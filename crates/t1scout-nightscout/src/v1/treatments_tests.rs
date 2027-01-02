//! `V1Treatments::list` tests (#144): `plan_read` (count defaults, `count=0`, ascending cap, refused operators), order,
//! soft-deleted rows, keyset paging, the `Query Error` answers before the first byte and the aborted body after it.
//! Synthetic values only.

use std::sync::Arc;
use std::time::Duration;

use axum::body::to_bytes;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use t1scout_core::audit::test_audit_context;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::glucose::GlucoseUnit;
use t1scout_core::id::IdSource;
use t1scout_core::query::{Dir, InvalidQuery, MAX_LIMIT, QueryError};
use t1scout_core::test_db::{self, TestDb, capture_logs};
use t1scout_core::time::{DocInstant, EpochMillis};

use super::{V1Treatments, plan_read, read_failure};
use crate::ids::NsIdSource;
use crate::pipeline::field::V1WriteCtx;
use crate::treatments::{NsTreatmentsError, TreatmentsStore, prepare_v1_treatments_post_sync};
use crate::v1::V1Error;
use crate::v1::stream::READ_DEADLINE;
use crate::v1_query::COUNT_CLAMP;

/// 2026-01-15T08:00:00.000Z.
const T: i64 = 1_768_464_000_000;
const MINUTE: i64 = 60_000;
const BODY_LIMIT: usize = 64 * 1024 * 1024;

fn now() -> EpochMillis {
    EpochMillis::new(T + 1_000)
}

struct Fx {
    db: TestDb,
    store: TreatmentsStore,
    treatments: V1Treatments,
}

async fn open() -> Fx {
    let db = test_db::open().await;
    let store = TreatmentsStore::new(
        db.pool.clone(),
        Clock::fixed(now()),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    let treatments = V1Treatments::with_store(store.clone(), Clock::fixed(now()));
    Fx {
        db,
        store,
        treatments,
    }
}

impl Fx {
    /// Writes `body` through the v1 pipeline and store (the POST route arrives later).
    async fn post(&self, body: &Value) {
        let ctx = V1WriteCtx {
            now: DocInstant::new(now().get()).expect("instant"),
            site_units: GlucoseUnit::MgDl,
        };
        let docs =
            prepare_v1_treatments_post_sync(body.to_string().as_bytes(), ctx).expect("prepare");
        self.store
            .write_v1(test_audit_context(), docs)
            .await
            .expect("write");
    }

    async fn list(&self, query: &str) -> Result<Response, V1Error> {
        Ok(self
            .treatments
            .list(query, &HeaderMap::new())
            .await?
            .into_response())
    }

    async fn docs(&self, query: &str) -> Value {
        let response = self.list(query).await.expect("list");
        assert_eq!(response.status(), 200);
        let bytes = to_bytes(response.into_body(), BODY_LIMIT)
            .await
            .expect("body");
        serde_json::from_slice(&bytes).expect("JSON array")
    }
}

fn iso(ms: i64) -> String {
    crate::doc::iso_utc(ms)
}

/// `n` notes one minute apart, newest at `T`.
async fn seed_minutes(fx: &Fx, n: i64) {
    let docs: Vec<Value> = (0..n)
        .map(|i| json!({"eventType": "Note", "notes": "synthetic", "created_at": iso(T - i * MINUTE)}))
        .collect();
    fx.post(&Value::Array(docs)).await;
}

fn created(docs: &Value) -> Vec<String> {
    docs.as_array()
        .expect("array")
        .iter()
        .map(|doc| doc["created_at"].as_str().expect("created_at").to_owned())
        .collect()
}

async fn error_json(error: V1Error) -> (u16, Value) {
    let response = error.into_response();
    let status = response.status().as_u16();
    let bytes = to_bytes(response.into_body(), BODY_LIMIT)
        .await
        .expect("body");
    (status, serde_json::from_slice(&bytes).expect("json"))
}

fn query_error_body() -> Value {
    json!({"status": 500, "message": "Query Error", "description": "storage error"})
}

// ---- plan_read ----

#[test]
fn plan_read_default_count_is_100_without_find_and_1000_with_find() {
    let (without, _) = plan_read("", now()).expect("plan");
    assert_eq!(without.rows, 100);
    let (with, _) = plan_read("find[eventType]=Note", now()).expect("plan");
    assert_eq!(with.rows, 1_000);
    // v1-treatments-001 counts any `find`, also one that only names the window field.
    let (window, _) = plan_read("find[created_at][$gte]=2026-01-14", now()).expect("plan");
    assert_eq!(window.rows, 1_000);
}

#[test]
fn plan_read_count_zero_with_two_sided_window_is_unlimited() {
    let (selection, deprecation) = plan_read(
        "count=0&find[created_at][$gte]=2026-01-01&find[created_at][$lte]=2026-01-15",
        now(),
    )
    .expect("plan");
    assert_eq!(selection.rows, COUNT_CLAMP);
    assert!(deprecation.count_zero);
}

#[test]
fn plan_read_ascending_is_one_page_at_most() {
    let (selection, _) = plan_read("count=5000&sort[created_at]=1", now()).expect("plan");
    assert_eq!(selection.rows, MAX_LIMIT);
    assert_eq!(selection.query.sort[0].dir, Dir::Asc);
    let (descending, _) = plan_read("count=5000&sort[created_at]=-1", now()).expect("plan");
    assert_eq!(descending.rows, 5_000);
}

#[tokio::test]
async fn plan_read_refuses_not_operator() {
    let Err(err) = plan_read("find[carbs][$not]=5", now()) else {
        panic!("$not is refused");
    };
    assert_eq!(
        error_json(V1Error::Query(err)).await,
        (
            400,
            json!({
                "status": 400,
                "message": "Query operator $not is not supported by the Nightscout API v1 field filter. Supported \
                            operators: $and $or (top level), $eq $ne $gt $gte $lt $lte $in $nin $regex $options \
                            $exists $type (on a field)."
            })
        )
    );
}

#[test]
fn plan_read_accepts_or_and_exists() {
    for query in [
        // urchin U5.
        "find[insulin][$exists]=true&count=10",
        // Trio T2.
        "find[carbs][$exists]=true&find[$and][0][enteredBy][$ne]=Trio&find[$and][1][enteredBy][$ne]=synthetic\
         &find[created_at][$gt]=2026-01-14T00:00:00.000Z",
        "find[$or][0][eventType]=Note&find[$or][1][carbs][$gte]=10",
    ] {
        plan_read(query, now()).unwrap_or_else(|err| panic!("{query}: {err}"));
    }
}

#[tokio::test]
async fn plan_read_refuses_other_sort_fields() {
    let Err(err) = plan_read("sort[date]=1", now()) else {
        panic!("sort[date] is refused");
    };
    assert_eq!(
        error_json(V1Error::Query(err)).await,
        (
            400,
            json!({"status": 400, "message": "sort supports only one sort[created_at] key, with 1, -1, asc, desc, ascending or descending"})
        )
    );
}

// ---- list ----

#[tokio::test]
async fn list_is_newest_created_at_first_ties_by_id() {
    let fx = open().await;
    fx.post(&json!([
        {"eventType": "A", "created_at": iso(T - MINUTE)},
        {"eventType": "B", "created_at": iso(T - MINUTE)},
        {"eventType": "C", "created_at": iso(T)},
        {"eventType": "D", "created_at": iso(T - MINUTE)},
    ]))
    .await;
    let docs = fx.docs("").await;
    let events: Vec<&str> = docs
        .as_array()
        .expect("array")
        .iter()
        .map(|doc| doc["eventType"].as_str().expect("eventType"))
        .collect();
    // Equal `created_at`: the later-written row (the higher core id) first.
    assert_eq!(events, ["C", "D", "B", "A"]);
    fx.db.close().await;
}

#[tokio::test]
async fn list_hides_soft_deleted_unless_is_valid_named() {
    let fx = open().await;
    fx.post(&json!([
        {"eventType": "Live", "created_at": iso(T)},
        {"eventType": "Gone", "created_at": iso(T - MINUTE)},
    ]))
    .await;
    sqlx::query("UPDATE treatments SET deleted_at = ? WHERE event_type = 'Gone'")
        .bind(T)
        .execute(&fx.db.pool)
        .await
        .expect("soft delete");
    let live = fx.docs("").await;
    assert_eq!(live.as_array().expect("array").len(), 1);
    assert_eq!(live[0]["eventType"], "Live");
    let gone = fx.docs("find[isValid]=false").await;
    assert_eq!(gone.as_array().expect("array").len(), 1);
    assert_eq!(gone[0]["eventType"], "Gone");
    assert_eq!(gone[0]["isValid"], false);
    fx.db.close().await;
}

#[tokio::test]
async fn list_streams_several_pages_as_one_array() {
    let fx = open().await;
    seed_minutes(&fx, 2_100).await;
    let docs = fx.docs("count=2050").await;
    assert_eq!(
        created(&docs),
        (0..2_050).map(|i| iso(T - i * MINUTE)).collect::<Vec<_>>()
    );
    fx.db.close().await;
}

#[tokio::test]
async fn list_storage_failure_before_first_byte_is_500_query_error() {
    let fx = open().await;
    sqlx::query("ALTER TABLE ns_treatments RENAME TO ns_treatments_gone")
        .execute(&fx.db.pool)
        .await
        .expect("rename");
    let (logs, guard) = capture_logs();
    let err = fx.list("").await.expect_err("500");
    drop(guard);
    assert_eq!(error_json(err).await, (500, query_error_body()));
    let text = logs.text();
    assert_eq!(text.matches("ERROR").count(), 1, "{text}");
    assert!(text.contains("v1 treatments read failed"), "{text}");
    assert!(
        text.contains("t1scout_nightscout::v1::treatments"),
        "{text}"
    );
    assert!(text.contains("variant=\"Query(Db)\""), "{text}");
    assert!(text.contains("code=\"1\""), "{text}");
    assert!(!text.contains("ns_treatments"), "{text}");
    fx.db.close().await;
}

#[tokio::test]
async fn list_pool_failure_before_first_byte_is_500_query_error() {
    let fx = open().await;
    fx.db.pool.close().await;
    let (logs, guard) = capture_logs();
    let err = fx.list("").await.expect_err("500");
    drop(guard);
    assert_eq!(error_json(err).await, (500, query_error_body()));
    let text = logs.text();
    assert_eq!(text.matches("ERROR").count(), 1, "{text}");
    // The connection acquire fails: a `Db` error without a SQLite result code.
    assert!(text.contains("variant=\"Db\""), "{text}");
    assert!(!text.contains("code="), "{text}");
    fx.db.close().await;
}

/// A statement timeout before the first byte cannot be provoked deterministically, so this maps the store error directly.
#[tokio::test]
async fn read_failure_timeout_is_500_query_error() {
    let (logs, guard) = capture_logs();
    let err = read_failure(NsTreatmentsError::Query(QueryError::Timeout));
    drop(guard);
    assert_eq!(error_json(err).await, (500, query_error_body()));
    let text = logs.text();
    assert!(text.contains("ERROR"), "{text}");
    assert!(text.contains("variant=\"Query(Timeout)\""), "{text}");
}

#[tokio::test]
async fn read_failure_answers_every_other_variant_with_query_error() {
    for (err, variant) in [
        (
            NsTreatmentsError::Query(QueryError::Cursor),
            "Query(Cursor)",
        ),
        (NsTreatmentsError::MissingNsRow, "MissingNsRow"),
        (NsTreatmentsError::Internal, "Internal"),
        (
            NsTreatmentsError::Query(QueryError::Invalid(InvalidQuery::Limit)),
            "Query(Invalid)",
        ),
    ] {
        let (logs, guard) = capture_logs();
        let error = read_failure(err);
        drop(guard);
        let text = logs.text();
        assert!(text.contains(&format!("variant=\"{variant}\"")), "{text}");
        assert_eq!(error_json(error).await, (500, query_error_body()));
    }
}

#[tokio::test]
async fn read_failure_answers_a_client_engine_cap_with_400() {
    let error = read_failure(NsTreatmentsError::Query(QueryError::Invalid(
        InvalidQuery::TooManyBinds,
    )));
    assert_eq!(error_json(error).await.0, 400);
}

#[tokio::test]
async fn treatments_read_aborts_after_first_byte_on_page_failure() {
    let fx = open().await;
    seed_minutes(&fx, 1_500).await;
    let response = fx.list("count=1500").await.expect("list");
    fx.db.pool.close().await;
    let (logs, _guard) = capture_logs();
    let mut body = response.into_body().into_data_stream();
    let mut sent = Vec::new();
    let mut failed = false;
    while let Some(frame) = futures_util::StreamExt::next(&mut body).await {
        match frame {
            Ok(bytes) => sent.extend_from_slice(&bytes),
            Err(_) => failed = true,
        }
    }
    assert!(failed, "the body ends with an error");
    assert!(serde_json::from_slice::<Value>(&sent).is_err());
    assert!(sent.starts_with(b"[") && !sent.ends_with(b"]"));
    let text = logs.text();
    assert!(text.contains("ERROR"), "{text}");
    assert!(
        text.contains("v1 read failed after the first page"),
        "{text}"
    );
    assert!(text.contains("collection=\"treatments\""), "{text}");
    assert!(text.contains("variant=\"Db\""), "{text}");
    assert!(text.contains("rows_sent=1000"), "{text}");
    fx.db.close().await;
}

#[tokio::test]
async fn treatments_read_aborts_at_deadline() {
    let fx = open().await;
    seed_minutes(&fx, 1_500).await;
    let response = fx.list("count=1500").await.expect("list");
    tokio::time::pause();
    tokio::time::advance(READ_DEADLINE + Duration::from_secs(1)).await;
    let (logs, _guard) = capture_logs();
    let result = to_bytes(response.into_body(), BODY_LIMIT).await;
    assert!(result.is_err());
    let text = logs.text();
    assert!(text.contains("WARN"), "{text}");
    assert!(
        text.contains("v1 read stopped at the 30 s deadline"),
        "{text}"
    );
    assert!(text.contains("collection=\"treatments\""), "{text}");
    tokio::time::resume();
    fx.db.close().await;
}
