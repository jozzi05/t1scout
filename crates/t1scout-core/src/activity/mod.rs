//! Activity (ADR 0006 §2, #132): the domain types and the service that writes, reads and hard-deletes them.
//!
//! The service works in the caller's `BEGIN IMMEDIATE` transaction and never commits (ADR 0006 §1). A write request
//! reserves one block of change stamps, one stamp per written row (ADR 0006 §6), and writes its rows in batched
//! statements of at most [`WRITE_BINDS_PER_STATEMENT`](crate::db::WRITE_BINDS_PER_STATEMENT) binds.
//!
//! Reads go through [`crate::query::search`] over [`ActivityTable`]. Callers pass [`DEFAULT_SORT`] when the client
//! gives no sort.

mod query;
mod repo;

use std::collections::HashMap;

use sqlx::SqliteConnection;

use crate::change_feed::{ChangeEvent, Collection, Op};
use crate::clock::{DriftWarner, TickError, tick};
use crate::db::WriteTx;
use crate::id::CoreId;
use crate::number::FiniteF64;
use crate::text::BoundedText;
use crate::time::{DocInstant, EpochMillis};
#[cfg(debug_assertions)]
use crate::write::all_unique;
use crate::write::{first_seen, tick_count};

pub use crate::row::Validity;
pub use query::{ActivityColumn, ActivityTable, DEFAULT_SORT};

/// Documents per write request (ADR 0006 §7). Nightscout already caps activity at 10 000. Checked here too, so a
/// caller bug can't move the change clock far ahead. The pipeline answers a larger body with 400 before it gets here.
pub const MAX_WRITE_ACTIVITY: usize = 10_000;
const _: () = assert!(MAX_WRITE_ACTIVITY <= crate::clock::MAX_STAMPS_PER_TICK as usize);

/// Every modelled column except bookkeeping: a full row (insert, replace, read).
#[derive(Debug, Clone, PartialEq)]
pub struct ActivityValues {
    pub occurred_at: DocInstant,
    pub kind: Option<BoundedText<1024>>,
    pub bpm: Option<FiniteF64>,
    pub steps: Option<FiniteF64>,
    pub accuracy: Option<FiniteF64>,
    pub heartrate: Option<FiniteF64>,
    pub author: Option<BoundedText<1024>>,
}

/// One row written by a request. Ids are distinct within a request (the caller folds duplicates).
///
/// Nightscout's ordered `bulkWrite` keeps the last of two equal `_id`s; the Nightscout activity slice folds
/// duplicates last-wins before calling [`write`].
#[derive(Debug, Clone, PartialEq)]
pub enum ActivityWrite {
    /// `modified_at = server_created_at = stamp`; `Deleted` → `deleted_at = stamp`.
    Insert {
        id: CoreId,
        values: ActivityValues,
        validity: Validity,
    },
    /// Every value column set from `values` (a field absent on replace is stored NULL); `modified_at = stamp`;
    /// `server_created_at` kept; `Valid` → `deleted_at` NULL; `Deleted` → `coalesce(deleted_at, stamp)`.
    Replace {
        id: CoreId,
        values: ActivityValues,
        validity: Validity,
    },
}

/// Per written row, in slice order. Inserts: `server_created_at = Some(stamp)`. Replaces: the stored value
/// (NULL stays NULL). Mapped from `RETURNING id, server_created_at` by id: RETURNING order is unspecified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActivityWritten {
    pub stamp: EpochMillis,
    pub server_created_at: Option<EpochMillis>,
}

/// A stored activity row.
#[derive(Debug, Clone, PartialEq)]
pub struct Activity {
    pub id: CoreId,
    pub modified_at: Option<EpochMillis>,
    pub server_created_at: Option<EpochMillis>,
    pub deleted_at: Option<EpochMillis>,
    pub values: ActivityValues,
}

/// Why an activity write, read or delete failed. Every variant is a 500 for the caller. `TooMany` is answered
/// with a 400 by the pipeline before it gets here. Log at `error` with the variant name only, never values, ids
/// or health data.
#[derive(Debug, thiserror::Error)]
pub enum ActivityError {
    #[error("more than {MAX_WRITE_ACTIVITY} activity records in one write")]
    TooMany,
    /// The UPDATE matched fewer rows than asked.
    #[error("an activity record to replace does not exist")]
    Missing,
    #[error("change clock exhausted: stamps must stay below 10000-01-01")]
    ClockExhausted,
    #[error("activity storage failed")]
    Db(#[source] sqlx::Error),
}

impl From<TickError> for ActivityError {
    fn from(err: TickError) -> Self {
        match err {
            TickError::Exhausted => Self::ClockExhausted,
            TickError::TooMany { .. } => Self::TooMany,
            TickError::Db(err) => Self::Db(err),
        }
    }
}

#[cfg(debug_assertions)]
fn write_id(write: &ActivityWrite) -> CoreId {
    match write {
        ActivityWrite::Insert { id, .. } | ActivityWrite::Replace { id, .. } => *id,
    }
}

/// Writes `writes` in the caller's open [`WriteTx`]; never commits. One clock tick for all rows:
/// row i gets stamp `first + i`. Empty → `Ok(vec![])` with no SQL. More than [`MAX_WRITE_ACTIVITY`] → `TooMany`
/// before any SQL. Returns one [`ActivityWritten`] per write, in slice order.
/// Records one Create or Update event per row after the replace count matches.
/// `warner` gets the drift check of the tick; pass the process-wide one.
pub async fn write(
    tx: &mut WriteTx,
    now: EpochMillis,
    warner: &DriftWarner,
    writes: &[ActivityWrite],
) -> Result<Vec<ActivityWritten>, ActivityError> {
    if writes.is_empty() {
        return Ok(Vec::new());
    }
    if writes.len() > MAX_WRITE_ACTIVITY {
        return Err(ActivityError::TooMany);
    }
    #[cfg(debug_assertions)]
    debug_assert!(
        all_unique(writes.iter().map(write_id)),
        "write ids must be unique within a write"
    );
    let stamps: Vec<EpochMillis> = tick(
        tx,
        now,
        tick_count(writes.len()).ok_or(ActivityError::TooMany)?,
        warner,
    )
    .await?
    .iter()
    .collect();
    // #161: one audit entry per request (collection activity, operation, count) in this transaction.
    repo::insert(tx, writes, &stamps)
        .await
        .map_err(ActivityError::Db)?;
    let replace_count = writes
        .iter()
        .filter(|write| matches!(write, ActivityWrite::Replace { .. }))
        .count();
    let returned = repo::replace(tx, writes, &stamps)
        .await
        .map_err(ActivityError::Db)?;
    if returned.len() != replace_count {
        return Err(ActivityError::Missing);
    }
    let created: HashMap<CoreId, _> = returned.into_iter().collect();
    let mut written = Vec::with_capacity(writes.len());
    for (write, stamp) in writes.iter().zip(&stamps) {
        let (op, id, server_created_at) = match write {
            ActivityWrite::Insert { id, .. } => (Op::Create, *id, Some(*stamp)),
            ActivityWrite::Replace { id, .. } => (
                Op::Update,
                *id,
                *created.get(id).ok_or(ActivityError::Missing)?,
            ),
        };
        written.push(ActivityWritten {
            stamp: *stamp,
            server_created_at,
        });
        tx.record(ChangeEvent {
            collection: Collection::Activity,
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
) -> Result<Vec<Activity>, ActivityError> {
    let unique = first_seen(ids);
    if unique.is_empty() {
        return Ok(Vec::new());
    }
    repo::get_many(conn, &unique)
        .await
        .map_err(ActivityError::Db)
}

/// Hard delete (v1 DELETE): removes the rows (Nightscout-side rows cascade once that table exists). Returns the
/// count; no tick. Records one Delete event per deleted row; `srv_modified` is the last stored `modified_at` from
/// `RETURNING`. Empty → `0` with no SQL. Unknown ids skipped. No length cap: the Nightscout caller passes
/// exactly one id (v1 DELETE has no filter form). Same shape as [`crate::treatments::delete`].
pub async fn delete(tx: &mut WriteTx, ids: &[CoreId]) -> Result<u64, ActivityError> {
    if ids.is_empty() {
        return Ok(0);
    }
    // #161: one audit entry per request (collection activity, operation, count) in this transaction.
    let deleted = repo::delete(tx, ids).await.map_err(ActivityError::Db)?;
    for (id, srv_modified) in &deleted {
        tx.record(ChangeEvent {
            collection: Collection::Activity,
            op: Op::Delete,
            id: *id,
            srv_modified: *srv_modified,
        });
    }
    Ok(u64::try_from(deleted.len()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests;
