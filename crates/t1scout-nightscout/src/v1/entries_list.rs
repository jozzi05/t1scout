//! v1 entries reads: GET `/api/v1/entries`, `/entries/current`, `/entries/{id}` and `/entries/{type}`
//! (v1-entries-001…042), in every format of v1-entries-020/021.
//!
//! A list is read in keyset pages of [`MAX_LIMIT`] rows on `(date, id)`, newest first, through the shared page stream
//! ([`super::super::stream`]: first page before the answer, the rest streamed, 30 s deadline). Every page is its own
//! read (no read transaction spans pages): a reading newer than the cursor never appears, a backfilled older one may,
//! and no row that exists throughout is dropped or repeated.
//!
//! `sort[date]` ascending selects the oldest rows (one page at most, KD-89) and still answers newest first
//! (v1-entries-003). `/entries/current` and `/entries/{id}` ignore the query string, as Nightscout does.

use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, header};
use serde_json::Value;
use t1scout_core::entries::EntriesError;
use t1scout_core::query::{Cursor, Dir, MAX_LIMIT, Page, PageQuery, QueryError, SortKey};
use t1scout_core::time::EpochMillis;
use tokio::time::Instant;

use super::{V1Entries, query_refused};
use crate::entries::render::{from_stored, text_cells};
use crate::entries::{
    ENTRIES, EntriesStore, EntryField, NsEntriesError, NsEntryHit, V1_DEFAULT_SORT,
};
use crate::ids::parse_object_id;
use crate::v1::stream::{
    JsonArray, KeysetSource, PageError, PageWriter, Pages, READ_DEADLINE, budget, conditional,
    stream_body,
};
use crate::v1::{EntriesFormat, EntriesTextWriter, V1Error, V1Payload, negotiate_entries};
use crate::v1_query::{
    COUNT_CLAMP, Count, Deprecation, Method, ParseError, RawFind, RawNode, V1Params, build_find,
    resolve_count, resolve_sort,
};

/// v1-entries-001.
const DEFAULT_COUNT: u32 = 10;

/// What the path after `/api/v1/entries` names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListSpec {
    /// `/api/v1/entries`.
    All,
    /// `/api/v1/entries/current`.
    Current,
    /// `/api/v1/entries/{24-hex}`, either case (v1-entries-040).
    Id(String),
    /// Any other segment, a UUID or `*` included (v1-entries-042).
    Type(String),
}

impl ListSpec {
    /// The `{spec}` path segment (after the suffix rewrite).
    pub fn from_path(spec: &str) -> Self {
        if spec == "current" {
            Self::Current
        } else if parse_object_id(spec).is_some() {
            Self::Id(spec.to_owned())
        } else {
            Self::Type(spec.to_owned())
        }
    }
}

/// The rows a read answers: the page query (its `limit` is set per page), how many rows in total, and the `type`
/// untyped entries are answered with (v1-entries-011).
pub(crate) struct Selection {
    pub(crate) query: PageQuery<EntryField>,
    pub(crate) rows: u32,
    pub(crate) fill: Option<String>,
}

impl V1Entries {
    /// GET `/api/v1/entries[/{spec}]`. `raw_query` is the query string without `?`; `headers` gives `Accept` (set by
    /// the suffix rewrite) and `If-Modified-Since`.
    pub async fn list(
        &self,
        spec: ListSpec,
        raw_query: &str,
        headers: &HeaderMap,
    ) -> Result<V1Payload, V1Error> {
        let started = Instant::now();
        let deadline = started + READ_DEADLINE;
        let format = negotiate_entries(headers.get(header::ACCEPT));
        let (selection, deprecation) = match spec {
            ListSpec::Id(id) => {
                // v1-entries-041: a soft-deleted entry is not found.
                let rows: Vec<Value> = self
                    .store
                    .get_by_ns_id(&id)
                    .await?
                    .filter(|entry| entry.core.deleted_at.is_none())
                    .map(|entry| from_stored(&entry.core, Some(&entry.ns), None))
                    .into_iter()
                    .collect();
                let newest = rows.first().and_then(newest_of);
                return Ok(answer(
                    format,
                    headers,
                    Deprecation::default(),
                    newest,
                    Out::new(format).whole(&rows),
                ));
            }
            ListSpec::Current => (
                plan_current(self.clock.now()).map_err(query_refused)?,
                Deprecation::default(),
            ),
            ListSpec::All | ListSpec::Type(_) => {
                let path_type = match spec {
                    ListSpec::Type(kind) => Some(kind),
                    _ => None,
                };
                let (raw, now) = (raw_query.to_owned(), self.clock.now());
                tokio::task::spawn_blocking(move || plan_read(&raw, path_type, now))
                    .await
                    .map_err(|_| super::list_join_failure("Join"))?
                    .map_err(query_refused)?
            }
        };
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
            .await?;
        let mut hits = page.rows;
        if ascending {
            hits.reverse();
        }
        let source = EntriesPages {
            store: self.store.clone(),
            fill: selection.fill,
        };
        let docs = source.render(hits);
        let newest = docs.first().and_then(newest_of);
        let rows_left = selection
            .rows
            .saturating_sub(u32::try_from(docs.len()).unwrap_or(u32::MAX));
        let mut out = Out::new(format);
        let next = page.next.filter(|_| !ascending && rows_left > 0);
        let body = match next {
            None => out.whole(&docs),
            Some(cursor) => {
                let first = out.page(&docs, true, false);
                let rest = Pages {
                    source,
                    writer: out,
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
        Ok(answer(format, headers, deprecation, newest, body))
    }
}

/// `/entries/current` (v1-entries-030): the newest entry of any type in the 4-day window, typed `sgv` if untyped.
pub(crate) fn plan_current(now: EpochMillis) -> Result<Selection, ParseError> {
    // An empty `find` is the window alone.
    let (filter, visibility) = build_find(&RawFind::empty(), &ENTRIES, Method::Read, now)?;
    Ok(Selection {
        query: page_query(filter, visibility, Dir::Desc),
        rows: 1,
        fill: Some("sgv".to_owned()),
    })
}

/// `/entries` and `/entries/{type}`: `count` (a bad count wins), `sort`, then `find` with the path type forced
/// (v1-entries-002). `build_find` compiles user regexes (budget charged in the parser): call this off the async
/// workers.
pub(crate) fn plan_read(
    raw_query: &str,
    path_type: Option<String>,
    now: EpochMillis,
) -> Result<(Selection, Deprecation), ParseError> {
    let mut params = V1Params::decode(raw_query)?;
    let count = resolve_count(&params, Method::Read)?;
    let dir = resolve_sort(&params, "date")?;
    if let Some(kind) = path_type {
        params.find_mut()?.set_top("type", RawNode::Leaf(kind));
    }
    let find = params.find()?;
    let fill = find
        .get("type")
        .and_then(RawNode::as_leaf)
        .map(str::to_owned);
    let (filter, visibility) = build_find(find, &ENTRIES, Method::Read, now)?;
    let rows = match count.count {
        Count::Default => DEFAULT_COUNT,
        Count::Limit(n) => n,
        Count::Unlimited => COUNT_CLAMP,
    };
    // KD-89: an ascending selection is reversed before the first byte, so it is one page at most.
    let rows = if dir == Dir::Asc {
        rows.min(MAX_LIMIT)
    } else {
        rows
    };
    let selection = Selection {
        query: page_query(filter, visibility, dir),
        rows,
        fill,
    };
    Ok((selection, count.deprecation))
}

fn page_query(
    filter: t1scout_core::query::Filter<EntryField>,
    visibility: t1scout_core::query::Visibility,
    dir: Dir,
) -> PageQuery<EntryField> {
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

/// The entries pages after the first: the store and the `type` untyped entries are answered with.
struct EntriesPages {
    store: EntriesStore,
    fill: Option<String>,
}

impl KeysetSource for EntriesPages {
    const COLLECTION: &'static str = "entries";
    type Field = EntryField;
    type Hit = NsEntryHit;

    async fn page(
        &self,
        query: &PageQuery<EntryField>,
        after: Option<&Cursor>,
        budget: Duration,
    ) -> Result<Page<NsEntryHit>, PageError> {
        Ok(self.store.search_page(query, after, budget).await?)
    }

    fn render(&self, hits: Vec<NsEntryHit>) -> Vec<Value> {
        hits.into_iter()
            .map(|hit| from_stored(&hit.core, hit.ns.as_ref(), self.fill.as_deref()))
            .collect()
    }
}

/// A read error after the first page: the variant name as in `From<NsEntriesError> for V1Error`, the SQLite code of a
/// database error.
impl From<NsEntriesError> for PageError {
    fn from(err: NsEntriesError) -> Self {
        match err {
            NsEntriesError::Query(QueryError::Timeout) => Self::Timeout,
            NsEntriesError::Query(QueryError::Db(err)) => Self::failed("Query(Db)", Some(&err)),
            NsEntriesError::Query(QueryError::Cursor) => Self::failed("Query(Cursor)", None),
            NsEntriesError::Query(QueryError::Invalid(_)) => Self::failed("Query(Invalid)", None),
            NsEntriesError::Db(err) => Self::failed("Db", Some(&err)),
            NsEntriesError::Core(EntriesError::Db(err)) => Self::failed("Core(Db)", Some(&err)),
            NsEntriesError::Core(EntriesError::TooMany) => Self::failed("Core(TooMany)", None),
            NsEntriesError::Core(EntriesError::Missing) => Self::failed("Core(Missing)", None),
            NsEntriesError::Core(EntriesError::ClockExhausted) => {
                Self::failed("Core(ClockExhausted)", None)
            }
            NsEntriesError::Extra { .. } => Self::failed("Extra", None),
            NsEntriesError::MissingDate { .. } => Self::failed("MissingDate", None),
            NsEntriesError::ExtraText => Self::failed("ExtraText", None),
            NsEntriesError::DuplicateId => Self::failed("DuplicateId", None),
            NsEntriesError::Plan(_) => Self::failed("Plan", None),
        }
    }
}

/// The `date` of the newest answered document (the first one): `Last-Modified` and the 304 compare use it (KD-33).
fn newest_of(doc: &Value) -> Option<i64> {
    doc.get("date").and_then(Value::as_i64)
}

/// Headers and body of a read in its negotiated format, or the 304 (v1-entries-014, [`conditional`]).
fn answer(
    format: EntriesFormat,
    headers: &HeaderMap,
    deprecation: Deprecation,
    newest: Option<i64>,
    body: Body,
) -> V1Payload {
    let payload = match format {
        EntriesFormat::Json => V1Payload::json_stream(body),
        EntriesFormat::Text(text) => V1Payload::text(text, body),
    };
    conditional(headers, newest, payload).with_count_deprecation(deprecation)
}

/// The body writer of one read: a JSON array written page by page, or the text rows of v1-entries-021.
enum Out {
    Json(JsonArray),
    Text(EntriesTextWriter),
}

impl Out {
    fn new(format: EntriesFormat) -> Self {
        match format {
            EntriesFormat::Json => Self::Json(JsonArray),
            EntriesFormat::Text(text) => Self::Text(EntriesTextWriter::new(text)),
        }
    }

    /// The whole body of a one-page read.
    fn whole(&mut self, docs: &[Value]) -> Body {
        Body::from(self.page(docs, true, true))
    }
}

impl PageWriter for Out {
    fn page(&mut self, docs: &[Value], first: bool, last: bool) -> Bytes {
        match self {
            Self::Json(json) => json.page(docs, first, last),
            Self::Text(writer) => {
                for doc in docs {
                    writer.push_row(text_cells(doc));
                }
                Bytes::from(writer.take_chunk())
            }
        }
    }
}
