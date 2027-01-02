//! Therapy profiles (ADR 0006 §2, #129): the domain types and the service that writes and reads profiles.
//!
//! The service works in the caller's `BEGIN IMMEDIATE` transaction and never commits (ADR 0006 §1). A write request
//! reserves one block of change stamps, one stamp per written parent row (ADR 0006 §6), and writes its rows in
//! batched statements of at most [`WRITE_BINDS_PER_STATEMENT`](crate::db::WRITE_BINDS_PER_STATEMENT) binds.
//! Children (stores, then schedules) are written in the same transaction as the parent.
//!
//! A read that loads a parent and its child rows in several statements runs in one read transaction (`conn.begin()`,
//! a SAVEPOINT when the caller already holds a transaction).

mod query;
mod repo;

use std::collections::HashSet;

use sqlx::Connection;
use sqlx::SqliteConnection;
use sqlx::error::DatabaseError;

use crate::change_feed::{ChangeEvent, Collection, Op};
use crate::clock::{DriftWarner, TickError, tick};
use crate::db::WriteTx;
use crate::glucose::{Glucose, GlucoseUnit};
use crate::id::CoreId;
use crate::number::FiniteF64;
use crate::text::BoundedText;
use crate::time::{DocInstant, EpochMillis};
use crate::write::{all_unique, first_seen, tick_count};

pub use crate::row::Validity;
pub use query::{ProfileColumn, ProfileTable};

/// Documents per write request (ADR 0006 §7, KD-50). Checked here too, so a caller bug can't move the change clock
/// far ahead. The pipeline answers a larger body with 400 before it gets here (KD-50).
pub const MAX_WRITE_PROFILES: usize = 10_000;
const _: () = assert!(MAX_WRITE_PROFILES <= crate::clock::MAX_STAMPS_PER_TICK as usize);

/// Stores per profile (ADR 0006 §7). Checked before the tick.
pub const MAX_STORES_PER_PROFILE: usize = 64;

/// Schedule items per kind per store (ADR 0006 §7). Checked before the tick.
pub const MAX_SCHEDULE_ITEMS: usize = 288;

/// Seconds from midnight, `0..=86399` (the `profile_schedule.seconds` CHECK).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SecondOfDay(u32);

/// `seconds` is outside `0..=86399`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("seconds of day out of range")]
pub struct SecondOfDayError;

impl SecondOfDay {
    pub const MAX: u32 = 86_399;

    pub fn new(seconds: u32) -> Result<Self, SecondOfDayError> {
        if seconds <= Self::MAX {
            Ok(Self(seconds))
        } else {
            Err(SecondOfDayError)
        }
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

impl TryFrom<i64> for SecondOfDay {
    type Error = SecondOfDayError;

    fn try_from(seconds: i64) -> Result<Self, Self::Error> {
        u32::try_from(seconds)
            .ok()
            .and_then(|s| Self::new(s).ok())
            .ok_or(SecondOfDayError)
    }
}

/// One basal or carb-ratio point. Never converted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SchedulePoint {
    pub seconds: SecondOfDay,
    pub value: FiniteF64,
}

/// One sensitivity or target point. Built with [`Glucose::new`] in the store's unit; never converted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlucosePoint {
    pub seconds: SecondOfDay,
    pub value: Glucose,
}

/// The five schedule kinds of one store. Position is the caller order of each vec (KD-10).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProfileSchedules {
    pub basal: Vec<SchedulePoint>,
    pub carbratio: Vec<SchedulePoint>,
    pub sens: Vec<GlucosePoint>,
    pub target_low: Vec<GlucosePoint>,
    pub target_high: Vec<GlucosePoint>,
}

/// One named store. `units` is required: the Nightscout layer pins it before calling core.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct ProfileStore {
    pub name: BoundedText<256>,
    pub units: GlucoseUnit,
    pub dia: Option<FiniteF64>,
    pub carbs_hr: Option<FiniteF64>,
    pub delay: Option<FiniteF64>,
    pub timezone: Option<BoundedText<1024>>,
    #[sqlx(skip)]
    pub schedules: ProfileSchedules,
}

/// Every modelled parent column except bookkeeping, plus stores in caller order.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct ProfileValues {
    pub recorded_at: DocInstant,
    pub valid_from: Option<DocInstant>,
    pub default_store: Option<BoundedText<256>>,
    pub units: GlucoseUnit,
    #[sqlx(skip)]
    pub stores: Vec<ProfileStore>,
}

/// One row written by a request. Ids are distinct within a request.
#[derive(Debug, Clone, PartialEq)]
pub enum ProfileWrite {
    /// `modified_at = server_created_at = stamp`; `Deleted` → `deleted_at = stamp`.
    Insert {
        id: CoreId,
        values: ProfileValues,
        validity: Validity,
    },
    /// Every parent value column set from `values`; `modified_at = stamp`; `server_created_at` kept; `Valid` →
    /// `deleted_at` NULL; `Deleted` → `coalesce(deleted_at, stamp)`. The stored stores and schedules are replaced.
    Replace {
        id: CoreId,
        values: ProfileValues,
        validity: Validity,
    },
}

impl ProfileWrite {
    pub fn id(&self) -> &CoreId {
        match self {
            Self::Insert { id, .. } | Self::Replace { id, .. } => id,
        }
    }

    pub fn values(&self) -> &ProfileValues {
        match self {
            Self::Insert { values, .. } | Self::Replace { values, .. } => values,
        }
    }
}

/// A stored profile, with stores and schedules.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Profile {
    pub id: CoreId,
    pub modified_at: Option<EpochMillis>,
    pub server_created_at: Option<EpochMillis>,
    pub deleted_at: Option<EpochMillis>,
    #[sqlx(flatten)]
    pub values: ProfileValues,
}

/// Why a profile write or read failed. Every variant is a 500 for the caller. `TooMany` is answered with a 400 by
/// the pipeline before it gets here (KD-50). Log at `error` with the variant name only, never values, ids or health
/// data.
#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("more than {MAX_WRITE_PROFILES} profiles in one write")]
    TooMany,
    #[error("more than {MAX_STORES_PER_PROFILE} stores on one profile")]
    TooManyStores,
    #[error("more than {MAX_SCHEDULE_ITEMS} schedule items of one kind")]
    TooManyScheduleItems,
    /// Store names are compared byte for byte, including an embedded NUL.
    #[error("duplicate profile store name")]
    DuplicateStoreName,
    /// A `sens`, `target_low` or `target_high` point whose [`Glucose`] unit is not the store's `units`.
    #[error("glucose point unit does not match the store unit")]
    StoreUnitMismatch,
    /// Core ids are server-generated UUID v7, so a duplicate core id is a caller bug (release check). The Nightscout
    /// `_id` rule (v1-profile-023) lives in the Nightscout profile store.
    #[error("duplicate profile id")]
    DuplicateId,
    /// The replace UPDATE matched fewer rows than asked: a target vanished inside the caller's transaction. A bug.
    #[error("a profile to replace does not exist")]
    Missing,
    #[error("change clock exhausted: stamps must stay below 10000-01-01")]
    ClockExhausted,
    #[error("profile storage failed")]
    Db(#[source] sqlx::Error),
}

impl From<TickError> for ProfileError {
    fn from(err: TickError) -> Self {
        match err {
            TickError::Exhausted => Self::ClockExhausted,
            TickError::TooMany { .. } => Self::TooMany,
            TickError::Db(err) => Self::Db(err),
        }
    }
}

fn schedule_over_cap(schedules: &ProfileSchedules) -> bool {
    schedules.basal.len() > MAX_SCHEDULE_ITEMS
        || schedules.carbratio.len() > MAX_SCHEDULE_ITEMS
        || schedules.sens.len() > MAX_SCHEDULE_ITEMS
        || schedules.target_low.len() > MAX_SCHEDULE_ITEMS
        || schedules.target_high.len() > MAX_SCHEDULE_ITEMS
}

fn glucose_unit_mismatch(store: &ProfileStore) -> bool {
    store
        .schedules
        .sens
        .iter()
        .chain(&store.schedules.target_low)
        .chain(&store.schedules.target_high)
        .any(|point| point.value.unit() != store.units)
}

/// Child caps, duplicate store names and glucose-point units, before the tick. Names are byte-exact (`str`
/// equality is NUL-safe).
fn check_children(writes: &[ProfileWrite]) -> Result<(), ProfileError> {
    for write in writes {
        let stores = &write.values().stores;
        if stores.len() > MAX_STORES_PER_PROFILE {
            return Err(ProfileError::TooManyStores);
        }
        let mut names = HashSet::new();
        for store in stores {
            if !names.insert(store.name.as_str()) {
                return Err(ProfileError::DuplicateStoreName);
            }
            if schedule_over_cap(&store.schedules) {
                return Err(ProfileError::TooManyScheduleItems);
            }
            if glucose_unit_mismatch(store) {
                return Err(ProfileError::StoreUnitMismatch);
            }
        }
    }
    Ok(())
}

/// `SQLITE_CONSTRAINT_PRIMARYKEY`. Mapped to [`ProfileError::DuplicateId`] only from the parent insert.
const SQLITE_CONSTRAINT_PRIMARYKEY: &str = "1555";

fn insert_error(err: sqlx::Error) -> ProfileError {
    if err
        .as_database_error()
        .and_then(DatabaseError::code)
        .is_some_and(|code| code.as_ref() == SQLITE_CONSTRAINT_PRIMARYKEY)
    {
        ProfileError::DuplicateId
    } else {
        ProfileError::Db(err)
    }
}

/// Writes `writes` in the caller's open [`WriteTx`]; never commits. One clock tick for all parent
/// rows: row i gets stamp `first + i`. Empty → `Ok(vec![])` with no SQL. More than [`MAX_WRITE_PROFILES`] → `TooMany`
/// before any SQL. Same-batch duplicate `id` → [`ProfileError::DuplicateId`] before the tick. Child caps, duplicate
/// store names and glucose-point units ([`ProfileError::StoreUnitMismatch`]) are checked for every write, Insert
/// and Replace, before the tick. After the tick: inserted parents, replaced parents (a lost target →
/// [`ProfileError::Missing`]), one set-based delete of the replaced rows' stores (schedules and companions cascade),
/// then stores and schedules of every write.
/// Returns the stamp of every write, in slice order. A UNIQUE failure on store names is
/// [`ProfileError::Db`], never `DuplicateId`. Records one Create (Insert) or Update (Replace) event per parent row
/// after children are written. `warner` gets the drift check of the tick; pass the process-wide one.
pub async fn write(
    tx: &mut WriteTx,
    now: EpochMillis,
    warner: &DriftWarner,
    writes: &[ProfileWrite],
) -> Result<Vec<EpochMillis>, ProfileError> {
    if writes.is_empty() {
        return Ok(Vec::new());
    }
    if writes.len() > MAX_WRITE_PROFILES {
        return Err(ProfileError::TooMany);
    }
    if !all_unique(writes.iter().map(ProfileWrite::id)) {
        return Err(ProfileError::DuplicateId);
    }
    check_children(writes)?;
    let stamps: Vec<EpochMillis> = tick(
        tx,
        now,
        tick_count(writes.len()).ok_or(ProfileError::TooMany)?,
        warner,
    )
    .await?
    .iter()
    .collect();
    repo::insert(tx, writes, &stamps)
        .await
        .map_err(insert_error)?;
    let replaced: Vec<CoreId> = writes
        .iter()
        .filter(|write| matches!(write, ProfileWrite::Replace { .. }))
        .map(|write| *write.id())
        .collect();
    let returned = repo::replace(tx, writes, &stamps)
        .await
        .map_err(ProfileError::Db)?;
    if returned != replaced.len() {
        return Err(ProfileError::Missing);
    }
    repo::delete_stores(tx, &replaced)
        .await
        .map_err(ProfileError::Db)?;
    repo::insert_stores(tx, writes)
        .await
        .map_err(ProfileError::Db)?;
    repo::insert_schedules(tx, writes)
        .await
        .map_err(ProfileError::Db)?;
    for (write, stamp) in writes.iter().zip(&stamps) {
        let op = match write {
            ProfileWrite::Insert { .. } => Op::Create,
            ProfileWrite::Replace { .. } => Op::Update,
        };
        tx.record(ChangeEvent {
            collection: Collection::Profile,
            op,
            id: *write.id(),
            srv_modified: Some(*stamp),
        });
    }
    Ok(stamps)
}

/// Rows by core id, in `ids` order of first appearance, soft-deleted included; unknown ids skipped.
/// Repeated ids are removed in Rust before binding. Empty after dedup → no SQL.
/// Parent and children load in one read transaction (`conn.begin()`, a SAVEPOINT if the caller already holds one).
pub async fn get_many(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Vec<Profile>, ProfileError> {
    let unique = first_seen(ids);
    if unique.is_empty() {
        return Ok(Vec::new());
    }
    let mut tx = conn.begin().await.map_err(ProfileError::Db)?;
    let parents = repo::get_many(&mut tx, &unique)
        .await
        .map_err(ProfileError::Db)?;
    let loaded = repo::load_children(&mut tx, parents)
        .await
        .map_err(ProfileError::Db)?;
    tx.commit().await.map_err(ProfileError::Db)?;
    Ok(loaded)
}

/// Visible ids whose `valid_from` equals the newest visible `valid_from` (NULL when every visible row has NULL
/// `valid_from`). Empty when none are visible. One statement on the caller's connection; does not open a
/// transaction. Nightscout `current` ranks this tie set by `_id`.
pub async fn newest_ids(conn: &mut SqliteConnection) -> Result<Vec<CoreId>, ProfileError> {
    repo::newest_ids(conn).await.map_err(ProfileError::Db)
}

/// Production SQL of [`newest_ids`]. EXPLAIN tests plan this text.
#[cfg(any(test, feature = "test-support"))]
pub fn newest_ids_sql() -> &'static str {
    repo::newest_ids_sql()
}

/// Stores and schedules for `parents` (rows of a [`ProfileTable`] search), attached in `parents` order. Two
/// statements on the caller's connection, so run it in the search's read transaction. Empty → no SQL.
pub async fn load_children(
    conn: &mut SqliteConnection,
    parents: Vec<Profile>,
) -> Result<Vec<Profile>, ProfileError> {
    repo::load_children(conn, parents)
        .await
        .map_err(ProfileError::Db)
}

/// The newest visible profile: `valid_from DESC` (NULLs last), then `id DESC`. Soft-deleted rows are skipped.
/// `None` when the table has no visible row. Core id order, not Nightscout `_id` order.
/// The parent row and its children load in one read transaction.
pub async fn current(conn: &mut SqliteConnection) -> Result<Option<Profile>, ProfileError> {
    let mut tx = conn.begin().await.map_err(ProfileError::Db)?;
    let parent = repo::current(&mut tx).await.map_err(ProfileError::Db)?;
    let loaded = match parent {
        None => None,
        Some(profile) => repo::load_children(&mut tx, vec![profile])
            .await
            .map_err(ProfileError::Db)?
            .into_iter()
            .next(),
    };
    tx.commit().await.map_err(ProfileError::Db)?;
    Ok(loaded)
}

/// Hard-deletes the profiles with these core ids, soft-deleted included; stores, schedules and every `ns_profile*`
/// row cascade. Records one hard Delete event per removed row with its last `modified_at` (audit `delete`). Unknown
/// ids are skipped and record nothing. Empty → no SQL. Returns the removed count.
pub async fn delete(tx: &mut WriteTx, ids: &[CoreId]) -> Result<u64, ProfileError> {
    if ids.is_empty() {
        return Ok(0);
    }
    let deleted = repo::delete(tx, ids).await.map_err(ProfileError::Db)?;
    for (id, srv_modified) in &deleted {
        tx.record_hard_delete(ChangeEvent {
            collection: Collection::Profile,
            op: Op::Delete,
            id: *id,
            srv_modified: *srv_modified,
        });
    }
    Ok(u64::try_from(deleted.len()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests;
