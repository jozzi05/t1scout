//! `V1Entries` facade tests (#143 PR 1): DELETE spec parsing, POST parity with the recorded Nightscout bodies, the
//! error map (status, body, log level) and the DELETE `count`/`type` rules.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::{Bytes, to_bytes};
use axum::response::IntoResponse;
use serde_json::{Value, json};
use sqlx::SqlitePool;
use t1scout_core::audit::test_audit_context;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::entries::EntriesError;
use t1scout_core::id::IdSource;
use t1scout_core::query::{InvalidQuery, QueryError};
use t1scout_core::test_db::{self, TestDb, capture_logs};
use t1scout_core::time::EpochMillis;

use super::V1Entries;
use crate::entries::{EntriesStore, NsEntriesError, PrepareV1Error};
use crate::ids::NsIdSource;
use crate::pipeline::extra::ExtraError;
use crate::v1::{V1Error, V1Payload};

pub(super) const T: i64 = 1_768_464_000_000;
pub(super) const HEX: &str = "e1000000120000000000ff01";

pub(super) struct Fx {
    pub(super) db: TestDb,
    pub(super) entries: V1Entries,
}

async fn open_with_chunk(chunk: u32) -> Fx {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(T + 1_000));
    let mut store = EntriesStore::new(
        db.pool.clone(),
        clock.clone(),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    store.delete_chunk_rows = chunk;
    Fx {
        db,
        entries: V1Entries::with_store(store, clock),
    }
}

pub(super) async fn open() -> Fx {
    open_with_chunk(t1scout_core::query::MAX_DELETE_ROWS).await
}

impl Fx {
    fn pool(&self) -> &SqlitePool {
        &self.db.pool
    }

    pub(super) async fn post(&self, body: &Value) -> Value {
        let payload = self
            .entries
            .post(test_audit_context(), Bytes::from(body.to_string()))
            .await
            .expect("post");
        let (status, json) = payload_json(payload).await;
        assert_eq!(status, 200);
        json
    }

    async fn delete(&self, query: &str) -> Result<u64, V1Error> {
        let payload = self.entries.delete(test_audit_context(), query).await?;
        let (status, json) = payload_json(payload).await;
        assert_eq!(status, 200);
        let n = json["n"].as_u64().expect("n");
        assert_eq!(
            json,
            json!({"acknowledged": true, "deletedCount": n, "n": n})
        );
        Ok(n)
    }

    async fn left(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM entries")
            .fetch_one(self.pool())
            .await
            .expect("count")
    }

    async fn entries_audit_rows(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE subject = 'entries'")
            .fetch_one(self.pool())
            .await
            .expect("audit")
    }

    /// Three `sgv` and one `mbg` at `T`, `T+1m`, `T+2m`, `T+3m`, plus one `sgv` five days earlier.
    pub(super) async fn seed(&self) {
        self.post(&json!([
            {"type": "sgv", "sgv": 100, "date": T},
            {"type": "sgv", "sgv": 101, "date": T + 60_000},
            {"type": "sgv", "sgv": 102, "date": T + 120_000},
            {"type": "mbg", "mbg": 110, "date": T + 180_000},
            {"type": "sgv", "sgv": 90, "date": T - 5 * 86_400_000},
        ]))
        .await;
    }
}

async fn payload_json(payload: V1Payload) -> (u16, Value) {
    response_json(payload.into_response()).await
}

async fn error_json(error: V1Error) -> (u16, Value) {
    response_json(error.into_response()).await
}

async fn response_json(response: axum::response::Response) -> (u16, Value) {
    let status = response.status().as_u16();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .expect("body");
    (status, serde_json::from_slice(&bytes).expect("JSON body"))
}

fn mongo_body() -> Value {
    json!({"status": 500, "message": "Mongo Error", "description": "storage error"})
}

// ---- POST parity with the recorded Nightscout answers ----

/// The recorded body with `<server-time>` for server stamps and `<id:N>` for ids the case did not send, in order.
fn normalise(body: Value, sent_ids: &[&str]) -> Value {
    let Value::Array(docs) = body else {
        panic!("not an array: {body}")
    };
    let mut seen: HashMap<String, usize> = HashMap::new();
    Value::Array(
        docs.into_iter()
            .map(|mut doc| {
                let map = doc.as_object_mut().expect("object");
                for key in ["srvModified", "srvCreated"] {
                    if map.contains_key(key) {
                        map.insert(key.to_owned(), json!("<server-time>"));
                    }
                }
                let id = map["_id"].as_str().expect("_id").to_owned();
                if !sent_ids.contains(&id.as_str()) {
                    let next = seen.len() + 1;
                    let n = *seen.entry(id).or_insert(next);
                    map.insert("_id".to_owned(), json!(format!("<id:{n}>")));
                }
                doc
            })
            .collect(),
    )
}

async fn assert_parity(case: &str, recorded: &str, sent_ids: &[&str]) {
    let case: Value = serde_json::from_str(case).expect("case");
    let recorded: Value = serde_json::from_str(recorded).expect("recording");
    let fx = open().await;
    if let Some(setup) = case["setup"]["entries"].as_array() {
        fx.post(&Value::Array(setup.clone())).await;
    }
    let answer = fx.post(&case["request"]["body"]).await;
    assert_eq!(normalise(answer, sent_ids), recorded["body"]);
    fx.db.close().await;
}

#[tokio::test]
async fn post_matches_recorded_055() {
    assert_parity(
        include_str!("../../../../compat/cases/v1/entries/v1-entries-055.json"),
        include_str!("../../../../compat/recorded/nightscout-15.0.9/v1-entries-055.json"),
        &[],
    )
    .await;
}

#[tokio::test]
async fn post_matches_recorded_052_merge() {
    assert_parity(
        include_str!("../../../../compat/cases/v1/entries/v1-entries-052.json"),
        include_str!("../../../../compat/recorded/nightscout-15.0.9/v1-entries-052.json"),
        &[HEX],
    )
    .await;
}

#[tokio::test]
async fn post_matches_recorded_052_in_batch() {
    assert_parity(
        include_str!("../../../../compat/cases/v1/entries/v1-entries-052-in-batch.json"),
        include_str!("../../../../compat/recorded/nightscout-15.0.9/v1-entries-052-in-batch.json"),
        &[],
    )
    .await;
}

#[tokio::test]
async fn post_matches_recorded_052_untyped_id() {
    assert_parity(
        include_str!("../../../../compat/cases/v1/entries/v1-entries-052-untyped-id.json"),
        include_str!(
            "../../../../compat/recorded/nightscout-15.0.9/v1-entries-052-untyped-id.json"
        ),
        &["e1000000120000000000ff02"],
    )
    .await;
}

#[tokio::test]
async fn post_refusal_is_a_400_and_writes_nothing() {
    let fx = open().await;
    let Err(err) = fx
        .entries
        .post(test_audit_context(), Bytes::from_static(b"[{\"sgv\":1}]"))
        .await
    else {
        panic!("no date must be refused");
    };
    let (status, body) = error_json(err).await;
    assert_eq!(status, 400);
    assert_eq!(body["message"], "Bad Request");
    assert_eq!(fx.left().await, 0);
    assert_eq!(fx.entries_audit_rows().await, 0);
    fx.db.close().await;
}

// ---- error map: status, body, log level ----

async fn assert_storage_failure(error: impl Into<V1Error>, variant: &str) {
    let (logs, guard) = capture_logs();
    let error = error.into();
    drop(guard);
    let text = logs.text();
    assert!(text.contains("ERROR"), "{text}");
    assert!(text.contains(&format!("variant=\"{variant}\"")), "{text}");
    assert_eq!(error_json(error).await, (500, mongo_body()));
}

#[tokio::test]
async fn storage_failures_answer_mongo_error_and_log_at_error() {
    assert_storage_failure(NsEntriesError::ExtraText, "ExtraText").await;
    assert_storage_failure(NsEntriesError::DuplicateId, "DuplicateId").await;
    assert_storage_failure(NsEntriesError::Core(EntriesError::Missing), "Core(Missing)").await;
    assert_storage_failure(NsEntriesError::Db(sqlx::Error::PoolTimedOut), "Db").await;
    assert_storage_failure(NsEntriesError::Plan(join_error().await), "Plan").await;
    assert_storage_failure(NsEntriesError::Query(QueryError::Timeout), "Query(Timeout)").await;
    assert_storage_failure(NsEntriesError::Query(QueryError::Cursor), "Query(Cursor)").await;
    assert_storage_failure(
        NsEntriesError::Query(QueryError::Db(sqlx::Error::PoolTimedOut)),
        "Query(Db)",
    )
    .await;
    assert_storage_failure(PrepareV1Error::Clock, "Clock").await;
    assert_storage_failure(PrepareV1Error::Join(join_error().await), "Join").await;
}

#[tokio::test]
async fn list_join_failure_keeps_the_entries_target_and_message() {
    let (logs, guard) = capture_logs();
    let error = super::list_join_failure("Join");
    drop(guard);
    let text = logs.text();
    assert!(text.contains("ERROR"), "{text}");
    assert!(
        text.contains(
            "t1scout_nightscout::v1::entries: v1 entries request failed variant=\"Join\""
        ),
        "{text}"
    );
    assert_eq!(error_json(error).await, (500, mongo_body()));
}

#[tokio::test]
async fn limit_after_the_clamp_is_a_500_not_a_client_error() {
    for invalid in [InvalidQuery::Limit, InvalidQuery::DeleteRows] {
        assert_storage_failure(
            NsEntriesError::Query(QueryError::Invalid(invalid)),
            "Query(Invalid)",
        )
        .await;
    }
}

async fn join_error() -> tokio::task::JoinError {
    let handle = tokio::spawn(std::future::pending::<()>());
    handle.abort();
    handle.await.expect_err("aborted")
}

async fn assert_refusal(error: NsEntriesError, variant: &str) -> Value {
    let (logs, guard) = capture_logs();
    let error = V1Error::from(error);
    drop(guard);
    let text = logs.text();
    assert!(text.contains("WARN"), "{text}");
    assert!(!text.contains("ERROR"), "{text}");
    assert!(text.contains(&format!("variant=\"{variant}\"")), "{text}");
    let (status, body) = error_json(error).await;
    assert_eq!(status, 400);
    body
}

#[tokio::test]
async fn client_refusals_answer_400_and_log_at_warn() {
    let body = assert_refusal(
        NsEntriesError::Extra {
            doc: 2,
            err: ExtraError::DocumentTooLarge { max: 10 },
        },
        "Extra",
    )
    .await;
    assert_eq!(body["message"], "Bad Request");
    assert!(body["description"].as_str().expect("text").contains("[2]"));

    let body = assert_refusal(NsEntriesError::MissingDate { doc: 1 }, "MissingDate").await;
    assert_eq!(body["message"], "Bad Request");
    let description = body["description"].as_str().expect("text");
    assert!(
        description.contains("[1]") && description.contains("date"),
        "{description}"
    );

    let body = assert_refusal(
        NsEntriesError::Query(QueryError::Invalid(InvalidQuery::Operator)),
        "Query(Invalid)",
    )
    .await;
    assert_eq!(body["status"], 400);
}

// ---- DELETE rules ----

#[tokio::test]
async fn delete_count_zero_is_a_400() {
    let fx = open().await;
    fx.seed().await;
    let err = fx
        .delete(&format!("count=0&find[date][$gte]={T}"))
        .await
        .expect_err("count=0");
    assert_eq!(error_json(err).await.0, 400);
    assert_eq!(fx.left().await, 5);
    fx.db.close().await;
}

#[tokio::test]
async fn delete_count_does_not_limit() {
    let fx = open().await;
    fx.seed().await;
    let n = fx
        .delete(&format!("count=1&find[date][$gte]={T}"))
        .await
        .expect("delete");
    assert_eq!(n, 4);
    fx.db.close().await;
}

#[tokio::test]
async fn delete_ignores_sort() {
    let fx = open().await;
    fx.seed().await;
    let n = fx
        .delete(&format!(
            "sort[date]=sideways&sort[sgv]=1&find[date][$gte]={T}"
        ))
        .await
        .expect("delete");
    assert_eq!(n, 4);
    fx.db.close().await;
}

#[tokio::test]
async fn delete_without_a_date_applies_the_default_window() {
    let fx = open().await;
    fx.seed().await;
    // No date term: the 4-day window keeps the five-day-old sgv.
    let n = fx.delete("find[type]=sgv").await.expect("type");
    assert_eq!(n, 3);
    assert_eq!(fx.left().await, 2);
    fx.db.close().await;
}

#[tokio::test]
async fn delete_find_keeps_a_sent_type() {
    let fx = open().await;
    fx.seed().await;
    let n = fx
        .delete("find[type]=mbg&find[date][$gte]=0")
        .await
        .expect("find");
    assert_eq!(n, 1);
    fx.db.close().await;
}

#[tokio::test]
async fn delete_refused_operator_is_a_400() {
    let fx = open().await;
    fx.seed().await;
    let err = fx.delete("find[sgv][$where]=1").await.expect_err("refused");
    assert_eq!(error_json(err).await.0, 400);
    assert_eq!(fx.left().await, 5);
    fx.db.close().await;
}

#[tokio::test]
async fn delete_records_one_audit_row_per_chunk() {
    let fx = open_with_chunk(2).await;
    fx.seed().await;
    let before = fx.entries_audit_rows().await;
    let n = fx.delete("find[date][$gte]=0").await.expect("chunked");
    assert_eq!(n, 5);
    assert_eq!(fx.entries_audit_rows().await - before, 3);
    fx.db.close().await;
}

// ---- log content: SQLite code, pipeline and query refusals, delete failures ----

/// A real SQLite error (no such table: result code 1), so the log can carry its code.
async fn sqlite_error(pool: &SqlitePool) -> sqlx::Error {
    sqlx::query("SELECT * FROM no_such_table")
        .execute(pool)
        .await
        .expect_err("missing table")
}

#[tokio::test]
async fn database_failures_log_the_sqlite_code() {
    let fx = open().await;
    assert_storage_failure(NsEntriesError::Db(sqlite_error(fx.pool()).await), "Db").await;
    assert_storage_failure(
        NsEntriesError::Query(QueryError::Db(sqlite_error(fx.pool()).await)),
        "Query(Db)",
    )
    .await;
    assert_storage_failure(
        NsEntriesError::Core(EntriesError::Db(sqlite_error(fx.pool()).await)),
        "Core(Db)",
    )
    .await;
    let (logs, guard) = capture_logs();
    let _ = V1Error::from(NsEntriesError::Db(sqlite_error(fx.pool()).await));
    drop(guard);
    let text = logs.text();
    assert!(text.contains("code=\"1\""), "{text}");
    assert!(!text.contains("no_such_table"), "{text}");
    fx.db.close().await;
}

#[tokio::test]
async fn pipeline_refusal_logs_variant_and_path_at_warn_without_the_value() {
    let fx = open().await;
    let (logs, guard) = capture_logs();
    let Err(err) = fx
        .entries
        .post(
            test_audit_context(),
            Bytes::from(json!([{"date": T, "sgv": {"leak": "value-xyz"}}]).to_string()),
        )
        .await
    else {
        panic!("an object sgv must be refused");
    };
    drop(guard);
    let (status, _) = error_json(err).await;
    assert_eq!(status, 400);
    let text = logs.text();
    assert!(text.contains("WARN"), "{text}");
    assert!(text.contains("variant=\"Field\""), "{text}");
    assert!(text.contains("[0].sgv"), "{text}");
    assert!(
        !text.contains("value-xyz") && !text.contains("leak"),
        "{text}"
    );
    fx.db.close().await;
}

#[tokio::test]
async fn delete_query_refusal_logs_at_warn() {
    let fx = open().await;
    let (logs, guard) = capture_logs();
    let err = fx
        .delete("find[sgv][$regex]=(&find[date][$gte]=0")
        .await
        .expect_err("bad regex");
    drop(guard);
    assert_eq!(error_json(err).await.0, 400);
    let text = logs.text();
    assert!(text.contains("WARN"), "{text}");
    assert!(!text.contains("ERROR"), "{text}");
    assert!(text.contains("variant=\"Query\""), "{text}");
    assert!(!text.contains("$regex=("), "{text}");
    fx.db.close().await;
}

#[tokio::test]
async fn delete_storage_failure_is_logged_at_error_once() {
    let fx = open().await;
    fx.seed().await;
    sqlx::query(
        "CREATE TRIGGER fail_delete BEFORE DELETE ON entries BEGIN SELECT RAISE(ABORT, 't'); END",
    )
    .execute(fx.pool())
    .await
    .expect("trigger");
    let (logs, guard) = capture_logs();
    let err = fx
        .delete("find[date][$gte]=0")
        .await
        .expect_err("trigger aborts");
    drop(guard);
    assert_eq!(error_json(err).await, (500, mongo_body()));
    let text = logs.text();
    assert_eq!(text.matches("ERROR").count(), 1, "{text}");
    assert!(text.contains("delete-by-filter chunk failed"), "{text}");
    let error_line = text
        .lines()
        .find(|line| line.contains("ERROR"))
        .unwrap_or_default();
    assert!(error_line.contains("code="), "{text}");
    assert!(text.contains("DEBUG"), "{text}");
    fx.db.close().await;
}

#[path = "entries_credentials_tests.rs"]
mod credentials;
