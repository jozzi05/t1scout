//! `V1Profile` facade tests (#153): the POST answer built from the stored rows, the request clock, all-or-nothing
//! batches, the document cap, the `/profile/current` error body, the `/profile` cap, `null` answer and bytes, and the
//! `/profiles` error split and tie direction.

use std::sync::Arc;

use axum::body::{Bytes, to_bytes};
use axum::response::IntoResponse;
use serde_json::{Value, json};
use sqlx::SqlitePool;
use t1scout_core::audit::test_audit_context;
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::db::WriteTx;
use t1scout_core::glucose::GlucoseUnit;
use t1scout_core::id::CoreId;
use t1scout_core::id::IdSource;
use t1scout_core::profile::{self as core, ProfileValues, ProfileWrite, Validity};
use t1scout_core::query::{
    DEFAULT_STATEMENT_BUDGET, Dir, Filter, InvalidQuery, QueryError, Visibility,
};
use t1scout_core::test_db::{self, TestDb, capture_logs};
use t1scout_core::time::{DocInstant, EpochMillis};

use super::{V1Profile, profiles_read_error, v1_document, write_documents};
use crate::ids::NsIdSource;
use crate::profile::{NsProfileError, NsProfileStore};
use crate::v1::{V1Error, V1Payload};
use crate::v1_query::ParseError;

/// 2026-01-15T08:00:00.000Z.
const T: i64 = 1_768_464_000_000;
const NOW: i64 = T + 1_000;

struct Fx {
    db: TestDb,
    profile: V1Profile,
}

async fn open() -> Fx {
    let db = test_db::open().await;
    let clock = Clock::fixed(EpochMillis::new(NOW));
    let store = NsProfileStore::new(
        db.pool.clone(),
        clock.clone(),
        Arc::new(DriftWarner::new()),
        IdSource::sequence(T as u64, 1),
        NsIdSource::sequence(1_768_464_000, 1),
        ChangeFeed::new(),
    );
    Fx {
        db,
        profile: V1Profile::with_store(store, clock),
    }
}

impl Fx {
    fn pool(&self) -> &SqlitePool {
        &self.db.pool
    }

    async fn post(&self, body: &Value) -> Result<Value, V1Error> {
        let payload = self
            .profile
            .post(test_audit_context(), Bytes::from(body.to_string()))
            .await?;
        let (status, json) = payload_json(payload).await;
        assert_eq!(status, 200);
        Ok(json)
    }

    async fn rows(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM profile")
            .fetch_one(self.pool())
            .await
            .expect("count")
    }

    async fn audit_rows(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE subject = 'profile'")
            .fetch_one(self.pool())
            .await
            .expect("audit")
    }
}

async fn payload_json(payload: V1Payload) -> (u16, Value) {
    let response = payload.into_response();
    let status = response.status().as_u16();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    (status, serde_json::from_slice(&bytes).expect("json"))
}

/// A Loop L7-shaped profile (generated values): string spellings, `loopSettings`, one store.
fn loop_profile() -> Value {
    json!({
        "defaultProfile": "Default",
        "startDate": "2026-01-15T07:00:00Z",
        "created_at": "2026-01-15T07:00:00.000Z",
        "units": "mg/dL",
        "enteredBy": "Loop",
        "loopSettings": {"dosingEnabled": true, "maximumBolus": 5},
        "store": {
            "Default": {
                "dia": 6,
                "carbs_hr": "0",
                "delay": "0",
                "timezone": "ETC/GMT+0",
                "units": "mg/dL",
                "basal": [{"time": "00:00", "value": 0.8, "timeAsSeconds": 0}],
                "carbratio": [{"time": "00:00", "value": 10, "timeAsSeconds": 0}],
                "sens": [{"time": "00:00", "value": 45, "timeAsSeconds": 0}],
                "target_low": [{"time": "00:00", "value": 100, "timeAsSeconds": 0}],
                "target_high": [{"time": "00:00", "value": 110, "timeAsSeconds": 0}]
            }
        }
    })
}

#[tokio::test]
async fn post_answers_the_stored_documents_with_server_stamps() {
    let fx = open().await;
    let answer = fx.post(&loop_profile()).await.expect("post");
    let id = answer[0]["_id"].as_str().expect("_id").to_owned();
    assert_eq!(id.len(), 24);
    let expected = json!([{
        "_id": id,
        "defaultProfile": "Default",
        "startDate": "2026-01-15T07:00:00.000Z",
        "created_at": "2026-01-15T07:00:00.000Z",
        "units": "mg/dL",
        "enteredBy": "Loop",
        "loopSettings": {"dosingEnabled": true, "maximumBolus": 5},
        "srvModified": NOW,
        "srvCreated": NOW,
        "store": {
            "Default": {
                "dia": 6,
                "carbs_hr": "0",
                "delay": "0",
                "timezone": "ETC/GMT+0",
                "units": "mg/dL",
                "basal": [{"time": "00:00", "value": 0.8, "timeAsSeconds": 0}],
                "carbratio": [{"time": "00:00", "value": 10, "timeAsSeconds": 0}],
                "sens": [{"time": "00:00", "value": 45, "timeAsSeconds": 0}],
                "target_low": [{"time": "00:00", "value": 100, "timeAsSeconds": 0}],
                "target_high": [{"time": "00:00", "value": 110, "timeAsSeconds": 0}]
            }
        }
    }]);
    assert_eq!(answer, expected);
    fx.db.close().await;
}

#[tokio::test]
async fn post_missing_created_at_is_the_request_clock() {
    let fx = open().await;
    let mut absent = loop_profile();
    absent
        .as_object_mut()
        .expect("object")
        .shift_remove("created_at");
    let mut falsy = loop_profile();
    falsy["created_at"] = json!("");
    let answer = fx.post(&json!([absent, falsy])).await.expect("post");
    assert_eq!(answer[0]["created_at"], "2026-01-15T08:00:01.000Z");
    assert_eq!(answer[1]["created_at"], "2026-01-15T08:00:01.000Z");
    fx.db.close().await;
}

#[tokio::test]
async fn post_batch_is_all_or_nothing() {
    let fx = open().await;
    let mut bad = loop_profile();
    bad["startDate"] = json!(true);
    let err = fx
        .post(&json!([loop_profile(), bad]))
        .await
        .expect_err("400");
    let (status, body) = err.status_and_body();
    assert_eq!(status, 400);
    assert!(
        body.to_string().contains("startDate"),
        "names the field: {body}"
    );
    assert_eq!(fx.rows().await, 0);
    assert_eq!(fx.audit_rows().await, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn post_over_10000_documents_is_400_too_many_profiles() {
    let fx = open().await;
    let docs = Value::Array(vec![json!({}); 10_001]);
    let err = fx.post(&docs).await.expect_err("too many");
    let (status, body) = err.status_and_body();
    assert_eq!(status, 400);
    assert_eq!(body["message"], "Too many profiles");
    assert_eq!(fx.rows().await, 0);
    fx.db.close().await;
}

#[tokio::test]
async fn post_stored_id_is_500_mongo_error() {
    let fx = open().await;
    let answer = fx.post(&loop_profile()).await.expect("post");
    let mut again = loop_profile();
    again["_id"] = json!(answer[0]["_id"].as_str().expect("_id").to_uppercase());
    let err = fx.post(&again).await.expect_err("duplicate");
    let (status, body) = err.status_and_body();
    assert_eq!(status, 500);
    assert_eq!(body["message"], "Mongo Error");
    assert_eq!(fx.rows().await, 1);
    fx.db.close().await;
}

#[tokio::test]
async fn current_read_error_is_500_internal_server_error() {
    let fx = open().await;
    fx.pool().close().await;
    let err = fx.profile.current().await.err().expect("closed pool");
    assert_eq!(
        err.status_and_body(),
        (
            500,
            json!({"status": 500, "message": "Internal Server Error"})
        )
    );
}

// ---- GET /profile ----

impl Fx {
    async fn list(&self, raw_query: &str) -> Value {
        let payload = self.profile.list(raw_query).await.expect("list");
        let (status, json) = payload_json(payload).await;
        assert_eq!(status, 200);
        json
    }

    /// `n` Loop-shaped profiles, one minute apart, in one POST.
    async fn post_many(&self, n: i64) {
        let docs: Vec<Value> = (0..n)
            .map(|i| {
                let mut doc = loop_profile();
                doc["startDate"] = json!(T - i * 60_000);
                doc
            })
            .collect();
        self.post(&Value::Array(docs)).await.expect("post");
    }
}

#[tokio::test]
async fn list_read_error_is_200_null() {
    let fx = open().await;
    fx.pool().close().await;
    assert_eq!(fx.list("count=1").await, Value::Null);
}

#[tokio::test]
async fn list_core_row_without_ns_profile_is_200_null() {
    let fx = open().await;
    fx.post(&loop_profile()).await.expect("post");
    let mut tx = WriteTx::begin_for_tests(fx.pool(), ChangeFeed::new())
        .await
        .expect("begin");
    let core_only = ProfileWrite::Insert {
        id: CoreId::from_bytes([9; 16]),
        values: ProfileValues {
            recorded_at: DocInstant::new(T).expect("instant"),
            valid_from: DocInstant::new(T).ok(),
            default_store: None,
            units: GlucoseUnit::MgDl,
            stores: Vec::new(),
        },
        validity: Validity::Valid,
    };
    core::write(
        &mut tx,
        EpochMillis::new(NOW),
        &DriftWarner::new(),
        &[core_only],
    )
    .await
    .expect("core-only row");
    tx.commit().await.expect("commit");
    assert_eq!(fx.list("").await, Value::Null);
    fx.db.close().await;
}

#[tokio::test]
async fn list_answers_at_most_1000() {
    let fx = open().await;
    fx.post_many(1_001).await;
    let docs = fx.list("count=5000").await;
    assert_eq!(docs.as_array().expect("array").len(), 1_000);
    fx.db.close().await;
}

#[tokio::test]
async fn list_count_zero_with_a_start_date_window_is_1000() {
    let fx = open().await;
    fx.post_many(1_001).await;
    let docs = fx
        .list("count=0&find[startDate][$gte]=2020-01-01&find[startDate][$lte]=2030-01-01")
        .await;
    assert_eq!(docs.as_array().expect("array").len(), 1_000);
    fx.db.close().await;
}

#[tokio::test]
async fn write_documents_equals_serialising_the_values() {
    let fx = open().await;
    assert_eq!(write_documents(&[]).expect("empty").as_ref(), b"[]");
    fx.post_many(3).await;
    let stored = fx
        .profile
        .store
        .list(
            Filter::And(Vec::new()),
            Visibility::Live,
            Dir::Desc,
            10,
            DEFAULT_STATEMENT_BUDGET,
        )
        .await
        .expect("list");
    assert_eq!(stored.len(), 3);
    let values = Value::Array(stored.iter().map(v1_document).collect());
    assert_eq!(
        write_documents(&stored).expect("bytes").as_ref(),
        serde_json::to_vec(&values).expect("vec")
    );
    fx.db.close().await;
}

#[tokio::test]
async fn list_answer_is_the_stored_documents_newest_first() {
    let fx = open().await;
    fx.post_many(3).await;
    let stored = fx
        .profile
        .store
        .list(
            Filter::And(Vec::new()),
            Visibility::Live,
            Dir::Desc,
            10,
            DEFAULT_STATEMENT_BUDGET,
        )
        .await
        .expect("list");
    let values = Value::Array(stored.iter().map(v1_document).collect());
    assert_eq!(fx.list("").await, values);
    fx.db.close().await;
}

// ---- DELETE ----

/// v1-profile-040: a storage failure still answers `200 {}`.
#[tokio::test]
async fn delete_by_id_storage_failure_still_answers_empty_object() {
    let fx = open().await;
    fx.pool().close().await;
    let payload = fx
        .profile
        .delete_by_id(test_audit_context(), "65a000000000000000000001", "")
        .await
        .expect("200");
    assert_eq!(payload_json(payload).await, (200, json!({})));
}

/// v1-profile-041: a failed prune boundary read answers 500 `Mongo Error`, logged at `error` once by the facade.
#[tokio::test]
async fn prune_boundary_failure_is_mongo_error_logged_once() {
    let fx = open().await;
    fx.pool().close().await;
    let (logs, guard) = capture_logs();
    let err = fx
        .profile
        .prune(test_audit_context(), "")
        .await
        .err()
        .expect("closed pool");
    drop(guard);
    assert_eq!(err.status_and_body().0, 500);
    assert!(matches!(err, V1Error::Mongo), "{err:?}");
    let text = logs.text();
    assert_eq!(text.matches("ERROR").count(), 1, "{text}");
    assert!(text.contains("v1 profile request failed"), "{text}");
}

/// v1-profile-041: a failed prune chunk answers 500 `Mongo Error` and is logged at `error` once, by
/// delete-by-filter with the SQLite code; the facade adds only a `debug` line.
#[tokio::test]
async fn prune_storage_failure_is_logged_at_error_once() {
    let fx = open().await;
    let docs = Value::Array((0..11).map(|_| loop_profile()).collect());
    fx.post(&docs).await.expect("post");
    sqlx::query(
        "CREATE TRIGGER fail_delete BEFORE DELETE ON profile BEGIN SELECT RAISE(ABORT, 't'); END",
    )
    .execute(fx.pool())
    .await
    .expect("trigger");
    let (logs, guard) = capture_logs();
    let err = fx
        .profile
        .prune(test_audit_context(), "keep=10")
        .await
        .err()
        .expect("trigger aborts");
    drop(guard);
    assert!(matches!(err, V1Error::Mongo), "{err:?}");
    let text = logs.text();
    assert_eq!(text.matches("ERROR").count(), 1, "{text}");
    assert!(text.contains("delete-by-filter chunk failed"), "{text}");
    let error_line = text
        .lines()
        .find(|line| line.contains("ERROR"))
        .unwrap_or_default();
    assert!(error_line.contains("code="), "{text}");
    assert!(text.contains("DEBUG"), "{text}");
    assert_eq!(fx.rows().await, 11);
}

// ---- GET /profiles ----

impl Fx {
    async fn list_query(&self, raw_query: &str) -> Result<Value, V1Error> {
        let (status, json) = payload_json(self.profile.list_query(raw_query).await?).await;
        assert_eq!(status, 200);
        Ok(json)
    }
}

fn unable_to_read_profiles() -> (u16, Value) {
    (
        500,
        json!({"status": 500, "message": "Unable to read profiles"}),
    )
}

#[tokio::test]
async fn profiles_storage_failure_is_500_unable_to_read_profiles() {
    let fx = open().await;
    fx.pool().close().await;
    let err = fx.list_query("").await.expect_err("closed pool");
    assert_eq!(err.status_and_body(), unable_to_read_profiles());
}

#[tokio::test]
async fn profiles_bad_date_operand_is_400() {
    let fx = open().await;
    let err = fx
        .list_query("find[startDate][$gte]=not-a-date")
        .await
        .expect_err("bad date");
    assert_eq!(
        err.status_and_body(),
        V1Error::Query(ParseError::BadDate).status_and_body()
    );
    fx.db.close().await;
}

/// The find builder refuses an over-long list before the store runs (`query_refused`). The store's own
/// `QueryError::Invalid` branch is covered by `profiles_limit_clamp_bug_is_500`.
#[tokio::test]
async fn profiles_builder_list_cap_is_400() {
    let fx = open().await;
    // List indexes 0..=100: one item over the engine's `MAX_LIST_ITEMS`.
    let query: Vec<String> = (0..=100)
        .map(|i| format!("find[app][$in][{i}]=app{i}"))
        .collect();
    let err = fx
        .list_query(&query.join("&"))
        .await
        .expect_err("over the list cap");
    assert_eq!(
        err.status_and_body(),
        V1Error::Query(ParseError::Invalid(InvalidQuery::ListTooLong)).status_and_body()
    );
    assert_eq!(err.status_and_body().0, 400);
    fx.db.close().await;
}

#[test]
fn profiles_limit_clamp_bug_is_500() {
    for invalid in [InvalidQuery::Limit, InvalidQuery::DeleteRows] {
        let err = profiles_read_error(NsProfileError::Query(QueryError::Invalid(invalid)));
        assert_eq!(err.status_and_body(), unable_to_read_profiles());
    }
    let refused = profiles_read_error(NsProfileError::Query(QueryError::Invalid(
        InvalidQuery::TooManyBinds,
    )));
    assert_eq!(
        refused.status_and_body(),
        V1Error::Query(ParseError::Invalid(InvalidQuery::TooManyBinds)).status_and_body()
    );
    assert_eq!(refused.status_and_body().0, 400);
}

/// `sort[startDate]=1` reverses the whole order, ties included (`_id` ascending). Core order (insertion) differs from
/// `_id` order, and each page of 3 ends inside the tie set of 4, so the tie-set search decides the cut. (String `_id`s
/// cannot be posted; their reversed place is the `rank` unit test's.)
#[tokio::test]
async fn profiles_tie_set_follows_the_requested_direction() {
    let fx = open().await;
    let mut docs: Vec<Value> = ["2", "4", "3", "1"]
        .into_iter()
        .map(|last| {
            let mut doc = loop_profile();
            doc["_id"] = json!(format!("65a00000000000000000000{last}"));
            doc
        })
        .collect();
    let mut older = loop_profile();
    older["startDate"] = json!("2026-01-15T06:00:00Z");
    older["_id"] = json!("65a000000000000000000009");
    docs.push(older);
    fx.post(&Value::Array(docs)).await.expect("post");
    let ids = |answer: Value| -> Vec<String> {
        answer
            .as_array()
            .expect("array")
            .iter()
            .map(|doc| doc["_id"].as_str().expect("_id").to_owned())
            .collect()
    };
    let asc = fx.list_query("count=3&sort[startDate]=1").await;
    assert_eq!(
        ids(asc.expect("asc")),
        [
            "65a000000000000000000009",
            "65a000000000000000000001",
            "65a000000000000000000002"
        ]
    );
    let desc = fx.list_query("count=3").await;
    assert_eq!(
        ids(desc.expect("desc")),
        [
            "65a000000000000000000004",
            "65a000000000000000000003",
            "65a000000000000000000002"
        ]
    );
    fx.db.close().await;
}

const PROFILES_READ_FAILED: &str = "t1scout_nightscout::v1::profile: v1 profile read failed";

async fn sqlite_error(pool: &SqlitePool) -> sqlx::Error {
    sqlx::query("SELECT * FROM no_such_table")
        .execute(pool)
        .await
        .expect_err("missing table")
}

/// `profiles_read_error`'s answer and log text for one store error.
fn profiles_failure(err: NsProfileError) -> ((u16, Value), String) {
    let (logs, guard) = capture_logs();
    let answer = profiles_read_error(err).status_and_body();
    drop(guard);
    (answer, logs.text())
}

/// v1-profile-006: every database failure of a `/profiles` read answers 500 `Unable to read profiles`, logged once at
/// `error` under the profile target with the variant and SQLite code, never the SQL.
#[tokio::test]
async fn profiles_read_error_logs_variant_and_sqlite_code() {
    let db = test_db::open().await;
    let cases = [
        ("Db", NsProfileError::Db(sqlite_error(&db.pool).await)),
        (
            "Core(Db)",
            NsProfileError::Core(core::ProfileError::Db(sqlite_error(&db.pool).await)),
        ),
        (
            "Query(Db)",
            NsProfileError::Query(QueryError::Db(sqlite_error(&db.pool).await)),
        ),
        (
            "PruneDelete(Db)",
            NsProfileError::PruneDelete(QueryError::Db(sqlite_error(&db.pool).await)),
        ),
    ];
    for (variant, err) in cases {
        let (answer, text) = profiles_failure(err);
        assert_eq!(answer, unable_to_read_profiles(), "{variant}");
        assert_eq!(text.matches("ERROR").count(), 1, "{text}");
        let line = text
            .lines()
            .find(|l| l.contains("ERROR"))
            .unwrap_or_default();
        assert!(
            line.contains(&format!("{PROFILES_READ_FAILED} variant=\"{variant}\"")),
            "{text}"
        );
        assert!(line.contains("code=\"1\""), "{text}");
        assert!(!text.contains("no_such_table"), "{text}");
    }
    let cases = [
        ("Query(Timeout)", NsProfileError::Query(QueryError::Timeout)),
        (
            "PruneDelete(Invalid)",
            NsProfileError::PruneDelete(QueryError::Invalid(InvalidQuery::Limit)),
        ),
    ];
    for (variant, err) in cases {
        let (answer, text) = profiles_failure(err);
        assert_eq!(answer, unable_to_read_profiles(), "{variant}");
        assert_eq!(text.matches("ERROR").count(), 1, "{text}");
        assert!(
            text.contains(&format!("{PROFILES_READ_FAILED} variant=\"{variant}\"")),
            "{text}"
        );
        assert!(!text.contains("code="), "{text}");
    }
    db.close().await;
}

/// Our own clamp is a server fault (`error`); an engine cap the client hit is a refusal (`warn`, 400).
#[test]
fn profiles_read_error_log_levels() {
    let (answer, text) = profiles_failure(NsProfileError::Query(QueryError::Invalid(
        InvalidQuery::Limit,
    )));
    assert_eq!(answer, unable_to_read_profiles());
    assert_eq!(text.matches("ERROR").count(), 1, "{text}");
    assert!(
        text.contains(&format!(
            "{PROFILES_READ_FAILED} variant=\"Query(Invalid)\""
        )),
        "{text}"
    );
    assert!(!text.contains("code="), "{text}");

    let (answer, text) = profiles_failure(NsProfileError::Query(QueryError::Invalid(
        InvalidQuery::TooManyBinds,
    )));
    assert_eq!(
        answer,
        V1Error::Query(ParseError::Invalid(InvalidQuery::TooManyBinds)).status_and_body()
    );
    assert!(!text.contains("ERROR"), "{text}");
    assert_eq!(text.matches("WARN").count(), 1, "{text}");
    assert!(
        text.contains(
            "t1scout_nightscout::v1::profile: v1 query refused variant=\"Query(Invalid)\""
        ),
        "{text}"
    );
}

#[path = "profile_credentials_tests.rs"]
mod credentials;
