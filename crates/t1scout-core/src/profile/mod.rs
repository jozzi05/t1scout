//! Therapy profiles (ADR 0006 §2, #129): the domain types and the service that writes and reads the parent row.
//!
//! The service works in the caller's `BEGIN IMMEDIATE` transaction and never commits (ADR 0006 §1). A write request
//! reserves one block of change stamps, one stamp per written row (ADR 0006 §6), and writes its rows in batched
//! statements of at most [`WRITE_BINDS_PER_STATEMENT`](crate::db::WRITE_BINDS_PER_STATEMENT) binds.
//!
//! Slice 129a stores the parent row only. [`get_many`] and [`current`] are one statement each, so each read is already
//! a snapshot. From 129b, a read that loads a parent and its child rows in several statements runs in one read
//! transaction (`conn.begin()`, a SAVEPOINT when the caller already holds a transaction).

mod repo;

use std::collections::HashSet;
use std::num::NonZeroU32;

use sqlx::SqliteConnection;
use sqlx::error::DatabaseError;

use crate::clock::{TickError, tick};
use crate::glucose::GlucoseUnit;
use crate::id::CoreId;
use crate::text::BoundedText;
use crate::time::{DocInstant, EpochMillis};

pub use crate::row::Validity;

/// Documents per write request (ADR 0006 §7, KD-50). Checked here too, so a caller bug can't move the change clock
/// far ahead. The pipeline answers a larger body with 400 before it gets here (KD-50).
pub const MAX_WRITE_PROFILES: usize = 10_000;

/// Every modelled parent column except bookkeeping: a full row (insert, read). Stores arrive in 129b.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileValues {
    pub recorded_at: DocInstant,
    pub valid_from: Option<DocInstant>,
    pub default_store: Option<BoundedText<256>>,
    pub units: GlucoseUnit,
}

/// One row written by a request. Ids are distinct within a request.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileInsert {
    pub id: CoreId,
    pub values: ProfileValues,
    pub validity: Validity,
}

/// A stored profile parent row.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub id: CoreId,
    pub modified_at: Option<EpochMillis>,
    pub server_created_at: Option<EpochMillis>,
    pub deleted_at: Option<EpochMillis>,
    pub values: ProfileValues,
}

/// Why a profile write or read failed. Every variant is a 500 for the caller. `TooMany` is answered with a 400 by
/// the pipeline before it gets here (KD-50). Log at `error` with the variant name only, never values, ids or health
/// data.
#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("more than {MAX_WRITE_PROFILES} profiles in one write")]
    TooMany,
    /// Core ids are server-generated UUID v7, so a duplicate core id is a caller bug (release check). The Nightscout
    /// `_id` rule (v1-profile-023) lives in 129c.
    #[error("duplicate profile id")]
    DuplicateId,
    #[error("change clock exhausted: stamps must stay below 10000-01-01")]
    ClockExhausted,
    #[error("profile storage failed")]
    Db(#[source] sqlx::Error),
}

impl From<TickError> for ProfileError {
    fn from(err: TickError) -> Self {
        match err {
            TickError::Exhausted => Self::ClockExhausted,
            TickError::Db(err) => Self::Db(err),
        }
    }
}

fn insert_ids_are_unique(writes: &[ProfileInsert]) -> bool {
    let mut seen = HashSet::new();
    writes.iter().all(|write| seen.insert(write.id))
}

fn tick_count(len: usize) -> Result<NonZeroU32, ProfileError> {
    u32::try_from(len)
        .ok()
        .and_then(NonZeroU32::new)
        .ok_or(ProfileError::TooMany)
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

/// Writes `writes` in the caller's open `BEGIN IMMEDIATE` transaction; never commits. One clock tick for all rows:
/// row i gets stamp `first + i`. Empty → `Ok(vec![])` with no SQL. More than [`MAX_WRITE_PROFILES`] → `TooMany`
/// before any SQL. Same-batch duplicate `id` → [`ProfileError::DuplicateId`] before the tick. Returns one stamp per
/// write, in slice order. Insert: `modified_at = server_created_at = stamp`; `Deleted` → `deleted_at = stamp`.
pub async fn write(
    conn: &mut SqliteConnection,
    now: EpochMillis,
    writes: &[ProfileInsert],
) -> Result<Vec<EpochMillis>, ProfileError> {
    if writes.is_empty() {
        return Ok(Vec::new());
    }
    if writes.len() > MAX_WRITE_PROFILES {
        return Err(ProfileError::TooMany);
    }
    if !insert_ids_are_unique(writes) {
        return Err(ProfileError::DuplicateId);
    }
    let stamps: Vec<EpochMillis> = tick(conn, now, tick_count(writes.len())?)
        .await?
        .iter()
        .collect();
    // #161: one audit entry per request (collection profile, operation, count) in this transaction.
    repo::insert(conn, writes, &stamps)
        .await
        .map_err(insert_error)?;
    Ok(stamps)
}

/// Rows by core id, in `ids` order of first appearance, soft-deleted included; unknown ids skipped.
/// Repeated ids are removed in Rust before binding. Empty after dedup → no SQL.
pub async fn get_many(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Vec<Profile>, ProfileError> {
    let mut seen = HashSet::new();
    let unique: Vec<CoreId> = ids.iter().copied().filter(|id| seen.insert(*id)).collect();
    if unique.is_empty() {
        return Ok(Vec::new());
    }
    repo::get_many(conn, &unique)
        .await
        .map_err(ProfileError::Db)
}

/// The newest visible profile: `valid_from DESC` (NULLs last), then `id DESC`. Soft-deleted rows are skipped.
/// `None` when the table has no visible row. Core id order, not Nightscout `_id` order (129c).
pub async fn current(conn: &mut SqliteConnection) -> Result<Option<Profile>, ProfileError> {
    repo::current(conn).await.map_err(ProfileError::Db)
}

#[cfg(test)]
mod tests;
