//! Nightscout entries store (#126): v1 writes with Nightscout's dedup (v1-entries-052…055) and reads by `_id`.
//!
//! The store runs SQL only on `ns_entries` and reaches `entries` through `t1scout_core::entries` (ADR 0006 §1). A
//! write is one `BEGIN IMMEDIATE` transaction holding the lookup, the clock tick, the core rows and the ns rows: all or
//! nothing (KD-17).

mod doc;
mod plan;
mod sql;

use std::collections::HashSet;

use sqlx::SqlitePool;
use t1scout_core::clock::Clock;
use t1scout_core::entries::{self as core, EntriesError};
use t1scout_core::id::IdSource;

pub(crate) use doc::{NsEntry, V1EntryDoc, WrittenEntry};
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
    /// 500, decided by the planner before any write. Merging unknown fields into a stored row lands in 126.1b-2.
    #[error("document [{doc}]: merging unknown fields into a stored entry is not supported yet")]
    ExtraMergeUnsupported { doc: usize },
    /// 500. Checked `extra` text failed to parse. A bug: the text was produced by `Extra::check`.
    #[error("checked extra text failed to parse")]
    ExtraText,
    /// 500.
    #[error(transparent)]
    Core(#[from] EntriesError),
    /// 500. A CHECK error here is a bug: every CHECK is enforced in Rust first.
    ///
    /// Until 126.1b-2 adds the `_id` path, an `_id` that is already stored also ends here (unique `ns_entries_ns_id`).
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
    ids: IdSource,
    ns_ids: NsIdSource,
}

impl EntriesStore {
    pub(crate) fn new(pool: SqlitePool, clock: Clock, ids: IdSource, ns_ids: NsIdSource) -> Self {
        Self {
            pool,
            clock,
            ids,
            ns_ids,
        }
    }

    /// v1 POST storage (v1-entries-052…055): one result per document, in request order.
    ///
    /// Statements: BEGIN, key lookup (0 without typed documents), the clock tick, chunked core and ns writes, COMMIT.
    /// Stored values other than keys are never read: unsent columns keep their value in SQL.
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

        let (core_ids, ns_ids) = (self.ids.clone(), self.ns_ids.clone());
        let (docs, plan) = tokio::task::spawn_blocking(move || {
            let plan = plan_v1(&docs, key_hits, &core_ids, &ns_ids);
            (docs, plan)
        })
        .await
        .map_err(NsEntriesError::Plan)?;
        let plan = plan?;

        let stamps = core::write(&mut tx, self.clock.now(), &plan.core).await?;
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
}

#[cfg(test)]
mod tests;
