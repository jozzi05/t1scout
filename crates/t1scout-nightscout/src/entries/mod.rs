//! Nightscout entries store (#126): v1 writes with Nightscout's dedup (v1-entries-052…055), reads by `_id` or
//! identifier, v1/v3 deletes, and allow-listed search / count / delete-by-filter / history.
//!
//! The store runs SQL only on `ns_entries` and reaches `entries` through `t1scout_core::entries` (ADR 0006 §1). A
//! write is one `BEGIN IMMEDIATE` transaction holding the lookups, the `extra` merges, the clock tick, the core rows
//! and the ns rows: all or nothing (KD-17). Search, count and page run one statement on an acquired
//! connection. History runs one read transaction so a write between the first page and the equal-stamp
//! tail cannot split a run. Delete-by-filter commits chunks of at most [`EntriesStore::delete_chunk_rows`]
//! matching rows.

mod doc;
mod extra;
mod plan;
mod query;
mod sql;
mod v1;
mod v1_norm;

use std::collections::HashSet;
use std::sync::Arc;

use sqlx::SqlitePool;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::entries::{self as core, EntriesError, EntryColumn, MAX_WRITE_ENTRIES};
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::query::{
    DEFAULT_STATEMENT_BUDGET, Field, Filter, HISTORY_PAGE_CAP, MAX_DELETE_ROWS, Page, PageQuery,
    Query, QueryError, Visibility, count, delete_where, search, search_history, search_page,
    validate_delete,
};
use t1scout_core::text::BoundedText;
use t1scout_core::time::EpochMillis;

pub(crate) use doc::{NsEntry, V1EntryDoc, WrittenEntry};
use extra::{EXTRA_GROUP_BYTES, extra_groups, merge_group};
use plan::plan_v1;
pub(crate) use query::{
    EntryField, NsEntriesExt, NsEntryHit, hinted_count_filter, hinted_delete_filter,
    hinted_page_query, hinted_search_query, history_page_query,
};

use crate::doc::V3Delete;
use crate::ids::{NsIdSource, ns_id_lookup_key};
use crate::pipeline::extra::ExtraError;

/// Errors of the entries store.
///
/// Logging, done where the route converts this to HTTP: `Extra` and `MissingDate` at `warn` with the variant name and
/// `doc` only (an uploader stuck retrying a 400 must be visible to the operator); query `Invalid` at `warn` with the
/// variant only; every other variant at `error` with the variant name only. A delete-chunk failure also logs
/// `deleted_so_far` (count only). History overflow (`HistoryRunTooLong`) logs collection, run stamp and cap at
/// `error` in [`EntriesStore::history`]. The HTTP route must not log `HistoryRunTooLong` again: the store already
/// logged it with the stamp. Never values, ids or health data.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NsEntriesError {
    /// 400. The merged unknown fields of a row exceed a cap; `doc` is the last document folded into the row.
    #[error("document [{doc}]: {err}")]
    Extra { doc: usize, err: ExtraError },
    /// 400. An inserting document has neither `date` nor `dateString` (KD-20).
    #[error("document [{doc}]: required field date is missing")]
    MissingDate { doc: usize },
    /// 500. Checked or stored `extra` text failed to parse as a JSON object. A bug: only `Extra::check` output is stored.
    #[error("checked extra text failed to parse")]
    ExtraText,
    /// 500, decided by the planner before any write: v1 `Mongo Error` (v1-entries-056).
    #[error("an _id is already used")]
    DuplicateId,
    /// 500.
    #[error(transparent)]
    Core(#[from] EntriesError),
    /// 500. A constraint error here is a bug: every CHECK is enforced in Rust first.
    #[error("entries storage failed")]
    Db(#[source] sqlx::Error),
    /// 500.
    #[error("write planning failed")]
    Plan(#[source] tokio::task::JoinError),
    /// Invalid → later 400; Timeout / Db / Cursor / HistoryRunTooLong → later 500.
    #[error(transparent)]
    Query(#[from] QueryError),
}

impl From<sqlx::Error> for NsEntriesError {
    fn from(err: sqlx::Error) -> Self {
        Self::Db(err)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct EntriesStore {
    pool: SqlitePool,
    clock: Clock,
    warner: Arc<DriftWarner>,
    ids: IdSource,
    ns_ids: NsIdSource,
    /// Rows per delete-by-filter chunk. Production uses [`MAX_DELETE_ROWS`]; tests may set 2.
    pub(crate) delete_chunk_rows: u32,
    /// Documents in one history answer. Production uses [`HISTORY_PAGE_CAP`]; tests may set a
    /// small value. Must be at least the client `limit` (cap tests use `limit = 1`).
    pub(crate) history_cap: u32,
}

impl EntriesStore {
    pub(crate) fn new(
        pool: SqlitePool,
        clock: Clock,
        warner: Arc<DriftWarner>,
        ids: IdSource,
        ns_ids: NsIdSource,
    ) -> Self {
        Self {
            pool,
            clock,
            warner,
            ids,
            ns_ids,
            delete_chunk_rows: MAX_DELETE_ROWS,
            history_cap: HISTORY_PAGE_CAP,
        }
    }

    /// v1 POST storage (v1-entries-052…055): one result per document, in request order.
    ///
    /// Statements: BEGIN, key lookup (0 without typed documents), id lookup (0 without `_id`s), 2 per `extra` group
    /// (0 unless merged rows receive unknown fields), the clock tick, chunked core and ns writes, COMMIT. Stored
    /// values other than keys are never read: unsent columns keep their value in SQL.
    #[expect(
        clippy::indexing_slicing,
        reason = "extra_groups returns ranges within `merges`; debug_assert checks the group is in range"
    )]
    pub(crate) async fn write_v1(
        &self,
        docs: Vec<V1EntryDoc>,
    ) -> Result<Vec<WrittenEntry>, NsEntriesError> {
        if docs.is_empty() {
            return Ok(Vec::new());
        }
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;

        let mut seen = HashSet::new();
        let keys: Vec<(i64, &str)> = docs
            .iter()
            .filter_map(|d| Some((d.sys_time.get().get(), d.key_type()?)))
            .filter(|k| seen.insert(*k))
            .collect();
        let key_hits = sql::lookup_keys(&mut tx, &keys).await?;
        let ids: Vec<String> = docs
            .iter()
            .filter_map(|d| d.id.map(|id| id.to_hex()))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let id_hits = sql::lookup_ids(&mut tx, &ids).await?;

        let (core_ids, ns_ids) = (self.ids.clone(), self.ns_ids.clone());
        let (docs, plan) = tokio::task::spawn_blocking(move || {
            let plan = plan_v1(&docs, key_hits, id_hits, &core_ids, &ns_ids);
            (docs, plan)
        })
        .await
        .map_err(NsEntriesError::Plan)?;
        let mut plan = plan?;

        // Before the tick and the row writes, so a merged `extra` over a cap fails before anything else is written.
        let mut merges = std::mem::take(&mut plan.extra_merges);
        let mut docs = docs;
        for group in extra_groups(&merges, EXTRA_GROUP_BYTES) {
            debug_assert!(
                group.end <= merges.len(),
                "extra group is a range within merges"
            );
            let group_ids = merges[group.clone()].iter().map(|m| m.entry_id);
            let stored = sql::fetch_extra(&mut tx, group_ids).await?;
            let (back_docs, back_merges, merged) = tokio::task::spawn_blocking(move || {
                debug_assert!(
                    group.end <= merges.len(),
                    "extra group is a range within merges"
                );
                let merged = merge_group(&docs, &merges[group], stored);
                (docs, merges, merged)
            })
            .await
            .map_err(NsEntriesError::Plan)?;
            (docs, merges) = (back_docs, back_merges);
            // Fails with `Missing` (rolling back) unless every targeted row was updated.
            sql::update_extra(&mut tx, &merged?).await?;
        }

        let stamps = core::write(&mut tx, self.clock.now(), &self.warner, &plan.core).await?;
        sql::insert_rows(&mut tx, &plan.ns, &docs).await?;
        sql::patch_rows(&mut tx, &plan.ns).await?;

        let core_ids: Vec<_> = plan
            .core
            .iter()
            .map(|w| match w {
                core::EntryWrite::Insert { id, .. } | core::EntryWrite::Patch { id, .. } => *id,
            })
            .collect();
        let rows: Vec<_> = core_ids.into_iter().zip(plan.ns_ids).zip(stamps).collect();
        let written: Vec<WrittenEntry> = docs
            .into_iter()
            .zip(plan.slots)
            .map(|(doc, slot)| {
                let ((row, ns_id), stamp) = rows
                    .get(slot.row)
                    .cloned()
                    .ok_or(NsEntriesError::Core(EntriesError::Missing))?;
                Ok(WrittenEntry {
                    doc,
                    row,
                    ns_id,
                    created: slot.created,
                    modified_at: stamp,
                    server_created_at: slot.created.then_some(stamp),
                })
            })
            .collect::<Result<_, NsEntriesError>>()?;
        tx.commit().await?;
        Ok(written)
    }

    /// v1-entries-040: a 24-hex id in either case matches both id forms; soft-deleted rows are returned.
    pub(crate) async fn get_by_ns_id(&self, id: &str) -> Result<Option<NsEntry>, NsEntriesError> {
        let mut tx = self.pool.begin().await?;
        let Some((entry_id, ns)) = sql::get(&mut tx, &ns_id_lookup_key(id)).await? else {
            return Ok(None);
        };
        let core = core::get(&mut tx, entry_id).await?;
        tx.commit().await?;
        Ok(core.map(|core| NsEntry { core, ns }))
    }

    /// v3-common-051: identifier OR `ns_id_match`; Mongo identifier DESC (NULL last), ObjectId before string,
    /// larger `ns_id`. Soft-deleted rows **are returned** (v3-doc-031 needs 410 vs 404). Empty identifier →
    /// `Ok(None)` with no SQL.
    pub(crate) async fn get_by_identifier(
        &self,
        identifier: &str,
    ) -> Result<Option<NsEntry>, NsEntriesError> {
        if identifier.is_empty() {
            return Ok(None);
        }
        let mut tx = self.pool.begin().await?;
        let Some((entry_id, ns)) =
            sql::get_by_identifier(&mut tx, identifier, &ns_id_lookup_key(identifier)).await?
        else {
            return Ok(None);
        };
        let core = core::get(&mut tx, entry_id).await?;
        tx.commit().await?;
        Ok(core.map(|core| NsEntry { core, ns }))
    }

    /// v3-doc-060/061/062. One `BEGIN IMMEDIATE`: lookup winner + every form, then write.
    /// Empty identifier → `NotFound` with no SQL. Winner none → `NotFound`. Winner read-only → `ReadOnly`
    /// (no tick, no write). every_form rows empty → `NotFound` (the upstream `_id` / other-identifier 404).
    /// Soft: `core::soft_delete` after sorting every-form ids by `entry_id`, then `modified_by` on those ns
    /// rows when `Some`. Permanent: `core::delete` (`modified_by` ignored). More than `MAX_WRITE_ENTRIES`
    /// matches → `TooMany` before the tick.
    pub(crate) async fn delete_v3(
        &self,
        identifier: &str,
        permanent: bool,
        modified_by: Option<&BoundedText<256>>,
    ) -> Result<V3Delete, NsEntriesError> {
        if identifier.is_empty() {
            return Ok(V3Delete::NotFound);
        }
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let rows = sql::delete_lookup(&mut tx, identifier, &ns_id_lookup_key(identifier)).await?;
        if rows.len() > MAX_WRITE_ENTRIES {
            return Err(NsEntriesError::Core(EntriesError::TooMany));
        }
        let Some(winner) = rows.first() else {
            tx.commit().await?;
            return Ok(V3Delete::NotFound);
        };
        if winner.read_only_flag() {
            tx.commit().await?;
            return Ok(V3Delete::ReadOnly);
        }
        let mut ids: Vec<CoreId> = rows
            .iter()
            .filter(|row| row.every_form)
            .map(|row| row.entry_id)
            .collect();
        if ids.is_empty() {
            tx.commit().await?;
            return Ok(V3Delete::NotFound);
        }
        ids.sort_unstable();
        let n = if permanent {
            core::delete(&mut tx, &ids).await?
        } else {
            let stamps = core::soft_delete(&mut tx, self.clock.now(), &self.warner, &ids).await?;
            if let Some(name) = modified_by {
                sql::update_modified_by(&mut tx, name.as_str(), &ids).await?;
            }
            u64::try_from(stamps.len()).unwrap_or(u64::MAX)
        };
        tx.commit().await?;
        Ok(V3Delete::Deleted(n))
    }

    /// v1-entries-070. One `BEGIN IMMEDIATE`. Matches `ns_id_match` only (no identifier, no read-only check).
    /// Empty id → `Ok(0)` with no SQL. Unknown → `Ok(0)`. Includes already soft-deleted. Cascades.
    pub(crate) async fn delete_v1_by_id(&self, id: &str) -> Result<u64, NsEntriesError> {
        if id.is_empty() {
            return Ok(0);
        }
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let Some(entry_id) = sql::lookup_ns_id(&mut tx, &ns_id_lookup_key(id)).await? else {
            tx.commit().await?;
            return Ok(0);
        };
        let n = core::delete(&mut tx, &[entry_id]).await?;
        tx.commit().await?;
        Ok(n)
    }

    /// One SELECT, `limit` ≤ [`t1scout_core::query::MAX_LIMIT`]. Applies the kind hint first.
    pub(crate) async fn search(
        &self,
        q: &Query<EntryField>,
    ) -> Result<Vec<NsEntryHit>, NsEntriesError> {
        let q = hinted_search_query(q);
        let mut conn = self.pool.acquire().await?;
        let rows = search::<NsEntriesExt>(&mut conn, &q, DEFAULT_STATEMENT_BUDGET).await?;
        drop(conn);
        Ok(rows.into_iter().map(NsEntryHit::from_row).collect())
    }

    /// Keyset page for large v1 reads.
    pub(crate) async fn search_page(
        &self,
        q: &PageQuery<EntryField>,
        after: Option<&t1scout_core::query::Cursor>,
    ) -> Result<Page<NsEntryHit>, NsEntriesError> {
        let q = hinted_page_query(q);
        let mut conn = self.pool.acquire().await?;
        let page =
            search_page::<NsEntriesExt>(&mut conn, &q, after, DEFAULT_STATEMENT_BUDGET).await?;
        drop(conn);
        Ok(Page {
            rows: page.rows.into_iter().map(NsEntryHit::from_row).collect(),
            next: page.next,
        })
    }

    /// Counts rows matching `filter` under `visibility`, after the kind hint.
    pub(crate) async fn count(
        &self,
        filter: &Filter<EntryField>,
        visibility: Visibility,
    ) -> Result<u64, NsEntriesError> {
        let filter = hinted_count_filter(filter);
        let mut conn = self.pool.acquire().await?;
        let n =
            count::<NsEntriesExt>(&mut conn, &filter, visibility, DEFAULT_STATEMENT_BUDGET).await?;
        drop(conn);
        Ok(n)
    }

    /// v1-entries-071/072. Loops [`delete_where`] with [`Self::delete_chunk_rows`]. Each chunk is
    /// its own `BEGIN IMMEDIATE`; `ns_entries` cascade. Soft-deleted rows match. Partial progress
    /// if a later chunk fails. Returns the total deleted count.
    pub(crate) async fn delete_by_filter(
        &self,
        filter: &Filter<EntryField>,
    ) -> Result<u64, NsEntriesError> {
        let filter = hinted_delete_filter(filter, self.delete_chunk_rows);
        validate_delete(&filter, self.delete_chunk_rows).map_err(QueryError::from)?;
        let mut deleted_so_far = 0_u64;
        loop {
            match self.delete_one_chunk(&filter).await {
                Ok(n) => {
                    deleted_so_far = deleted_so_far.saturating_add(n);
                    if n < u64::from(self.delete_chunk_rows) {
                        return Ok(deleted_so_far);
                    }
                }
                Err(err) => {
                    tracing::error!(
                        variant = delete_failure_variant(&err),
                        deleted_so_far,
                        "entries delete-by-filter chunk failed"
                    );
                    return Err(err);
                }
            }
        }
    }

    async fn delete_one_chunk(&self, filter: &Filter<EntryField>) -> Result<u64, NsEntriesError> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let ids = match delete_where::<NsEntriesExt>(
            &mut tx,
            filter,
            self.delete_chunk_rows,
            DEFAULT_STATEMENT_BUDGET,
        )
        .await
        {
            Ok(ids) => ids,
            Err(err) => {
                drop(tx);
                return Err(err.into());
            }
        };
        // #161: one audit entry (collection entries, operation delete-by-filter, count = ids.len())
        let n = u64::try_from(ids.len()).unwrap_or(u64::MAX);
        tx.commit().await?;
        Ok(n)
    }

    /// v3-history-002…006, 012. Includes soft-deleted. `exclusive`: path form `>`; header form `>=`.
    /// A full page is extended through the last stamp's equal-`modified_at` run, up to
    /// [`Self::history_cap`]. Never returns a truncated run.
    pub(crate) async fn history(
        &self,
        since: EpochMillis,
        exclusive: bool,
        limit: u32,
    ) -> Result<Vec<NsEntryHit>, NsEntriesError> {
        debug_assert!(
            self.history_cap >= limit,
            "history cap must be at least the client limit"
        );
        let q = history_page_query(since, exclusive, limit).map_err(QueryError::from)?;
        let mut tx = self.pool.begin().await?;
        // History has no date/type terms, so `hinted_page_query` is a no-op; call `search_page`
        // (via `search_history`) directly.
        let rows = match search_history::<NsEntriesExt>(
            &mut tx,
            &q,
            Field::Core(EntryColumn::ModifiedAt),
            self.history_cap,
            DEFAULT_STATEMENT_BUDGET,
        )
        .await
        {
            Ok(rows) => rows,
            Err(err) => {
                drop(tx);
                if let QueryError::HistoryRunTooLong { stamp } = err {
                    tracing::error!(
                        collection = "entries",
                        stamp = stamp.get(),
                        cap = self.history_cap,
                        "history equal-stamp run is longer than the cap"
                    );
                }
                return Err(err.into());
            }
        };
        tx.commit().await?;
        Ok(rows.into_iter().map(NsEntryHit::from_row).collect())
    }
}

fn sqlite_busy(err: &sqlx::Error) -> bool {
    err.as_database_error()
        .and_then(sqlx::error::DatabaseError::code)
        .and_then(|code| code.parse::<i32>().ok())
        .is_some_and(|code| matches!(code & 0xff, 5 | 6))
}

fn delete_failure_variant(err: &NsEntriesError) -> &'static str {
    match err {
        NsEntriesError::Query(QueryError::Timeout) => "Timeout",
        NsEntriesError::Query(QueryError::Cursor) => "Cursor",
        NsEntriesError::Query(QueryError::HistoryRunTooLong { .. }) => "HistoryRunTooLong",
        NsEntriesError::Query(QueryError::Invalid(_)) => "Invalid",
        NsEntriesError::Query(QueryError::Db(db)) if sqlite_busy(db) => "Busy",
        NsEntriesError::Query(QueryError::Db(_)) => "Db",
        NsEntriesError::Db(db) if sqlite_busy(db) => "Busy",
        NsEntriesError::Db(_) => "Db",
        _ => "Other",
    }
}

#[cfg(test)]
mod query_seed;
#[cfg(test)]
mod query_tests;
#[cfg(test)]
mod tests;
