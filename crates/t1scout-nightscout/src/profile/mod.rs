//! Nightscout profile store (#129): `ns_profile` rows, `_id` dedup, Nightscout `current`.
//!
//! The store runs SQL only on `ns_profile` and reaches `profile` through `t1scout_core::profile` (ADR 0006 §1). A
//! write is one `BEGIN IMMEDIATE` transaction holding the `_id` lookup, the clock tick, the core rows and the ns
//! rows: all or nothing. Document translation pins units, maps `startDate` and schedule times, and builds
//! [`NsProfileWrite`]. Posted 24-hex `_id`s of either case are one id (ADR 0006 §2); the store takes an
//! already-built [`NsId`].
//!
//! Every production profile row is written through [`NsProfileStore::write`], in the same transaction as its
//! `ns_profile` row. Nightscout `current` and `get_many` treat a core row without an `ns_profile` row as
//! [`NsProfileError::MissingNsRow`].

mod sql;
mod translate;

use std::collections::{HashMap, HashSet};

use sqlx::{Connection, SqliteConnection, SqlitePool};
use t1scout_core::clock::Clock;
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::profile::{
    self as core, MAX_WRITE_PROFILES, Profile, ProfileError, ProfileInsert, ProfileValues, Validity,
};
use t1scout_core::text::BoundedText;
use t1scout_core::time::EpochMillis;

use crate::doc::NsId;
use crate::ids::{NsIdSource, ns_id_lookup_key};
use crate::pipeline::extra::Extra;

/// Nightscout columns kept after `values` move into the core insert.
struct NsAssigned {
    id: CoreId,
    ns_id: NsId,
    identifier: Option<BoundedText<1024>>,
    subject: Option<BoundedText<256>>,
    modified_by: Option<BoundedText<256>>,
    app: Option<BoundedText<1024>>,
    is_read_only: Option<bool>,
    read_only: Option<bool>,
    readonly: Option<bool>,
    units_text: Option<BoundedText<1024>>,
    extra: Extra,
}

/// Already-pinned write of one profile, built from a Nightscout document.
#[derive(Debug)]
pub(crate) struct NsProfileWrite {
    pub values: ProfileValues,
    pub validity: Validity,
    /// `None` → the store generates an ObjectId.
    pub ns_id: Option<NsId>,
    pub identifier: Option<BoundedText<1024>>,
    pub subject: Option<BoundedText<256>>,
    pub modified_by: Option<BoundedText<256>>,
    pub app: Option<BoundedText<1024>>,
    pub is_read_only: Option<bool>,
    pub read_only: Option<bool>,
    pub readonly: Option<bool>,
    /// `units` as sent; `None` = absent.
    pub units_text: Option<BoundedText<1024>>,
    /// [`Extra::check`] output; empty (`as_text()` `None`) stores SQL NULL.
    pub extra: Extra,
}

/// Result of one stored profile, in write order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NsProfileWritten {
    pub id: CoreId,
    pub ns_id: NsId,
    pub modified_at: EpochMillis,
}

/// Nightscout columns of one stored profile, without the core row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NsProfileRow {
    pub profile_id: CoreId,
    pub ns_id: NsId,
    pub identifier: Option<String>,
    pub subject: Option<String>,
    pub modified_by: Option<String>,
    pub app: Option<String>,
    pub is_read_only: Option<bool>,
    pub read_only: Option<bool>,
    pub readonly: Option<bool>,
    pub units_text: Option<String>,
    pub extra: Option<String>,
}

/// A stored profile: core parent, stores and schedules, plus the Nightscout row.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NsProfile {
    pub core: Profile,
    pub ns_id: NsId,
    pub identifier: Option<String>,
    pub subject: Option<String>,
    pub modified_by: Option<String>,
    pub app: Option<String>,
    pub is_read_only: Option<bool>,
    pub read_only: Option<bool>,
    pub readonly: Option<bool>,
    pub units_text: Option<String>,
    pub extra: Option<String>,
}

/// Errors of the profile store. Every variant is a 500 for the caller. `TooMany` is answered with a 400 by the
/// pipeline before it gets here (KD-50). Logged at `error` with the variant name only, never values, ids or
/// health data.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NsProfileError {
    /// Nightscout `_id` already stored or repeated in the batch (v1-profile-023). Later HTTP 500.
    #[error("an _id is already used")]
    DuplicateId,
    #[error("more than {MAX_WRITE_PROFILES} profiles in one write")]
    TooMany,
    #[error(transparent)]
    Core(#[from] ProfileError),
    /// A CHECK, UNIQUE or FOREIGN KEY error here is a bug: every CHECK is enforced in Rust first. UNIQUE on
    /// `ns_id_match` stays `Db`; `DuplicateId` comes only from the pre-tick lookup.
    #[error("profile storage failed")]
    Db(#[source] sqlx::Error),
    /// A core profile row without its `ns_profile` row. An invariant bug.
    #[error("an ns profile row is missing")]
    MissingNsRow,
}

impl From<sqlx::Error> for NsProfileError {
    fn from(err: sqlx::Error) -> Self {
        Self::Db(err)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct NsProfileStore {
    pool: SqlitePool,
    clock: Clock,
    ids: IdSource,
    ns_ids: NsIdSource,
}

impl NsProfileStore {
    pub(crate) fn new(pool: SqlitePool, clock: Clock, ids: IdSource, ns_ids: NsIdSource) -> Self {
        Self {
            pool,
            clock,
            ids,
            ns_ids,
        }
    }

    /// Insert profiles. Empty → `Ok(vec![])` with no `BEGIN`. Cap and same-batch duplicate `_id` run in Rust
    /// before any SQL. Duplicate stored `_id` (including soft-deleted) → `DuplicateId` before the tick.
    pub(crate) async fn write(
        &self,
        writes: Vec<NsProfileWrite>,
    ) -> Result<Vec<NsProfileWritten>, NsProfileError> {
        if writes.is_empty() {
            return Ok(Vec::new());
        }
        if writes.len() > MAX_WRITE_PROFILES {
            return Err(NsProfileError::TooMany);
        }
        if same_batch_duplicate(&writes) {
            return Err(NsProfileError::DuplicateId);
        }

        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let keys = lookup_keys(&writes);
        if sql::id_taken(&mut tx, &keys).await? {
            return Err(NsProfileError::DuplicateId);
        }

        let mut assigned = Vec::with_capacity(writes.len());
        let mut inserts = Vec::with_capacity(writes.len());
        for write in writes {
            let NsProfileWrite {
                values,
                validity,
                ns_id,
                identifier,
                subject,
                modified_by,
                app,
                is_read_only,
                read_only,
                readonly,
                units_text,
                extra,
            } = write;
            let id = self.ids.next_id();
            let ns_id = ns_id.unwrap_or_else(|| NsId::object(self.ns_ids.next_object_id()));
            inserts.push(ProfileInsert {
                id,
                values,
                validity,
            });
            assigned.push(NsAssigned {
                id,
                ns_id,
                identifier,
                subject,
                modified_by,
                app,
                is_read_only,
                read_only,
                readonly,
                units_text,
                extra,
            });
        }

        let stamps = core::write(&mut tx, self.clock.now(), &inserts).await?;
        let ns_rows: Vec<sql::NsInsert<'_>> = assigned
            .iter()
            .map(|row| sql::NsInsert {
                id: row.id,
                ns_id: &row.ns_id,
                identifier: row.identifier.as_ref().map(BoundedText::as_str),
                subject: row.subject.as_ref().map(BoundedText::as_str),
                modified_by: row.modified_by.as_ref().map(BoundedText::as_str),
                app: row.app.as_ref().map(BoundedText::as_str),
                is_read_only: row.is_read_only,
                read_only: row.read_only,
                readonly: row.readonly,
                units_text: row.units_text.as_ref().map(BoundedText::as_str),
                extra: row.extra.as_text(),
            })
            .collect();
        sql::insert_rows(&mut tx, &ns_rows).await?;

        let written = assigned
            .into_iter()
            .zip(stamps)
            .map(|(row, stamp)| NsProfileWritten {
                id: row.id,
                ns_id: row.ns_id,
                modified_at: stamp,
            })
            .collect();
        tx.commit().await?;
        Ok(written)
    }

    /// Nightscout `current`: newest visible `valid_from`, then `_id` DESC (ObjectId before string). Soft-deleted
    /// rows are skipped. `None` when none are visible. Core `current` stays `valid_from DESC`, core `id DESC`
    /// and may pick a different row on a `startDate` tie.
    pub(crate) async fn current(&self) -> Result<Option<NsProfile>, NsProfileError> {
        let mut conn = self.pool.acquire().await?;
        current_on(&mut conn).await
    }

    /// Rows by core id, first-seen order, soft-deleted included; unknown ids skipped. A found core row without
    /// its `ns_profile` row is [`NsProfileError::MissingNsRow`]. Empty → no SQL.
    pub(crate) async fn get_many(&self, ids: &[CoreId]) -> Result<Vec<NsProfile>, NsProfileError> {
        let mut conn = self.pool.acquire().await?;
        get_many_on(&mut conn, ids).await
    }
}

fn same_batch_duplicate(writes: &[NsProfileWrite]) -> bool {
    let mut seen = HashSet::new();
    writes.iter().any(|write| {
        write
            .ns_id
            .as_ref()
            .is_some_and(|ns_id| !seen.insert(ns_id_lookup_key(ns_id.as_str()).into_owned()))
    })
}

fn lookup_keys(writes: &[NsProfileWrite]) -> Vec<String> {
    let mut seen = HashSet::new();
    writes
        .iter()
        .filter_map(|write| write.ns_id.as_ref())
        .map(|ns_id| ns_id_lookup_key(ns_id.as_str()).into_owned())
        .filter(|key| seen.insert(key.clone()))
        .collect()
}

fn attach(core: Profile, ns: NsProfileRow) -> NsProfile {
    NsProfile {
        core,
        ns_id: ns.ns_id,
        identifier: ns.identifier,
        subject: ns.subject,
        modified_by: ns.modified_by,
        app: ns.app,
        is_read_only: ns.is_read_only,
        read_only: ns.read_only,
        readonly: ns.readonly,
        units_text: ns.units_text,
        extra: ns.extra,
    }
}

fn join_ns(
    cores: Vec<Profile>,
    ns_rows: Vec<NsProfileRow>,
) -> Result<Vec<NsProfile>, NsProfileError> {
    let mut by_id: HashMap<CoreId, NsProfileRow> = ns_rows
        .into_iter()
        .map(|row| (row.profile_id, row))
        .collect();
    cores
        .into_iter()
        .map(|core| {
            let ns = by_id.remove(&core.id).ok_or(NsProfileError::MissingNsRow)?;
            Ok(attach(core, ns))
        })
        .collect()
}

/// Nightscout `current` on `conn`. Opens a read transaction (a SAVEPOINT if the caller already holds one).
pub(super) async fn current_on(
    conn: &mut SqliteConnection,
) -> Result<Option<NsProfile>, NsProfileError> {
    let mut tx = conn.begin().await?;
    let tie = core::newest_ids(&mut tx).await?;
    if tie.is_empty() {
        tx.commit().await?;
        return Ok(None);
    }
    let Some(id) = sql::tie_rank(&mut tx, &tie).await? else {
        return Err(NsProfileError::MissingNsRow);
    };
    let cores = core::get_many(&mut tx, &[id]).await?;
    let ns_rows = sql::load_by_ids(&mut tx, &[id]).await?;
    tx.commit().await?;
    let joined = join_ns(cores, ns_rows)?;
    joined
        .into_iter()
        .next()
        .map(Some)
        .ok_or(NsProfileError::MissingNsRow)
}

/// Nightscout `get_many` on `conn`. Opens a read transaction (a SAVEPOINT if the caller already holds one).
pub(super) async fn get_many_on(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Vec<NsProfile>, NsProfileError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut tx = conn.begin().await?;
    let cores = core::get_many(&mut tx, ids).await?;
    if cores.is_empty() {
        tx.commit().await?;
        return Ok(Vec::new());
    }
    let found: Vec<CoreId> = cores.iter().map(|row| row.id).collect();
    let ns_rows = sql::load_by_ids(&mut tx, &found).await?;
    tx.commit().await?;
    join_ns(cores, ns_rows)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod translate_tests;
