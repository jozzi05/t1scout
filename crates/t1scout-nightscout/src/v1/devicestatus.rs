//! v1 device-status endpoints behind one facade: GET `/api/v1/devicestatus` (v1-devicestatus-001…007) and DELETE
//! `/api/v1/devicestatus` and `/api/v1/devicestatus/{id}` (040…042). The binary checks the caller and hands over the
//! raw query; storage, the renderer and the query collection stay private to this crate (ADR 0006 §1).
//!
//! Every DELETE is one filtered delete ([`plan_delete`]): chunks of 5 000 rows, one audit row per chunk, none when
//! nothing matched.
//!
//! A read is newest `created_at` first unless `sort[created_at]` asks for ascending, in the 4-day window unless `find`
//! constrains `created_at` or `_id`, 10 rows unless `count` says otherwise. It always answers JSON (v1-query-011),
//! without `Last-Modified` or 304 (v1-devicestatus-007), so an ascending read streams like a descending one and is not
//! capped. Pages are [`PAGE_ROWS`] rows, smaller than the other collections': one stored document may hold up to
//! 512 KiB (KD-45). Each page is rendered off the async workers. The database is always read: there is no in-memory
//! shortcut (v1-devicestatus-002).

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::SqlitePool;
use t1scout_core::audit::AuditContext;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::devicestatus::DeviceStatusError;
use t1scout_core::id::IdSource;
use t1scout_core::query::{Cursor, Dir, Filter, Page, PageQuery, QueryError, SortKey, Visibility};
use t1scout_core::time::EpochMillis;
use tokio::time::Instant;

use super::failure::{engine_refusal, log_storage_failure, sqlite_code, storage_failure};
use super::profile::HEX_ID_DESCRIPTION;
use super::stream::{
    JsonArray, KeysetSource, PageError, PageWriter, Pages, READ_DEADLINE, budget, stream_body,
};
use super::{V1Error, V1Payload, query_refused};
use crate::devicestatus::query::{
    DEVICESTATUS, DevicestatusField, NsDevicestatusHit, V1_DEFAULT_SORT,
};
use crate::devicestatus::render::from_stored;
use crate::devicestatus::{DevicestatusStore, NsDevicestatusError};
use crate::ids::{NsIdSource, parse_object_id};
use crate::v1_query::{
    COUNT_CLAMP, Count, Deprecation, Method, ParseError, RawNode, V1Params, build_find,
    resolve_count, resolve_sort,
};

/// v1-devicestatus-001.
const DEFAULT_COUNT: u32 = 10;

/// Rows per page: 100 bounds one page to about 50 MB of stored JSON (more while parsed and written out) even when
/// every `original` is at its 512 KiB cap.
const PAGE_ROWS: u32 = 100;

/// Storage-failure log message of a read.
const READ_FAILED: &str = "v1 devicestatus read failed";

/// Storage-failure log message of a delete.
const DELETE_FAILED: &str = "v1 devicestatus delete failed";

/// The v1 device-status endpoints. Cheap to clone; built once at start-up with the store's change feed.
#[derive(Debug, Clone)]
pub struct V1Devicestatus {
    store: DevicestatusStore,
    clock: Clock,
}

/// The rows a read answers: the page query (its `limit` is set per page) and how many rows in total.
#[derive(Debug)]
pub(crate) struct Selection {
    pub(crate) query: PageQuery<DevicestatusField>,
    pub(crate) rows: u32,
}

impl V1Devicestatus {
    /// Production facade: system clock and ids, the store's change feed and the process's drift warner.
    pub fn new(pool: SqlitePool, feed: ChangeFeed, drift: Arc<DriftWarner>) -> Self {
        Self {
            store: DevicestatusStore::new(
                pool,
                Clock::System,
                drift,
                IdSource::System,
                NsIdSource::System,
                feed,
            ),
            clock: Clock::System,
        }
    }

    /// Tests: the store's fixed clock and sequence ids, and the same clock for `now`.
    #[cfg(test)]
    pub(crate) fn with_store(store: DevicestatusStore, clock: Clock) -> Self {
        Self { store, clock }
    }

    /// GET `/api/v1/devicestatus`. `raw_query` is the query string without `?`. The first page is read before the
    /// answer starts (its failure is a 500, [`read_failure`]); the rest is streamed.
    pub async fn list(&self, raw_query: &str) -> Result<V1Payload, V1Error> {
        let started = Instant::now();
        let deadline = started + READ_DEADLINE;
        let (raw, now) = (raw_query.to_owned(), self.clock.now());
        let (selection, deprecation) = tokio::task::spawn_blocking(move || plan_read(&raw, now))
            .await
            .map_err(|_| read_failed("Join", None))?
            .map_err(query_refused)?;
        let mut query = selection.query;
        query.limit = selection.rows.min(PAGE_ROWS);
        let page = self
            .store
            .search_page(&query, None, budget(deadline))
            .await
            .map_err(read_failure)?;
        let docs = render_page(page.rows)
            .await
            .map_err(|_| read_failed("Join", None))?;
        let rows_left = selection
            .rows
            .saturating_sub(u32::try_from(docs.len()).unwrap_or(u32::MAX));
        let mut writer = JsonArray;
        let body = match page.next.filter(|_| rows_left > 0) {
            None => Body::from(writer.page(&docs, true, true)),
            Some(cursor) => {
                let first = writer.page(&docs, true, false);
                let rest = Pages {
                    source: Source {
                        store: self.store.clone(),
                    },
                    writer,
                    query,
                    cursor,
                    rows_left,
                    deadline,
                    started,
                    sent: docs.len(),
                };
                stream_body(first, rest)
            }
        };
        Ok(V1Payload::json_stream(body).with_count_deprecation(deprecation))
    }

    /// DELETE `/api/v1/devicestatus?find…` (v1-devicestatus-041, 042): everything `find` matches, in the 4-day window
    /// unless `find` constrains `created_at` or `_id`, soft-deleted rows included (v1-query-091);
    /// `{"acknowledged":true,"deletedCount":N,"n":N}`. A bad `count` answers 400, a valid one does not limit it.
    pub async fn delete(&self, ctx: AuditContext, raw_query: &str) -> Result<V1Payload, V1Error> {
        self.delete_where(ctx, raw_query, None).await
    }

    /// DELETE `/api/v1/devicestatus/{id}` (v1-devicestatus-040, 041): `*` is [`Self::delete`]; a 24-hex `id` (either
    /// case) becomes `find[_id]`, ANDed with the other `find` keys, as Nightscout does. Any other `id` answers 400
    /// `Invalid _id format` before the query is read (KD-57: the id is not echoed).
    pub async fn delete_id(
        &self,
        ctx: AuditContext,
        id: &str,
        raw_query: &str,
    ) -> Result<V1Payload, V1Error> {
        if id != "*" && parse_object_id(id).is_none() {
            tracing::warn!(variant = "InvalidId", "v1 query refused");
            return Err(V1Error::Status {
                status: StatusCode::BAD_REQUEST,
                message: "Invalid _id format",
                description: Some(HEX_ID_DESCRIPTION),
            });
        }
        self.delete_where(ctx, raw_query, Some(id)).await
    }

    /// [`plan_delete`] off the async workers, then one chunked delete (one audit row per chunk, none for 0 rows).
    async fn delete_where(
        &self,
        ctx: AuditContext,
        raw_query: &str,
        id: Option<&str>,
    ) -> Result<V1Payload, V1Error> {
        let (raw, id, now) = (
            raw_query.to_owned(),
            id.map(str::to_owned),
            self.clock.now(),
        );
        let filter = tokio::task::spawn_blocking(move || plan_delete(&raw, id.as_deref(), now))
            .await
            .map_err(|_| storage_failure!(DELETE_FAILED, "Join"))?
            .map_err(query_refused)?;
        let n = self
            .store
            .delete_by_filter(ctx, &filter)
            .await
            .map_err(delete_failure)?;
        Ok(V1Payload::json(
            json!({"acknowledged": true, "deletedCount": n, "n": n}),
        ))
    }
}

/// `count` (a bad count wins), `sort[created_at]`, then `find` (window, allow-list, `_id` rewrite, visibility).
/// `build_find` compiles user regexes (budget charged in the parser): call this off the async workers.
pub(crate) fn plan_read(
    raw_query: &str,
    now: EpochMillis,
) -> Result<(Selection, Deprecation), ParseError> {
    let params = V1Params::decode(raw_query)?;
    let count = resolve_count(&params, Method::Read)?;
    let dir = resolve_sort(&params, "created_at")?;
    let (filter, visibility) = build_find(params.find()?, &DEVICESTATUS, Method::Read, now)?;
    let rows = match count.count {
        Count::Default => DEFAULT_COUNT,
        Count::Limit(n) => n,
        Count::Unlimited => COUNT_CLAMP,
    };
    let selection = Selection {
        query: page_query(filter, visibility, dir),
        rows,
    };
    Ok((selection, count.deprecation))
}

/// One filter for every DELETE (v1-devicestatus-041): `count` is validated only (a bad one wins); a 24-hex path id
/// is set as the top-level `_id`, replacing a sent `find[_id]`, and `*` drops a sent `find[_id]`, as Nightscout
/// does; then `build_find` (window unless `created_at` or `_id` is constrained, every visibility). The caller has
/// checked that `id` is `*` or 24-hex. Compiles user regexes: call this off the async workers.
pub(crate) fn plan_delete(
    raw_query: &str,
    id: Option<&str>,
    now: EpochMillis,
) -> Result<Filter<DevicestatusField>, ParseError> {
    let mut params = V1Params::decode(raw_query)?;
    resolve_count(&params, Method::Delete)?;
    match id {
        None => {}
        Some("*") => params.find_mut()?.remove_top("_id"),
        Some(id) => params
            .find_mut()?
            .set_top("_id", RawNode::Leaf(id.to_owned())),
    }
    let (filter, _visibility) = build_find(params.find()?, &DEVICESTATUS, Method::Delete, now)?;
    Ok(filter)
}

fn page_query(
    filter: Filter<DevicestatusField>,
    visibility: Visibility,
    dir: Dir,
) -> PageQuery<DevicestatusField> {
    PageQuery {
        filter,
        visibility,
        sort: vec![SortKey {
            dir,
            ..V1_DEFAULT_SORT
        }],
        limit: PAGE_ROWS,
        residual_leading_sort: false,
    }
}

/// The v1 documents of one page, rendered on the blocking pool (up to [`PAGE_ROWS`] `original` parses), inside the
/// request's span.
async fn render_page(hits: Vec<NsDevicestatusHit>) -> Result<Vec<Value>, tokio::task::JoinError> {
    let span = tracing::Span::current();
    tokio::task::spawn_blocking(move || {
        span.in_scope(|| {
            hits.iter()
                .map(|hit| from_stored(&hit.core, hit.ns.as_ref()))
                .collect()
        })
    })
    .await
}

/// The device-status pages after the first. A page is fetched and rendered in [`Source::page`], so its hits are the
/// finished documents.
struct Source {
    store: DevicestatusStore,
}

impl KeysetSource for Source {
    const COLLECTION: &'static str = "devicestatus";
    const PAGE_ROWS: u32 = PAGE_ROWS;
    type Field = DevicestatusField;
    type Hit = Value;

    async fn page(
        &self,
        query: &PageQuery<DevicestatusField>,
        after: Option<&Cursor>,
        budget: Duration,
    ) -> Result<Page<Value>, PageError> {
        let page = self.store.search_page(query, after, budget).await?;
        let rows = render_page(page.rows)
            .await
            .map_err(|_| PageError::failed("Join", None))?;
        Ok(Page {
            rows,
            next: page.next,
        })
    }

    fn render(&self, hits: Vec<Value>) -> Vec<Value> {
        hits
    }
}

/// GET before the first byte (D2): a query the engine refuses (bind, depth, list or regex caps) is a 400; our own
/// clamp (`Limit`, `DeleteRows`) and every storage failure answer 500 `Query Error`, logged once at `error` with the
/// variant name and the SQLite code.
fn read_failure(err: NsDevicestatusError) -> V1Error {
    let (variant, db) = variant(&err);
    match err {
        NsDevicestatusError::Core(DeviceStatusError::Query(QueryError::Invalid(invalid))) => {
            engine_refusal!(invalid, read_failed(variant, None))
        }
        _ => read_failed(variant, db.and_then(sqlite_code)),
    }
}

/// A delete chunk that failed was already logged at `error` by [`t1scout_core::query::delete_by_filter`]
/// (collection, variant, `deleted_so_far`), so only a `debug` line is added; every other error maps as a write error.
fn delete_failure(err: NsDevicestatusError) -> V1Error {
    match err {
        NsDevicestatusError::Core(DeviceStatusError::Query(
            QueryError::Timeout | QueryError::Db(_) | QueryError::Cursor,
        )) => {
            tracing::debug!("v1 devicestatus delete failed (logged by delete-by-filter)");
            V1Error::Mongo
        }
        other => other.into(),
    }
}

/// A delete error: a query the engine refuses is a 400 (our own clamp is a 500 bug); every other error
/// answers 500 `Mongo Error`, logged once at `error` with the variant name and the SQLite code.
impl From<NsDevicestatusError> for V1Error {
    fn from(err: NsDevicestatusError) -> Self {
        let (name, db) = variant(&err);
        match err {
            NsDevicestatusError::Core(DeviceStatusError::Query(QueryError::Invalid(invalid))) => {
                engine_refusal!(invalid, storage_failure!(DELETE_FAILED, name))
            }
            _ => storage_failure!(DELETE_FAILED, name, db.and_then(sqlite_code)),
        }
    }
}

/// 500 `{"status":500,"message":"Query Error","description":"storage error"}` (v1-devicestatus-006 answers 500 `[]`;
/// KD-93), after the one `error` line.
fn read_failed(variant: &'static str, code: Option<std::borrow::Cow<'_, str>>) -> V1Error {
    log_storage_failure!(READ_FAILED, variant, code);
    V1Error::Status {
        status: StatusCode::INTERNAL_SERVER_ERROR,
        message: "Query Error",
        description: Some("storage error"),
    }
}

/// The variant name of a store error for the logs, and its database error when it has one.
fn variant(err: &NsDevicestatusError) -> (&'static str, Option<&sqlx::Error>) {
    match err {
        NsDevicestatusError::Core(DeviceStatusError::Query(query)) => match query {
            QueryError::Timeout => ("Query(Timeout)", None),
            QueryError::Db(err) => ("Query(Db)", Some(err)),
            QueryError::Cursor => ("Query(Cursor)", None),
            QueryError::Invalid(_) => ("Query(Invalid)", None),
        },
        NsDevicestatusError::Core(DeviceStatusError::Db(err)) => ("Core(Db)", Some(err)),
        NsDevicestatusError::Core(DeviceStatusError::TooMany) => ("Core(TooMany)", None),
        NsDevicestatusError::Core(DeviceStatusError::Missing) => ("Core(Missing)", None),
        NsDevicestatusError::Core(DeviceStatusError::ClockExhausted) => {
            ("Core(ClockExhausted)", None)
        }
        NsDevicestatusError::Db(err) => ("Db", Some(err)),
        NsDevicestatusError::MissingNsRow => ("MissingNsRow", None),
        NsDevicestatusError::Internal => ("Internal", None),
    }
}

/// A read error after the first page: the variant name as [`read_failure`] logs it, the SQLite code of a database
/// error.
impl From<NsDevicestatusError> for PageError {
    fn from(err: NsDevicestatusError) -> Self {
        match err {
            NsDevicestatusError::Core(DeviceStatusError::Query(QueryError::Timeout)) => {
                Self::Timeout
            }
            other => {
                let (name, db) = variant(&other);
                Self::failed(name, db)
            }
        }
    }
}

#[cfg(test)]
#[path = "devicestatus_tests.rs"]
mod tests;
