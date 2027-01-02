//! Glucose entries (ADR 0006 §2, #126): the domain types and the service that writes and reads them.
//!
//! The service works in the caller's `BEGIN IMMEDIATE` transaction and never commits (ADR 0006 §1). A write request
//! reserves one block of change stamps, one stamp per written row (ADR 0006 §6), and writes its rows in batched
//! statements of at most [`WRITE_BINDS_PER_STATEMENT`](crate::db::WRITE_BINDS_PER_STATEMENT) binds.
//!
//! Reads go through [`crate::query::search`] over [`EntryTable`]. Callers fill the sort. Nightscout
//! field names stay out of this module.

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
use crate::write::tick_count;

pub use crate::row::Validity;
pub use query::{EntryColumn, EntryTable};

#[cfg(any(test, feature = "test-support"))]
pub mod query_fixture;

/// Documents per write request (ADR 0006 §7). Checked here too, so a caller bug can't move the clock far ahead.
pub const MAX_WRITE_ENTRIES: usize = 10_000;
const _: () = assert!(MAX_WRITE_ENTRIES <= crate::clock::MAX_STAMPS_PER_TICK as usize);

/// The entry `type` (`kind` column). Stored values decode by exact match (`sgv`, `mbg`, `cal`,
/// `other`); unknown text fails as `ColumnDecode` (the CHECK keeps it out of the table).
/// [`from_type_text`](Self::from_type_text) is the lenient input parser: any text other than the
/// three standard spellings is `Other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum EntryKind {
    Sgv,
    Mbg,
    Cal,
    Other,
}

impl EntryKind {
    /// Exact match on `sgv`, `mbg`, `cal`; anything else (`SGV`, `""`, `Sensor`) is `Other`.
    pub fn from_type_text(text: &str) -> Self {
        match text {
            "sgv" => Self::Sgv,
            "mbg" => Self::Mbg,
            "cal" => Self::Cal,
            _ => Self::Other,
        }
    }

    /// The `kind` column value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sgv => "sgv",
            Self::Mbg => "mbg",
            Self::Cal => "cal",
            Self::Other => "other",
        }
    }
}

/// Trend arrow (`direction` column): the spellings of Nightscout's `lib/plugins/direction.js:55-67`.
/// Stored values decode by exact match; unknown text fails as `ColumnDecode` (the CHECK keeps it
/// out of the table). [`from_text`](Self::from_text) is the lenient input parser: anything else is
/// `Other`; the caller keeps the original text (ADR 0006 §2: never 400).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, sqlx::Type)]
pub enum Direction {
    #[sqlx(rename = "TripleUp")]
    TripleUp,
    #[sqlx(rename = "DoubleUp")]
    DoubleUp,
    #[sqlx(rename = "SingleUp")]
    SingleUp,
    #[sqlx(rename = "FortyFiveUp")]
    FortyFiveUp,
    #[sqlx(rename = "Flat")]
    Flat,
    #[sqlx(rename = "FortyFiveDown")]
    FortyFiveDown,
    #[sqlx(rename = "SingleDown")]
    SingleDown,
    #[sqlx(rename = "DoubleDown")]
    DoubleDown,
    #[sqlx(rename = "TripleDown")]
    TripleDown,
    #[sqlx(rename = "NONE")]
    None,
    #[sqlx(rename = "NOT COMPUTABLE")]
    NotComputable,
    #[sqlx(rename = "RATE OUT OF RANGE")]
    RateOutOfRange,
    #[sqlx(rename = "other")]
    Other,
}

impl Direction {
    const ALL: [(Self, &'static str); 13] = [
        (Self::TripleUp, "TripleUp"),
        (Self::DoubleUp, "DoubleUp"),
        (Self::SingleUp, "SingleUp"),
        (Self::FortyFiveUp, "FortyFiveUp"),
        (Self::Flat, "Flat"),
        (Self::FortyFiveDown, "FortyFiveDown"),
        (Self::SingleDown, "SingleDown"),
        (Self::DoubleDown, "DoubleDown"),
        (Self::TripleDown, "TripleDown"),
        (Self::None, "NONE"),
        (Self::NotComputable, "NOT COMPUTABLE"),
        (Self::RateOutOfRange, "RATE OUT OF RANGE"),
        (Self::Other, "other"),
    ];

    /// Exact match on a Nightscout spelling; anything else (`up`, `flat`, `other`) is `Other`.
    pub fn from_text(text: &str) -> Self {
        Self::ALL
            .iter()
            .find(|(d, name)| *d != Self::Other && *name == text)
            .map_or(Self::Other, |(d, _)| *d)
    }

    /// The `direction` column value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TripleUp => "TripleUp",
            Self::DoubleUp => "DoubleUp",
            Self::SingleUp => "SingleUp",
            Self::FortyFiveUp => "FortyFiveUp",
            Self::Flat => "Flat",
            Self::FortyFiveDown => "FortyFiveDown",
            Self::SingleDown => "SingleDown",
            Self::DoubleDown => "DoubleDown",
            Self::TripleDown => "TripleDown",
            Self::None => "NONE",
            Self::NotComputable => "NOT COMPUTABLE",
            Self::RateOutOfRange => "RATE OUT OF RANGE",
            Self::Other => "other",
        }
    }
}

/// Every modelled column except the core bookkeeping ones: a full row, for inserts and reads.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct EntryValues {
    pub measured_at: DocInstant,
    #[sqlx(rename = "utc_offset_min")]
    pub utc_offset: Option<UtcOffsetMinutes>,
    pub kind: Option<EntryKind>,
    pub sgv_mgdl: Option<FiniteF64>,
    pub mbg_mgdl: Option<FiniteF64>,
    pub direction: Option<Direction>,
    pub trend: Option<i64>,
    pub trend_rate: Option<FiniteF64>,
    pub delta: Option<FiniteF64>,
    pub noise: Option<i64>,
    pub raw_filtered: Option<FiniteF64>,
    pub raw_unfiltered: Option<FiniteF64>,
    pub rssi: Option<i64>,
    pub device: Option<BoundedText<1024>>,
    pub cal_slope: Option<FiniteF64>,
    pub cal_intercept: Option<FiniteF64>,
    pub cal_scale: Option<FiniteF64>,
    pub is_calibration: Option<bool>,
}

/// One column of a `$set` merge: `Keep` leaves the stored value (field not sent), `Set` writes it (`Set(None)` = NULL).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Change<T> {
    #[default]
    Keep,
    Set(T),
}

impl<T> Change<T> {
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Change<U> {
        match self {
            Self::Keep => Change::Keep,
            Self::Set(v) => Change::Set(f(v)),
        }
    }

    pub const fn as_ref(&self) -> Change<&T> {
        match self {
            Self::Keep => Change::Keep,
            Self::Set(v) => Change::Set(v),
        }
    }
}

/// The columns of [`EntryValues`], each `Change`d. `measured_at` can't be set to NULL by construction.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EntryPatch {
    pub measured_at: Change<DocInstant>,
    pub utc_offset: Change<Option<UtcOffsetMinutes>>,
    pub kind: Change<Option<EntryKind>>,
    pub sgv_mgdl: Change<Option<FiniteF64>>,
    pub mbg_mgdl: Change<Option<FiniteF64>>,
    pub direction: Change<Option<Direction>>,
    pub trend: Change<Option<i64>>,
    pub trend_rate: Change<Option<FiniteF64>>,
    pub delta: Change<Option<FiniteF64>>,
    pub noise: Change<Option<i64>>,
    pub raw_filtered: Change<Option<FiniteF64>>,
    pub raw_unfiltered: Change<Option<FiniteF64>>,
    pub rssi: Change<Option<i64>>,
    pub device: Change<Option<BoundedText<1024>>>,
    pub cal_slope: Change<Option<FiniteF64>>,
    pub cal_intercept: Change<Option<FiniteF64>>,
    pub cal_scale: Change<Option<FiniteF64>>,
    pub is_calibration: Change<Option<bool>>,
}

impl EntryPatch {
    /// Every column set to `values`: the insert and replace form of a row.
    fn set_all(values: &EntryValues) -> Self {
        Self {
            measured_at: Change::Set(values.measured_at),
            utc_offset: Change::Set(values.utc_offset),
            kind: Change::Set(values.kind),
            sgv_mgdl: Change::Set(values.sgv_mgdl),
            mbg_mgdl: Change::Set(values.mbg_mgdl),
            direction: Change::Set(values.direction),
            trend: Change::Set(values.trend),
            trend_rate: Change::Set(values.trend_rate),
            delta: Change::Set(values.delta),
            noise: Change::Set(values.noise),
            raw_filtered: Change::Set(values.raw_filtered),
            raw_unfiltered: Change::Set(values.raw_unfiltered),
            rssi: Change::Set(values.rssi),
            device: Change::Set(values.device.clone()),
            cal_slope: Change::Set(values.cal_slope),
            cal_intercept: Change::Set(values.cal_intercept),
            cal_scale: Change::Set(values.cal_scale),
            is_calibration: Change::Set(values.is_calibration),
        }
    }
}

/// One row written by a request. Ids are disjoint within a request (the caller folds duplicates).
#[derive(Debug, Clone, PartialEq)]
pub enum EntryWrite {
    /// New row: `modified_at = server_created_at` = its stamp; `Deleted` → `deleted_at` = its stamp.
    Insert {
        id: CoreId,
        values: EntryValues,
        validity: Validity,
    },
    /// `$set` into an existing row: `Keep` columns unchanged, `modified_at` = its stamp, `server_created_at` kept,
    /// `Valid` → `deleted_at` NULL, `Deleted` → `deleted_at = coalesce(deleted_at, stamp)`.
    Patch {
        id: CoreId,
        patch: EntryPatch,
        validity: Validity,
    },
    /// Whole-row replace of an existing row (an import of a changed document, mig-id-014): every value column set
    /// to `values` (a field the replacement lacks is NULL afterwards), otherwise as `Patch`: `modified_at` = its
    /// stamp, `server_created_at` kept, `Valid` → `deleted_at` NULL, `Deleted` → `coalesce(deleted_at, stamp)`.
    /// Only the import engine builds it; the v1 and v3 write paths never do.
    Replace {
        id: CoreId,
        values: EntryValues,
        validity: Validity,
    },
}

/// A stored entry.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Entry {
    pub id: CoreId,
    pub modified_at: Option<EpochMillis>,
    pub server_created_at: Option<EpochMillis>,
    pub deleted_at: Option<EpochMillis>,
    #[sqlx(flatten)]
    pub values: EntryValues,
}

/// Why an entries write or read failed. Every variant is a 500 for the caller except `TooMany`, which the write
/// pipeline already answers with v1-query-101's 400 before it gets here.
#[derive(Debug, thiserror::Error)]
pub enum EntriesError {
    #[error("more than {MAX_WRITE_ENTRIES} entries in one write")]
    TooMany,
    /// An UPDATE matched fewer rows than it targeted (a `Patch` or `Replace` write, a soft delete, or a Nightscout
    /// `extra` / `modified_by` update).
    #[error("an entry to patch does not exist")]
    Missing,
    #[error("change clock exhausted: stamps must stay below 10000-01-01")]
    ClockExhausted,
    #[error("entries storage failed")]
    Db(#[source] sqlx::Error),
}

impl From<TickError> for EntriesError {
    fn from(err: TickError) -> Self {
        match err {
            TickError::Exhausted => Self::ClockExhausted,
            TickError::TooMany { .. } => Self::TooMany,
            TickError::Db(err) => Self::Db(err),
        }
    }
}

/// Writes `writes` in the caller's open [`WriteTx`]; never commits. One clock tick for all rows:
/// row i gets stamp `first + i`, so stamps follow slice order. Returns the stamps in slice order.
/// Records one Create or Update event per row after the patch count matches.
/// `warner` gets the drift check of the tick; pass the process-wide one.
///
/// Empty → `Ok(vec![])` without ticking. More than [`MAX_WRITE_ENTRIES`] → `TooMany` before any SQL.
pub async fn write(
    tx: &mut WriteTx,
    now: EpochMillis,
    warner: &DriftWarner,
    writes: &[EntryWrite],
) -> Result<Vec<EpochMillis>, EntriesError> {
    if writes.is_empty() {
        return Ok(Vec::new());
    }
    if writes.len() > MAX_WRITE_ENTRIES {
        return Err(EntriesError::TooMany);
    }
    #[cfg(debug_assertions)]
    debug_assert!(
        all_unique(writes.iter().filter_map(|write| match write {
            EntryWrite::Patch { id, .. } | EntryWrite::Replace { id, .. } => Some(*id),
            EntryWrite::Insert { .. } => None,
        })),
        "patch and replace ids must be unique within a write"
    );
    let stamps: Vec<EpochMillis> = tick(
        tx,
        now,
        tick_count(writes.len()).ok_or(EntriesError::TooMany)?,
        warner,
    )
    .await?
    .iter()
    .collect();
    repo::insert(tx, writes, &stamps)
        .await
        .map_err(EntriesError::Db)?;
    let patches = writes
        .iter()
        .filter(|w| matches!(w, EntryWrite::Patch { .. } | EntryWrite::Replace { .. }))
        .count();
    let patched = repo::patch(tx, writes, &stamps)
        .await
        .map_err(EntriesError::Db)?;
    if usize::try_from(patched).ok() != Some(patches) {
        return Err(EntriesError::Missing);
    }
    for (write, stamp) in writes.iter().zip(&stamps) {
        let (op, id) = match write {
            EntryWrite::Insert { id, .. } => (Op::Create, *id),
            EntryWrite::Patch { id, .. } | EntryWrite::Replace { id, .. } => (Op::Update, *id),
        };
        tx.record(ChangeEvent {
            collection: Collection::Entries,
            op,
            id,
            srv_modified: Some(*stamp),
        });
    }
    Ok(stamps)
}

/// One row by core id, soft-deleted included (callers decide, v1-entries-041 / v3-doc-031). A primary key lookup.
pub async fn get(conn: &mut SqliteConnection, id: CoreId) -> Result<Option<Entry>, EntriesError> {
    repo::get(conn, id).await.map_err(EntriesError::Db)
}

/// Soft delete (v3-doc-061): one tick; `modified_at = stamp`, `deleted_at = coalesce(deleted_at, stamp)`. Distinct
/// ids; any unknown id → `Missing`. Returns the stamps in `ids` order. Empty → `Ok(vec![])` with no SQL. More than
/// [`MAX_WRITE_ENTRIES`] → `TooMany` before the tick.
/// `warner` gets the drift check of the tick; pass the process-wide one.
/// `delete` has no tick and stays warner-free.
pub async fn soft_delete(
    tx: &mut WriteTx,
    now: EpochMillis,
    warner: &DriftWarner,
    ids: &[CoreId],
) -> Result<Vec<EpochMillis>, EntriesError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    if ids.len() > MAX_WRITE_ENTRIES {
        return Err(EntriesError::TooMany);
    }
    #[cfg(debug_assertions)]
    debug_assert!(
        all_unique(ids),
        "soft_delete ids must be unique within a call"
    );
    let stamps: Vec<EpochMillis> = tick(
        tx,
        now,
        tick_count(ids.len()).ok_or(EntriesError::TooMany)?,
        warner,
    )
    .await?
    .iter()
    .collect();
    let affected = repo::soft_delete(tx, ids, &stamps)
        .await
        .map_err(EntriesError::Db)?;
    if usize::try_from(affected).ok() != Some(ids.len()) {
        return Err(EntriesError::Missing);
    }
    for (id, stamp) in ids.iter().zip(&stamps) {
        tx.record(ChangeEvent {
            collection: Collection::Entries,
            op: Op::Delete,
            id: *id,
            srv_modified: Some(*stamp),
        });
    }
    Ok(stamps)
}

/// Hard delete (v1 DELETE, v3 permanent): removes the rows (`ns_entries` cascades). Returns the count; no tick.
/// Records one Delete event per deleted row; `srv_modified` is the last stored `modified_at` from `RETURNING`.
/// Empty → `0` with no SQL. Unknown ids skipped (count may be `< ids.len()`). More than [`MAX_WRITE_ENTRIES`] →
/// `TooMany` with no SQL.
pub async fn delete(tx: &mut WriteTx, ids: &[CoreId]) -> Result<u64, EntriesError> {
    if ids.is_empty() {
        return Ok(0);
    }
    if ids.len() > MAX_WRITE_ENTRIES {
        return Err(EntriesError::TooMany);
    }
    let deleted = repo::delete(tx, ids).await.map_err(EntriesError::Db)?;
    for (id, srv_modified) in &deleted {
        tx.record_hard_delete(ChangeEvent {
            collection: Collection::Entries,
            op: Op::Delete,
            id: *id,
            srv_modified: *srv_modified,
        });
    }
    Ok(u64::try_from(deleted.len()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests;
