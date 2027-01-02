//! v1 treatments endpoints behind one facade: GET `/api/v1/treatments` (v1-treatments-001…010), POST (020…035) and
//! PUT (040…042) `/api/v1/treatments`, DELETE `/api/v1/treatments` and `/api/v1/treatments/{id}` (050…052). The
//! binary checks the caller and hands over the audit context, the body, the raw query and the headers; storage, the
//! renderer and the query collection stay private to this crate (ADR 0006 §1).
//!
//! A list is read in keyset pages of [`MAX_LIMIT`] rows on `(created_at, id)` through the shared page stream
//! ([`super::stream`]: first page before the answer, the rest streamed, 30 s deadline), always as JSON whatever the
//! suffix or `Accept` (v1-query-011). Every read is a database read: there is no in-memory shortcut
//! (v1-treatments-004). `sort[created_at]` ascending answers the oldest rows oldest first, one page at most (KD-89).
//!
//! A DELETE validates `count` (v1-query-032) but never limits the delete with it, and matches soft-deleted rows
//! (v1-query-091). `/{id}` without a `find` deletes that id (24-hex, UUID or other) in one transaction; with a `find`
//! the id is set as `find[_id]` and ANDed with the other keys, as Nightscout does. `/*` and the collection path
//! delete everything `find` matches, within the default 4-day window (v1-treatments-051).

use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, StatusCode};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use t1scout_core::audit::AuditContext;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::id::IdSource;
use t1scout_core::query::{
    Cursor, Dir, Filter, MAX_LIMIT, Page, PageQuery, QueryError, SortKey, Visibility,
};
use t1scout_core::time::EpochMillis;
use t1scout_core::treatments::TreatmentsError;
use tokio::time::Instant;

use super::failure::{engine_refusal, log_storage_failure, sqlite_code, storage_failure};
use super::stream::{
    JsonArray, KeysetSource, PageError, PageWriter, Pages, READ_DEADLINE, budget, conditional,
    stream_body,
};
use super::{V1Error, V1Payload, pipeline_refused, query_refused};
use crate::ids::NsIdSource;
use crate::treatments::render::{from_stored, from_written};
use crate::treatments::{
    NsTreatmentHit, NsTreatmentsError, PrepareV1TreatmentsError, TREATMENTS, TreatmentField,
    TreatmentsStore, V1_DEFAULT_SORT, WrittenTreatment, prepare_v1_treatment_put,
    prepare_v1_treatments_post,
};
use crate::v1_query::{
    COUNT_CLAMP, Count, Deprecation, Method, ParseError, RawNode, V1Params, build_find,
    resolve_count, resolve_sort,
};

/// Storage-failure log message of a read.
const READ_FAILED: &str = "v1 treatments read failed";
/// Storage-failure log message of a delete.
const DELETE_FAILED: &str = "v1 treatments delete failed";
/// Storage-failure log message of a POST or PUT.
const WRITE_FAILED: &str = "v1 treatments write failed";

/// v1-treatments-001: 100 rows without a `find`, 1 000 with one.
const DEFAULT_COUNT: u32 = 100;
const DEFAULT_COUNT_WITH_FIND: u32 = 1_000;

/// The v1 treatments endpoints. Cheap to clone; built once at start-up with the store's change feed.
#[derive(Debug, Clone)]
pub struct V1Treatments {
    store: TreatmentsStore,
    clock: Clock,
}

/// The rows a read answers: the page query (its `limit` is set per page) and how many rows in total.
pub(crate) struct Selection {
    pub(crate) query: PageQuery<TreatmentField>,
    pub(crate) rows: u32,
}

/// What a DELETE removes: one id through the store's id path, or everything a filter matches.
#[derive(Debug, PartialEq)]
pub(crate) enum DeletePlan {
    ById(String),
    Filter(Filter<TreatmentField>),
}

impl V1Treatments {
    /// Production facade: system clock and ids, the store's change feed and the process's drift warner.
    pub fn new(pool: SqlitePool, feed: ChangeFeed, drift: Arc<DriftWarner>) -> Self {
        Self {
            store: TreatmentsStore::new(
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
    pub(crate) fn with_store(store: TreatmentsStore, clock: Clock) -> Self {
        Self { store, clock }
    }

    /// GET `/api/v1/treatments`. `raw_query` is the query string without `?`; `headers` gives `If-Modified-Since`.
    /// A refused query answers 400; a storage failure before the first byte answers 500 `Query Error`
    /// (v1-treatments-010), after it the body is aborted.
    pub async fn list(&self, raw_query: &str, headers: &HeaderMap) -> Result<V1Payload, V1Error> {
        let started = Instant::now();
        let deadline = started + READ_DEADLINE;
        let (raw, now) = (raw_query.to_owned(), self.clock.now());
        // `build_find` compiles user regexes (budget charged in the parser): off the async workers.
        let (selection, deprecation) = tokio::task::spawn_blocking(move || plan_read(&raw, now))
            .await
            .map_err(|_| query_error("Join", None))?
            .map_err(query_refused)?;
        let ascending = selection
            .query
            .sort
            .first()
            .is_some_and(|key| key.dir == Dir::Asc);
        let mut query = selection.query;
        query.limit = selection.rows.min(MAX_LIMIT);
        let page = self
            .store
            .search_page(&query, None, budget(deadline))
            .await
            .map_err(read_failure)?;
        // v1-treatments-009: the newest answered `created_at`, the first row descending and the last ascending.
        let newest = if ascending {
            page.rows.last()
        } else {
            page.rows.first()
        }
        .map(|hit| hit.core.values.occurred_at.get().get());
        let source = TreatmentsPages {
            store: self.store.clone(),
        };
        let docs = source.render(page.rows);
        let rows_left = selection
            .rows
            .saturating_sub(u32::try_from(docs.len()).unwrap_or(u32::MAX));
        let mut writer = JsonArray;
        // KD-89: an ascending read is one page, so its newest row is known before the first byte.
        let body = match page.next.filter(|_| !ascending && rows_left > 0) {
            None => Body::from(writer.page(&docs, true, true)),
            Some(cursor) => {
                let first = writer.page(&docs, true, false);
                let rest = Pages {
                    source,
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
        Ok(conditional(headers, newest, V1Payload::json_stream(body))
            .with_count_deprecation(deprecation))
    }

    /// POST `/api/v1/treatments` (v1-treatments-020…035): one object or an array, answered as a JSON array of the
    /// stored documents in request order, each preBolus companion right after its parent. An empty array answers
    /// `[]` with no transaction. `count` and `sort` are ignored (v1-query-033). The site has no display units yet,
    /// so a kept `glucose` without `units` answers 400 (KD-92).
    pub async fn post(&self, ctx: AuditContext, body: Bytes) -> Result<V1Payload, V1Error> {
        let docs = prepare_v1_treatments_post(body, self.clock.now(), None).await?;
        let written = self.store.write_v1(ctx, docs).await?;
        Ok(V1Payload::json(Value::Array(
            written.iter().map(from_written).collect(),
        )))
    }

    /// PUT `/api/v1/treatments` (v1-treatments-040…042): one object (an array answers 400, KD-74), never split
    /// (KD-72), replaced by `identifier` > `_id` > the fallback keys or inserted. Answered as one object.
    pub async fn put(&self, ctx: AuditContext, body: Bytes) -> Result<V1Payload, V1Error> {
        let doc = prepare_v1_treatment_put(body, self.clock.now(), None).await?;
        let written = self.store.write_v1(ctx, vec![doc]).await?;
        let [written] = <[WrittenTreatment; 1]>::try_from(written).map_err(|_| {
            // `write_v1` answers one result per document.
            storage_failure!(WRITE_FAILED, "Internal")
        })?;
        Ok(V1Payload::json(from_written(&written)))
    }

    /// DELETE `/api/v1/treatments?find…` (v1-treatments-051, 052): everything `find` matches.
    /// `{"acknowledged":true,"deletedCount":N,"n":N}`; `raw_query` is the query string without `?`.
    pub async fn delete(&self, ctx: AuditContext, raw_query: &str) -> Result<V1Payload, V1Error> {
        self.run_delete(ctx, raw_query, None).await
    }

    /// DELETE `/api/v1/treatments/{id}` (v1-treatments-050…052). `*` deletes what `find` matches, like the collection
    /// path; any other id is deleted by id, or ANDed with a `find` when the query has one. Same answer as [`Self::delete`].
    pub async fn delete_id(
        &self,
        ctx: AuditContext,
        id: &str,
        raw_query: &str,
    ) -> Result<V1Payload, V1Error> {
        self.run_delete(ctx, raw_query, Some(id.to_owned())).await
    }

    async fn run_delete(
        &self,
        ctx: AuditContext,
        raw_query: &str,
        id: Option<String>,
    ) -> Result<V1Payload, V1Error> {
        let (raw, now) = (raw_query.to_owned(), self.clock.now());
        // `build_find` compiles user regexes (budget charged in the parser): off the async workers.
        let plan = tokio::task::spawn_blocking(move || plan_delete(&raw, id.as_deref(), now))
            .await
            .map_err(|_| storage_failure!(DELETE_FAILED, "Join"))?
            .map_err(query_refused)?;
        let n = match plan {
            DeletePlan::ById(id) => self.store.delete_v1_by_id(ctx, &id).await,
            DeletePlan::Filter(filter) => self.store.delete_by_filter(ctx, &filter).await,
        }
        .map_err(delete_failure)?;
        Ok(V1Payload::json(
            json!({"acknowledged": true, "deletedCount": n, "n": n}),
        ))
    }
}

/// A DELETE's plan. `count` is validated only (v1-query-032: a bad one wins and answers 400). `id` is the path
/// segment (`None` on the collection path). Like Nightscout's `req.query.find._id = id`: an id without a `find` is
/// the id path; with one it replaces any sent `find[_id]` and is ANDed with the other keys, which lifts the default
/// window; `*` removes `find[_id]` instead. `build_find` compiles user regexes: call this off the async workers.
pub(crate) fn plan_delete(
    raw_query: &str,
    id: Option<&str>,
    now: EpochMillis,
) -> Result<DeletePlan, ParseError> {
    let mut params = V1Params::decode(raw_query)?;
    resolve_count(&params, Method::Delete)?;
    let find_present = params.find_present();
    let find = params.find_mut()?;
    match id {
        None => {}
        Some("*") => find.remove_top("_id"),
        Some(id) if !find_present => return Ok(DeletePlan::ById(id.to_owned())),
        Some(id) => find.set_top("_id", RawNode::Leaf(id.to_owned())),
    }
    let (filter, _visibility) = build_find(find, &TREATMENTS, Method::Delete, now)?;
    Ok(DeletePlan::Filter(filter))
}

/// `count` (a bad count wins), `sort[created_at]`, then `find`. `build_find` compiles user regexes (budget charged in
/// the parser): call this off the async workers.
pub(crate) fn plan_read(
    raw_query: &str,
    now: EpochMillis,
) -> Result<(Selection, Deprecation), ParseError> {
    let params = V1Params::decode(raw_query)?;
    let count = resolve_count(&params, Method::Read)?;
    let dir = resolve_sort(&params, "created_at")?;
    let (filter, visibility) = build_find(params.find()?, &TREATMENTS, Method::Read, now)?;
    let rows = match count.count {
        Count::Default if params.find_present() => DEFAULT_COUNT_WITH_FIND,
        Count::Default => DEFAULT_COUNT,
        Count::Limit(n) => n,
        Count::Unlimited => COUNT_CLAMP,
    };
    // KD-89: the 304 and `Last-Modified` need the newest answered row before the first byte, so an ascending read is
    // one page at most.
    let rows = if dir == Dir::Asc {
        rows.min(MAX_LIMIT)
    } else {
        rows
    };
    let selection = Selection {
        query: page_query(filter, visibility, dir),
        rows,
    };
    Ok((selection, count.deprecation))
}

fn page_query(
    filter: Filter<TreatmentField>,
    visibility: Visibility,
    dir: Dir,
) -> PageQuery<TreatmentField> {
    PageQuery {
        filter,
        visibility,
        sort: vec![SortKey {
            dir,
            ..V1_DEFAULT_SORT
        }],
        limit: MAX_LIMIT,
        residual_leading_sort: false,
    }
}

/// A read failure before the first byte. Engine caps the client hit (bind, depth, list, regex) answer 400; everything
/// else answers 500 `Query Error` (v1-treatments-010) with a fixed description, logged once at `error` with the variant
/// name and the SQLite result code. The facade's own clamp (`Limit`, `DeleteRows`) and the write-only variants can't
/// happen on a read: they are logged the same way, as a bug.
fn read_failure(err: NsTreatmentsError) -> V1Error {
    match err {
        NsTreatmentsError::Query(QueryError::Invalid(invalid)) => {
            engine_refusal!(invalid, query_error("Query(Invalid)", None))
        }
        other => query_error(variant(&other), db_error(&other).and_then(sqlite_code)),
    }
}

/// The variant name of a store error for the log lines (before and after the first byte). Exhaustive, so a new
/// variant is a compile error here.
fn variant(err: &NsTreatmentsError) -> &'static str {
    match err {
        NsTreatmentsError::Query(QueryError::Invalid(_)) => "Query(Invalid)",
        NsTreatmentsError::Query(QueryError::Timeout) => "Query(Timeout)",
        NsTreatmentsError::Query(QueryError::Db(_)) => "Query(Db)",
        NsTreatmentsError::Query(QueryError::Cursor) => "Query(Cursor)",
        NsTreatmentsError::Db(_) => "Db",
        NsTreatmentsError::Core(TreatmentsError::Db(_)) => "Core(Db)",
        NsTreatmentsError::Core(TreatmentsError::TooMany) => "Core(TooMany)",
        NsTreatmentsError::Core(TreatmentsError::Missing) => "Core(Missing)",
        NsTreatmentsError::Core(TreatmentsError::ClockExhausted) => "Core(ClockExhausted)",
        NsTreatmentsError::MissingNsRow => "MissingNsRow",
        NsTreatmentsError::Internal => "Internal",
        NsTreatmentsError::Plan(_) => "Plan",
    }
}

/// The database error behind a store error, for its SQLite result code. Exhaustive, so a new variant carrying a
/// database error can't lose its code quietly.
fn db_error(err: &NsTreatmentsError) -> Option<&sqlx::Error> {
    match err {
        NsTreatmentsError::Query(QueryError::Db(db))
        | NsTreatmentsError::Db(db)
        | NsTreatmentsError::Core(TreatmentsError::Db(db)) => Some(db),
        NsTreatmentsError::Query(
            QueryError::Invalid(_) | QueryError::Timeout | QueryError::Cursor,
        )
        | NsTreatmentsError::Core(
            TreatmentsError::TooMany | TreatmentsError::Missing | TreatmentsError::ClockExhausted,
        )
        | NsTreatmentsError::MissingNsRow
        | NsTreatmentsError::Internal
        | NsTreatmentsError::Plan(_) => None,
    }
}

/// A DELETE failure. A failed delete-by-filter chunk (`Query(Timeout | Db | Cursor)`) was already logged at `error` by
/// [`t1scout_core::query::delete_by_filter`] (collection, variant, `deleted_so_far`), so only a `debug` line is added.
/// An engine cap the filter hits answers 400 as on a read. The id path's errors are logged once here, at `error` with
/// the variant and the SQLite code. Every storage failure answers 500 `Mongo Error`.
fn delete_failure(err: NsTreatmentsError) -> V1Error {
    match err {
        NsTreatmentsError::Query(QueryError::Invalid(invalid)) => {
            engine_refusal!(invalid, storage_failure!(DELETE_FAILED, "Query(Invalid)"))
        }
        NsTreatmentsError::Query(QueryError::Timeout | QueryError::Db(_) | QueryError::Cursor) => {
            tracing::debug!("v1 treatments delete failed (logged by delete-by-filter)");
            V1Error::Mongo
        }
        other => storage_failure!(
            DELETE_FAILED,
            variant(&other),
            db_error(&other).and_then(sqlite_code)
        ),
    }
}

/// Logs through `log_storage_failure!` (variant and SQLite code only), then 500
/// `{"status":500,"message":"Query Error","description":"storage error"}`. Nightscout puts the driver's error text in
/// `description` (U-query-3); t1scout a fixed one.
fn query_error(variant: &'static str, code: Option<std::borrow::Cow<'_, str>>) -> V1Error {
    log_storage_failure!(READ_FAILED, variant, code);
    V1Error::Status {
        status: StatusCode::INTERNAL_SERVER_ERROR,
        message: "Query Error",
        description: Some("storage error"),
    }
}

/// A POST / PUT storage failure. An engine cap answers 400 as on a read (the write builds no client filter, so it
/// can't happen); every other error is a 500 `Mongo Error` (v1-treatments-033), logged once at `error` with the
/// variant name and the SQLite result code. The whole request fails: nothing of the batch is stored.
impl From<NsTreatmentsError> for V1Error {
    fn from(err: NsTreatmentsError) -> Self {
        match err {
            NsTreatmentsError::Query(QueryError::Invalid(invalid)) => {
                engine_refusal!(invalid, storage_failure!(WRITE_FAILED, "Query(Invalid)"))
            }
            other => storage_failure!(
                WRITE_FAILED,
                variant(&other),
                db_error(&other).and_then(sqlite_code)
            ),
        }
    }
}

/// A POST / PUT body refusal. Pipeline 400s are logged at `warn` with the variant, the document index and the field
/// path, never values. A non-string `identifier` or `eventType` is Nightscout's failed Mongo query: 500 `Mongo Error`
/// (v1-treatments-030), logged at `warn` because the client sent it. `Join` and `Clock` are server faults.
impl From<PrepareV1TreatmentsError> for V1Error {
    fn from(err: PrepareV1TreatmentsError) -> Self {
        match err {
            PrepareV1TreatmentsError::Pipeline(err) => pipeline_refused(err),
            PrepareV1TreatmentsError::DedupFieldType { field, doc } => {
                tracing::warn!(variant = "DedupFieldType", field, doc, "v1 body refused");
                Self::Mongo
            }
            PrepareV1TreatmentsError::Join(_) => storage_failure!(WRITE_FAILED, "Join"),
            PrepareV1TreatmentsError::Clock => storage_failure!(WRITE_FAILED, "Clock"),
        }
    }
}

/// The treatments pages after the first.
struct TreatmentsPages {
    store: TreatmentsStore,
}

impl KeysetSource for TreatmentsPages {
    const COLLECTION: &'static str = "treatments";
    type Field = TreatmentField;
    type Hit = NsTreatmentHit;

    async fn page(
        &self,
        query: &PageQuery<TreatmentField>,
        after: Option<&Cursor>,
        budget: Duration,
    ) -> Result<Page<NsTreatmentHit>, PageError> {
        Ok(self.store.search_page(query, after, budget).await?)
    }

    fn render(&self, hits: Vec<NsTreatmentHit>) -> Vec<Value> {
        hits.iter()
            .map(|hit| from_stored(&hit.core, hit.ns.as_ref()))
            .collect()
    }
}

/// A read error after the first page: the variant name as in [`read_failure`], the SQLite code of a database error.
impl From<NsTreatmentsError> for PageError {
    fn from(err: NsTreatmentsError) -> Self {
        match err {
            NsTreatmentsError::Query(QueryError::Timeout) => Self::Timeout,
            other => Self::failed(variant(&other), db_error(&other)),
        }
    }
}

#[cfg(test)]
#[path = "treatments_tests.rs"]
mod tests;
