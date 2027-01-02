//! Nightscout device-status store: v1 writes that skip a resent `_id`, reads by `_id`, allow-listed keyset pages,
//! delete-by-filter, and the v3 soft delete.
//!
//! The store runs SQL only on `ns_devicestatus` and reaches `devicestatus` through
//! `t1scout_core::devicestatus`. A write is one `WriteTx` (`BEGIN IMMEDIATE`) holding the lookup, the clock
//! tick, the core rows and the ns rows: all or nothing. Core writes record Create/Delete events on that
//! transaction; they publish after commit. Skip planning is O(n) hash work and runs inline. A page runs one
//! statement on an acquired connection; delete-by-filter commits chunks of at most
//! [`DevicestatusStore::delete_chunk_rows`] matching rows.

mod doc;
mod original;
pub(crate) mod query;
pub(crate) mod render;
mod sql;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v1 devicestatus routes")
)]
mod v1;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use sqlx::SqlitePool;
use t1scout_core::audit::AuditContext;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::db::{CommitError, WriteTx};
use t1scout_core::devicestatus::{
    self as core, DeviceStatusError, DeviceStatusWrite, MAX_WRITE_DEVICESTATUS,
};
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::query::{
    Cursor, Filter, MAX_DELETE_ROWS, Page, PageQuery, QueryError, delete_by_filter, search_page,
};

pub(crate) use doc::{NsDevicestatus, V1DevicestatusDoc, WrittenDevicestatus};
use query::{DevicestatusField, NsDevicestatusExt, NsDevicestatusHit};
#[cfg(test)]
pub(crate) use v1::{PrepareV1DevicestatusError, prepare_v1_devicestatus_post_sync};

use crate::doc::NsId;
use crate::ids::{NsIdSource, ns_id_lookup_key};

/// Errors of the device-status store. Every variant is a 500 except `Core(Query(Invalid))`, a later 400. Logged at
/// `error` with the variant name only (query `Invalid` at `warn`). A delete-by-filter chunk failure is logged once,
/// by [`t1scout_core::query::delete_by_filter`], with the collection, the variant and `deleted_so_far`.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NsDevicestatusError {
    #[error(transparent)]
    Core(#[from] DeviceStatusError),
    /// A CHECK or unique error here is a bug: every CHECK is enforced in Rust first.
    #[error("device-status storage failed")]
    Db(#[source] sqlx::Error),
    #[error("an ns device-status row to read is missing")]
    MissingNsRow,
    #[error("device-status write invariant failed")]
    Internal,
}

impl From<sqlx::Error> for NsDevicestatusError {
    fn from(err: sqlx::Error) -> Self {
        Self::Db(err)
    }
}

impl From<CommitError> for NsDevicestatusError {
    fn from(err: CommitError) -> Self {
        Self::Db(err.into_sqlx_error())
    }
}

impl From<QueryError> for NsDevicestatusError {
    fn from(err: QueryError) -> Self {
        Self::Core(DeviceStatusError::Query(err))
    }
}

#[derive(Debug, Clone)]
pub(crate) struct DevicestatusStore {
    pool: SqlitePool,
    clock: Clock,
    warner: Arc<DriftWarner>,
    ids: IdSource,
    ns_ids: NsIdSource,
    feed: ChangeFeed,
    /// Rows per delete-by-filter chunk. Production uses [`MAX_DELETE_ROWS`]; tests may set 2.
    pub(crate) delete_chunk_rows: u32,
}

struct PlannedInsert {
    id: CoreId,
    ns_id: NsId,
    doc_index: usize,
}

struct Slot {
    row: CoreId,
    ns_id: String,
    created: bool,
    insert_index: Option<usize>,
}

impl DevicestatusStore {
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
            delete_chunk_rows: MAX_DELETE_ROWS,
        }
    }

    /// v1 POST storage: one `WriteTx`, all or nothing. Empty → `Ok(vec![])` with no BEGIN.
    /// `docs.len() > MAX_WRITE_DEVICESTATUS` → `Core(TooMany)` before BEGIN.
    /// A stored or in-batch `_id` is skipped; the result still reports the stored id.
    pub(crate) async fn write_v1(
        &self,
        ctx: AuditContext,
        docs: Vec<V1DevicestatusDoc>,
    ) -> Result<Vec<WrittenDevicestatus>, NsDevicestatusError> {
        if docs.is_empty() {
            return Ok(Vec::new());
        }
        if docs.len() > MAX_WRITE_DEVICESTATUS {
            return Err(NsDevicestatusError::Core(DeviceStatusError::TooMany));
        }
        let at = self.clock.now();
        let mut tx = WriteTx::begin(&self.pool, self.feed.clone(), ctx, at).await?;

        let keys = distinct_lookup_keys(&docs);
        let hits = sql::lookup_ids(&mut tx, &keys).await?;
        let mut stored: HashMap<String, (CoreId, String)> = HashMap::new();
        for hit in hits {
            stored.insert(
                ns_id_lookup_key(&hit.ns_id).into_owned(),
                (hit.devicestatus_id, hit.ns_id),
            );
        }

        let mut inserts: Vec<PlannedInsert> = Vec::new();
        let mut slots: Vec<Slot> = Vec::with_capacity(docs.len());
        let mut planned: HashMap<String, (CoreId, String)> = HashMap::new();

        for (index, doc) in docs.iter().enumerate() {
            if let Some(oid) = doc.id {
                let ns_id = NsId::object(oid);
                let key = ns_id_lookup_key(ns_id.as_str()).into_owned();
                if let Some((row, stored_id)) = stored.get(&key).or_else(|| planned.get(&key)) {
                    slots.push(Slot {
                        row: *row,
                        ns_id: stored_id.clone(),
                        created: false,
                        insert_index: None,
                    });
                    continue;
                }
                let id = self.ids.next_id();
                planned.insert(key, (id, ns_id.as_str().to_owned()));
                slots.push(Slot {
                    row: id,
                    ns_id: ns_id.as_str().to_owned(),
                    created: true,
                    insert_index: Some(inserts.len()),
                });
                inserts.push(PlannedInsert {
                    id,
                    ns_id,
                    doc_index: index,
                });
            } else {
                let ns_id = NsId::object(self.ns_ids.next_object_id());
                let id = self.ids.next_id();
                slots.push(Slot {
                    row: id,
                    ns_id: ns_id.as_str().to_owned(),
                    created: true,
                    insert_index: Some(inserts.len()),
                });
                inserts.push(PlannedInsert {
                    id,
                    ns_id,
                    doc_index: index,
                });
            }
        }

        let writes: Vec<DeviceStatusWrite> = inserts
            .iter()
            .map(|insert| {
                let doc = docs
                    .get(insert.doc_index)
                    .ok_or(NsDevicestatusError::Internal)?;
                Ok(DeviceStatusWrite::Insert {
                    id: insert.id,
                    values: doc.values.clone(),
                    validity: doc.validity,
                })
            })
            .collect::<Result<_, NsDevicestatusError>>()?;

        let stamps = if writes.is_empty() {
            Vec::new()
        } else {
            core::write(&mut tx, at, &self.warner, &writes).await?
        };

        let ns_rows: Vec<(CoreId, NsId, &V1DevicestatusDoc)> = inserts
            .iter()
            .map(|insert| {
                let doc = docs
                    .get(insert.doc_index)
                    .ok_or(NsDevicestatusError::Internal)?;
                Ok((insert.id, insert.ns_id.clone(), doc))
            })
            .collect::<Result<_, NsDevicestatusError>>()?;
        sql::insert_rows(&mut tx, &ns_rows).await?;

        let results: Vec<WrittenDevicestatus> = docs
            .into_iter()
            .zip(slots)
            .map(|(doc, slot)| {
                let (modified_at, server_created_at) = match slot.insert_index {
                    Some(i) => {
                        let stamp = stamps
                            .get(i)
                            .copied()
                            .ok_or(NsDevicestatusError::Internal)?;
                        (Some(stamp), Some(stamp))
                    }
                    None => (None, None),
                };
                Ok(WrittenDevicestatus {
                    doc,
                    row: slot.row,
                    ns_id: slot.ns_id,
                    created: slot.created,
                    modified_at,
                    server_created_at,
                })
            })
            .collect::<Result<_, NsDevicestatusError>>()?;
        tx.commit().await?;
        Ok(results)
    }

    /// 24-hex either case. Soft-deleted rows included.
    pub(crate) async fn get_by_ns_id(
        &self,
        id: &str,
    ) -> Result<Option<NsDevicestatus>, NsDevicestatusError> {
        let mut tx = self.pool.begin().await?;
        let Some((core_id, ns)) = sql::get(&mut tx, id).await? else {
            tx.commit().await?;
            return Ok(None);
        };
        let cores = core::get_many(&mut tx, &[core_id]).await?;
        let core = cores
            .into_iter()
            .find(|row| row.id == core_id)
            .ok_or(NsDevicestatusError::MissingNsRow)?;
        tx.commit().await?;
        Ok(Some(NsDevicestatus { core, ns }))
    }

    /// Keyset page for v1 reads, one statement under `budget` (the request's remaining read time, at most
    /// [`t1scout_core::query::DEFAULT_STATEMENT_BUDGET`]). The connection is released before the page is returned,
    /// so none is held across client I/O.
    pub(crate) async fn search_page(
        &self,
        q: &PageQuery<DevicestatusField>,
        after: Option<&Cursor>,
        budget: std::time::Duration,
    ) -> Result<Page<NsDevicestatusHit>, NsDevicestatusError> {
        let mut conn = self.pool.acquire().await?;
        let page = search_page::<NsDevicestatusExt>(&mut conn, q, after, budget).await?;
        drop(conn);
        Ok(Page {
            rows: page
                .rows
                .into_iter()
                .map(NsDevicestatusHit::from_row)
                .collect(),
            next: page.next,
        })
    }

    /// v1 DELETE by `find` and by `/{id}` (v1-devicestatus-041/042): hard delete in chunks of
    /// [`Self::delete_chunk_rows`], each its own [`WriteTx`] with one audit row and one Delete event per removed row.
    /// Soft-deleted rows match (v1-query-091); child and ns rows cascade. Partial progress if a later chunk fails.
    /// Returns the total deleted count.
    pub(crate) async fn delete_by_filter(
        &self,
        ctx: AuditContext,
        filter: &Filter<DevicestatusField>,
    ) -> Result<u64, NsDevicestatusError> {
        let at = self.clock.now();
        delete_by_filter::<NsDevicestatusExt>(
            &self.pool,
            self.feed.clone(),
            ctx,
            at,
            filter,
            self.delete_chunk_rows,
        )
        .await
        .map_err(Into::into)
    }

    /// v3 path later; store method matches treatments. Empty → `Ok(vec![])` with no SQL.
    pub(crate) async fn soft_delete(
        &self,
        ctx: AuditContext,
        ids: &[CoreId],
    ) -> Result<Vec<t1scout_core::time::EpochMillis>, NsDevicestatusError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let at = self.clock.now();
        let mut tx = WriteTx::begin(&self.pool, self.feed.clone(), ctx, at).await?;
        let stamps = core::soft_delete(&mut tx, at, &self.warner, ids).await?;
        tx.commit().await?;
        Ok(stamps)
    }
}

fn distinct_lookup_keys(docs: &[V1DevicestatusDoc]) -> Vec<String> {
    let mut seen = HashSet::new();
    docs.iter()
        .filter_map(|doc| doc.id.map(|id| id.to_hex()))
        .filter(|key| seen.insert(key.clone()))
        .collect()
}

#[cfg(test)]
pub(crate) mod explain_tests;
#[cfg(test)]
mod query_tests;
#[cfg(test)]
mod tests;
