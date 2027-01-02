//! The keyset page stream of a v1 list read, shared by every collection that answers one.
//!
//! The first page is read before the answer starts, so its errors are ordinary 400/500 answers and the 304 is decided
//! on it ([`conditional`]). The remaining pages are streamed ([`stream_body`]): each one acquires and releases its own
//! pooled connection through its [`KeysetSource`], and none is held while the client reads. A request has 30 s
//! ([`READ_DEADLINE`], ADR 0006 §7); every statement runs under the time left, at most [`DEFAULT_STATEMENT_BUDGET`]. A
//! page failure or the deadline after the first byte ends the body with an error, so the client sees an aborted
//! transfer, never a complete-looking array.

use std::future::Future;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, header};
use futures_util::{StreamExt, future, stream};
use serde_json::Value;
use t1scout_core::query::{Cursor, DEFAULT_STATEMENT_BUDGET, MAX_LIMIT, Page, PageQuery};
use t1scout_core::time::EpochMillis;
use tokio::time::Instant;

use super::V1Payload;
use crate::http_date::{if_modified_since, last_modified};

/// The read deadline of one v1 request (ADR 0006 §7).
pub(crate) const READ_DEADLINE: Duration = Duration::from_secs(30);

/// One collection's pages after the first: how to read one and how to render its rows.
pub(crate) trait KeysetSource: Send + 'static {
    /// The `collection` field of the abort log lines.
    const COLLECTION: &'static str;
    /// Rows per page after the first. A collection with large documents reads smaller pages.
    const PAGE_ROWS: u32 = MAX_LIMIT;
    type Field: Send + Sync + 'static;
    type Hit: Send;

    /// One page after `after`, its statement under `budget`.
    fn page(
        &self,
        query: &PageQuery<Self::Field>,
        after: Option<&Cursor>,
        budget: Duration,
    ) -> impl Future<Output = Result<Page<Self::Hit>, PageError>> + Send;

    /// The v1 documents of one page's rows. By value, so a source can hand over documents it already rendered.
    fn render(&self, hits: Vec<Self::Hit>) -> Vec<Value>;
}

/// How one page of rendered documents becomes body bytes.
pub(crate) trait PageWriter: Send + 'static {
    fn page(&mut self, docs: &[Value], first: bool, last: bool) -> Bytes;
}

/// A JSON array written page by page. serde_json has no incremental array writer for an async stream, so the framing
/// (`[`, `,`, `]`) is written here around each serialised document.
pub(crate) struct JsonArray;

impl PageWriter for JsonArray {
    fn page(&mut self, docs: &[Value], first: bool, last: bool) -> Bytes {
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
}

/// Why a page after the first was not read. Built by each source from its store error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PageError {
    /// The statement ran out of budget. Only a deadline abort once the request's 30 s are up.
    Timeout,
    /// Any other failure: the store error's variant name and, for a database error, the SQLite result code.
    Failed {
        variant: &'static str,
        code: Option<String>,
    },
}

impl PageError {
    /// A failed page, with the SQLite result code when `err` is a database error (`SQLITE_FULL` "13",
    /// `SQLITE_BUSY` "5", …), so an operator can tell a full disk from a busy database. Never a value.
    pub(crate) fn failed(variant: &'static str, err: Option<&sqlx::Error>) -> Self {
        let code = err
            .and_then(sqlx::Error::as_database_error)
            .and_then(|e| e.code())
            .map(|code| code.into_owned());
        Self::Failed { variant, code }
    }
}

/// The stream's error. Fixed text: `TraceLayer`'s failure hook prints it, and the cause was logged once already.
#[derive(Debug, thiserror::Error)]
#[error("v1 read aborted")]
struct ReadAborted;

/// The state of a streamed read after its first page.
pub(crate) struct Pages<S: KeysetSource, W: PageWriter> {
    pub(crate) source: S,
    pub(crate) writer: W,
    /// Its `limit` is set per page.
    pub(crate) query: PageQuery<S::Field>,
    pub(crate) cursor: Cursor,
    pub(crate) rows_left: u32,
    pub(crate) deadline: Instant,
    pub(crate) started: Instant,
    /// Rows already sent (the first page's).
    pub(crate) sent: usize,
}

impl<S: KeysetSource, W: PageWriter> Pages<S, W> {
    fn elapsed_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn deadline_reached(&self) -> ReadAborted {
        tracing::warn!(
            collection = S::COLLECTION,
            rows_sent = self.sent,
            elapsed_ms = self.elapsed_ms(),
            "v1 read stopped at the 30 s deadline"
        );
        ReadAborted
    }
}

/// The body of a read longer than one page: the first page's bytes, then the rest read as the client consumes them.
pub(crate) fn stream_body<S: KeysetSource, W: PageWriter>(first: Bytes, rest: Pages<S, W>) -> Body {
    let rest = stream::try_unfold(Some(rest), next_page);
    Body::from_stream(stream::once(future::ready(Ok(first))).chain(rest))
}

/// One more page, or the end. Logs an abort once: `warn` at the deadline, `error` for a failed page (a statement
/// timeout with time left included); counts, variant and SQLite code only.
async fn next_page<S: KeysetSource, W: PageWriter>(
    state: Option<Pages<S, W>>,
) -> Result<Option<(Bytes, Option<Pages<S, W>>)>, ReadAborted> {
    let Some(mut pages) = state else {
        return Ok(None);
    };
    if Instant::now() >= pages.deadline {
        return Err(pages.deadline_reached());
    }
    pages.query.limit = pages.rows_left.min(S::PAGE_ROWS);
    let page = match pages
        .source
        .page(&pages.query, Some(&pages.cursor), budget(pages.deadline))
        .await
    {
        Ok(page) => page,
        Err(PageError::Timeout) if Instant::now() >= pages.deadline => {
            return Err(pages.deadline_reached());
        }
        Err(err) => {
            let (variant, code) = match &err {
                PageError::Timeout => ("Timeout", None),
                PageError::Failed { variant, code } => (*variant, code.as_deref()),
            };
            tracing::error!(
                collection = S::COLLECTION,
                rows_sent = pages.sent,
                elapsed_ms = pages.elapsed_ms(),
                variant,
                code,
                "v1 read failed after the first page"
            );
            return Err(ReadAborted);
        }
    };
    let docs = pages.source.render(page.rows);
    pages.sent = pages.sent.saturating_add(docs.len());
    pages.rows_left = pages
        .rows_left
        .saturating_sub(u32::try_from(docs.len()).unwrap_or(u32::MAX));
    match page.next.filter(|_| pages.rows_left > 0) {
        Some(cursor) => {
            let chunk = pages.writer.page(&docs, false, false);
            pages.cursor = cursor;
            Ok(Some((chunk, Some(pages))))
        }
        None => Ok(Some((pages.writer.page(&docs, false, true), None))),
    }
}

/// `Last-Modified` and the 304 of a read (v1-entries-014): the 304 when the newest answered time (epoch ms) is not
/// after `If-Modified-Since` (full milliseconds against the whole-second header, upstream `api/entries:173`). No
/// rows, an unparsable header or a time outside the HTTP-date range → `payload` unchanged.
pub(crate) fn conditional(
    headers: &HeaderMap,
    newest_ms: Option<i64>,
    payload: V1Payload,
) -> V1Payload {
    let modified = newest_ms.and_then(|ms| Some((ms, last_modified(EpochMillis::new(ms))?)));
    let since = headers
        .get(header::IF_MODIFIED_SINCE)
        .and_then(if_modified_since);
    let mut payload = match (&modified, since) {
        (Some((newest, _)), Some(since)) if *newest <= since.get() => V1Payload::not_modified(),
        _ => payload,
    };
    if let Some((_, value)) = modified {
        payload = payload.with_header(header::LAST_MODIFIED, value);
    }
    payload
}

/// The time left before `deadline`, at most one statement's budget.
pub(crate) fn budget(deadline: Instant) -> Duration {
    deadline
        .saturating_duration_since(Instant::now())
        .min(DEFAULT_STATEMENT_BUDGET)
}

#[cfg(test)]
#[path = "stream_tests.rs"]
mod tests;
