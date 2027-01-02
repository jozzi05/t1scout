//! Nightscout profile store (#129): `ns_profile` rows, `_id` dedup, Nightscout `current`, and optional
//! store/schedule companions.
//!
//! The store runs SQL only on `ns_profile`, `ns_profile_store` and `ns_profile_schedule`, and reaches `profile`
//! through `t1scout_core::profile` (ADR 0006 §1). A write is one `BEGIN IMMEDIATE` transaction holding the `_id`
//! lookup, the clock tick, the core rows and the ns rows: all or nothing. The tick goes through the store's shared
//! [`DriftWarner`] (one per process, #319). Document translation pins units, maps `startDate` and schedule times,
//! and builds [`NsProfileWrite`]. Posted 24-hex `_id`s of either case are one id (ADR 0006 §2); the store takes an
//! already-built [`NsId`].
//!
//! Every production profile row is written through [`NsProfileStore::write`], in the same transaction as its
//! `ns_profile` row. Nightscout `current` and `get_many` treat a core row without an `ns_profile` row as
//! [`NsProfileError::MissingNsRow`]. A companion without its core child is [`NsProfileError::OrphanCompanion`].

pub(crate) mod document;
mod query;
mod sql;
pub(crate) mod translate;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use sqlx::{Connection, SqliteConnection, SqlitePool};
use t1scout_core::audit::AuditContext;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::db::{CommitError, WriteTx};
use t1scout_core::glucose::GlucoseUnit;
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::number::FiniteF64;
use t1scout_core::profile::{
    self as core, GlucosePoint, MAX_WRITE_PROFILES, Profile, ProfileColumn, ProfileError,
    ProfileSchedules, ProfileStore, ProfileValues, ProfileWrite, SchedulePoint, Validity,
};
use t1scout_core::query::{
    CmpOp, Dir, Field, Filter, MAX_LIMIT, Query, QueryError, SortKey, Value, Visibility,
    delete_by_filter, search,
};
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis};

use crate::doc::{NsId, StoredNsId};
use crate::ids::{NsIdSource, ns_id_lookup_key};
use crate::pipeline::extra::Extra;
use query::{NsProfileColumn, NsProfileExt, NsProfileJoinRow, PROFILE_V1_DEFAULT_SORT};
pub(crate) use query::{PROFILES, ProfileField};

/// Rows per prune chunk (≤ `MAX_DELETE_ROWS` 5 000). Measured: 1 000 profiles with 24 schedule rows each plus the
/// cascade take 49–52 ms under the writer lock; 5 000 Loop-sized profiles (~120 child rows) would hold it about a
/// second.
const PRUNE_CHUNK_ROWS: u32 = 1_000;

/// Nightscout leftovers of one schedule item. Empty (all `None`) writes no companion row.
#[derive(Debug)]
pub(crate) struct NsItemWrite {
    pub time_text: Option<BoundedText<1024>>,
    pub value_text: Option<BoundedText<1024>>,
    pub time_as_seconds_text: Option<BoundedText<1024>>,
    pub extra: Extra,
}

impl NsItemWrite {
    #[cfg(test)]
    pub(crate) fn empty() -> Self {
        Self {
            time_text: None,
            value_text: None,
            time_as_seconds_text: None,
            extra: Extra::none(),
        }
    }

    fn is_empty(&self) -> bool {
        self.time_text.is_none()
            && self.value_text.is_none()
            && self.time_as_seconds_text.is_none()
            && self.extra.as_text().is_none()
    }
}

/// Nightscout leftovers of one store. Empty (all `None`) writes no companion row.
#[derive(Debug)]
pub(crate) struct NsStoreWrite {
    pub units_text: Option<BoundedText<1024>>,
    pub dia_text: Option<BoundedText<1024>>,
    pub carbs_hr_text: Option<BoundedText<1024>>,
    pub delay_text: Option<BoundedText<1024>>,
    pub extra: Extra,
}

impl NsStoreWrite {
    #[cfg(test)]
    pub(crate) fn empty() -> Self {
        Self {
            units_text: None,
            dia_text: None,
            carbs_hr_text: None,
            delay_text: None,
            extra: Extra::none(),
        }
    }

    fn is_empty(&self) -> bool {
        self.units_text.is_none()
            && self.dia_text.is_none()
            && self.carbs_hr_text.is_none()
            && self.delay_text.is_none()
            && self.extra.as_text().is_none()
    }
}

/// One store: core typed fields plus Nightscout leftovers. Item companions travel with the core points, so a
/// length mismatch cannot be built.
#[derive(Debug)]
pub(crate) struct NsStorePart {
    pub name: BoundedText<256>,
    pub units: GlucoseUnit,
    pub dia: Option<FiniteF64>,
    pub carbs_hr: Option<FiniteF64>,
    pub delay: Option<FiniteF64>,
    pub timezone: Option<BoundedText<1024>>,
    pub ns: NsStoreWrite,
    pub basal: Vec<(SchedulePoint, NsItemWrite)>,
    pub carbratio: Vec<(SchedulePoint, NsItemWrite)>,
    pub sens: Vec<(GlucosePoint, NsItemWrite)>,
    pub target_low: Vec<(GlucosePoint, NsItemWrite)>,
    pub target_high: Vec<(GlucosePoint, NsItemWrite)>,
}

impl NsStorePart {
    /// Core store with empty Nightscout leftovers. Translation fills leftovers on the write path.
    #[cfg(test)]
    pub(crate) fn from_core(store: ProfileStore) -> Self {
        Self {
            name: store.name,
            units: store.units,
            dia: store.dia,
            carbs_hr: store.carbs_hr,
            delay: store.delay,
            timezone: store.timezone,
            ns: NsStoreWrite::empty(),
            basal: with_empty(store.schedules.basal),
            carbratio: with_empty(store.schedules.carbratio),
            sens: with_empty(store.schedules.sens),
            target_low: with_empty(store.schedules.target_low),
            target_high: with_empty(store.schedules.target_high),
        }
    }

    fn into_core(self) -> (ProfileStore, NsStoreWrite, ScheduleCompanions) {
        let (basal, basal_ns) = split_points(self.basal);
        let (carbratio, carbratio_ns) = split_points(self.carbratio);
        let (sens, sens_ns) = split_points(self.sens);
        let (target_low, target_low_ns) = split_points(self.target_low);
        let (target_high, target_high_ns) = split_points(self.target_high);
        let schedules = ProfileSchedules {
            basal,
            carbratio,
            sens,
            target_low,
            target_high,
        };
        let items = ScheduleCompanions {
            basal: basal_ns,
            carbratio: carbratio_ns,
            sens: sens_ns,
            target_low: target_low_ns,
            target_high: target_high_ns,
        };
        (
            ProfileStore {
                name: self.name,
                units: self.units,
                dia: self.dia,
                carbs_hr: self.carbs_hr,
                delay: self.delay,
                timezone: self.timezone,
                schedules,
            },
            self.ns,
            items,
        )
    }
}

struct ScheduleCompanions {
    basal: Vec<NsItemWrite>,
    carbratio: Vec<NsItemWrite>,
    sens: Vec<NsItemWrite>,
    target_low: Vec<NsItemWrite>,
    target_high: Vec<NsItemWrite>,
}

struct StoreAssigned {
    ns: NsStoreWrite,
    items: ScheduleCompanions,
}

/// Insert a new row, or replace the stored one with this core id (v1 PUT). Decides the core write and whether the
/// `ns_profile` row is inserted or updated.
#[derive(Debug, Clone, Copy)]
enum WriteKind {
    Insert,
    /// An insert whose `_id` the caller already looked up in this write transaction and found free (v1 PUT), so
    /// [`sql::id_taken`] does not look it up again.
    InsertChecked,
    Replace(CoreId),
}

fn inserts(writes: Vec<NsProfileWrite>) -> Vec<(WriteKind, NsProfileWrite)> {
    writes
        .into_iter()
        .map(|write| (WriteKind::Insert, write))
        .collect()
}

/// Nightscout columns kept after core values move into the write.
struct NsAssigned {
    id: CoreId,
    /// `ns_profile` row is updated, not inserted.
    replace: bool,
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
    stores: Vec<StoreAssigned>,
}

impl NsAssigned {
    fn ns_row(&self) -> sql::NsInsert<'_> {
        sql::NsInsert {
            id: self.id,
            ns_id: &self.ns_id,
            identifier: self.identifier.as_ref().map(BoundedText::as_str),
            subject: self.subject.as_ref().map(BoundedText::as_str),
            modified_by: self.modified_by.as_ref().map(BoundedText::as_str),
            app: self.app.as_ref().map(BoundedText::as_str),
            is_read_only: self.is_read_only,
            read_only: self.read_only,
            readonly: self.readonly,
            units_text: self.units_text.as_ref().map(BoundedText::as_str),
            extra: self.extra.as_text(),
        }
    }
}

/// Already-pinned write of one profile, built from a Nightscout document.
#[derive(Debug)]
pub(crate) struct NsProfileWrite {
    pub recorded_at: DocInstant,
    pub valid_from: Option<DocInstant>,
    pub default_store: Option<BoundedText<256>>,
    pub units: GlucoseUnit,
    pub stores: Vec<NsStorePart>,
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

/// Nightscout columns of one stored profile, without the core row. Decoded from the unprefixed `ns_profile` column
/// names of the load by core ids and of the [`query::NsProfileExt`] search.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub(crate) struct NsProfileRow {
    pub profile_id: CoreId,
    #[sqlx(flatten, try_from = "StoredNsId")]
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

/// Loaded Nightscout leftovers of one schedule item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NsItemLoaded {
    pub time_text: Option<String>,
    pub value_text: Option<String>,
    pub time_as_seconds_text: Option<String>,
    pub extra: Option<String>,
}

/// Loaded Nightscout leftovers of one store. Item vecs are aligned by position with the matching core schedule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NsStoreLoaded {
    pub units_text: Option<String>,
    pub dia_text: Option<String>,
    pub carbs_hr_text: Option<String>,
    pub delay_text: Option<String>,
    pub extra: Option<String>,
    pub basal: Vec<Option<NsItemLoaded>>,
    pub carbratio: Vec<Option<NsItemLoaded>>,
    pub sens: Vec<Option<NsItemLoaded>>,
    pub target_low: Vec<Option<NsItemLoaded>>,
    pub target_high: Vec<Option<NsItemLoaded>>,
}

impl NsStoreLoaded {
    fn empty_for(store: &ProfileStore) -> Self {
        Self {
            units_text: None,
            dia_text: None,
            carbs_hr_text: None,
            delay_text: None,
            extra: None,
            basal: vec![None; store.schedules.basal.len()],
            carbratio: vec![None; store.schedules.carbratio.len()],
            sens: vec![None; store.schedules.sens.len()],
            target_low: vec![None; store.schedules.target_low.len()],
            target_high: vec![None; store.schedules.target_high.len()],
        }
    }
}

/// A stored profile: core parent, stores and schedules, plus the Nightscout row and companions.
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
    /// Aligned by position with `core.values.stores`.
    pub stores_ns: Vec<NsStoreLoaded>,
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
    /// A list search failed: an engine cap (`Invalid`), the statement deadline or the database.
    #[error(transparent)]
    Query(#[from] QueryError),
    /// The prune's [`delete_by_filter`] failed. A failed chunk is already logged at `error` there.
    #[error("profile prune delete failed")]
    PruneDelete(#[source] QueryError),
    /// A core profile row without its `ns_profile` row. An invariant bug.
    #[error("an ns profile row is missing")]
    MissingNsRow,
    /// A companion row whose core store or schedule item is missing. An invariant bug.
    #[error("a profile companion has no core child")]
    OrphanCompanion,
    /// A companion INSERT whose `rows_affected` did not equal the chunk length.
    #[error("companion insert wrote the wrong number of rows")]
    CompanionWrite,
}

impl From<sqlx::Error> for NsProfileError {
    fn from(err: sqlx::Error) -> Self {
        Self::Db(err)
    }
}

impl From<CommitError> for NsProfileError {
    fn from(err: CommitError) -> Self {
        Self::Db(err.into_sqlx_error())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScheduleKind {
    Basal,
    Carbratio,
    Sens,
    TargetLow,
    TargetHigh,
}

impl ScheduleKind {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "basal" => Some(Self::Basal),
            "carbratio" => Some(Self::Carbratio),
            "sens" => Some(Self::Sens),
            "target_low" => Some(Self::TargetLow),
            "target_high" => Some(Self::TargetHigh),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Basal => "basal",
            Self::Carbratio => "carbratio",
            Self::Sens => "sens",
            Self::TargetLow => "target_low",
            Self::TargetHigh => "target_high",
        }
    }
}

struct NsStoreCompanionRow {
    profile_id: CoreId,
    position: i64,
    units_text: Option<String>,
    dia_text: Option<String>,
    carbs_hr_text: Option<String>,
    delay_text: Option<String>,
    extra: Option<String>,
}

struct NsScheduleCompanionRow {
    profile_id: CoreId,
    store_position: i64,
    kind: ScheduleKind,
    position: i64,
    item: NsItemLoaded,
}

#[derive(Debug, Clone)]
pub(crate) struct NsProfileStore {
    pool: SqlitePool,
    clock: Clock,
    warner: Arc<DriftWarner>,
    ids: IdSource,
    ns_ids: NsIdSource,
    feed: ChangeFeed,
}

impl NsProfileStore {
    pub(crate) fn new(
        pool: SqlitePool,
        clock: Clock,
        warner: Arc<DriftWarner>,
        ids: IdSource,
        ns_ids: NsIdSource,
        feed: ChangeFeed,
    ) -> Self {
        Self {
            pool,
            clock,
            warner,
            ids,
            ns_ids,
            feed,
        }
    }

    /// Insert profiles. Empty → `Ok(vec![])` with no `BEGIN`. Cap and same-batch duplicate `_id` run in Rust
    /// before any SQL. Duplicate stored `_id` (including soft-deleted) → `DuplicateId` before the tick.
    /// The tick reports clock drift to the store's shared warner.
    #[cfg_attr(not(test), expect(dead_code, reason = "import runner (#203)"))]
    pub(crate) async fn write(
        &self,
        ctx: AuditContext,
        writes: Vec<NsProfileWrite>,
    ) -> Result<Vec<NsProfileWritten>, NsProfileError> {
        if writes.is_empty() {
            return Ok(Vec::new());
        }
        check_batch(&writes)?;
        let at = self.clock.now();
        let mut tx = WriteTx::begin(&self.pool, self.feed.clone(), ctx, at).await?;
        let written = self.insert_in(&mut tx, at, inserts(writes)).await?;
        tx.commit().await?;
        Ok(written)
    }

    /// v1 POST (v1-profile-020…024): [`Self::write`], then the stored profiles reloaded inside the same write
    /// transaction, in write order, so the answer is what a later read returns. Empty → `Ok(vec![])`, no `BEGIN`.
    pub(crate) async fn write_v1(
        &self,
        ctx: AuditContext,
        writes: Vec<NsProfileWrite>,
    ) -> Result<Vec<NsProfile>, NsProfileError> {
        if writes.is_empty() {
            return Ok(Vec::new());
        }
        check_batch(&writes)?;
        let at = self.clock.now();
        let mut tx = WriteTx::begin(&self.pool, self.feed.clone(), ctx, at).await?;
        let written = self.insert_in(&mut tx, at, inserts(writes)).await?;
        let ids: Vec<CoreId> = written.iter().map(|row| row.id).collect();
        let stored = get_many_on(&mut tx, &ids).await?;
        tx.commit().await?;
        Ok(stored)
    }

    /// v1 PUT (v1-profile-030…032), Nightscout's `replaceOne` upsert in one write transaction. No `_id` → insert
    /// with a generated ObjectId. A `_id` matching a stored profile (either hex case, soft-deleted included) →
    /// replace it in place: same core id, `server_created_at` kept, stores and companions rewritten, the stored
    /// `_id` rewritten to the ObjectId form, the stored `identifier` kept when the body has none. An unknown `_id` →
    /// insert with that `_id`. Answers the stored profile, reloaded inside the transaction.
    pub(crate) async fn replace_v1(
        &self,
        ctx: AuditContext,
        write: NsProfileWrite,
    ) -> Result<NsProfile, NsProfileError> {
        let at = self.clock.now();
        let mut tx = WriteTx::begin(&self.pool, self.feed.clone(), ctx, at).await?;
        let target = match &write.ns_id {
            Some(ns_id) => sql::find_by_match(&mut tx, &ns_id_lookup_key(ns_id.as_str())).await?,
            None => None,
        };
        // No `_id`: a generated one, never looked up. An unknown `_id` was just looked up by `find_by_match`.
        let kind = target.map_or(WriteKind::InsertChecked, WriteKind::Replace);
        let written = self.insert_in(&mut tx, at, vec![(kind, write)]).await?;
        let ids: Vec<CoreId> = written.iter().map(|row| row.id).collect();
        let stored = get_many_on(&mut tx, &ids).await?;
        tx.commit().await?;
        stored
            .into_iter()
            .next()
            .ok_or(NsProfileError::MissingNsRow)
    }

    /// The body of a write in the caller's open transaction (never commits): `_id` lookup of the Insert rows, one
    /// tick, core rows, `ns_profile` rows (inserted, or updated for Replace rows) and companions. [`check_batch`]
    /// has run for batches.
    async fn insert_in(
        &self,
        tx: &mut WriteTx,
        at: EpochMillis,
        writes: Vec<(WriteKind, NsProfileWrite)>,
    ) -> Result<Vec<NsProfileWritten>, NsProfileError> {
        let keys = lookup_keys(&writes);
        if sql::id_taken(tx, &keys).await? {
            return Err(NsProfileError::DuplicateId);
        }

        let mut assigned = Vec::with_capacity(writes.len());
        let mut core_writes = Vec::with_capacity(writes.len());
        for (kind, write) in writes {
            let NsProfileWrite {
                recorded_at,
                valid_from,
                default_store,
                units,
                stores,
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
            let mut core_stores = Vec::with_capacity(stores.len());
            let mut store_assigned = Vec::with_capacity(stores.len());
            for part in stores {
                let (core_store, ns, items) = part.into_core();
                core_stores.push(core_store);
                store_assigned.push(StoreAssigned { ns, items });
            }
            let ns_id = ns_id.unwrap_or_else(|| NsId::object(self.ns_ids.next_object_id()));
            let values = ProfileValues {
                recorded_at,
                valid_from,
                default_store,
                units,
                stores: core_stores,
            };
            let (id, core_write) = match kind {
                WriteKind::Insert | WriteKind::InsertChecked => {
                    let id = self.ids.next_id();
                    let write = ProfileWrite::Insert {
                        id,
                        values,
                        validity,
                    };
                    (id, write)
                }
                WriteKind::Replace(id) => {
                    let write = ProfileWrite::Replace {
                        id,
                        values,
                        validity,
                    };
                    (id, write)
                }
            };
            core_writes.push(core_write);
            assigned.push(NsAssigned {
                id,
                replace: matches!(kind, WriteKind::Replace(_)),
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
                stores: store_assigned,
            });
        }

        let written = core::write(tx, at, &self.warner, &core_writes).await?;
        let ns_rows: Vec<sql::NsInsert<'_>> = assigned
            .iter()
            .filter(|row| !row.replace)
            .map(NsAssigned::ns_row)
            .collect();
        sql::insert_rows(tx, &ns_rows).await?;
        for row in assigned.iter().filter(|row| row.replace) {
            sql::update_ns_row(tx, &row.ns_row()).await?;
        }
        // Replaced rows' old companions went with their core stores (cascade); write every row's new ones.
        let (store_rows, schedule_rows) = companion_inserts(&assigned)?;
        sql::insert_store_rows(tx, &store_rows).await?;
        sql::insert_schedule_rows(tx, &schedule_rows).await?;

        let written = assigned
            .into_iter()
            .zip(written)
            .map(|(row, stamp)| NsProfileWritten {
                id: row.id,
                ns_id: row.ns_id,
                modified_at: stamp,
            })
            .collect();
        Ok(written)
    }

    /// Nightscout `current`: newest visible `valid_from`, then `_id` DESC (ObjectId before string). Soft-deleted
    /// rows are skipped. `None` when none are visible. Core `current` stays `valid_from DESC`, core `id DESC`
    /// and may pick a different row on a `startDate` tie.
    pub(crate) async fn current(&self) -> Result<Option<NsProfile>, NsProfileError> {
        let mut conn = self.pool.acquire().await?;
        current_on(&mut conn).await
    }

    /// Nightscout list order (v1-profile-001): `startDate` in `dir` order, ties by `_id` as [`Self::current`], at
    /// most `rows` (`1..=MAX_LIMIT`). The search runs in core order (`valid_from`, core id), which the
    /// `profile_visible_valid_from` index serves. Only the last `valid_from` of a full page can be cut in the wrong
    /// place, so a second search reads that whole tie set and [`rank`] orders both before the cut. A tie set over
    /// `MAX_LIMIT` rows on one `startDate` is ranked on its first `MAX_LIMIT` rows in core order. One read
    /// transaction: 1 or 2 searches, then 4 child and companion loads. A row without `ns_profile` is `MissingNsRow`.
    pub(crate) async fn list(
        &self,
        filter: Filter<ProfileField>,
        visibility: Visibility,
        dir: Dir,
        rows: u32,
        budget: Duration,
    ) -> Result<Vec<NsProfile>, NsProfileError> {
        let mut conn = self.pool.acquire().await?;
        let mut tx = conn.begin().await?;
        let page = list_page_query(filter, visibility, dir, rows);
        let mut found = search::<NsProfileExt>(&mut tx, &page, budget).await?;
        let full = usize::try_from(rows).is_ok_and(|rows| found.len() == rows);
        if let Some((last, _)) = found.last().filter(|_| full) {
            let tie = list_tie_query(page, last.values.valid_from);
            found.extend(search::<NsProfileExt>(&mut tx, &tie, budget).await?);
        }
        let mut ranked = found
            .into_iter()
            .map(|(core, NsProfileJoinRow(ns))| ns.map(|ns| (core, ns)))
            .collect::<Option<Vec<_>>>()
            .ok_or(NsProfileError::MissingNsRow)?;
        rank(&mut ranked, dir);
        ranked.truncate(usize::try_from(rows).unwrap_or(usize::MAX));
        let (cores, ns_rows): (Vec<Profile>, Vec<NsProfileRow>) = ranked.into_iter().unzip();
        let cores = core::load_children(&mut tx, cores).await?;
        let ids: Vec<CoreId> = cores.iter().map(|row| row.id).collect();
        let store_rows = sql::load_store_companions(&mut tx, &ids).await?;
        let schedule_rows = sql::load_schedule_companions(&mut tx, &ids).await?;
        tx.commit().await?;
        join_ns(cores, ns_rows, store_rows, schedule_rows)
    }

    /// v1 DELETE `/profile/{id}` (v1-profile-040): hard-deletes the profile whose `_id` is `id` (either hex case,
    /// soft-deleted included, v1-query-091) with its stores, schedules and `ns_profile*` rows, in one write
    /// transaction (audit `delete`). No match → 0, no audit row.
    pub(crate) async fn delete_by_ns_id(
        &self,
        ctx: AuditContext,
        id: &str,
    ) -> Result<u64, NsProfileError> {
        let at = self.clock.now();
        let mut tx = WriteTx::begin(&self.pool, self.feed.clone(), ctx, at).await?;
        let Some(core_id) = sql::find_by_match(&mut tx, &ns_id_lookup_key(id)).await? else {
            tx.commit().await?;
            return Ok(0);
        };
        let n = core::delete(&mut tx, &[core_id]).await?;
        tx.commit().await?;
        Ok(n)
    }

    /// v1 DELETE `/profile?keep=N` (v1-profile-041), Nightscout's `prune`: the row at position `keep` of the
    /// Nightscout order over every profile, soft-deleted included, is the boundary; it, every row after it and every
    /// row without `startDate` are deleted by [`delete_by_filter`] in chunks of [`PRUNE_CHUNK_ROWS`], each chunk
    /// its own write transaction and audit row. No boundary (total ≤ `keep`) → 0, no write lock, profiles without
    /// `startDate` kept. The boundary is fixed, so a profile posted during the prune is kept. Partial progress stays
    /// on a failed chunk, as `deleteMany`.
    pub(crate) async fn prune(
        &self,
        ctx: AuditContext,
        keep: u32,
        budget: Duration,
    ) -> Result<u64, NsProfileError> {
        let boundary = {
            let mut conn = self.pool.acquire().await?;
            search::<NsProfileExt>(&mut conn, &prune_boundary_query(keep), budget)
                .await?
                .pop()
        };
        let Some((core, NsProfileJoinRow(ns))) = boundary else {
            return Ok(0);
        };
        let ns = ns.ok_or(NsProfileError::MissingNsRow)?;
        let filter = prune_filter(core.values.valid_from, &ns.ns_id);
        let at = self.clock.now();
        delete_by_filter::<NsProfileExt>(
            &self.pool,
            self.feed.clone(),
            ctx,
            at,
            &filter,
            PRUNE_CHUNK_ROWS,
        )
        .await
        .map_err(NsProfileError::PruneDelete)
    }

    /// Rows by core id, first-seen order, soft-deleted included; unknown ids skipped. A found core row without
    /// its `ns_profile` row is [`NsProfileError::MissingNsRow`]. Empty → no SQL.
    #[cfg(test)]
    pub(crate) async fn get_many(&self, ids: &[CoreId]) -> Result<Vec<NsProfile>, NsProfileError> {
        let mut conn = self.pool.acquire().await?;
        get_many_on(&mut conn, ids).await
    }
}

#[cfg(test)]
fn with_empty<P>(points: Vec<P>) -> Vec<(P, NsItemWrite)> {
    points
        .into_iter()
        .map(|point| (point, NsItemWrite::empty()))
        .collect()
}

fn split_points<P>(pairs: Vec<(P, NsItemWrite)>) -> (Vec<P>, Vec<NsItemWrite>) {
    let mut points = Vec::with_capacity(pairs.len());
    let mut items = Vec::with_capacity(pairs.len());
    for (point, item) in pairs {
        points.push(point);
        items.push(item);
    }
    (points, items)
}

/// Batch cap and same-batch duplicate `_id`, in Rust before any SQL.
fn check_batch(writes: &[NsProfileWrite]) -> Result<(), NsProfileError> {
    if writes.len() > MAX_WRITE_PROFILES {
        return Err(NsProfileError::TooMany);
    }
    if same_batch_duplicate(writes) {
        return Err(NsProfileError::DuplicateId);
    }
    Ok(())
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

/// Lookup keys of the Insert rows that bring their own `_id`. A Replace row keeps its stored `_id`; an
/// `InsertChecked` row was looked up by the caller.
fn lookup_keys(writes: &[(WriteKind, NsProfileWrite)]) -> Vec<String> {
    let mut seen = HashSet::new();
    writes
        .iter()
        .filter(|(kind, _)| matches!(kind, WriteKind::Insert))
        .filter_map(|(_, write)| write.ns_id.as_ref())
        .map(|ns_id| ns_id_lookup_key(ns_id.as_str()).into_owned())
        .filter(|key| seen.insert(key.clone()))
        .collect()
}

/// Unreachable: positions are capped at 64/288.
fn position_i64(index: usize) -> Result<i64, NsProfileError> {
    i64::try_from(index).map_err(|err| NsProfileError::Db(sqlx::Error::Encode(Box::new(err))))
}

fn companion_inserts<'a>(
    assigned: &'a [NsAssigned],
) -> Result<(Vec<sql::StoreInsert<'a>>, Vec<sql::ScheduleInsert<'a>>), NsProfileError> {
    let mut stores = Vec::new();
    let mut schedules = Vec::new();
    for row in assigned {
        for (store_i, store) in row.stores.iter().enumerate() {
            let position = position_i64(store_i)?;
            if !store.ns.is_empty() {
                stores.push(sql::StoreInsert {
                    id: row.id,
                    position,
                    units_text: store.ns.units_text.as_ref().map(BoundedText::as_str),
                    dia_text: store.ns.dia_text.as_ref().map(BoundedText::as_str),
                    carbs_hr_text: store.ns.carbs_hr_text.as_ref().map(BoundedText::as_str),
                    delay_text: store.ns.delay_text.as_ref().map(BoundedText::as_str),
                    extra: store.ns.extra.as_text(),
                });
            }
            for (kind, items) in [
                (ScheduleKind::Basal, store.items.basal.as_slice()),
                (ScheduleKind::Carbratio, store.items.carbratio.as_slice()),
                (ScheduleKind::Sens, store.items.sens.as_slice()),
                (ScheduleKind::TargetLow, store.items.target_low.as_slice()),
                (ScheduleKind::TargetHigh, store.items.target_high.as_slice()),
            ] {
                push_item_inserts(&mut schedules, row.id, position, kind, items)?;
            }
        }
    }
    Ok((stores, schedules))
}

fn push_item_inserts<'a>(
    rows: &mut Vec<sql::ScheduleInsert<'a>>,
    id: CoreId,
    store_position: i64,
    kind: ScheduleKind,
    items: &'a [NsItemWrite],
) -> Result<(), NsProfileError> {
    for (i, item) in items.iter().enumerate() {
        if item.is_empty() {
            continue;
        }
        rows.push(sql::ScheduleInsert {
            id,
            store_position,
            kind: kind.as_str(),
            position: position_i64(i)?,
            time_text: item.time_text.as_ref().map(BoundedText::as_str),
            value_text: item.value_text.as_ref().map(BoundedText::as_str),
            time_as_seconds_text: item.time_as_seconds_text.as_ref().map(BoundedText::as_str),
            extra: item.extra.as_text(),
        });
    }
    Ok(())
}

/// The page search of [`NsProfileStore::list`]: core order on `valid_from` (the engine appends the core id).
/// Production and EXPLAIN tests share this function.
fn list_page_query(
    filter: Filter<ProfileField>,
    visibility: Visibility,
    dir: Dir,
    rows: u32,
) -> Query<ProfileField> {
    Query {
        filter,
        visibility,
        sort: vec![SortKey {
            col: Field::Core(ProfileColumn::ValidFrom),
            dir,
        }],
        limit: rows,
        skip: 0,
    }
}

/// The tie-set search of [`NsProfileStore::list`]: the page's filter narrowed to one `valid_from` (`IS NULL` for
/// none), up to [`MAX_LIMIT`] rows. Production and EXPLAIN tests share this function.
fn list_tie_query(
    page: Query<ProfileField>,
    valid_from: Option<DocInstant>,
) -> Query<ProfileField> {
    let col = Field::Core(ProfileColumn::ValidFrom);
    let tie = match valid_from {
        Some(at) => Filter::Cmp {
            col,
            op: CmpOp::Eq,
            value: Value::Instant(at.get()),
        },
        None => Filter::Exists { col, exists: false },
    };
    Query {
        filter: Filter::And(vec![page.filter, tie]),
        limit: MAX_LIMIT,
        ..page
    }
}

/// The prune boundary read of [`NsProfileStore::prune`]: Nightscout's `find({}).sort(…).skip(keep).limit(1)`. The
/// order ends in `ns_profile` columns, so SQLite sorts the whole table: accepted for this rare write (measured
/// 14 ms at 30 000 profiles). Production and EXPLAIN tests share this function.
fn prune_boundary_query(keep: u32) -> Query<ProfileField> {
    Query {
        filter: Filter::And(Vec::new()),
        visibility: Visibility::All,
        sort: PROFILE_V1_DEFAULT_SORT.to_vec(),
        limit: 1,
        skip: u64::from(keep),
    }
}

/// Nightscout's `pruneFilterForBoundary`: the boundary and every row after it in the Nightscout order (older
/// `startDate`, or the same one and an `_id` of the boundary's type at or below it), plus every row without
/// `startDate`.
/// Production and EXPLAIN tests share this function.
fn prune_filter(valid_from: Option<DocInstant>, ns_id: &NsId) -> Filter<ProfileField> {
    let start = Field::Core(ProfileColumn::ValidFrom);
    let kind = Field::Ext(NsProfileColumn::IdKind);
    // Nightscout's `_id: {$lte: boundary._id}`. MongoDB compares only `_id`s of the same type, so a tie deletes only
    // `_id`s of the boundary's kind at or below it and keeps the other kind.
    let id_at_or_below = Filter::And(vec![
        Filter::Cmp {
            col: kind,
            op: CmpOp::Eq,
            value: Value::Int(ns_id.id_kind()),
        },
        Filter::Cmp {
            col: Field::Ext(NsProfileColumn::NsId),
            op: CmpOp::Lte,
            value: Value::Text(ns_id.as_str().to_owned()),
        },
    ]);
    let no_start = Filter::Exists {
        col: start,
        exists: false,
    };
    match valid_from {
        Some(at) => {
            let at = Value::Instant(at.get());
            Filter::Or(vec![
                Filter::Cmp {
                    col: start,
                    op: CmpOp::Lt,
                    value: at.clone(),
                },
                Filter::And(vec![
                    Filter::Cmp {
                        col: start,
                        op: CmpOp::Eq,
                        value: at,
                    },
                    id_at_or_below,
                ]),
                no_start,
            ])
        }
        None => Filter::And(vec![no_start, id_at_or_below]),
    }
}

/// Nightscout order of list rows, merged from both searches of [`NsProfileStore::list`]: newest `valid_from` first
/// (NULLs last), then `id_kind` ASC (ObjectIds before strings), `ns_id` DESC, core id DESC, the rule of `current`.
/// `Asc` is the exact reverse. A row found by both searches is kept once.
fn rank(rows: &mut Vec<(Profile, NsProfileRow)>, dir: Dir) {
    rows.sort_by(|(a, a_ns), (b, b_ns)| {
        let newest_first = b
            .values
            .valid_from
            .cmp(&a.values.valid_from)
            .then_with(|| a_ns.ns_id.id_kind().cmp(&b_ns.ns_id.id_kind()))
            .then_with(|| b_ns.ns_id.as_str().cmp(a_ns.ns_id.as_str()))
            .then_with(|| b.id.cmp(&a.id));
        match dir {
            Dir::Desc => newest_first,
            Dir::Asc => newest_first.reverse(),
        }
    });
    rows.dedup_by_key(|(core, _)| core.id);
}

fn attach(core: Profile, ns: NsProfileRow) -> NsProfile {
    let stores_ns = core
        .values
        .stores
        .iter()
        .map(NsStoreLoaded::empty_for)
        .collect();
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
        stores_ns,
    }
}

fn join_ns(
    cores: Vec<Profile>,
    ns_rows: Vec<NsProfileRow>,
    store_rows: Vec<NsStoreCompanionRow>,
    schedule_rows: Vec<NsScheduleCompanionRow>,
) -> Result<Vec<NsProfile>, NsProfileError> {
    let mut by_id: HashMap<CoreId, NsProfileRow> = ns_rows
        .into_iter()
        .map(|row| (row.profile_id, row))
        .collect();
    let mut profiles: Vec<NsProfile> = cores
        .into_iter()
        .map(|core| {
            let ns = by_id.remove(&core.id).ok_or(NsProfileError::MissingNsRow)?;
            Ok(attach(core, ns))
        })
        .collect::<Result<Vec<_>, NsProfileError>>()?;
    attach_companions(&mut profiles, store_rows, schedule_rows)?;
    Ok(profiles)
}

fn profile_index(profiles: &[NsProfile]) -> HashMap<CoreId, usize> {
    profiles
        .iter()
        .enumerate()
        .map(|(i, profile)| (profile.core.id, i))
        .collect()
}

fn store_slot(position: i64) -> Result<usize, NsProfileError> {
    usize::try_from(position).map_err(|_| NsProfileError::OrphanCompanion)
}

/// Attach companion rows to loaded profiles. Core writes positions `0..n` without gaps and loads them in
/// position order, so a companion `position` indexes the matching core list.
fn attach_companions(
    profiles: &mut [NsProfile],
    store_rows: Vec<NsStoreCompanionRow>,
    schedule_rows: Vec<NsScheduleCompanionRow>,
) -> Result<(), NsProfileError> {
    let index = profile_index(profiles);
    for row in store_rows {
        let profile_i = *index
            .get(&row.profile_id)
            .ok_or(NsProfileError::OrphanCompanion)?;
        let slot = store_slot(row.position)?;
        let loaded = profiles
            .get_mut(profile_i)
            .and_then(|profile| profile.stores_ns.get_mut(slot))
            .ok_or(NsProfileError::OrphanCompanion)?;
        loaded.units_text = row.units_text;
        loaded.dia_text = row.dia_text;
        loaded.carbs_hr_text = row.carbs_hr_text;
        loaded.delay_text = row.delay_text;
        loaded.extra = row.extra;
    }
    for row in schedule_rows {
        let profile_i = *index
            .get(&row.profile_id)
            .ok_or(NsProfileError::OrphanCompanion)?;
        let store_i = store_slot(row.store_position)?;
        let item_i = store_slot(row.position)?;
        let loaded = profiles
            .get_mut(profile_i)
            .and_then(|profile| profile.stores_ns.get_mut(store_i))
            .ok_or(NsProfileError::OrphanCompanion)?;
        let slot = match row.kind {
            ScheduleKind::Basal => loaded.basal.get_mut(item_i),
            ScheduleKind::Carbratio => loaded.carbratio.get_mut(item_i),
            ScheduleKind::Sens => loaded.sens.get_mut(item_i),
            ScheduleKind::TargetLow => loaded.target_low.get_mut(item_i),
            ScheduleKind::TargetHigh => loaded.target_high.get_mut(item_i),
        }
        .ok_or(NsProfileError::OrphanCompanion)?;
        *slot = Some(row.item);
    }
    Ok(())
}

async fn load_joined(
    conn: &mut SqliteConnection,
    cores: Vec<Profile>,
) -> Result<Vec<NsProfile>, NsProfileError> {
    let found: Vec<CoreId> = cores.iter().map(|row| row.id).collect();
    let ns_rows = sql::load_by_ids(conn, &found).await?;
    let store_rows = sql::load_store_companions(conn, &found).await?;
    let schedule_rows = sql::load_schedule_companions(conn, &found).await?;
    join_ns(cores, ns_rows, store_rows, schedule_rows)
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
    let joined = load_joined(&mut tx, cores).await?;
    tx.commit().await?;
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
    let joined = load_joined(&mut tx, cores).await?;
    tx.commit().await?;
    Ok(joined)
}

#[cfg(test)]
mod delete_tests;
#[cfg(test)]
mod query_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod translate_tests;
