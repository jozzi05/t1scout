//! Nightscout treatments store: v1 writes with rules 1/2/P/3/4 (v1-treatments-027) and reads by `_id`.
//!
//! The store runs SQL only on `ns_treatments` and reaches `treatments` through `t1scout_core::treatments`. A write
//! is one `BEGIN IMMEDIATE` transaction holding the lookups, the clock tick, the core rows and the ns rows: all or
//! nothing.

mod doc;
mod plan;
mod sql;

use std::collections::HashSet;
use std::sync::Arc;

use sqlx::SqlitePool;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::id::IdSource;
use t1scout_core::treatments::{self as core, MAX_WRITE_TREATMENTS, TreatmentKey, TreatmentsError};

pub(crate) use doc::{NsTreatment, V1TreatmentDoc, WrittenTreatment};
use plan::{distinct_fallback_keys, distinct_rule1_identifiers, distinct_rule2_ids, plan_v1};

use crate::ids::{NsIdSource, is_uuid};

/// Errors of the treatments store. Every variant is a 500. Logged at `error` with the variant name only, never
/// values, ids or health data.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NsTreatmentsError {
    #[error(transparent)]
    Core(#[from] TreatmentsError),
    /// A CHECK or unique error here is a bug: every CHECK is enforced in Rust first.
    #[error("treatments storage failed")]
    Db(#[source] sqlx::Error),
    #[error("an ns treatments row to replace or read is missing")]
    MissingNsRow,
    /// Unreachable planner or result-mapping invariant. Logged as this variant, not as a missing row.
    #[error("treatments write invariant failed")]
    Internal,
    #[error("write planning failed")]
    Plan(#[source] tokio::task::JoinError),
}

impl From<sqlx::Error> for NsTreatmentsError {
    fn from(err: sqlx::Error) -> Self {
        Self::Db(err)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct TreatmentsStore {
    pool: SqlitePool,
    clock: Clock,
    warner: Arc<DriftWarner>,
    ids: IdSource,
    ns_ids: NsIdSource,
}

impl TreatmentsStore {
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

    /// v1 POST and PUT storage: one `BEGIN IMMEDIATE`, all or nothing. Empty → `Ok(vec![])` with no BEGIN.
    /// `docs.len() > MAX_WRITE_TREATMENTS` → `Core(TooMany)` before BEGIN.
    pub(crate) async fn write_v1(
        &self,
        docs: Vec<V1TreatmentDoc>,
    ) -> Result<Vec<WrittenTreatment>, NsTreatmentsError> {
        if docs.is_empty() {
            return Ok(Vec::new());
        }
        if docs.len() > MAX_WRITE_TREATMENTS {
            return Err(NsTreatmentsError::Core(TreatmentsError::TooMany));
        }
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;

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

        let written = core::write(&mut tx, self.clock.now(), &self.warner, &plan.core).await?;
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
}

#[cfg(test)]
mod tests;
