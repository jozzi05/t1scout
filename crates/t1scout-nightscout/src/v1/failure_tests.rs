//! Pins the v1 facade log lines (target, level, message, fields) and the shared helpers.

use std::sync::Arc;

use axum::body::{Bytes, to_bytes};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use serde_json::Value;
use t1scout_core::audit::test_audit_context;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::id::IdSource;
use t1scout_core::query::{InvalidQuery, QueryError};
use t1scout_core::test_db::{self, TestDb, capture_logs};
use t1scout_core::time::EpochMillis;

use super::sqlite_code;

use crate::entries::{EntriesStore, NsEntriesError};
use crate::ids::NsIdSource;
use crate::pipeline::parse::parse_body;
use crate::profile::translate::ProfileTranslateError;
use crate::profile::{NsProfileError, NsProfileStore};
use crate::v1::V1Error;
use crate::v1::entries::V1Entries;
use crate::v1::profile::V1Profile;

const T: i64 = 1_768_464_000_000;

fn clock() -> Clock {
    Clock::fixed(EpochMillis::new(T + 1_000))
}

fn entries_facade(db: &TestDb) -> V1Entries {
    let clock = clock();
    let store = EntriesStore::new(
        db.pool.clone(),
        clock.clone(),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    V1Entries::with_store(store, clock)
}

fn profile_facade(db: &TestDb) -> V1Profile {
    let clock = clock();
    let store = NsProfileStore::new(
        db.pool.clone(),
        clock.clone(),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    V1Profile::with_store(store, clock)
}

async fn payload_json(payload: crate::v1::V1Payload) -> (u16, Value) {
    let response = payload.into_response();
    let status = response.status().as_u16();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    (status, serde_json::from_slice(&bytes).expect("json"))
}

fn error_line(text: &str) -> &str {
    text.lines()
        .find(|line| line.contains("ERROR"))
        .unwrap_or_default()
}

fn warn_line(text: &str) -> &str {
    text.lines()
        .find(|line| line.contains("WARN"))
        .unwrap_or_default()
}

fn mongo_body() -> Value {
    serde_json::json!({"status": 500, "message": "Mongo Error", "description": "storage error"})
}

#[test]
fn storage_failure_logs_the_variant_at_error_without_a_code_and_answers_mongo_error() {
    let (logs, guard) = capture_logs();
    let error = storage_failure!("v1 entries request failed", "X");
    drop(guard);
    let text = logs.text();
    assert_eq!(text.matches("ERROR").count(), 1, "{text}");
    assert!(text.contains("variant=\"X\""), "{text}");
    assert!(!text.contains("code="), "{text}");
    assert_eq!(error.status_and_body(), (500, mongo_body()));
}

#[tokio::test]
async fn storage_failure_logs_the_sqlite_result_code() {
    let db = test_db::open().await;
    let err = sqlx::query("SELECT * FROM no_such_table")
        .execute(&db.pool)
        .await
        .expect_err("missing table");
    let (logs, guard) = capture_logs();
    let error = storage_failure!("v1 entries request failed", "Db", sqlite_code(&err));
    drop(guard);
    let text = logs.text();
    assert!(text.contains("ERROR"), "{text}");
    assert!(text.contains("code=\"1\""), "{text}");
    assert!(!text.contains("no_such_table"), "{text}");
    assert_eq!(error.status_and_body(), (500, mongo_body()));
    db.close().await;
}

#[test]
fn log_storage_failure_logs_once_and_leaves_the_answer_to_the_caller() {
    let (logs, guard) = capture_logs();
    log_storage_failure!("v1 profile read failed", "Db", None);
    let error = V1Error::Status {
        status: StatusCode::INTERNAL_SERVER_ERROR,
        message: "Query Error",
        description: None,
    };
    drop(guard);
    let text = logs.text();
    assert_eq!(text.matches("ERROR").count(), 1, "{text}");
    assert!(text.contains("v1 profile read failed"), "{text}");
    assert!(text.contains("variant=\"Db\""), "{text}");
    assert_eq!(
        error.status_and_body(),
        (
            500,
            serde_json::json!({"status": 500, "message": "Query Error"})
        )
    );
}

#[test]
fn engine_refusal_of_a_client_cap_is_400_at_warn_and_skips_the_bug_arm() {
    let (logs, guard) = capture_logs();
    let error = engine_refusal!(
        InvalidQuery::TooManyLeaves,
        storage_failure!("v1 entries request failed", "Query(Invalid)")
    );
    drop(guard);
    let text = logs.text();
    assert_eq!(text.matches("WARN").count(), 1, "{text}");
    assert!(
        text.contains("v1 query refused variant=\"Query(Invalid)\""),
        "{text}"
    );
    assert!(!text.contains("ERROR"), "{text}");
    assert_eq!(error.status_and_body().0, 400);
}

#[test]
fn engine_refusal_of_our_own_clamp_answers_the_bug_arm() {
    let (logs, guard) = capture_logs();
    let limit = engine_refusal!(
        InvalidQuery::Limit,
        storage_failure!("v1 entries request failed", "Query(Invalid)")
    );
    let delete_rows = engine_refusal!(
        InvalidQuery::DeleteRows,
        storage_failure!("v1 entries request failed", "Query(Invalid)")
    );
    drop(guard);
    let text = logs.text();
    assert_eq!(text.matches("ERROR").count(), 2, "{text}");
    assert!(!text.contains("WARN"), "{text}");
    assert_eq!(limit.status_and_body(), (500, mongo_body()));
    assert_eq!(delete_rows.status_and_body(), (500, mongo_body()));
}

#[tokio::test]
async fn entries_failures_keep_the_entries_target_and_message() {
    let (logs, guard) = capture_logs();
    let _ = V1Error::from(NsEntriesError::Db(sqlx::Error::PoolTimedOut));
    drop(guard);
    let text = logs.text();
    assert!(
        text.contains("t1scout_nightscout::v1::entries: v1 entries request failed variant=\"Db\""),
        "{text}"
    );
    assert!(text.contains("ERROR"), "{text}");
    assert!(!error_line(&text).contains("code="), "{text}");

    let db = test_db::open().await;
    let err = sqlx::query("SELECT * FROM no_such_table")
        .execute(&db.pool)
        .await
        .expect_err("missing table");
    let (logs, guard) = capture_logs();
    let _ = V1Error::from(NsEntriesError::Db(err));
    drop(guard);
    let text = logs.text();
    assert!(
        text.contains("t1scout_nightscout::v1::entries: v1 entries request failed variant=\"Db\""),
        "{text}"
    );
    assert!(text.contains("ERROR"), "{text}");
    assert!(text.contains("code=\"1\""), "{text}");
    assert!(!text.contains("no_such_table"), "{text}");

    let (logs, guard) = capture_logs();
    let _ = V1Error::from(NsEntriesError::Query(QueryError::Invalid(
        InvalidQuery::TooDeep,
    )));
    drop(guard);
    let text = logs.text();
    assert!(text.contains("WARN"), "{text}");
    assert!(!text.contains("ERROR"), "{text}");
    assert!(
        text.contains(
            "t1scout_nightscout::v1::entries: v1 query refused variant=\"Query(Invalid)\""
        ),
        "{text}"
    );

    let (logs, guard) = capture_logs();
    let _ = V1Error::from(NsEntriesError::Query(QueryError::Invalid(
        InvalidQuery::Limit,
    )));
    drop(guard);
    let text = logs.text();
    assert!(text.contains("ERROR"), "{text}");
    assert!(
        text.contains(
            "t1scout_nightscout::v1::entries: v1 entries request failed variant=\"Query(Invalid)\""
        ),
        "{text}"
    );
    assert!(!error_line(&text).contains("code="), "{text}");
    db.close().await;
}

#[tokio::test]
async fn profile_failures_keep_the_profile_target_and_message() {
    let (logs, guard) = capture_logs();
    let _ = V1Error::from(NsProfileError::TooMany);
    drop(guard);
    let text = logs.text();
    assert!(text.contains("ERROR"), "{text}");
    assert!(
        text.contains(
            "t1scout_nightscout::v1::profile: v1 profile request failed variant=\"TooMany\""
        ),
        "{text}"
    );

    let (logs, guard) = capture_logs();
    let _ = V1Error::from(NsProfileError::DuplicateId);
    drop(guard);
    let text = logs.text();
    assert!(text.contains("WARN"), "{text}");
    assert!(!text.contains("ERROR"), "{text}");
    assert!(
        text.contains(
            "t1scout_nightscout::v1::profile: v1 profile request failed variant=\"DuplicateId\""
        ),
        "{text}"
    );

    let (logs, guard) = capture_logs();
    let _ = V1Error::from(NsProfileError::Query(QueryError::Invalid(
        InvalidQuery::TooDeep,
    )));
    drop(guard);
    let text = logs.text();
    assert!(text.contains("WARN"), "{text}");
    assert!(!text.contains("ERROR"), "{text}");
    assert!(
        text.contains("t1scout_nightscout::v1::profile: v1 query refused"),
        "{text}"
    );
    assert!(
        warn_line(&text).contains("variant=\"Query(Invalid)\""),
        "{text}"
    );

    let (logs, guard) = capture_logs();
    let _ = V1Error::from(NsProfileError::Query(QueryError::Invalid(
        InvalidQuery::Limit,
    )));
    drop(guard);
    let text = logs.text();
    assert!(text.contains("ERROR"), "{text}");
    assert!(
        text.contains(
            "t1scout_nightscout::v1::profile: v1 profile request failed variant=\"Query(Invalid)\""
        ),
        "{text}"
    );
    assert!(!error_line(&text).contains("code="), "{text}");
}

#[tokio::test]
async fn profile_read_failures_keep_the_read_message() {
    let db = test_db::open().await;
    let profile = profile_facade(&db);
    db.pool.close().await;

    let (logs, guard) = capture_logs();
    let err = profile.current().await.err().expect("closed pool");
    drop(guard);
    assert_eq!(
        err.status_and_body(),
        (
            500,
            serde_json::json!({"status": 500, "message": "Internal Server Error"})
        )
    );
    let text = logs.text();
    assert!(text.contains("ERROR"), "{text}");
    let line = error_line(&text);
    assert!(
        line.contains("t1scout_nightscout::v1::profile: v1 profile read failed variant=\"Db\""),
        "{text}"
    );
    assert!(!line.contains("code="), "{text}");

    let (logs, guard) = capture_logs();
    let payload = profile.list("count=1").await.expect("list");
    drop(guard);
    assert_eq!(payload_json(payload).await, (200, Value::Null));
    let text = logs.text();
    assert!(text.contains("ERROR"), "{text}");
    let line = error_line(&text);
    assert!(
        line.contains("t1scout_nightscout::v1::profile: v1 profile read failed variant=\"Db\""),
        "{text}"
    );
}

#[tokio::test]
async fn pipeline_refusals_keep_the_v1_target() {
    let db = test_db::open().await;
    let entries = entries_facade(&db);
    let profile = profile_facade(&db);
    let body = Bytes::from_static(b"{");

    let (logs, guard) = capture_logs();
    let err = entries
        .post(test_audit_context(), body.clone())
        .await
        .err()
        .expect("syntax");
    drop(guard);
    assert_eq!(err.status_and_body().0, 400);
    let text = logs.text();
    assert!(text.contains("WARN"), "{text}");
    assert!(
        text.contains("t1scout_nightscout::v1: v1 body refused variant=\"Syntax\""),
        "{text}"
    );

    let err = profile
        .post(test_audit_context(), body)
        .await
        .err()
        .expect("syntax");
    assert_eq!(err.status_and_body().0, 400);
    // `V1Profile::post` parses on the blocking pool; `capture_logs` is thread-local, so the same
    // Syntax conversion is logged on this thread.
    let syntax = parse_body(b"{").expect_err("syntax");
    let (logs, guard) = capture_logs();
    let _ = V1Error::from(ProfileTranslateError::Pipeline(syntax));
    drop(guard);
    let text = logs.text();
    assert!(text.contains("WARN"), "{text}");
    assert!(
        text.contains("t1scout_nightscout::v1: v1 body refused variant=\"Syntax\""),
        "{text}"
    );
    db.close().await;
}
