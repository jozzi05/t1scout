//! Nightscout entries store (#126): v1 writes with Nightscout's dedup (v1-entries-052…055), reads by `_id` or
//! identifier, and v1/v3 deletes.
//!
//! The store runs SQL only on `ns_entries` and reaches `entries` through `t1scout_core::entries` (ADR 0006 §1). A
//! write is one `BEGIN IMMEDIATE` transaction holding the lookups, the `extra` merges, the clock tick, the core rows
//! and the ns rows: all or nothing (KD-17).

mod doc;
mod extra;
mod plan;
mod sql;
mod v1;
mod v1_norm;

use std::collections::HashSet;
use std::sync::Arc;

use sqlx::SqlitePool;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::entries::{self as core, EntriesError, MAX_WRITE_ENTRIES};
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::text::BoundedText;

pub(crate) use doc::{NsEntry, V1EntryDoc, WrittenEntry};
use extra::{EXTRA_GROUP_BYTES, extra_groups, merge_group};
use plan::plan_v1;

use crate::ids::{NsIdSource, ns_id_lookup_key};
use crate::pipeline::extra::ExtraError;

/// Errors of the entries store.
///
/// Logging, done where the route converts this to HTTP: `Extra` and `MissingDate` at `warn` with the variant name and
/// `doc` only (an uploader stuck retrying a 400 must be visible to the operator); every other variant at `error` with
/// the variant name only. Never values, ids or health data.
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
}

/// Outcome of a v3 DELETE. The route maps `NotFound` → 404, `ReadOnly` → 422, `Deleted(_)` → 200.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum V3Delete {
    NotFound,
    ReadOnly,
    Deleted(u64),
}

#[cfg(test)]
mod tests;
