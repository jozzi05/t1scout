//! Food (ADR 0006 §2, #130): the domain types and the service that writes, reads, soft-deletes and hard-deletes them.
//!
//! The service works in the caller's `BEGIN IMMEDIATE` transaction and never commits (ADR 0006 §1). A write request
//! reserves one block of change stamps, one stamp per written row (ADR 0006 §6), and writes its rows in batched
//! statements of at most [`WRITE_BINDS_PER_STATEMENT`](crate::db::WRITE_BINDS_PER_STATEMENT) binds.
//!
//! Nightscout field names stay out of this module. Unknown keys live in the Nightscout layer's `extra`.
//!
//! Reads go through [`crate::query::search`] over [`FoodTable`]. Callers pass [`FOOD_CORE_DEFAULT_SORT`] when the
//! client gives no sort. [`find_occurred_at`] is the core half of the v3 food fallback lookup.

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
use crate::time::{DocInstant, EpochMillis, UtcOffsetMinutes};
#[cfg(debug_assertions)]
use crate::write::all_unique;
use crate::write::{first_seen, tick_count};

pub use crate::row::Validity;
pub use query::{FOOD_CORE_DEFAULT_SORT, FoodColumn, FoodTable};

/// Documents per write request (ADR 0006 §7, v1-query-101). Checked here too, so a caller bug can't move the change
/// clock far ahead. The pipeline answers a larger body with 400 before it gets here.
pub const MAX_WRITE_FOOD: usize = 10_000;
const _: () = assert!(MAX_WRITE_FOOD <= crate::clock::MAX_STAMPS_PER_TICK as usize);

/// Every modelled column except bookkeeping: a full row (insert, replace, read).
#[derive(Debug, Clone, PartialEq)]
pub struct FoodValues {
    /// Required. Callers fill this before the write; storage rejects a missing instant.
    pub occurred_at: DocInstant,
    pub utc_offset: Option<UtcOffsetMinutes>,
    pub kind: Option<BoundedText<1024>>,
    pub name: Option<BoundedText<1024>>,
    pub category: Option<BoundedText<1024>>,
    pub subcategory: Option<BoundedText<1024>>,
    pub portion: Option<FiniteF64>,
    pub unit: Option<BoundedText<1024>>,
    pub carbs: Option<FiniteF64>,
    pub fat: Option<FiniteF64>,
    pub protein: Option<FiniteF64>,
    pub energy: Option<FiniteF64>,
    pub gi: Option<FiniteF64>,
    pub hidden: Option<bool>,
    pub hide_after_use: Option<bool>,
    pub position: Option<i64>,
}

/// One row written by a request. Ids are distinct within a request (the caller folds duplicates).
#[derive(Debug, Clone, PartialEq)]
pub enum FoodWrite {
    /// `modified_at = server_created_at = stamp`; `Deleted` → `deleted_at = stamp`.
    Insert {
        id: CoreId,
        values: FoodValues,
        validity: Validity,
    },
    /// Every value column set from `values` (a field absent on replace is stored NULL); `modified_at = stamp`;
    /// `server_created_at` kept; `Valid` → `deleted_at` NULL; `Deleted` → `coalesce(deleted_at, stamp)`.
    Replace {
        id: CoreId,
        values: FoodValues,
        validity: Validity,
    },
}

/// Per written row, in slice order. Inserts: `server_created_at = Some(stamp)`. Replaces: the stored value
/// (NULL stays NULL). Mapped from `RETURNING id, server_created_at` by id: RETURNING order is unspecified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoodWritten {
    pub stamp: EpochMillis,
    pub server_created_at: Option<EpochMillis>,
}

/// A stored food row.
#[derive(Debug, Clone, PartialEq)]
pub struct Food {
    pub id: CoreId,
    pub modified_at: Option<EpochMillis>,
    pub server_created_at: Option<EpochMillis>,
    pub deleted_at: Option<EpochMillis>,
    pub values: FoodValues,
}

/// Why a food write, read or delete failed. Every variant is a 500 for the caller. `TooMany` is answered
/// with a 400 by the pipeline before it gets here. Log at `error` with the variant name only, never values, ids
/// or health data.
#[derive(Debug, thiserror::Error)]
pub enum FoodError {
    #[error("more than {MAX_WRITE_FOOD} food records in one write")]
    TooMany,
    /// The UPDATE matched fewer rows than asked.
    #[error("a food record to replace or delete does not exist")]
    Missing,
    #[error("change clock exhausted: stamps must stay below 10000-01-01")]
    ClockExhausted,
    #[error("food storage failed")]
    Db(#[source] sqlx::Error),
}

impl From<TickError> for FoodError {
    fn from(err: TickError) -> Self {
        match err {
            TickError::Exhausted => Self::ClockExhausted,
            TickError::TooMany { .. } => Self::TooMany,
            TickError::Db(err) => Self::Db(err),
        }
    }
}

#[cfg(debug_assertions)]
fn write_id(write: &FoodWrite) -> CoreId {
    match write {
        FoodWrite::Insert { id, .. } | FoodWrite::Replace { id, .. } => *id,
    }
}

/// Writes `writes` in the caller's open [`WriteTx`]; never commits. One clock tick for all rows:
/// row i gets stamp `first + i`. Empty → `Ok(vec![])` with no SQL. More than [`MAX_WRITE_FOOD`] → `TooMany`
/// before any SQL. Returns one [`FoodWritten`] per write, in slice order.
/// Records one Create or Update event per row after the replace count matches.
/// `warner` gets the drift check of the tick; pass the process-wide one.
pub async fn write(
    tx: &mut WriteTx,
    now: EpochMillis,
    warner: &DriftWarner,
    writes: &[FoodWrite],
) -> Result<Vec<FoodWritten>, FoodError> {
    if writes.is_empty() {
        return Ok(Vec::new());
    }
    if writes.len() > MAX_WRITE_FOOD {
        return Err(FoodError::TooMany);
    }
    #[cfg(debug_assertions)]
    debug_assert!(
        all_unique(writes.iter().map(write_id)),
        "write ids must be unique within a write"
    );
    let stamps: Vec<EpochMillis> = tick(
        tx,
        now,
        tick_count(writes.len()).ok_or(FoodError::TooMany)?,
        warner,
    )
    .await?
    .iter()
    .collect();
    // #161: one audit entry per request (collection food, operation, count) in this transaction.
    repo::insert(tx, writes, &stamps)
        .await
        .map_err(FoodError::Db)?;
    let replace_count = writes
        .iter()
        .filter(|write| matches!(write, FoodWrite::Replace { .. }))
        .count();
    let returned = repo::replace(tx, writes, &stamps)
        .await
        .map_err(FoodError::Db)?;
    if returned.len() != replace_count {
        return Err(FoodError::Missing);
    }
    let created: HashMap<CoreId, _> = returned.into_iter().collect();
    let mut written = Vec::with_capacity(writes.len());
    for (write, stamp) in writes.iter().zip(&stamps) {
        let (op, id, server_created_at) = match write {
            FoodWrite::Insert { id, .. } => (Op::Create, *id, Some(*stamp)),
            FoodWrite::Replace { id, .. } => {
                (Op::Update, *id, *created.get(id).ok_or(FoodError::Missing)?)
            }
        };
        written.push(FoodWritten {
            stamp: *stamp,
            server_created_at,
        });
        tx.record(ChangeEvent {
            collection: Collection::Food,
            op,
            id,
            srv_modified: Some(*stamp),
        });
    }
    Ok(written)
}

/// Rows by core id, in `ids` order of first appearance, soft-deleted included; unknown ids skipped.
/// Repeated ids are removed in Rust before binding. Empty after dedup → no SQL.
pub async fn get_many(conn: &mut SqliteConnection, ids: &[CoreId]) -> Result<Vec<Food>, FoodError> {
    let unique = first_seen(ids);
    if unique.is_empty() {
        return Ok(Vec::new());
    }
    repo::get_many(conn, &unique).await.map_err(FoodError::Db)
}

/// Soft delete (v3-doc-061): one tick; `modified_at = stamp`, `deleted_at = coalesce(deleted_at, stamp)`. Distinct
/// ids; any unknown id → `Missing`. Returns the stamps in `ids` order. Empty → `Ok(vec![])` with no SQL. More than
/// [`MAX_WRITE_FOOD`] → `TooMany` before the tick.
/// `warner` gets the drift check of the tick; pass the process-wide one.
pub async fn soft_delete(
    tx: &mut WriteTx,
    now: EpochMillis,
    warner: &DriftWarner,
    ids: &[CoreId],
) -> Result<Vec<EpochMillis>, FoodError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    if ids.len() > MAX_WRITE_FOOD {
        return Err(FoodError::TooMany);
    }
    #[cfg(debug_assertions)]
    debug_assert!(
        all_unique(ids),
        "soft_delete ids must be unique within a call"
    );
    let stamps: Vec<EpochMillis> = tick(
        tx,
        now,
        tick_count(ids.len()).ok_or(FoodError::TooMany)?,
        warner,
    )
    .await?
    .iter()
    .collect();
    // #161: one audit entry per request (collection food, operation, count) in this transaction.
    let affected = repo::soft_delete(tx, ids, &stamps)
        .await
        .map_err(FoodError::Db)?;
    if usize::try_from(affected).ok() != Some(ids.len()) {
        return Err(FoodError::Missing);
    }
    for (id, stamp) in ids.iter().zip(&stamps) {
        tx.record(ChangeEvent {
            collection: Collection::Food,
            op: Op::Delete,
            id: *id,
            srv_modified: Some(*stamp),
        });
    }
    Ok(stamps)
}

/// Core ids whose `occurred_at` equals `at`, in core-id order. Soft-deleted rows included.
/// Caller holds `BEGIN IMMEDIATE` when this runs inside a write.
pub async fn find_occurred_at(
    conn: &mut SqliteConnection,
    at: DocInstant,
) -> Result<Vec<CoreId>, FoodError> {
    repo::find_occurred_at(conn, at)
        .await
        .map_err(FoodError::Db)
}

/// Hard delete (v1 DELETE, v3 permanent): removes the rows (`ns_food` cascades).
/// Returns the count; no tick. Records one Delete event per deleted row; `srv_modified` is the last stored
/// `modified_at` from `RETURNING`. Empty → `0` with no SQL. Unknown ids skipped.
pub async fn delete(tx: &mut WriteTx, ids: &[CoreId]) -> Result<u64, FoodError> {
    if ids.is_empty() {
        return Ok(0);
    }
    // #161: one audit entry per request (collection food, operation, count) in this transaction.
    let deleted = repo::delete(tx, ids).await.map_err(FoodError::Db)?;
    for (id, srv_modified) in &deleted {
        tx.record(ChangeEvent {
            collection: Collection::Food,
            op: Op::Delete,
            id: *id,
            srv_modified: *srv_modified,
        });
    }
    Ok(u64::try_from(deleted.len()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests;
