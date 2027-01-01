//! Device status (ADR 0006 §2, #128): the domain types and the service that writes and reads them.
//!
//! The service works in the caller's `BEGIN IMMEDIATE` transaction and never commits (ADR 0006 §1). A write request
//! reserves one block of change stamps, one stamp per written row (ADR 0006 §6), and writes its rows in batched
//! statements of at most [`WRITE_BINDS_PER_STATEMENT`](crate::db::WRITE_BINDS_PER_STATEMENT) binds.
//!
//! A child row exists iff the matching `Option<…Values>` is `Some` on write. On read, presence is the `has_*` flag
//! from the child `LEFT JOIN`; an empty subtree (`Some` with every typed leaf NULL, `enacted` false) stays present.

mod query;
mod repo;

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
pub use query::{DeviceStatusColumn, DeviceStatusHead, DeviceStatusTable, delete_older_than};

/// Documents per write request (ADR 0006 §7, v1-query-101). Checked here too, so a caller bug can't move the change
/// clock far ahead. The pipeline answers a larger body with 400 before it gets here.
pub const MAX_WRITE_DEVICESTATUS: usize = 10_000;
const _: () = assert!(MAX_WRITE_DEVICESTATUS <= crate::clock::MAX_STAMPS_PER_TICK as usize);

/// Typed `uploader` leaves. A child row is written when [`DeviceStatusValues::uploader`] is `Some`.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct UploaderValues {
    #[sqlx(rename = "uploader_battery")]
    pub battery: Option<i64>,
}

/// Typed `pump` leaves. A child row is written when [`DeviceStatusValues::pump`] is `Some`.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct PumpValues {
    pub reservoir: Option<FiniteF64>,
    pub battery_percent: Option<i64>,
    #[sqlx(rename = "clock_at")]
    pub clock: Option<DocInstant>,
}

/// Typed `loop` leaves. A child row is written when [`DeviceStatusValues::loop_status`] is `Some`.
/// `enacted` is true iff `loop.enacted` was stored as a JSON object.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct LoopValues {
    #[sqlx(rename = "loop_iob")]
    pub iob: Option<FiniteF64>,
    pub cob: Option<FiniteF64>,
    pub enacted: bool,
    pub enacted_at: Option<DocInstant>,
    pub failure_reason: Option<BoundedText<16384>>,
}

/// Typed `openaps` leaves. A child row is written when [`DeviceStatusValues::openaps`] is `Some`.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct OpenapsValues {
    #[sqlx(rename = "openaps_iob")]
    pub iob: Option<FiniteF64>,
}

/// Every modelled parent column except bookkeeping: a full row (insert, read).
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceStatusValues {
    pub recorded_at: DocInstant,
    pub utc_offset: Option<UtcOffsetMinutes>,
    pub device: Option<BoundedText<1024>>,
    pub uploader: Option<UploaderValues>,
    pub pump: Option<PumpValues>,
    pub loop_status: Option<LoopValues>,
    pub openaps: Option<OpenapsValues>,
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
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct DeviceStatus {
    pub id: CoreId,
    pub modified_at: Option<EpochMillis>,
    pub server_created_at: Option<EpochMillis>,
    pub deleted_at: Option<EpochMillis>,
    #[sqlx(flatten)]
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
    /// Invalid → later 400; Timeout / Db / Cursor → later 500.
    #[error(transparent)]
    Query(#[from] crate::query::QueryError),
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

/// Release-mode guard: a child INSERT chunk must write one row per payload.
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

/// Writes `writes` in the caller's open [`WriteTx`]; never commits. One clock tick for all rows:
/// row i gets stamp `first + i`. Empty → `Ok(vec![])` with no SQL. More than [`MAX_WRITE_DEVICESTATUS`] → `TooMany`
/// before any SQL. Returns the stamps in slice order. Inserts have `modified_at = server_created_at = stamp`.
/// Records one Create event per row after the insert succeeds.
/// `warner` gets the drift check of the tick; pass the process-wide one.
pub async fn write(
    tx: &mut WriteTx,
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
        all_unique(writes.iter().map(write_id)),
        "write ids must be unique within a write"
    );
    let stamps: Vec<EpochMillis> = tick(
        tx,
        now,
        tick_count(writes.len()).ok_or(DeviceStatusError::TooMany)?,
        warner,
    )
    .await?
    .iter()
    .collect();
    repo::insert(tx, writes, &stamps).await?;
    for (write, stamp) in writes.iter().zip(&stamps) {
        let DeviceStatusWrite::Insert { id, .. } = write;
        tx.record(ChangeEvent {
            collection: Collection::DeviceStatus,
            op: Op::Create,
            id: *id,
            srv_modified: Some(*stamp),
        });
    }
    Ok(stamps)
}

/// Rows by core id, in `ids` order of first appearance, soft-deleted included; unknown ids skipped.
/// Repeated ids are removed in Rust before binding. Empty after dedup → no SQL.
pub async fn get_many(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Vec<DeviceStatus>, DeviceStatusError> {
    let unique = first_seen(ids);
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
    tx: &mut WriteTx,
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
        all_unique(ids),
        "soft_delete ids must be unique within a call"
    );
    let stamps: Vec<EpochMillis> = tick(
        tx,
        now,
        tick_count(ids.len()).ok_or(DeviceStatusError::TooMany)?,
        warner,
    )
    .await?
    .iter()
    .collect();
    let affected = repo::soft_delete(tx, ids, &stamps)
        .await
        .map_err(DeviceStatusError::Db)?;
    if usize::try_from(affected).ok() != Some(ids.len()) {
        return Err(DeviceStatusError::Missing);
    }
    for (id, stamp) in ids.iter().zip(&stamps) {
        tx.record(ChangeEvent {
            collection: Collection::DeviceStatus,
            op: Op::Delete,
            id: *id,
            srv_modified: Some(*stamp),
        });
    }
    Ok(stamps)
}

/// Hard delete (v1 DELETE, v3 permanent): removes the rows; child rows cascade. Returns the count; no tick.
/// Records one Delete event per deleted row; `srv_modified` is the last stored `modified_at` from `RETURNING`.
/// Empty → `0` with no SQL. Unknown ids skipped.
pub async fn delete(tx: &mut WriteTx, ids: &[CoreId]) -> Result<u64, DeviceStatusError> {
    if ids.is_empty() {
        return Ok(0);
    }
    let deleted = repo::delete(tx, ids).await.map_err(DeviceStatusError::Db)?;
    for (id, srv_modified) in &deleted {
        tx.record_hard_delete(ChangeEvent {
            collection: Collection::DeviceStatus,
            op: Op::Delete,
            id: *id,
            srv_modified: *srv_modified,
        });
    }
    Ok(u64::try_from(deleted.len()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod query_tests;
#[cfg(test)]
mod tests;
