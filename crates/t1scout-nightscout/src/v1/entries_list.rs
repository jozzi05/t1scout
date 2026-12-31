//! v1 entries reads: GET `/api/v1/entries`, `/entries/current`, `/entries/{id}` and `/entries/{type}`
//! (v1-entries-001…042), in every format of v1-entries-020/021.
//!
//! A list is read in keyset pages of [`MAX_LIMIT`] rows on `(date, id)`, newest first. The first page is read before
//! the answer starts, so its errors are ordinary 400/500 answers and the 304 is decided on it. The remaining pages are
//! streamed: each one acquires and releases its own pooled connection, and none is held while the client reads. Every
//! page is its own read (no read transaction spans pages): a reading newer than the cursor never appears, a backfilled
//! older one may, and no row that exists throughout is dropped or repeated. A request has 30 s (ADR 0006 §7); every
//! statement runs under the time left, at most [`DEFAULT_STATEMENT_BUDGET`]. A page failure or the deadline after the
//! first byte ends the body with an error, so the client sees an aborted transfer, never a complete-looking array.
//!
//! `sort[date]` ascending selects the oldest rows (one page at most, KD-89) and still answers newest first
//! (v1-entries-003). `/entries/current` and `/entries/{id}` ignore the query string, as Nightscout does.

use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderValue, header};
use futures_util::{StreamExt, future, stream};
use serde_json::Value;
use t1scout_core::query::{
    Cursor, DEFAULT_STATEMENT_BUDGET, Dir, MAX_LIMIT, PageQuery, QueryError, SortKey,
};
use t1scout_core::time::EpochMillis;
use tokio::time::Instant;

use super::{V1Entries, query_refused};
use crate::entries::render::{from_stored, text_cells};
use crate::entries::{
    ENTRIES, EntriesStore, EntryField, NsEntriesError, NsEntryHit, V1_DEFAULT_SORT,
};
use crate::http_date::{if_modified_since, last_modified};
use crate::ids::parse_object_id;
use crate::v1::{EntriesFormat, EntriesTextWriter, V1Error, V1Payload, negotiate_entries};
use crate::v1_query::{
    COUNT_CLAMP, Count, Deprecation, Method, ParseError, RawFind, RawNode, V1Params, build_find,
    resolve_count, resolve_sort,
};

/// The read deadline of one v1 request (ADR 0006 §7).
pub(crate) const READ_DEADLINE: Duration = Duration::from_secs(30);
/// v1-entries-001.
const DEFAULT_COUNT: u32 = 10;

const LEADING_NUMBER_WARNING: &str = "299 - \"a count followed by other text is deprecated \
     (API_V1_COUNT_LEADING_NUMBER) and may be refused by a future major release; send count as a whole number only\"";
const COUNT_ZERO_WARNING: &str = "299 - \"count=0 is deprecated (API_V1_COUNT_ZERO_WINDOW) and may be refused by a \
     future major release; send a whole number of documents, 1 or greater\"";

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

/// The stream's error. Fixed text: `TraceLayer`'s failure hook prints it, and the cause was logged once already.
#[derive(Debug, thiserror::Error)]
#[error("v1 entries read aborted")]
struct ReadAborted;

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
                    .map_err(|_| super::storage_failure("Join"))?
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
        let docs = render(&hits, selection.fill.as_deref());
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
                let pages = Pages {
                    store: self.store.clone(),
                    query,
                    cursor,
                    rows_left,
                    fill: selection.fill,
                    out,
                    deadline,
                    started,
                    sent: docs.len(),
                };
                let rest = stream::try_unfold(Some(pages), next_page);
                Body::from_stream(stream::once(future::ready(Ok(first))).chain(rest))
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
    let dir = resolve_sort(&params)?;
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

/// The time left before `deadline`, at most one statement's budget.
pub(crate) fn budget(deadline: Instant) -> Duration {
    deadline
        .saturating_duration_since(Instant::now())
        .min(DEFAULT_STATEMENT_BUDGET)
}

fn render(hits: &[NsEntryHit], fill: Option<&str>) -> Vec<Value> {
    hits.iter()
        .map(|hit| from_stored(&hit.core, hit.ns.as_ref(), fill))
        .collect()
}

/// The `date` of the newest answered document (the first one): `Last-Modified` and the 304 compare use it (KD-33).
fn newest_of(doc: &Value) -> Option<i64> {
    doc.get("date").and_then(Value::as_i64)
}

/// Headers and body of a read, or the 304 (v1-entries-014): the newest `date` not after `If-Modified-Since` (full
/// milliseconds against the whole-second header, upstream `api/entries:173`). No rows, an unparsable header or a
/// `date` outside the HTTP-date range → 200.
fn answer(
    format: EntriesFormat,
    headers: &HeaderMap,
    deprecation: Deprecation,
    newest: Option<i64>,
    body: Body,
) -> V1Payload {
    let modified = newest.and_then(|ms| Some((ms, last_modified(EpochMillis::new(ms))?)));
    let since = headers
        .get(header::IF_MODIFIED_SINCE)
        .and_then(if_modified_since);
    let mut payload = match (&modified, since) {
        (Some((newest, _)), Some(since)) if *newest <= since.get() => V1Payload::not_modified(),
        _ => match format {
            EntriesFormat::Json => V1Payload::json_stream(body),
            EntriesFormat::Text(text) => V1Payload::text(text, body),
        },
    };
    if let Some((_, value)) = modified {
        payload = payload.with_header(header::LAST_MODIFIED, value);
    }
    // Nightscout sets both rewrites' headers in turn, so `count=0?…` answers the `count=0` warning.
    let warning = if deprecation.count_zero {
        Some(COUNT_ZERO_WARNING)
    } else if deprecation.leading_number {
        Some(LEADING_NUMBER_WARNING)
    } else {
        None
    };
    if let Some(warning) = warning {
        payload = payload
            .with_header(
                header::HeaderName::from_static("deprecation"),
                HeaderValue::from_static("true"),
            )
            .with_header(header::WARNING, HeaderValue::from_static(warning));
    }
    payload
}

/// The body writer of one read: a JSON array written page by page, or the text rows of v1-entries-021.
enum Out {
    Json,
    Text(EntriesTextWriter),
}

impl Out {
    fn new(format: EntriesFormat) -> Self {
        match format {
            EntriesFormat::Json => Self::Json,
            EntriesFormat::Text(text) => Self::Text(EntriesTextWriter::new(text)),
        }
    }

    /// The whole body of a one-page read.
    fn whole(&mut self, docs: &[Value]) -> Body {
        Body::from(self.page(docs, true, true))
    }

    /// One page's bytes. serde_json has no incremental array writer for an async stream, so the JSON framing (`[`,
    /// `,`, `]`) is written here around each serialised document.
    fn page(&mut self, docs: &[Value], first: bool, last: bool) -> Bytes {
        match self {
            Self::Json => {
                let mut out = Vec::new();
                if first {
                    out.push(b'[');
                }
                for (index, doc) in docs.iter().enumerate() {
                    if !first || index > 0 {
                        out.push(b',');
                    }
                    // `Vec<u8>` I/O cannot fail, and a `Value` always serialises.
                    let _ = serde_json::to_writer(&mut out, doc);
                }
                if last {
                    out.push(b']');
                }
                Bytes::from(out)
            }
            Self::Text(writer) => {
                for doc in docs {
                    writer.push_row(text_cells(doc));
                }
                Bytes::from(writer.take_chunk())
            }
        }
    }
}

/// The state of a streamed read after its first page.
struct Pages {
    store: EntriesStore,
    query: PageQuery<EntryField>,
    cursor: Cursor,
    rows_left: u32,
    fill: Option<String>,
    out: Out,
    deadline: Instant,
    started: Instant,
    sent: usize,
}

impl Pages {
    fn elapsed_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

/// One more page, or the end. Logs an abort once: `warn` at the deadline, `error` for a failed page; counts only.
async fn next_page(state: Option<Pages>) -> Result<Option<(Bytes, Option<Pages>)>, ReadAborted> {
    let Some(mut pages) = state else {
        return Ok(None);
    };
    if Instant::now() >= pages.deadline {
        tracing::warn!(
            rows_sent = pages.sent,
            elapsed_ms = pages.elapsed_ms(),
            "v1 entries read stopped at the 30 s deadline"
        );
        return Err(ReadAborted);
    }
    pages.query.limit = pages.rows_left.min(MAX_LIMIT);
    let page = match pages
        .store
        .search_page(&pages.query, Some(&pages.cursor), budget(pages.deadline))
        .await
    {
        Ok(page) => page,
        Err(NsEntriesError::Query(QueryError::Timeout)) if Instant::now() >= pages.deadline => {
            tracing::warn!(
                rows_sent = pages.sent,
                elapsed_ms = pages.elapsed_ms(),
                "v1 entries read stopped at the 30 s deadline"
            );
            return Err(ReadAborted);
        }
        Err(err) => {
            // `NsEntriesError`'s Display is fixed text per variant: no values.
            tracing::error!(
                rows_sent = pages.sent,
                elapsed_ms = pages.elapsed_ms(),
                error = %err,
                "v1 entries read failed after the first page"
            );
            return Err(ReadAborted);
        }
    };
    let docs = render(&page.rows, pages.fill.as_deref());
    pages.sent = pages.sent.saturating_add(docs.len());
    pages.rows_left = pages
        .rows_left
        .saturating_sub(u32::try_from(docs.len()).unwrap_or(u32::MAX));
    match page.next.filter(|_| pages.rows_left > 0) {
        Some(cursor) => {
            let chunk = pages.out.page(&docs, false, false);
            pages.cursor = cursor;
            Ok(Some((chunk, Some(pages))))
        }
        None => Ok(Some((pages.out.page(&docs, false, true), None))),
    }
}
