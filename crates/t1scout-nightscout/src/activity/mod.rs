//! Nightscout activity store: v1 writes that replace by `_id`, v1 hard delete by `_id`, and keyset reads.
//!
//! The store runs SQL only on `ns_activity` and reaches `activity` through `t1scout_core::activity`. A write
//! is one [`WriteTx`] (`BEGIN IMMEDIATE`) holding the lookup, the clock tick, the core rows and the ns rows:
//! all or nothing. After a successful commit, `WriteTx` sends one change-feed message for that transaction.

mod doc;
mod plan;
pub(crate) mod query;
pub(crate) mod render;
mod sql;

use std::sync::Arc;

use sqlx::SqlitePool;
use t1scout_core::activity::{self as core, ActivityError, MAX_WRITE_ACTIVITY};
use t1scout_core::audit::AuditContext;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::db::{CommitError, WriteTx};
use t1scout_core::id::IdSource;
use t1scout_core::query::{Cursor, Page, PageQuery, QueryError, search_page};

pub(crate) use doc::{V1ActivityDoc, WrittenActivity};
use plan::{distinct_posted_ids, plan_v1};
use query::{NsActivityExt, NsActivityField, NsActivityHit};

use crate::ids::{NsIdSource, ns_id_lookup_key};

/// Errors of the activity store. Every variant is a 500 except `Query(Invalid)`, a later 400. Logged at `error` with a
/// fixed operation message and the variant name (`Query(Invalid)` at `warn`); `Db` and `Query(Db)` also log the SQLite
/// result code. Never values, ids or health data.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NsActivityError {
    #[error(transparent)]
    Core(#[from] ActivityError),
    /// A CHECK or unique error here is a bug: every CHECK is enforced in Rust first.
    #[error("activity storage failed")]
    Db(#[source] sqlx::Error),
    #[error("an ns activity row to replace is missing")]
    MissingNsRow,
    /// Unreachable planner or result-mapping invariant.
    #[error("activity write invariant failed")]
    Internal,
    /// Invalid → later 400; Timeout / Db / Cursor → later 500.
    #[error(transparent)]
    Query(#[from] QueryError),
}

impl From<sqlx::Error> for NsActivityError {
    fn from(err: sqlx::Error) -> Self {
        Self::Db(err)
    }
}

impl From<CommitError> for NsActivityError {
    fn from(err: CommitError) -> Self {
        Self::Db(err.into_sqlx_error())
    }
}

impl NsActivityError {
    fn log(&self, message: &'static str) {
        match self {
            Self::Core(_) => tracing::error!(variant = "Core", "{message}"),
            Self::Db(err) => {
                let code = err.as_database_error().and_then(|e| e.code());
                tracing::error!(variant = "Db", code = code.as_deref(), "{message}");
            }
            Self::MissingNsRow => tracing::error!(variant = "MissingNsRow", "{message}"),
            Self::Internal => tracing::error!(variant = "Internal", "{message}"),
            Self::Query(QueryError::Invalid(_)) => {
                tracing::warn!(variant = "Query(Invalid)", "{message}");
            }
            Self::Query(QueryError::Timeout) => {
                tracing::error!(variant = "Query(Timeout)", "{message}")
            }
            Self::Query(QueryError::Db(err)) => {
                let code = err.as_database_error().and_then(|e| e.code());
                tracing::error!(variant = "Query(Db)", code = code.as_deref(), "{message}");
            }
            Self::Query(QueryError::Cursor) => {
                tracing::error!(variant = "Query(Cursor)", "{message}")
            }
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ActivityStore {
    pool: SqlitePool,
    clock: Clock,
    warner: Arc<DriftWarner>,
    ids: IdSource,
    ns_ids: NsIdSource,
    feed: ChangeFeed,
}

impl ActivityStore {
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
    /// `docs.len() > MAX_WRITE_ACTIVITY` → `Core(TooMany)` before BEGIN. PUT is this method with one document.
    pub(crate) async fn write_v1(
        &self,
        ctx: AuditContext,
        docs: Vec<V1ActivityDoc>,
    ) -> Result<Vec<WrittenActivity>, NsActivityError> {
        match self.write_v1_inner(ctx, docs).await {
            Ok(written) => Ok(written),
            Err(err) => {
                err.log("activity write failed");
                Err(err)
            }
        }
    }

    async fn write_v1_inner(
        &self,
        ctx: AuditContext,
        docs: Vec<V1ActivityDoc>,
    ) -> Result<Vec<WrittenActivity>, NsActivityError> {
        if docs.is_empty() {
            return Ok(Vec::new());
        }
        if docs.len() > MAX_WRITE_ACTIVITY {
            return Err(NsActivityError::Core(ActivityError::TooMany));
        }
        let at = self.clock.now();
        let mut tx = WriteTx::begin(&self.pool, self.feed.clone(), ctx, at).await?;

        let keys = distinct_posted_ids(&docs);
        let hits = sql::lookup_ids(&mut tx, &keys).await?;
        let plan = plan_v1(&docs, hits, &self.ids, &self.ns_ids);

        core::write(&mut tx, at, &self.warner, &plan.core).await?;
        sql::insert_rows(&mut tx, &plan.core, &plan.ns, &docs).await?;
        sql::replace_rows(&mut tx, &plan.core, &plan.ns, &docs).await?;

        if plan.slots.len() != docs.len() {
            return Err(NsActivityError::Internal);
        }
        let results = plan
            .slots
            .into_iter()
            .map(|ns_id| WrittenActivity { ns_id })
            .collect();
        tx.commit().await?;
        Ok(results)
    }

    /// v1-activity-050/051. Permanent delete by `_id`. Empty id → `Ok(0)` with no SQL. Unknown → `Ok(0)`.
    /// Lookup uses `ns_id_lookup_key`. Includes already `isValid: false`. No clock tick.
    pub(crate) async fn delete_v1_by_id(
        &self,
        ctx: AuditContext,
        id: &str,
    ) -> Result<u64, NsActivityError> {
        match self.delete_v1_by_id_inner(ctx, id).await {
            Ok(n) => Ok(n),
            Err(err) => {
                err.log("activity delete failed");
                Err(err)
            }
        }
    }

    async fn delete_v1_by_id_inner(
        &self,
        ctx: AuditContext,
        id: &str,
    ) -> Result<u64, NsActivityError> {
        if id.is_empty() {
            return Ok(0);
        }
        let at = self.clock.now();
        let mut tx = WriteTx::begin(&self.pool, self.feed.clone(), ctx, at).await?;
        let Some(activity_id) = sql::lookup_activity_id(&mut tx, &ns_id_lookup_key(id)).await?
        else {
            tx.commit().await?;
            return Ok(0);
        };
        // The audit entry is the core's (#161).
        let n = core::delete(&mut tx, &[activity_id]).await?;
        if n != 1 {
            return Err(NsActivityError::Internal);
        }
        tx.commit().await?;
        Ok(1)
    }

    /// Keyset page for v1 reads, one statement under `budget` (the request's remaining read time, at most
    /// [`t1scout_core::query::DEFAULT_STATEMENT_BUDGET`]). The connection is released before the page is returned,
    /// so none is held across client I/O. Does not log: the caller logs each failure once.
    pub(crate) async fn search_page(
        &self,
        q: &PageQuery<NsActivityField>,
        after: Option<&Cursor>,
        budget: std::time::Duration,
    ) -> Result<Page<NsActivityHit>, NsActivityError> {
        let mut conn = self.pool.acquire().await?;
        let page = search_page::<NsActivityExt>(&mut conn, q, after, budget).await?;
        drop(conn);
        Ok(Page {
            rows: page.rows.into_iter().map(NsActivityHit::from_row).collect(),
            next: page.next,
        })
    }
}

#[cfg(test)]
mod explain_tests;
#[cfg(test)]
mod query_tests;
#[cfg(test)]
mod render_tests;
#[cfg(test)]
mod tests;
