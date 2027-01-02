//! The shared v1 page stream: JSON array framing, the SQLite code of a failed page, and a statement timeout with time
//! left logged as a failed page. The entries list tests cover paging, the deadline and the text writer end to end.
//! Synthetic values only.

use std::sync::Arc;
use std::time::Duration;

use axum::body::{Bytes, to_bytes};
use serde_json::{Value, json};
use sqlx::{Connection, SqliteConnection};
use t1scout_core::audit::test_audit_context;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::id::IdSource;
use t1scout_core::query::{Cursor, Page, PageQuery};
use t1scout_core::test_db::{self, capture_logs};
use t1scout_core::time::EpochMillis;
use tokio::time::Instant;

use super::{JsonArray, KeysetSource, PageError, PageWriter, Pages, READ_DEADLINE, stream_body};
use crate::entries::{EntriesStore, EntryField};
use crate::ids::NsIdSource;
use crate::v1::entries::V1Entries;
use crate::v1::entries::list::plan_read;

const T: i64 = 1_768_464_000_000;

// ---- JSON array framing ----

fn framed(docs: &[Value], first: bool, last: bool) -> String {
    let bytes = JsonArray.page(docs, first, last);
    String::from_utf8(bytes.to_vec()).expect("utf-8")
}

#[test]
fn json_array_frames_first_middle_last_and_single_pages() {
    let docs = [json!({"a": 1}), json!({"a": 2})];
    assert_eq!(framed(&docs, true, false), r#"[{"a":1},{"a":2}"#);
    assert_eq!(framed(&docs, false, false), r#",{"a":1},{"a":2}"#);
    assert_eq!(framed(&docs, false, true), r#",{"a":1},{"a":2}]"#);
    assert_eq!(framed(&docs, true, true), r#"[{"a":1},{"a":2}]"#);
    assert_eq!(framed(&[], true, true), "[]");
}

// ---- failed page: SQLite result code ----

/// A real `SQLITE_FULL`: a one-page in-memory database asked to store a large blob.
async fn sqlite_full() -> sqlx::Error {
    let mut conn = SqliteConnection::connect("sqlite::memory:")
        .await
        .expect("connect");
    sqlx::query("PRAGMA max_page_count = 2")
        .execute(&mut conn)
        .await
        .expect("pragma");
    sqlx::query("CREATE TABLE t (x BLOB)")
        .execute(&mut conn)
        .await
        .expect("create");
    sqlx::query("INSERT INTO t VALUES (zeroblob(1000000))")
        .execute(&mut conn)
        .await
        .expect_err("the database is full")
}

#[tokio::test]
async fn page_error_failed_keeps_the_sqlite_code() {
    let full = sqlite_full().await;
    assert_eq!(
        PageError::failed("Query(Db)", Some(&full)),
        PageError::Failed {
            variant: "Query(Db)",
            code: Some("13".to_owned()),
        }
    );
    assert_eq!(
        PageError::failed("Db", Some(&sqlx::Error::PoolClosed)),
        PageError::Failed {
            variant: "Db",
            code: None,
        }
    );
}

// ---- statement timeout with time left ----

/// Every page after the first times out at once, long before the request's deadline.
struct TimesOut;

impl KeysetSource for TimesOut {
    const COLLECTION: &'static str = "stub";
    type Field = EntryField;
    type Hit = ();

    async fn page(
        &self,
        _query: &PageQuery<EntryField>,
        _after: Option<&Cursor>,
        _budget: Duration,
    ) -> Result<Page<()>, PageError> {
        Err(PageError::Timeout)
    }

    fn render(&self, _hits: Vec<()>) -> Vec<Value> {
        Vec::new()
    }
}

/// A query and the cursor after its first of two rows, read from a real entries store (a cursor is only built by the
/// engine).
async fn second_page() -> (test_db::TestDb, PageQuery<EntryField>, Cursor) {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(T + 1_000));
    let store = EntriesStore::new(
        db.pool.clone(),
        clock.clone(),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    let body = json!([
        {"type": "sgv", "sgv": 100, "date": T},
        {"type": "sgv", "sgv": 101, "date": T - 60_000},
    ]);
    V1Entries::with_store(store.clone(), clock)
        .post(test_audit_context(), Bytes::from(body.to_string()))
        .await
        .expect("post");
    let (selection, _) = plan_read("count=2", None, EpochMillis::new(T + 1_000)).expect("plan");
    let mut query = selection.query;
    query.limit = 1;
    let page = store
        .search_page(&query, None, Duration::from_secs(10))
        .await
        .expect("first page");
    let cursor = page.next.expect("a second page");
    (db, query, cursor)
}

#[tokio::test]
async fn statement_timeout_before_deadline_logs_failed_page() {
    let (db, query, cursor) = second_page().await;
    let started = Instant::now();
    let rest = Pages {
        source: TimesOut,
        writer: JsonArray,
        query,
        cursor,
        rows_left: 1,
        deadline: started + READ_DEADLINE,
        started,
        sent: 1,
    };
    let (logs, _guard) = capture_logs();
    let result = to_bytes(stream_body(Bytes::from_static(b"[{}"), rest), usize::MAX).await;
    assert!(result.is_err(), "the body ends with an error");
    let text = logs.text();
    assert!(text.contains("ERROR"), "{text}");
    assert!(
        text.contains("v1 read failed after the first page"),
        "{text}"
    );
    assert!(text.contains("collection=\"stub\""), "{text}");
    assert!(text.contains("variant=\"Timeout\""), "{text}");
    assert!(!text.contains("deadline"), "{text}");
    db.close().await;
}

/// The second page times out after the request's 30 s have run out.
struct TimesOutAtDeadline;

impl KeysetSource for TimesOutAtDeadline {
    const COLLECTION: &'static str = "stub";
    type Field = EntryField;
    type Hit = ();

    async fn page(
        &self,
        _query: &PageQuery<EntryField>,
        _after: Option<&Cursor>,
        _budget: Duration,
    ) -> Result<Page<()>, PageError> {
        tokio::time::advance(READ_DEADLINE).await;
        Err(PageError::Timeout)
    }

    fn render(&self, _hits: Vec<()>) -> Vec<Value> {
        Vec::new()
    }
}

#[tokio::test]
async fn statement_timeout_at_the_deadline_logs_the_deadline_warn() {
    let (db, query, cursor) = second_page().await;
    tokio::time::pause();
    let started = Instant::now();
    let rest = Pages {
        source: TimesOutAtDeadline,
        writer: JsonArray,
        query,
        cursor,
        rows_left: 1,
        deadline: started + READ_DEADLINE,
        started,
        sent: 1,
    };
    let (logs, _guard) = capture_logs();
    let result = to_bytes(stream_body(Bytes::from_static(b"[{}"), rest), usize::MAX).await;
    assert!(result.is_err(), "the body ends with an error");
    let text = logs.text();
    assert!(text.contains("WARN"), "{text}");
    assert!(
        text.contains("v1 read stopped at the 30 s deadline"),
        "{text}"
    );
    assert!(text.contains("collection=\"stub\""), "{text}");
    assert!(
        !text.contains("v1 read failed after the first page"),
        "{text}"
    );
    tokio::time::resume();
    db.close().await;
}
