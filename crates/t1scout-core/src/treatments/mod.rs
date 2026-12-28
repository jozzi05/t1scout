//! Treatments (ADR 0006 §2, #127): the domain types and the service that writes and reads them.
//!
//! The service works in the caller's `BEGIN IMMEDIATE` transaction and never commits (ADR 0006 §1). A write request
//! reserves one block of change stamps, one stamp per written row (ADR 0006 §6), and writes its rows in batched
//! statements of at most [`WRITE_BINDS_PER_STATEMENT`](crate::db::WRITE_BINDS_PER_STATEMENT) binds.
//!
//! Filtered and ordered reads go through [`crate::query::search`] over [`TreatmentTable`]. Callers fill
//! the sort. Nightscout field names stay out of this module.

mod query;
mod repo;

use std::collections::HashMap;

use sqlx::SqliteConnection;

use crate::change_feed::{ChangeEvent, Collection, Op};
use crate::clock::{DriftWarner, TickError, tick};
use crate::db::WriteTx;
use crate::glucose::{Glucose, GlucoseTargets};
use crate::id::CoreId;
use crate::number::FiniteF64;
use crate::text::BoundedText;
use crate::time::{DocInstant, EpochMillis, UtcOffsetMinutes};
#[cfg(debug_assertions)]
use crate::write::all_unique;
use crate::write::{first_seen, tick_count};

pub use crate::row::Validity;
pub use query::{TreatmentColumn, TreatmentTable};

#[cfg(any(test, feature = "test-support"))]
pub mod query_fixture;

/// Rows per write request. At most two rows per v1 document (the preBolus companion); KD-29 caps v1 documents at
/// 10 000. Checked here too, so a caller bug can't move the change clock far ahead. The pipeline answers a larger
/// body with 400 before it gets here (KD-29).
pub const MAX_WRITE_TREATMENTS: usize = 20_000;
const _: () = assert!(MAX_WRITE_TREATMENTS <= crate::clock::MAX_STAMPS_PER_TICK as usize);

/// Every modelled column except bookkeeping: a full row (insert, replace, read).
#[derive(Debug, Clone, PartialEq)]
pub struct TreatmentValues {
    pub occurred_at: DocInstant,
    pub utc_offset: Option<UtcOffsetMinutes>,
    pub event_type: Option<BoundedText<1024>>,
    pub insulin: Option<FiniteF64>,
    pub carbs: Option<FiniteF64>,
    pub fat: Option<FiniteF64>,
    pub protein: Option<FiniteF64>,
    pub duration_min: Option<FiniteF64>,
    pub rate: Option<FiniteF64>,
    pub percent: Option<FiniteF64>,
    pub absolute: Option<FiniteF64>,
    pub relative: Option<FiniteF64>,
    pub notes: Option<BoundedText<16384>>,
    pub author: Option<BoundedText<1024>>,
    pub glucose: Option<Glucose>,
    pub glucose_source: Option<BoundedText<1024>>,
    pub targets: Option<GlucoseTargets>,
    pub profile_name: Option<BoundedText<256>>,
}

/// One row written by a request. Ids are distinct within a request (the caller folds duplicates).
#[derive(Debug, Clone, PartialEq)]
pub enum TreatmentWrite {
    /// `modified_at = server_created_at = stamp`; `Deleted` → `deleted_at = stamp`.
    Insert {
        id: CoreId,
        values: TreatmentValues,
        validity: Validity,
    },
    /// Every value column set from `values` (v1-treatments-028); `modified_at = stamp`; `server_created_at` kept;
    /// `Valid` → `deleted_at` NULL; `Deleted` → `coalesce(deleted_at, stamp)`.
    Replace {
        id: CoreId,
        values: TreatmentValues,
        validity: Validity,
    },
}

/// Per written row, in slice order. Inserts: `server_created_at = Some(stamp)`. Replaces: the stored value
/// (NULL stays NULL). Mapped from `RETURNING id, server_created_at` by id: RETURNING order is unspecified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreatmentWritten {
    pub stamp: EpochMillis,
    pub server_created_at: Option<EpochMillis>,
}

/// A stored treatment.
#[derive(Debug, Clone, PartialEq)]
pub struct Treatment {
    pub id: CoreId,
    pub modified_at: Option<EpochMillis>,
    pub server_created_at: Option<EpochMillis>,
    pub deleted_at: Option<EpochMillis>,
    pub values: TreatmentValues,
}

/// The fallback key of v1-treatments-027 (`created_at` instant, `eventType`; NULL = missing).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TreatmentKey<'a> {
    pub occurred_at: DocInstant,
    pub event_type: Option<&'a str>,
}

/// A stored row with key `keys[key]`, soft-deleted rows included. Only what rule 4 needs from the core.
/// `key` is the **global** index into the caller's `keys` slice (chunk offset added).
#[derive(Debug, Clone, PartialEq)]
pub struct KeyHit {
    pub key: usize,
    pub id: CoreId,
    pub carbs: Option<FiniteF64>,
    pub insulin: Option<FiniteF64>,
}

/// Why a treatments write or read failed. Every variant is a 500 for the caller. `TooMany` is answered with a 400
/// by the pipeline before it gets here (KD-29). Log at `error` with the variant name only, never values, ids or
/// health data.
#[derive(Debug, thiserror::Error)]
pub enum TreatmentsError {
    #[error("more than {MAX_WRITE_TREATMENTS} treatments in one write")]
    TooMany,
    /// The UPDATE matched fewer rows than asked.
    #[error("a treatment to replace or delete does not exist")]
    Missing,
    #[error("change clock exhausted: stamps must stay below 10000-01-01")]
    ClockExhausted,
    #[error("treatments storage failed")]
    Db(#[source] sqlx::Error),
}

impl From<TickError> for TreatmentsError {
    fn from(err: TickError) -> Self {
        match err {
            TickError::Exhausted => Self::ClockExhausted,
            TickError::TooMany { .. } => Self::TooMany,
            TickError::Db(err) => Self::Db(err),
        }
    }
}

#[cfg(debug_assertions)]
fn write_id(write: &TreatmentWrite) -> CoreId {
    match write {
        TreatmentWrite::Insert { id, .. } | TreatmentWrite::Replace { id, .. } => *id,
    }
}

/// Writes `writes` in the caller's open [`WriteTx`]; never commits. One clock tick for all rows:
/// row i gets stamp `first + i`. Empty → `Ok(vec![])` with no SQL. More than [`MAX_WRITE_TREATMENTS`] → `TooMany`
/// before any SQL. Returns one [`TreatmentWritten`] per write, in slice order.
/// Records one Create or Update event per row after the replace count matches.
/// `warner` gets the drift check of the tick; pass the process-wide one.
pub async fn write(
    tx: &mut WriteTx,
    now: EpochMillis,
    warner: &DriftWarner,
    writes: &[TreatmentWrite],
) -> Result<Vec<TreatmentWritten>, TreatmentsError> {
    if writes.is_empty() {
        return Ok(Vec::new());
    }
    if writes.len() > MAX_WRITE_TREATMENTS {
        return Err(TreatmentsError::TooMany);
    }
    #[cfg(debug_assertions)]
    debug_assert!(
        all_unique(writes.iter().map(write_id)),
        "write ids must be unique within a write"
    );
    let stamps: Vec<EpochMillis> = tick(
        tx,
        now,
        tick_count(writes.len()).ok_or(TreatmentsError::TooMany)?,
        warner,
    )
    .await?
    .iter()
    .collect();
    // #161: one audit entry per request (collection treatments, operation, count) in this transaction.
    repo::insert(tx, writes, &stamps)
        .await
        .map_err(TreatmentsError::Db)?;
    let replace_ids: Vec<CoreId> = writes
        .iter()
        .filter_map(|write| match write {
            TreatmentWrite::Replace { id, .. } => Some(*id),
            TreatmentWrite::Insert { .. } => None,
        })
        .collect();
    let returned = repo::replace(tx, writes, &stamps)
        .await
        .map_err(TreatmentsError::Db)?;
    if returned.len() != replace_ids.len() {
        return Err(TreatmentsError::Missing);
    }
    let created: HashMap<CoreId, _> = returned.into_iter().collect();
    let mut written = Vec::with_capacity(writes.len());
    for (write, stamp) in writes.iter().zip(&stamps) {
        let (op, id, server_created_at) = match write {
            TreatmentWrite::Insert { id, .. } => (Op::Create, *id, Some(*stamp)),
            TreatmentWrite::Replace { id, .. } => (
                Op::Update,
                *id,
                *created.get(id).ok_or(TreatmentsError::Missing)?,
            ),
        };
        written.push(TreatmentWritten {
            stamp: *stamp,
            server_created_at,
        });
        tx.record(ChangeEvent {
            collection: Collection::Treatments,
            op,
            id,
            srv_modified: Some(*stamp),
        });
    }
    Ok(written)
}

/// Rows by core id, in `ids` order of first appearance, soft-deleted included; unknown ids skipped.
/// Repeated ids are removed in Rust before binding. Empty after dedup → no SQL.
pub async fn get_many(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Vec<Treatment>, TreatmentsError> {
    let unique = first_seen(ids);
    if unique.is_empty() {
        return Ok(Vec::new());
    }
    repo::get_many(conn, &unique)
        .await
        .map_err(TreatmentsError::Db)
}

/// Every stored row per key, sorted by `(key, id)`. Empty → no SQL. Duplicate keys are a caller bug
/// (`debug_assert!`).
pub async fn find_keys(
    conn: &mut SqliteConnection,
    keys: &[TreatmentKey<'_>],
) -> Result<Vec<KeyHit>, TreatmentsError> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    #[cfg(debug_assertions)]
    debug_assert!(
        all_unique(keys.iter().copied()),
        "find_keys keys must be unique within a call"
    );
    repo::find_keys(conn, keys)
        .await
        .map_err(TreatmentsError::Db)
}

/// Soft delete (v3-doc-061): one tick; `modified_at = stamp`, `deleted_at = coalesce(deleted_at, stamp)`. Distinct
/// ids; any unknown id → `Missing`. Returns the stamps in `ids` order. Empty → `Ok(vec![])` with no SQL. More than
/// [`MAX_WRITE_TREATMENTS`] → `TooMany` before the tick.
/// `warner` gets the drift check of the tick; pass the process-wide one.
pub async fn soft_delete(
    tx: &mut WriteTx,
    now: EpochMillis,
    warner: &DriftWarner,
    ids: &[CoreId],
) -> Result<Vec<EpochMillis>, TreatmentsError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    if ids.len() > MAX_WRITE_TREATMENTS {
        return Err(TreatmentsError::TooMany);
    }
    #[cfg(debug_assertions)]
    debug_assert!(
        all_unique(ids),
        "soft_delete ids must be unique within a call"
    );
    let stamps: Vec<EpochMillis> = tick(
        tx,
        now,
        tick_count(ids.len()).ok_or(TreatmentsError::TooMany)?,
        warner,
    )
    .await?
    .iter()
    .collect();
    // #161: one audit entry per request (collection treatments, operation, count) in this transaction.
    let affected = repo::soft_delete(tx, ids, &stamps)
        .await
        .map_err(TreatmentsError::Db)?;
    if usize::try_from(affected).ok() != Some(ids.len()) {
        return Err(TreatmentsError::Missing);
    }
    for (id, stamp) in ids.iter().zip(&stamps) {
        tx.record(ChangeEvent {
            collection: Collection::Treatments,
            op: Op::Delete,
            id: *id,
            srv_modified: Some(*stamp),
        });
    }
    Ok(stamps)
}

/// Hard delete (v1 DELETE, v3 permanent): removes the rows (Nightscout-side rows cascade). Returns the count; no
/// tick. Records one Delete event per deleted row; `srv_modified` is the last stored `modified_at` from `RETURNING`.
/// Empty → `0` with no SQL. Unknown ids skipped (count may be `< ids.len()`).
pub async fn delete(tx: &mut WriteTx, ids: &[CoreId]) -> Result<u64, TreatmentsError> {
    if ids.is_empty() {
        return Ok(0);
    }
    // #161: one audit entry per request (collection treatments, operation, count) in this transaction.
    let deleted = repo::delete(tx, ids).await.map_err(TreatmentsError::Db)?;
    for (id, srv_modified) in &deleted {
        tx.record(ChangeEvent {
            collection: Collection::Treatments,
            op: Op::Delete,
            id: *id,
            srv_modified: *srv_modified,
        });
    }
    Ok(u64::try_from(deleted.len()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests;
