//! Nightscout treatments store: v1 writes with rules 1/2/P/3/4 (v1-treatments-027), reads by `_id` or identifier,
//! v1/v3 deletes, allow-listed search / count / page / delete-by-filter / history, and the v3 POST dedup
//! lookup that finds the stored treatment a create replaces.
//!
//! The store runs SQL only on `ns_treatments` and reaches `treatments` through `t1scout_core::treatments`. A write
//! is one `BEGIN IMMEDIATE` transaction holding the lookups, the clock tick, the core rows and the ns rows: all or
//! nothing. Search, count, each page and history run one statement on an acquired connection. Delete-by-filter
//! commits chunks of at most [`t1scout_core::query::MAX_DELETE_ROWS`] matching rows.

pub(crate) mod doc;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v1 treatments POST and PUT")
)]
mod plan;
mod query;
pub(crate) mod render;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the write and v3 statements are first used by the v1 POST/PUT and v3 routes"
    )
)]
mod sql;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v1 treatments routes")
)]
mod v1;
mod v1_norm;

use std::collections::HashSet;
use std::sync::Arc;

use sqlx::{SqliteConnection, SqlitePool};
use t1scout_core::audit::AuditContext;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::db::{CommitError, WriteTx};
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::query::{
    DEFAULT_STATEMENT_BUDGET, Field, Filter, MAX_DELETE_ROWS, Page, PageQuery, Query, QueryError,
    Visibility, count, delete_by_filter, history_query, search, search_page,
};
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis};
use t1scout_core::treatments::{
    self as core, MAX_WRITE_TREATMENTS, Treatment, TreatmentColumn, TreatmentKey, TreatmentsError,
};

pub(crate) use doc::{IdentifyingTreatment, NsTreatment, V1TreatmentDoc, WrittenTreatment};
use plan::{distinct_fallback_keys, distinct_rule1_identifiers, distinct_rule2_ids, plan_v1};
pub(crate) use query::{
    NsTreatmentHit, NsTreatmentsExt, TREATMENTS, TreatmentField, V1_DEFAULT_SORT,
};
#[cfg(test)]
pub(crate) use v1::prepare_v1_treatments_post_sync;

use crate::doc::V3Delete;
use crate::ids::{NsIdSource, is_uuid, ns_id_lookup_key};

/// Errors of the treatments store.
///
/// `Query(Invalid)` is later answered with 400. Every other variant, including `Query` Timeout /
/// Db / Cursor, is later answered with 500. Logged with the variant name only, never values, ids
/// or health data.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NsTreatmentsError {
    #[error(transparent)]
    Core(#[from] TreatmentsError),
    /// A CHECK or unique error here is a bug: every CHECK is enforced in Rust first.
    #[error("treatments storage failed")]
    Db(#[source] sqlx::Error),
    #[error("an ns treatments row to replace or read is missing")]
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "first used by the v1 treatments POST and PUT")
    )]
    MissingNsRow,
    /// Unreachable planner or result-mapping invariant. Logged as this variant, not as a missing row.
    #[error("treatments write invariant failed")]
    Internal,
    #[error("write planning failed")]
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "first used by the v1 treatments POST and PUT")
    )]
    Plan(#[source] tokio::task::JoinError),
    /// Invalid → later 400; Timeout / Db / Cursor → later 500.
    #[error(transparent)]
    Query(#[from] QueryError),
}

impl From<sqlx::Error> for NsTreatmentsError {
    fn from(err: sqlx::Error) -> Self {
        Self::Db(err)
    }
}

impl From<CommitError> for NsTreatmentsError {
    fn from(err: CommitError) -> Self {
        Self::Db(err.into_sqlx_error())
    }
}

#[derive(Debug, Clone)]
pub(crate) struct TreatmentsStore {
    pool: SqlitePool,
    clock: Clock,
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "first used by the v1 treatments POST and PUT")
    )]
    warner: Arc<DriftWarner>,
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "first used by the v1 treatments POST and PUT")
    )]
    ids: IdSource,
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "first used by the v1 treatments POST and PUT")
    )]
    ns_ids: NsIdSource,
    feed: ChangeFeed,
}

impl TreatmentsStore {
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

    /// v1 POST and PUT storage: one `BEGIN IMMEDIATE`, all or nothing. Empty → `Ok(vec![])` with no BEGIN.
    /// `docs.len() > MAX_WRITE_TREATMENTS` → `Core(TooMany)` before BEGIN.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "first used by the v1 treatments POST and PUT")
    )]
    pub(crate) async fn write_v1(
        &self,
        ctx: AuditContext,
        docs: Vec<V1TreatmentDoc>,
    ) -> Result<Vec<WrittenTreatment>, NsTreatmentsError> {
        if docs.is_empty() {
            return Ok(Vec::new());
        }
        if docs.len() > MAX_WRITE_TREATMENTS {
            return Err(NsTreatmentsError::Core(TreatmentsError::TooMany));
        }
        let at = self.clock.now();
        let mut tx = WriteTx::begin(&self.pool, self.feed.clone(), ctx, at).await?;

        let identifiers = distinct_rule1_identifiers(&docs);
        let ident_hits = sql::lookup_identifiers(&mut tx, &identifiers).await?;
        let object_ids = distinct_rule2_ids(&docs);
        let object_hits = sql::lookup_object_ids(&mut tx, &object_ids).await?;
        let fallback_keys = distinct_fallback_keys(&docs);
        let key_refs: Vec<TreatmentKey<'_>> = fallback_keys
            .iter()
            .map(|key| TreatmentKey {
                occurred_at: key.occurred_at,
                event_type: key.event_type.as_deref(),
            })
            .collect();
        let key_hits = core::find_keys(&mut tx, &key_refs).await?;
        let mut key_ids = Vec::new();
        let mut seen_key_id = HashSet::new();
        for hit in &key_hits {
            if seen_key_id.insert(hit.id) {
                key_ids.push(hit.id);
            }
        }
        let key_ns = sql::fetch_keys(&mut tx, &key_ids).await?;
        if key_ns.len() != key_ids.len() {
            return Err(NsTreatmentsError::MissingNsRow);
        }

        let (core_ids, ns_ids) = (self.ids.clone(), self.ns_ids.clone());
        let (docs, plan) = tokio::task::spawn_blocking(move || {
            let plan = plan_v1(
                &docs,
                ident_hits,
                object_hits,
                key_hits,
                key_ns,
                &core_ids,
                &ns_ids,
            );
            (docs, plan)
        })
        .await
        .map_err(NsTreatmentsError::Plan)?;
        let plan = plan?;

        let written = core::write(&mut tx, at, &self.warner, &plan.core).await?;
        sql::insert_rows(&mut tx, &plan.ns, &docs).await?;
        sql::replace_rows(&mut tx, &plan.ns, &docs).await?;

        let results: Vec<WrittenTreatment> = docs
            .into_iter()
            .zip(plan.slots)
            .map(|(doc, slot)| {
                let write = plan.core.get(slot.row).ok_or(NsTreatmentsError::Internal)?;
                let row = match write {
                    core::TreatmentWrite::Insert { id, .. }
                    | core::TreatmentWrite::Replace { id, .. } => *id,
                };
                let stamp = written.get(slot.row).ok_or(NsTreatmentsError::Internal)?;
                Ok(WrittenTreatment {
                    doc,
                    row,
                    ns_id: slot.ns_id,
                    rule: slot.rule,
                    created: slot.created,
                    identifier: slot.identifier,
                    modified_at: stamp.stamp,
                    server_created_at: stamp.server_created_at,
                })
            })
            .collect::<Result<_, NsTreatmentsError>>()?;
        tx.commit().await?;
        Ok(results)
    }

    /// v1-treatments-050 / v1-query-070/071: 24-hex either case → that id; UUID → identifier or string `_id`;
    /// other → `_id` exactly. Soft-deleted rows included. Ordered by core id.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "first used by the v3 treatments routes (#149)")
    )]
    pub(crate) async fn get_by_ns_id(
        &self,
        id: &str,
    ) -> Result<Vec<NsTreatment>, NsTreatmentsError> {
        let mut tx = self.pool.begin().await?;
        let ns_rows = sql::get(&mut tx, id, is_uuid(id)).await?;
        let ids: Vec<_> = ns_rows.iter().map(|(core_id, _)| *core_id).collect();
        let cores = core::get_many(&mut tx, &ids).await?;
        let mut out = Vec::with_capacity(ns_rows.len());
        for (core_id, ns) in ns_rows {
            let core = cores
                .iter()
                .find(|row| row.id == core_id)
                .cloned()
                .ok_or(NsTreatmentsError::MissingNsRow)?;
            out.push(NsTreatment { core, ns });
        }
        tx.commit().await?;
        Ok(out)
    }

    /// v3-common-051 winner. Soft-deleted rows **are returned** (v3-doc-031 needs 410 vs 404).
    /// Empty identifier → `Ok(None)`.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "first used by the v3 treatments routes (#149)")
    )]
    pub(crate) async fn get_by_identifier(
        &self,
        identifier: &str,
    ) -> Result<Option<NsTreatment>, NsTreatmentsError> {
        if identifier.is_empty() {
            return Ok(None);
        }
        let mut tx = self.pool.begin().await?;
        let Some((treatment_id, ns)) =
            sql::get_by_identifier(&mut tx, identifier, &ns_id_lookup_key(identifier)).await?
        else {
            tx.commit().await?;
            return Ok(None);
        };
        let cores = core::get_many(&mut tx, &[treatment_id]).await?;
        let core = cores
            .into_iter()
            .find(|row| row.id == treatment_id)
            .ok_or(NsTreatmentsError::MissingNsRow)?;
        tx.commit().await?;
        Ok(Some(NsTreatment { core, ns }))
    }

    /// v1-treatments-050/052. Permanent `deleteMany`. Empty id → `Ok(0)`. Unknown → `Ok(0)`.
    /// UUID: every row whose `identifier` or `ns_id_match` equals the path. Otherwise `ns_id_match` of
    /// `ns_id_lookup_key(id)` (at most one row). No read-only check. Includes already soft-deleted.
    /// No clock tick.
    pub(crate) async fn delete_v1_by_id(
        &self,
        ctx: AuditContext,
        id: &str,
    ) -> Result<u64, NsTreatmentsError> {
        if id.is_empty() {
            return Ok(0);
        }
        let at = self.clock.now();
        let mut tx = WriteTx::begin(&self.pool, self.feed.clone(), ctx, at).await?;
        let ids = if is_uuid(id) {
            let ids = sql::v1_delete_uuid_ids(&mut tx, id).await?;
            if ids.len() > MAX_WRITE_TREATMENTS {
                return Err(NsTreatmentsError::Core(TreatmentsError::TooMany));
            }
            ids
        } else {
            match sql::v1_delete_match(&mut tx, &ns_id_lookup_key(id)).await? {
                Some(treatment_id) => vec![treatment_id],
                None => {
                    tx.commit().await?;
                    return Ok(0);
                }
            }
        };
        if ids.is_empty() {
            tx.commit().await?;
            return Ok(0);
        }
        let n = core::delete(&mut tx, &ids).await?;
        let n = expect_all(n, ids.len())?;
        tx.commit().await?;
        Ok(n)
    }

    /// v3-doc-060/061/070. Empty identifier → `NotFound`. Winner none → `NotFound`.
    /// Winner read-only → `ReadOnly` (no tick, no write). every-form rows empty → `NotFound`.
    /// Soft-deletes every-form ids after sorting by `treatment_id`. `modified_by` is written on those
    /// ns rows when `Some`; `None` leaves the stored value (v3-common-055).
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "first used by the v3 treatments routes (#149)")
    )]
    pub(crate) async fn soft_delete(
        &self,
        ctx: AuditContext,
        identifier: &str,
        modified_by: Option<&BoundedText<256>>,
    ) -> Result<V3Delete, NsTreatmentsError> {
        if identifier.is_empty() {
            return Ok(V3Delete::NotFound);
        }
        let at = self.clock.now();
        let mut tx = WriteTx::begin(&self.pool, self.feed.clone(), ctx, at).await?;
        let ids = match v3_delete_prep(&mut tx, identifier).await? {
            V3Prep::Early(outcome) => {
                tx.commit().await?;
                return Ok(outcome);
            }
            V3Prep::Ids(ids) => ids,
        };
        let stamps = core::soft_delete(&mut tx, at, &self.warner, &ids).await?;
        if let Some(name) = modified_by {
            let affected = sql::update_modified_by(&mut tx, name.as_str(), &ids).await?;
            expect_all(affected, ids.len())?;
        }
        let n = u64::try_from(stamps.len()).map_err(|_| NsTreatmentsError::Internal)?;
        tx.commit().await?;
        Ok(V3Delete::Deleted(n))
    }

    /// v3-doc-060/062/070. Same lookup as `soft_delete`. Permanent: `core::delete`. `modified_by` is
    /// not written. No clock tick.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "first used by the v3 treatments routes (#149)")
    )]
    pub(crate) async fn delete_permanently(
        &self,
        ctx: AuditContext,
        identifier: &str,
    ) -> Result<V3Delete, NsTreatmentsError> {
        if identifier.is_empty() {
            return Ok(V3Delete::NotFound);
        }
        let at = self.clock.now();
        let mut tx = WriteTx::begin(&self.pool, self.feed.clone(), ctx, at).await?;
        let ids = match v3_delete_prep(&mut tx, identifier).await? {
            V3Prep::Early(outcome) => {
                tx.commit().await?;
                return Ok(outcome);
            }
            V3Prep::Ids(ids) => ids,
        };
        let n = core::delete(&mut tx, &ids).await?;
        let n = expect_all(n, ids.len())?;
        tx.commit().await?;
        Ok(V3Delete::Deleted(n))
    }

    /// One SELECT, `limit` ≤ [`t1scout_core::query::MAX_LIMIT`].
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "first used by the v3 treatments routes (#149)")
    )]
    pub(crate) async fn search(
        &self,
        q: &Query<TreatmentField>,
    ) -> Result<Vec<NsTreatmentHit>, NsTreatmentsError> {
        let mut conn = self.pool.acquire().await?;
        let rows = search::<NsTreatmentsExt>(&mut conn, q, DEFAULT_STATEMENT_BUDGET).await?;
        drop(conn);
        Ok(rows.into_iter().map(NsTreatmentHit::from_row).collect())
    }

    /// Keyset page for large v1 reads, one statement under `budget` (the request's remaining read time, at most
    /// [`DEFAULT_STATEMENT_BUDGET`]). The connection is released before the page is returned.
    pub(crate) async fn search_page(
        &self,
        q: &PageQuery<TreatmentField>,
        after: Option<&t1scout_core::query::Cursor>,
        budget: std::time::Duration,
    ) -> Result<Page<NsTreatmentHit>, NsTreatmentsError> {
        let mut conn = self.pool.acquire().await?;
        let page = search_page::<NsTreatmentsExt>(&mut conn, q, after, budget).await?;
        drop(conn);
        Ok(Page {
            rows: page
                .rows
                .into_iter()
                .map(NsTreatmentHit::from_row)
                .collect(),
            next: page.next,
        })
    }

    /// Counts rows matching `filter` under `visibility`.
    /// Production caller: `GET /api/v1/count/treatments/where` (v1-entries-080), same filter
    /// and date window as a list.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "first used by GET /api/v1/count/treatments/where")
    )]
    pub(crate) async fn count(
        &self,
        filter: &Filter<TreatmentField>,
        visibility: Visibility,
    ) -> Result<u64, NsTreatmentsError> {
        let mut conn = self.pool.acquire().await?;
        let n = count::<NsTreatmentsExt>(&mut conn, filter, visibility, DEFAULT_STATEMENT_BUDGET)
            .await?;
        drop(conn);
        Ok(n)
    }

    /// v1-treatments-051 / v1-query-091. Calls [`delete_by_filter`] with [`MAX_DELETE_ROWS`].
    /// Each chunk is its own [`WriteTx`]. Soft-deleted rows match. `ns_treatments` cascade.
    /// Returns the total deleted count.
    pub(crate) async fn delete_by_filter(
        &self,
        ctx: AuditContext,
        filter: &Filter<TreatmentField>,
    ) -> Result<u64, NsTreatmentsError> {
        let at = self.clock.now();
        delete_by_filter::<NsTreatmentsExt>(
            &self.pool,
            self.feed.clone(),
            ctx,
            at,
            filter,
            MAX_DELETE_ROWS,
        )
        .await
        .map_err(Into::into)
    }

    /// v3-history-002…006. Includes soft-deleted. `exclusive`: path form `>`; header form `>=`.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "first used by the v3 treatments routes (#149)")
    )]
    pub(crate) async fn history(
        &self,
        since: EpochMillis,
        exclusive: bool,
        limit: u32,
    ) -> Result<Vec<NsTreatmentHit>, NsTreatmentsError> {
        let q = history_query(
            Field::Core(TreatmentColumn::ModifiedAt),
            since,
            exclusive,
            limit,
        )
        .map_err(QueryError::from)?;
        self.search(&q).await
    }
}

async fn core_row(conn: &mut SqliteConnection, id: CoreId) -> Result<Treatment, NsTreatmentsError> {
    let mut rows = core::get_many(conn, &[id]).await?;
    rows.pop().ok_or(NsTreatmentsError::Internal)
}

/// v3-doc-004 (a)(b)(c). Identifying lookup for (a)+(b). `fallback` is `Some((instant, event_type))`
/// only when both env flags are on and `eventType` is a non-empty string (upstream truthiness,
/// `utils.js:194-203`). The instant is the normalised `date` per v3-common-060. Non-string or empty
/// `eventType` → `None`. A re-post without `eventType` never falls back.
///
/// If (a) hit, that identifying winner is the dedup target. If (a) missed, (b) and (c) are compared
/// (`id_kind ASC`, `ns_id DESC`); (c) is not skipped when (b) hit. Fallback compares `created_at` as
/// an instant (KD-79) and `eventType` as exact, case-sensitive text. "No identifier field" is
/// `identifier IS NULL` only: a stored `""` is never a (b) or (c) target. Empty identifier →
/// `Ok(None)` with no SQL. The function never writes.
///
/// Caller holds `BEGIN IMMEDIATE` / [`WriteTx`].
/// Cost: at most 4 SELECTs per request (2 when (a) hits), constant: 1 identifying SELECT; if (a)
/// miss and fallback on: +1 `find_keys` + 1 ns-by-PK; then 1 `get_many` if a winner. The whole
/// `extra` is never read under the lock.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v3 create route (#149)")
)]
pub(crate) async fn find_dedup_target(
    conn: &mut SqliteConnection,
    posted_identifier: &str,
    fallback: Option<(DocInstant, &str)>,
) -> Result<Option<IdentifyingTreatment>, NsTreatmentsError> {
    if posted_identifier.is_empty() {
        return Ok(None);
    }
    let key = ns_id_lookup_key(posted_identifier);
    let identifying = sql::identifying_lookup(conn, posted_identifier, key.as_ref()).await?;
    match identifying {
        Some(hit) if hit.identifier.as_deref() == Some(posted_identifier) => {
            let core = core_row(conn, hit.treatment_id).await?;
            Ok(Some(IdentifyingTreatment { core, ns: hit }))
        }
        identifying => {
            let mut candidates = Vec::new();
            if let Some(hit) = identifying {
                candidates.push(hit);
            }
            if let Some((occurred_at, event_type)) = fallback {
                let hits = core::find_keys(
                    conn,
                    &[TreatmentKey {
                        occurred_at,
                        event_type: Some(event_type),
                    }],
                )
                .await?;
                let ids: Vec<CoreId> = hits.into_iter().map(|hit| hit.id).collect();
                candidates.extend(sql::fallback_ns(conn, &ids).await?);
            }
            let Some(hit) = plan::winner(candidates) else {
                return Ok(None);
            };
            let core = core_row(conn, hit.treatment_id).await?;
            Ok(Some(IdentifyingTreatment { core, ns: hit }))
        }
    }
}

/// Shared count check for the three write paths. A mismatch is `Core(Missing)` so the caller rolls back.
fn expect_all(n: u64, len: usize) -> Result<u64, NsTreatmentsError> {
    let expected = u64::try_from(len).map_err(|_| NsTreatmentsError::Internal)?;
    if n != expected {
        return Err(NsTreatmentsError::Core(TreatmentsError::Missing));
    }
    Ok(n)
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v3 treatments routes (#149)")
)]
enum V3Prep {
    Early(V3Delete),
    Ids(Vec<CoreId>),
}

/// Shared v3 DELETE step: lookup, cap, winner, read-only, every-form ids sorted. The caller opened
/// `BEGIN IMMEDIATE`. Does not take a `permanent` flag.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v3 treatments routes (#149)")
)]
async fn v3_delete_prep(
    conn: &mut sqlx::SqliteConnection,
    identifier: &str,
) -> Result<V3Prep, NsTreatmentsError> {
    let rows = sql::delete_lookup(conn, identifier, &ns_id_lookup_key(identifier)).await?;
    if rows.len() > MAX_WRITE_TREATMENTS {
        return Err(NsTreatmentsError::Core(TreatmentsError::TooMany));
    }
    let Some(winner) = rows.first() else {
        return Ok(V3Prep::Early(V3Delete::NotFound));
    };
    if winner.read_only_flag() {
        return Ok(V3Prep::Early(V3Delete::ReadOnly));
    }
    let mut ids: Vec<CoreId> = rows
        .iter()
        .filter(|row| row.every_form)
        .map(|row| row.treatment_id)
        .collect();
    if ids.is_empty() {
        return Ok(V3Prep::Early(V3Delete::NotFound));
    }
    ids.sort_unstable();
    Ok(V3Prep::Ids(ids))
}

#[cfg(test)]
mod dedup_tests;
#[cfg(test)]
mod query_seed;
#[cfg(test)]
mod query_tests;
#[cfg(test)]
mod render_tests;
#[cfg(test)]
mod tests;
