//! Device status (ADR 0006 §2, #128): the domain types and the service that writes and reads them.
//!
//! The service works in the caller's `BEGIN IMMEDIATE` transaction and never commits (ADR 0006 §1). A write request
//! reserves one block of change stamps, one stamp per written row (ADR 0006 §6), and writes its rows in batched
//! statements of at most [`WRITE_BINDS_PER_STATEMENT`](crate::db::WRITE_BINDS_PER_STATEMENT) binds.

mod repo;

use std::collections::HashSet;
use std::num::NonZeroU32;

use sqlx::SqliteConnection;

use crate::clock::{DriftWarner, TickError, tick};
use crate::id::CoreId;
use crate::text::BoundedText;
use crate::time::{DocInstant, EpochMillis, UtcOffsetMinutes};

pub use crate::row::Validity;

/// Documents per write request (ADR 0006 §7, v1-query-101). Checked here too, so a caller bug can't move the change
/// clock far ahead. The pipeline answers a larger body with 400 before it gets here.
pub const MAX_WRITE_DEVICESTATUS: usize = 10_000;
const _: () = assert!(MAX_WRITE_DEVICESTATUS <= crate::clock::MAX_STAMPS_PER_TICK as usize);

/// Which of the four presence child rows a document carries. A child row exists iff that subtree was stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Subtrees {
    pub uploader: bool,
    pub pump: bool,
    pub loop_status: bool,
    pub openaps: bool,
}

/// Every modelled parent column except bookkeeping: a full row (insert, read).
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceStatusValues {
    pub recorded_at: DocInstant,
    pub utc_offset: Option<UtcOffsetMinutes>,
    pub device: Option<BoundedText<1024>>,
    pub subtrees: Subtrees,
}

/// One row written by a request. Ids are distinct within a request (the caller folds duplicates).
#[derive(Debug, Clone, PartialEq)]
pub enum DeviceStatusWrite {
    /// `modified_at = server_created_at = stamp`; `Deleted` → `deleted_at = stamp`.
    Insert {
        id: CoreId,
        values: DeviceStatusValues,
        validity: Validity,
    },
}

/// A stored device-status row.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceStatus {
    pub id: CoreId,
    pub modified_at: Option<EpochMillis>,
    pub server_created_at: Option<EpochMillis>,
    pub deleted_at: Option<EpochMillis>,
    pub values: DeviceStatusValues,
}

/// Why a device-status write or read failed. Every variant is a 500 for the caller. `TooMany` is answered with a 400
/// by the pipeline before it gets here. Log at `error` with the variant name only, never values, ids or health data.
#[derive(Debug, thiserror::Error)]
pub enum DeviceStatusError {
    #[error("more than {MAX_WRITE_DEVICESTATUS} device-status rows in one write")]
    TooMany,
    /// The UPDATE matched fewer rows than asked.
    #[error("a device-status row to delete does not exist")]
    Missing,
    #[error("change clock exhausted: stamps must stay below 10000-01-01")]
    ClockExhausted,
    #[error("device-status storage failed")]
    Db(#[source] sqlx::Error),
}

impl From<TickError> for DeviceStatusError {
    fn from(err: TickError) -> Self {
        match err {
            TickError::Exhausted => Self::ClockExhausted,
            TickError::TooMany { .. } => Self::TooMany,
            TickError::Db(err) => Self::Db(err),
        }
    }
}

/// Release-mode guard: a child `INSERT … SELECT … json_each` must write one row per flagged id.
pub(super) fn require_child_row_count(
    affected: u64,
    expected: usize,
) -> Result<(), DeviceStatusError> {
    if usize::try_from(affected).ok() == Some(expected) {
        Ok(())
    } else {
        Err(DeviceStatusError::Db(sqlx::Error::Protocol(
            "devicestatus child insert row count mismatch".into(),
        )))
    }
}

#[cfg(debug_assertions)]
fn write_id(write: &DeviceStatusWrite) -> CoreId {
    match write {
        DeviceStatusWrite::Insert { id, .. } => *id,
    }
}

#[cfg(debug_assertions)]
fn write_ids_are_unique(writes: &[DeviceStatusWrite]) -> bool {
    let mut seen = HashSet::new();
    writes.iter().all(|write| seen.insert(write_id(write)))
}

#[cfg(debug_assertions)]
fn ids_are_unique(ids: &[CoreId]) -> bool {
    let mut seen = HashSet::new();
    ids.iter().all(|id| seen.insert(*id))
}

fn tick_count(len: usize) -> Result<NonZeroU32, DeviceStatusError> {
    u32::try_from(len)
        .ok()
        .and_then(NonZeroU32::new)
        .ok_or(DeviceStatusError::TooMany)
}

/// Writes `writes` in the caller's open `BEGIN IMMEDIATE` transaction; never commits. One clock tick for all rows:
/// row i gets stamp `first + i`. Empty → `Ok(vec![])` with no SQL. More than [`MAX_WRITE_DEVICESTATUS`] → `TooMany`
/// before any SQL. Returns the stamps in slice order. Inserts have `modified_at = server_created_at = stamp`.
/// `warner` gets the drift check of the tick; pass the process-wide one.
pub async fn write(
    conn: &mut SqliteConnection,
    now: EpochMillis,
    warner: &DriftWarner,
    writes: &[DeviceStatusWrite],
) -> Result<Vec<EpochMillis>, DeviceStatusError> {
    if writes.is_empty() {
        return Ok(Vec::new());
    }
    if writes.len() > MAX_WRITE_DEVICESTATUS {
        return Err(DeviceStatusError::TooMany);
    }
    #[cfg(debug_assertions)]
    debug_assert!(
        write_ids_are_unique(writes),
        "write ids must be unique within a write"
    );
    let stamps: Vec<EpochMillis> = tick(conn, now, tick_count(writes.len())?, warner)
        .await?
        .iter()
        .collect();
    // #161: one audit entry per request (collection devicestatus, operation, count) in this transaction.
    repo::insert(conn, writes, &stamps).await?;
    Ok(stamps)
}

/// Rows by core id, in `ids` order of first appearance, soft-deleted included; unknown ids skipped.
/// Repeated ids are removed in Rust before binding. Empty after dedup → no SQL.
pub async fn get_many(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Vec<DeviceStatus>, DeviceStatusError> {
    let mut seen = HashSet::new();
    let unique: Vec<CoreId> = ids.iter().copied().filter(|id| seen.insert(*id)).collect();
    if unique.is_empty() {
        return Ok(Vec::new());
    }
    repo::get_many(conn, &unique)
        .await
        .map_err(DeviceStatusError::Db)
}

/// Soft delete (v3-doc-061): one tick; `modified_at = stamp`, `deleted_at = coalesce(deleted_at, stamp)`. Distinct
/// ids; any unknown id → `Missing`. Returns the stamps in `ids` order. Empty → `Ok(vec![])` with no SQL. More than
/// [`MAX_WRITE_DEVICESTATUS`] → `TooMany` before the tick.
/// `warner` gets the drift check of the tick; pass the process-wide one.
pub async fn soft_delete(
    conn: &mut SqliteConnection,
    now: EpochMillis,
    warner: &DriftWarner,
    ids: &[CoreId],
) -> Result<Vec<EpochMillis>, DeviceStatusError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    if ids.len() > MAX_WRITE_DEVICESTATUS {
        return Err(DeviceStatusError::TooMany);
    }
    #[cfg(debug_assertions)]
    debug_assert!(
        ids_are_unique(ids),
        "soft_delete ids must be unique within a call"
    );
    let stamps: Vec<EpochMillis> = tick(conn, now, tick_count(ids.len())?, warner)
        .await?
        .iter()
        .collect();
    // #161: one audit entry per request (collection devicestatus, operation, count) in this transaction.
    let affected = repo::soft_delete(conn, ids, &stamps)
        .await
        .map_err(DeviceStatusError::Db)?;
    if usize::try_from(affected).ok() != Some(ids.len()) {
        return Err(DeviceStatusError::Missing);
    }
    Ok(stamps)
}

/// Hard delete (v1 DELETE, v3 permanent): removes the rows; child rows cascade. Returns the count; no tick.
/// Empty → `0` with no SQL.
pub async fn delete(conn: &mut SqliteConnection, ids: &[CoreId]) -> Result<u64, DeviceStatusError> {
    if ids.is_empty() {
        return Ok(0);
    }
    // #161: one audit entry per request (collection devicestatus, operation, count) in this transaction.
    repo::delete(conn, ids).await.map_err(DeviceStatusError::Db)
}

#[cfg(test)]
mod tests;
