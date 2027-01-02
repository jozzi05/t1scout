//! Router tests for the v1 profile POST, PUT, DELETE (by id and prune), `/profile`, `/profile/current` and
//! `/profiles` on the production builder: flag gate, caller checks before parsing, and the uploader and follower
//! request shapes from docs/api/clients (Loop L7/L8, Trio T9/T11, Nightguard N16, xDrip4iOS X12).
#![allow(
    clippy::expect_used,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};
use t1scout_core::audit::test_audit_context;
use t1scout_core::auth::{Permission, PermissionSet};
use t1scout_core::clock::DriftWarner;
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::time::EpochMillis;
use t1scout_nightscout::legacy::{Flag, Group, Switch};
use tempfile::TempDir;
use tower::ServiceExt;

use crate::auth::{ApiSecretState, CredentialResolver, StubTable, test_mac};
use crate::config::DATABASE_FILE_NAME;
use crate::store::Store;
use crate::v1_entries::tests::{Answer, answer, raw_parts, send, token_with, unauthorized};
use crate::{AppState, ClientIpSource};

const FULL: &str = "stub-full";
const READ: &str = "stub-read";
const CREATE: &str = "stub-create";
const UPDATE: &str = "stub-update";
const POSTER: &str = "stub-poster";
const DELETER: &str = "stub-deleter";
const JSON_UTF8: &str = "application/json; charset=utf-8";
const T: i64 = 1_768_464_000_000;

struct Harness {
    _dir: TempDir,
    store: Store,
    state: AppState,
    tokens: HashMap<String, CoreId>,
}

impl Harness {
    /// No API secret configured. `served` turns on the `v1` group, `v1.profile.read` and `v1.profile.write`.
    async fn open(served: bool) -> Self {
        let dir = TempDir::new().expect("temp dir");
        let store = Store::open(&dir.path().join(DATABASE_FILE_NAME))
            .await
            .expect("store");
        let ids = IdSource::sequence(T as u64, 1);
        let read = PermissionSet::empty().with(Permission::ProfileRead);
        let mut tokens = HashMap::new();
        for (name, permissions) in [
            (
                FULL,
                read.with(Permission::ProfileCreate)
                    .with(Permission::ProfileUpdate)
                    .with(Permission::ProfileDelete),
            ),
            (READ, read),
            (POSTER, read.with(Permission::ProfileCreate)),
            (
                UPDATE,
                PermissionSet::empty().with(Permission::ProfileUpdate),
            ),
            (
                CREATE,
                PermissionSet::empty().with(Permission::ProfileCreate),
            ),
            (
                DELETER,
                PermissionSet::empty().with(Permission::ProfileDelete),
            ),
        ] {
            let id = token_with(&store, &ids, name, permissions).await;
            tokens.insert(name.to_owned(), id);
        }
        let state = AppState::load(
            store.clone(),
            test_mac(1),
            ApiSecretState::none(),
            Arc::new(DriftWarner::new()),
        )
        .await
        .expect("flags")
        .with_auth(
            CredentialResolver::with_stubs(
                test_mac(1),
                ApiSecretState::none(),
                StubTable::new(tokens.clone(), HashMap::new()),
            ),
            None,
        );
        if served {
            for switch in [
                Switch::Group(Group::V1),
                Switch::Flag(Flag::V1ProfileRead),
                Switch::Flag(Flag::V1ProfileWrite),
            ] {
                state
                    .legacy_flags()
                    .set(switch, true, test_audit_context(), EpochMillis::new(T))
                    .await
                    .expect("flag");
            }
        }
        Self {
            _dir: dir,
            store,
            state,
            tokens,
        }
    }

    fn app(&self) -> Router {
        crate::try_router_with(
            self.state.clone(),
            Router::new(),
            ClientIpSource::ConnectInfo,
            crate::legacy_routes,
        )
        .expect("router")
    }

    fn unregistered(&self) -> Router {
        crate::try_router_with(
            self.state.clone(),
            Router::new(),
            ClientIpSource::ConnectInfo,
            Ok,
        )
        .expect("router")
    }

    async fn send(&self, method: Method, uri: &str, body: Option<&Value>) -> Answer {
        answer(send(self.app(), method, uri, body).await).await
    }

    async fn post(&self, body: &Value) -> Answer {
        self.post_as(FULL, body).await
    }

    async fn post_as(&self, token: &str, body: &Value) -> Answer {
        let uri = format!("/api/v1/profile?token={token}");
        self.send(Method::POST, &uri, Some(body)).await
    }

    async fn put_as(&self, token: &str, query: &str, body: &Value) -> Answer {
        let uri = format!("/api/v1/profile?{query}token={token}");
        self.send(Method::PUT, &uri, Some(body)).await
    }

    async fn put(&self, body: &Value) -> Answer {
        self.put_as(FULL, "", body).await
    }

    async fn current(&self, path: &str) -> Answer {
        let uri = format!("{path}?token={READ}");
        self.send(Method::GET, &uri, None).await
    }

    async fn rows(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM profile")
            .fetch_one(self.store.pool())
            .await
            .expect("count")
    }

    /// Profile audit rows only: the flag switches above record `legacy_flags` rows.
    async fn audit(&self) -> Vec<(String, i64, String, Option<Vec<u8>>)> {
        sqlx::query_as(
            "SELECT action, count, actor_kind, actor_id FROM audit_log WHERE subject = 'profile' ORDER BY id",
        )
        .fetch_all(self.store.pool())
        .await
        .expect("audit")
    }
}

fn items(value: f64) -> Value {
    json!([{"time": "00:00", "value": value, "timeAsSeconds": 0}])
}

/// Trio T9 body (generated values): one profile-set object, mmol/L.
fn trio_profile(start: &str) -> Value {
    json!({
        "defaultProfile": "default",
        "startDate": start,
        "units": "mmol/L",
        "enteredBy": "Trio",
        "store": {"default": {
            "dia": 6, "carbs_hr": 0, "delay": 0, "timezone": "UTC", "units": "mmol/L",
            "basal": items(0.8), "carbratio": items(10.0), "sens": items(2.5),
            "target_low": items(5.5), "target_high": items(6.5)
        }}
    })
}

/// Loop L7 body (generated values): `loopSettings`, a string `mills`, `carbs_hr`/`delay` as `"0"`, mg/dL.
fn loop_profile(start: &str) -> Value {
    json!({
        "defaultProfile": "Default",
        "startDate": start,
        "mills": "1768460400000",
        "units": "mg/dL",
        "enteredBy": "Loop",
        "loopSettings": {"dosingEnabled": true, "maximumBolus": 5, "preMealTargetRange": [80, 90]},
        "store": {"Default": {
            "dia": 6, "carbs_hr": "0", "delay": "0", "timezone": "ETC/GMT+0", "units": "mg/dL",
            "basal": items(0.8), "carbratio": items(10.0), "sens": items(45.0),
            "target_low": items(100.0), "target_high": items(110.0)
        }}
    })
}

// ---- gate and caller checks ----

#[tokio::test]
async fn profile_flags_off_answer_like_an_unknown_route() {
    let h = Harness::open(false).await;
    let body = trio_profile("2026-01-15T00:00:00.000Z");
    for (method, uri) in [
        (Method::POST, "/api/v1/profile"),
        (Method::POST, "/api/v1/profile.json"),
        (Method::GET, "/api/v1/profile"),
        (Method::GET, "/api/v1/profile.json"),
        (Method::HEAD, "/api/v1/profile"),
        (Method::GET, "/api/v1/profile/current"),
        (Method::GET, "/api/v1/profile/current.json"),
        (Method::HEAD, "/api/v1/profile/current"),
        (Method::PUT, "/api/v1/profile"),
        (Method::PUT, "/api/v1/profile.json"),
        (Method::PUT, "/api/v1/profile/current"),
        (Method::DELETE, "/api/v1/profile"),
        (Method::DELETE, "/api/v1/profile.json"),
        (Method::DELETE, "/api/v1/profile/65a000000000000000000001"),
        (Method::DELETE, "/api/v1/profile/current"),
        (Method::GET, "/api/v1/profiles"),
        (Method::GET, "/api/v1/profiles.json"),
        (Method::HEAD, "/api/v1/profiles"),
    ] {
        let gated = raw_parts(send(h.app(), method.clone(), uri, Some(&body)).await).await;
        let unknown =
            raw_parts(send(h.unregistered(), method.clone(), uri, Some(&body)).await).await;
        assert_eq!(gated, unknown, "{method} {uri}");
    }
    assert_eq!(h.rows().await, 0);
}

#[tokio::test]
async fn current_without_credential_is_401() {
    let h = Harness::open(true).await;
    let a = h.send(Method::GET, "/api/v1/profile/current", None).await;
    assert_eq!(a.status, StatusCode::UNAUTHORIZED);
    assert_eq!(a.body, unauthorized());
}

#[tokio::test]
async fn post_needs_create_and_read() {
    let h = Harness::open(true).await;
    let body = trio_profile("2026-01-15T00:00:00.000Z");
    let read_only = h.post_as(READ, &body).await;
    assert_eq!(read_only.status, StatusCode::UNAUTHORIZED);
    assert_eq!(read_only.body, unauthorized());
    let create_only = h.post_as(CREATE, &body).await;
    assert_eq!(create_only.status, StatusCode::UNAUTHORIZED);
    assert_eq!(h.rows().await, 0);
    assert_eq!(h.post_as(FULL, &body).await.status, StatusCode::OK);
    assert_eq!(h.rows().await, 1);
}

/// A chunked body has no Content-Length, so only reading it can hit the cap. The answer is 401 (not 413) and the
/// stream is never polled: an anonymous POST is refused before its body is buffered.
#[tokio::test]
async fn anonymous_post_over_the_body_cap_is_401_not_413() {
    let h = Harness::open(true).await;
    let polled = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&polled);
    let chunk = axum::body::Bytes::from(vec![b' '; 1024 * 1024]);
    let chunks = t1scout_nightscout::v1::MAX_BODY_BYTES / chunk.len() + 1;
    let stream = futures_util::stream::iter(std::iter::repeat_n(chunk, chunks).map(move |c| {
        seen.store(true, Ordering::SeqCst);
        Ok::<_, std::convert::Infallible>(c)
    }));
    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/profile")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from_stream(stream))
        .expect("request");
    let a = answer(h.app().oneshot(request).await.expect("respond")).await;
    assert_eq!(a.status, StatusCode::UNAUTHORIZED);
    assert_eq!(a.body, unauthorized());
    assert!(!polled.load(Ordering::SeqCst), "the body was read");
}

// ---- POST ----

#[tokio::test]
async fn trio_t9_single_object_post_answers_exactly_200_json_array() {
    let h = Harness::open(true).await;
    let uri = format!("/api/v1/profile.json?token={FULL}");
    let a = h
        .send(
            Method::POST,
            &uri,
            Some(&trio_profile("2026-01-15T00:00:00.000Z")),
        )
        .await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.content_type, JSON_UTF8);
    let docs = a.body.as_array().expect("array");
    assert_eq!(docs.len(), 1);
    let doc = &docs[0];
    let id = doc["_id"].as_str().expect("_id");
    assert!(
        id.len() == 24 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "{id}"
    );
    assert!(doc["created_at"].is_string(), "{doc}");
    assert!(doc["srvModified"].is_i64(), "{doc}");
    assert_eq!(doc["srvCreated"], doc["srvModified"]);
}

#[tokio::test]
async fn loop_l7_array_post_stores_every_profile() {
    let h = Harness::open(true).await;
    let body = json!([
        loop_profile("2026-01-14T00:00:00.000Z"),
        loop_profile("2026-01-15T00:00:00.000Z")
    ]);
    let a = h.post(&body).await;
    assert_eq!(a.status, StatusCode::OK);
    let docs = a.body.as_array().expect("array");
    assert_eq!(docs.len(), 2);
    assert_eq!(docs[0]["startDate"], "2026-01-14T00:00:00.000Z");
    assert_eq!(docs[1]["startDate"], "2026-01-15T00:00:00.000Z");
    let current = h.current("/api/v1/profile/current").await.body;
    assert_eq!(current["_id"], docs[1]["_id"]);
    assert_eq!(current["loopSettings"], body[1]["loopSettings"]);
    assert_eq!(current["mills"], "1768460400000");
    assert_eq!(current["store"]["Default"]["carbs_hr"], "0");
    assert_eq!(current["store"]["Default"]["delay"], "0");
    assert_eq!(h.rows().await, 2);
}

#[tokio::test]
async fn post_without_id_inserts_every_time() {
    let h = Harness::open(true).await;
    let body = trio_profile("2026-01-15T00:00:00.000Z");
    let first = h.post(&body).await.body;
    let second = h.post(&body).await.body;
    assert_ne!(first[0]["_id"], second[0]["_id"]);
    assert_eq!(h.rows().await, 2);
}

#[tokio::test]
async fn post_with_a_stored_id_is_500_and_writes_nothing() {
    let h = Harness::open(true).await;
    let first = h.post(&trio_profile("2026-01-15T00:00:00.000Z")).await;
    let mut again = trio_profile("2026-01-16T00:00:00.000Z");
    again["_id"] = json!(first.body[0]["_id"].as_str().expect("_id").to_uppercase());
    let a = h.post(&again).await;
    assert_eq!(a.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(a.body["status"], 500);
    assert_eq!(a.body["message"], "Mongo Error");
    assert_eq!(h.rows().await, 1);
    assert_eq!(h.audit().await.len(), 1);
}

#[tokio::test]
async fn post_non_hex_id_is_400_invalid_id_format() {
    let h = Harness::open(true).await;
    let mut body = trio_profile("2026-01-15T00:00:00.000Z");
    body["_id"] = json!("abc");
    let a = h.post(&body).await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert_eq!(a.content_type, JSON_UTF8);
    assert_eq!(
        a.body,
        json!({
            "status": 400,
            "message": "Invalid _id format",
            "description": "Must be 24-character hex string or omit for auto-generation."
        })
    );
    assert_eq!(h.rows().await, 0);
}

#[tokio::test]
async fn post_bad_start_date_is_400() {
    let h = Harness::open(true).await;
    let mut body = trio_profile("2026-01-15T00:00:00.000Z");
    body["startDate"] = json!(true);
    let a = h.post(&body).await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert!(a.body.to_string().contains("startDate"), "{}", a.body);
    assert_eq!(h.rows().await, 0);
}

/// KD-91: no site display units on the server yet.
#[tokio::test]
async fn post_without_units_is_400() {
    let h = Harness::open(true).await;
    let mut body = trio_profile("2026-01-15T00:00:00.000Z");
    body.as_object_mut().expect("object").shift_remove("units");
    body["store"]["default"]
        .as_object_mut()
        .expect("store")
        .shift_remove("units");
    let a = h.post(&body).await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert!(a.body.to_string().contains("units"), "{}", a.body);
    assert_eq!(h.rows().await, 0);
}

/// KD-91 edge: a store `units` does not stand in for the profile's.
#[tokio::test]
async fn post_profile_level_units_absent_store_units_present_is_400() {
    let h = Harness::open(true).await;
    let mut body = trio_profile("2026-01-15T00:00:00.000Z");
    body.as_object_mut().expect("object").shift_remove("units");
    let a = h.post(&body).await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert!(a.body.to_string().contains("units"), "{}", a.body);
    assert_eq!(h.rows().await, 0);
}

/// Store glucose points take the store's units (ADR 0006 §5), so profile and store units may differ; the write
/// never reaches a 500 from a database CHECK.
#[tokio::test]
async fn post_store_units_other_than_profile_units_is_stored_not_500() {
    let h = Harness::open(true).await;
    let mut body = trio_profile("2026-01-15T00:00:00.000Z");
    body["units"] = json!("mg/dl");
    let a = h.post(&body).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert_eq!(a.body[0]["units"], "mg/dl");
    assert_eq!(a.body[0]["store"]["default"]["units"], "mmol/L");
    assert_eq!(a.body[0]["store"]["default"]["sens"][0]["value"], 2.5);
}

#[tokio::test]
async fn post_empty_array_answers_empty_array_without_audit() {
    let h = Harness::open(true).await;
    let a = h.post(&json!([])).await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.body, json!([]));
    assert!(h.audit().await.is_empty());
}

#[tokio::test]
async fn post_ignores_count_and_sort() {
    let h = Harness::open(true).await;
    let uri = format!("/api/v1/profile.json?count=abc&sort[x]=1&token={FULL}");
    let body = trio_profile("2026-01-15T00:00:00.000Z");
    let a = h.send(Method::POST, &uri, Some(&body)).await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.body.as_array().expect("array").len(), 1);
}

#[tokio::test]
async fn post_writes_one_write_audit_row() {
    let h = Harness::open(true).await;
    let body = json!([
        trio_profile("2026-01-13T00:00:00.000Z"),
        trio_profile("2026-01-14T00:00:00.000Z"),
        trio_profile("2026-01-15T00:00:00.000Z")
    ]);
    assert_eq!(h.post(&body).await.status, StatusCode::OK);
    let token = h.tokens[FULL].as_bytes().to_vec();
    assert_eq!(
        h.audit().await,
        [("write".to_owned(), 3, "token".to_owned(), Some(token))]
    );
}

#[tokio::test]
async fn post_trailing_slash_is_served() {
    let h = Harness::open(true).await;
    let uri = format!("/api/v1/profile/?token={FULL}");
    let body = trio_profile("2026-01-15T00:00:00.000Z");
    let a = h.send(Method::POST, &uri, Some(&body)).await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(h.rows().await, 1);
}

#[tokio::test]
async fn post_answer_equals_current_document() {
    let h = Harness::open(true).await;
    let posted = h.post(&loop_profile("2026-01-15T00:00:00.000Z")).await.body[0].clone();
    let current = h.current("/api/v1/profile/current").await.body;
    assert_eq!(current, posted);
}

// ---- /profile/current ----

#[tokio::test]
async fn current_is_one_object_newest_start_date() {
    let h = Harness::open(true).await;
    let posted = h
        .post(&json!([
            trio_profile("2026-01-15T00:00:00.000Z"),
            trio_profile("2026-01-14T00:00:00.000Z")
        ]))
        .await
        .body;
    let a = h.current("/api/v1/profile/current").await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.content_type, JSON_UTF8);
    assert!(a.body.is_object(), "{}", a.body);
    assert_eq!(a.body["_id"], posted[0]["_id"]);
    assert_eq!(a.body["startDate"], "2026-01-15T00:00:00.000Z");
}

#[tokio::test]
async fn current_is_null_without_profiles() {
    let h = Harness::open(true).await;
    let a = h.current("/api/v1/profile/current").await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.content_type, JSON_UTF8);
    assert_eq!(a.body, Value::Null);
}

#[tokio::test]
async fn current_suffix_and_trailing_slash() {
    let h = Harness::open(true).await;
    h.post(&trio_profile("2026-01-15T00:00:00.000Z")).await;
    let bare = h.current("/api/v1/profile/current").await.body;
    assert!(bare.is_object(), "{bare}");
    assert_eq!(h.current("/api/v1/profile/current.json").await.body, bare);
    assert_eq!(h.current("/api/v1/profile/current/").await.body, bare);
}

// ---- GET /profile ----

impl Harness {
    async fn list(&self, query: &str) -> Answer {
        self.send(
            Method::GET,
            &format!("/api/v1/profile?token={READ}&{query}"),
            None,
        )
        .await
    }

    /// One profile per day, `days` back from 2026-01-15, in one POST (oldest first).
    async fn post_days(&self, days: i64) {
        let docs: Vec<Value> = (0..days)
            .rev()
            .map(|day| trio_profile(&start_date(day)))
            .collect();
        assert_eq!(self.post(&Value::Array(docs)).await.status, StatusCode::OK);
    }
}

fn start_date(days_back: i64) -> String {
    let at = jiff::Timestamp::from_millisecond(T - days_back * 86_400_000).expect("instant");
    format!("{}", at.strftime("%Y-%m-%dT%H:%M:%S%.3fZ"))
}

fn start_dates(answer: &Answer) -> Vec<&str> {
    answer
        .body
        .as_array()
        .expect("array")
        .iter()
        .map(|doc| doc["startDate"].as_str().expect("startDate"))
        .collect()
}

fn ids(answer: &Answer) -> Vec<&str> {
    answer
        .body
        .as_array()
        .expect("array")
        .iter()
        .map(|doc| doc["_id"].as_str().expect("_id"))
        .collect()
}

#[tokio::test]
async fn list_is_newest_first_and_ten_by_default() {
    let h = Harness::open(true).await;
    h.post_days(12).await;
    let a = h.list("").await;
    assert_eq!(a.status, StatusCode::OK);
    let expected: Vec<String> = (0..10).map(start_date).collect();
    assert_eq!(start_dates(&a), expected);
}

#[tokio::test]
async fn list_ties_order_by_id_desc() {
    let h = Harness::open(true).await;
    let start = start_date(0);
    let docs: Vec<Value> = [
        "65a000000000000000000002",
        "65a000000000000000000003",
        "65a000000000000000000001",
    ]
    .into_iter()
    .map(|id| {
        let mut doc = trio_profile(&start);
        doc["_id"] = json!(id);
        doc
    })
    .collect();
    h.post(&Value::Array(docs)).await;
    assert_eq!(
        ids(&h.list("").await),
        [
            "65a000000000000000000003",
            "65a000000000000000000002",
            "65a000000000000000000001"
        ]
    );
}

#[tokio::test]
async fn nightguard_n16_find_and_sort_are_ignored() {
    let h = Harness::open(true).await;
    h.post_days(3).await;
    let plain = h.list("count=1000").await;
    let n16 = h
        .list("count=1000&find[startDate][$lt]=2026-01-14T00:00:00.000Z&sort[startDate]=1")
        .await;
    assert_eq!(n16.status, StatusCode::OK);
    assert_eq!(n16.body, plain.body);
    assert_eq!(start_dates(&n16).len(), 3);
}

#[tokio::test]
async fn trio_t11_count_one_is_application_json() {
    let h = Harness::open(true).await;
    h.post_days(2).await;
    let uri = format!("/api/v1/profile.json?token={READ}&count=1");
    let a = h.send(Method::GET, &uri, None).await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.content_type, JSON_UTF8);
    assert_eq!(start_dates(&a), [start_date(0)]);
}

#[tokio::test]
async fn xdrip4ios_x12_without_suffix_is_json() {
    let h = Harness::open(true).await;
    h.post_days(1).await;
    let uri = format!("/api/v1/profile?token={READ}");
    let response = send(h.app(), Method::GET, &uri, None).await;
    assert!(response.headers().get(header::VARY).is_none());
    let a = answer(response).await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.content_type, JSON_UTF8);
    assert_eq!(start_dates(&a), [start_date(0)]);
}

#[tokio::test]
async fn list_bad_count_is_400() {
    let h = Harness::open(true).await;
    let a = h.list("count=abc").await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert_eq!(a.content_type, JSON_UTF8);
    assert_eq!(a.body["message"], "Bad count");
}

#[tokio::test]
async fn list_count_zero_has_deprecation_headers() {
    let h = Harness::open(true).await;
    h.post_days(12).await;
    let uri = format!("/api/v1/profile?token={READ}&count=0");
    let response = send(h.app(), Method::GET, &uri, None).await;
    assert_eq!(response.headers()["deprecation"], "true");
    let warning = response.headers()[header::WARNING].to_str().expect("ascii");
    assert!(warning.contains("API_V1_COUNT_ZERO_WINDOW"), "{warning}");
    assert_eq!(start_dates(&answer(response).await).len(), 10);
}

#[tokio::test]
async fn list_hides_soft_deleted() {
    let h = Harness::open(true).await;
    h.post_days(1).await;
    let mut deleted = trio_profile(&start_date(-1));
    deleted["isValid"] = json!(false);
    h.post(&deleted).await;
    assert_eq!(start_dates(&h.list("").await), [start_date(0)]);
    let current = h.current("/api/v1/profile/current").await.body;
    assert_eq!(current["startDate"], start_date(0));
}

#[tokio::test]
async fn list_needs_profile_read() {
    let h = Harness::open(true).await;
    let anonymous = h.send(Method::GET, "/api/v1/profile", None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    let uri = format!("/api/v1/profile?token={CREATE}");
    let create_only = h.send(Method::GET, &uri, None).await;
    assert_eq!(create_only.status, StatusCode::UNAUTHORIZED);
    assert_eq!(create_only.body, unauthorized());
}

// ---- PUT ----

#[tokio::test]
async fn put_replaces_and_answers_one_object() {
    let h = Harness::open(true).await;
    let posted = h.post(&trio_profile("2026-01-15T00:00:00.000Z")).await.body[0].clone();
    let mut body = trio_profile("2026-01-16T00:00:00.000Z");
    body["_id"] = posted["_id"].clone();
    let a = h.put(&body).await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.content_type, JSON_UTF8);
    assert!(a.body.is_object(), "{}", a.body);
    assert_eq!(a.body["_id"], posted["_id"]);
    assert_eq!(a.body["startDate"], "2026-01-16T00:00:00.000Z");
    assert_eq!(a.body["srvCreated"], posted["srvCreated"]);
    assert!(
        a.body["srvModified"].as_i64() > posted["srvModified"].as_i64(),
        "{}",
        a.body
    );
    assert_eq!(h.rows().await, 1);
    assert_eq!(h.current("/api/v1/profile/current").await.body, a.body);
}

#[tokio::test]
async fn put_without_id_inserts() {
    let h = Harness::open(true).await;
    let body = trio_profile("2026-01-15T00:00:00.000Z");
    let first = h.put(&body).await;
    assert_eq!(first.status, StatusCode::OK);
    let id = first.body["_id"].as_str().expect("_id");
    assert!(
        id.len() == 24 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "{id}"
    );
    let second = h.put(&body).await;
    assert_ne!(second.body["_id"], first.body["_id"]);
    assert_eq!(h.rows().await, 2);
}

#[tokio::test]
async fn put_non_hex_id_is_400() {
    let h = Harness::open(true).await;
    let mut body = trio_profile("2026-01-15T00:00:00.000Z");
    body["_id"] = json!("abc");
    let a = h.put(&body).await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert_eq!(a.content_type, JSON_UTF8);
    assert_eq!(
        a.body,
        json!({
            "status": 400,
            "message": "Invalid _id format",
            "description": "Must be 24-character hex string."
        })
    );
    assert_eq!(h.rows().await, 0);
}

/// Nightscout answers 500 for an array PUT body; t1scout answers 400 with PUT's own description
/// (docs/api/v1/profile.md).
#[tokio::test]
async fn put_array_body_is_400() {
    let h = Harness::open(true).await;
    let a = h
        .put(&json!([trio_profile("2026-01-15T00:00:00.000Z")]))
        .await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert_eq!(a.content_type, JSON_UTF8);
    assert_eq!(
        a.body,
        json!({
            "status": 400,
            "message": "Invalid profile payload",
            "description": "Expected an object"
        })
    );
    assert_eq!(h.rows().await, 0);
    assert!(h.audit().await.is_empty());
}

#[tokio::test]
async fn put_keeps_sent_created_at_and_fills_a_missing_one() {
    let h = Harness::open(true).await;
    let mut sent = trio_profile("2026-01-15T00:00:00.000Z");
    sent["created_at"] = json!("2026-01-10T08:00:00.000Z");
    let kept = h.put(&sent).await;
    assert_eq!(kept.status, StatusCode::OK);
    assert_eq!(kept.body["created_at"], "2026-01-10T08:00:00.000Z");
    let filled = h.put(&trio_profile("2026-01-15T00:00:00.000Z")).await;
    assert_eq!(filled.status, StatusCode::OK);
    let created_at = filled.body["created_at"].as_str().expect("created_at");
    assert!(
        created_at.ends_with('Z') && created_at.len() == 24,
        "{created_at}"
    );
}

#[tokio::test]
async fn put_needs_update_and_read() {
    let h = Harness::open(true).await;
    let body = trio_profile("2026-01-15T00:00:00.000Z");
    let anonymous = h.send(Method::PUT, "/api/v1/profile", Some(&body)).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    assert_eq!(anonymous.body, unauthorized());
    for token in [READ, POSTER, UPDATE] {
        let a = h.put_as(token, "", &body).await;
        assert_eq!(a.status, StatusCode::UNAUTHORIZED, "{token}");
        assert_eq!(a.body, unauthorized(), "{token}");
    }
    assert_eq!(h.rows().await, 0);
    assert_eq!(h.put(&body).await.status, StatusCode::OK);
    assert_eq!(h.rows().await, 1);
}

#[tokio::test]
async fn put_writes_one_write_audit_row() {
    let h = Harness::open(true).await;
    let posted = h.post(&trio_profile("2026-01-15T00:00:00.000Z")).await.body[0].clone();
    let mut body = trio_profile("2026-01-16T00:00:00.000Z");
    body["_id"] = posted["_id"].clone();
    assert_eq!(h.put(&body).await.status, StatusCode::OK);
    let token = h.tokens[FULL].as_bytes().to_vec();
    assert_eq!(
        h.audit().await,
        [
            (
                "write".to_owned(),
                1,
                "token".to_owned(),
                Some(token.clone())
            ),
            ("write".to_owned(), 1, "token".to_owned(), Some(token))
        ]
    );
}

#[tokio::test]
async fn put_ignores_count() {
    let h = Harness::open(true).await;
    let a = h
        .put_as(
            FULL,
            "count=abc&",
            &trio_profile("2026-01-15T00:00:00.000Z"),
        )
        .await;
    assert_eq!(a.status, StatusCode::OK);
    assert!(a.body.is_object(), "{}", a.body);
}

#[tokio::test]
async fn put_suffix_and_trailing_slash_are_served() {
    let h = Harness::open(true).await;
    let body = trio_profile("2026-01-15T00:00:00.000Z");
    for path in ["/api/v1/profile.json", "/api/v1/profile/"] {
        let uri = format!("{path}?token={FULL}");
        let a = h.send(Method::PUT, &uri, Some(&body)).await;
        assert_eq!(a.status, StatusCode::OK, "{path}");
        assert!(a.body.is_object(), "{path}");
    }
    assert_eq!(h.rows().await, 2);
}

// ---- DELETE /profile/{id} and prune ----

const PROFILE_ID: &str = "65a000000000000000000001";

impl Harness {
    async fn delete_as(&self, token: &str, path: &str, query: &str) -> Answer {
        let uri = format!("{path}?{query}token={token}");
        self.send(Method::DELETE, &uri, None).await
    }

    async fn delete(&self, path: &str, query: &str) -> Answer {
        self.delete_as(FULL, path, query).await
    }
}

fn invalid_keep() -> Value {
    json!({
        "status": 400,
        "message": "Invalid keep count",
        "description": "Must be a whole number between 10 and 10000."
    })
}

/// v1-profile-040: `200 {}` for a stored `_id` (sent upper-case) and for an unknown one.
#[tokio::test]
async fn delete_by_id_answers_empty_object() {
    let h = Harness::open(true).await;
    let mut doc = trio_profile("2026-01-15T00:00:00.000Z");
    doc["_id"] = json!(PROFILE_ID);
    h.post(&doc).await;
    let path = format!("/api/v1/profile/{}", PROFILE_ID.to_ascii_uppercase());
    let a = h.delete(&path, "").await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.content_type, JSON_UTF8);
    assert_eq!(a.body, json!({}));
    assert_eq!(h.rows().await, 0);
    let unknown = h.delete(&path, "").await;
    assert_eq!(unknown.status, StatusCode::OK);
    assert_eq!(unknown.body, json!({}));
}

#[tokio::test]
async fn delete_by_id_non_hex_is_400() {
    let h = Harness::open(true).await;
    h.post(&trio_profile("2026-01-15T00:00:00.000Z")).await;
    let a = h.delete("/api/v1/profile/abc", "").await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert_eq!(a.content_type, JSON_UTF8);
    assert_eq!(
        a.body,
        json!({
            "status": 400,
            "message": "Invalid _id format",
            "description": "Must be 24-character hex string."
        })
    );
    assert_eq!(h.rows().await, 1);
}

/// v1-query-032: `count=0` on a DELETE answers 400 before anything is deleted.
#[tokio::test]
async fn delete_count_zero_is_400() {
    let h = Harness::open(true).await;
    h.post_days(11).await;
    let by_id = h
        .delete(&format!("/api/v1/profile/{PROFILE_ID}"), "count=0&")
        .await;
    assert_eq!(by_id.status, StatusCode::BAD_REQUEST);
    let prune = h.delete("/api/v1/profile", "keep=10&count=0&").await;
    assert_eq!(prune.status, StatusCode::BAD_REQUEST);
    assert_eq!(prune.body["message"], by_id.body["message"]);
    assert_eq!(h.rows().await, 11);
}

/// v1-profile-041: without `keep` the newest 100 stay.
#[tokio::test]
async fn prune_default_keep_is_100() {
    let h = Harness::open(true).await;
    h.post_days(101).await;
    let a = h.delete("/api/v1/profile", "").await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.body["deletedCount"], 1);
    assert_eq!(h.rows().await, 100);
}

#[tokio::test]
async fn prune_answers_the_acknowledged_shape() {
    let h = Harness::open(true).await;
    h.post_days(12).await;
    let a = h.delete("/api/v1/profile.json", "keep=10&").await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.content_type, JSON_UTF8);
    assert_eq!(
        a.body,
        json!({"acknowledged": true, "deletedCount": 2, "n": 2})
    );
    assert_eq!(h.rows().await, 10);
}

#[tokio::test]
async fn prune_nothing_answers_the_zero_shape() {
    let h = Harness::open(true).await;
    h.post_days(3).await;
    let a = h.delete("/api/v1/profile", "keep=10&").await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.body, json!({"deletedCount": 0, "n": 0}));
    assert_eq!(h.rows().await, 3);
}

#[tokio::test]
async fn prune_keep_outside_10_to_10000_is_400() {
    let h = Harness::open(true).await;
    h.post_days(11).await;
    for query in [
        "keep=5&",
        "keep=10001&",
        "keep=abc&",
        "keep=1e2&",
        "keep=&",
        "keep=20&keep=20&",
        "keep[]=20&",
    ] {
        let a = h.delete("/api/v1/profile", query).await;
        assert_eq!(a.status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(a.content_type, JSON_UTF8, "{query}");
        assert_eq!(a.body, invalid_keep(), "{query}");
    }
    assert_eq!(h.rows().await, 11);
    for query in ["keep=10000&", "keep=%2010%20&"] {
        let a = h.delete("/api/v1/profile", query).await;
        assert_eq!(a.status, StatusCode::OK, "{query}");
    }
    assert_eq!(h.rows().await, 10);
}

#[tokio::test]
async fn deletes_need_delete_and_read() {
    let h = Harness::open(true).await;
    h.post_days(11).await;
    let by_id = format!("/api/v1/profile/{PROFILE_ID}");
    for path in [by_id.as_str(), "/api/v1/profile"] {
        let anonymous = h
            .send(Method::DELETE, &format!("{path}?keep=10"), None)
            .await;
        assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED, "{path}");
        assert_eq!(anonymous.body, unauthorized(), "{path}");
        for token in [READ, POSTER, DELETER] {
            let a = h.delete_as(token, path, "keep=10&").await;
            assert_eq!(a.status, StatusCode::UNAUTHORIZED, "{token} {path}");
            assert_eq!(a.body, unauthorized(), "{token} {path}");
        }
    }
    assert_eq!(h.rows().await, 11);
    assert_eq!(
        h.delete("/api/v1/profile", "keep=10&").await.status,
        StatusCode::OK
    );
    assert_eq!(h.rows().await, 10);
}

#[tokio::test]
async fn delete_writes_a_delete_audit_row() {
    let h = Harness::open(true).await;
    let mut doc = trio_profile("2026-01-15T00:00:00.000Z");
    doc["_id"] = json!(PROFILE_ID);
    h.post(&doc).await;
    h.post_days(11).await;
    h.delete(&format!("/api/v1/profile/{PROFILE_ID}"), "").await;
    h.delete("/api/v1/profile", "keep=10&").await;
    let token = Some(h.tokens[FULL].as_bytes().to_vec());
    let rows: Vec<_> = h.audit().await.into_iter().skip(2).collect();
    assert_eq!(
        rows,
        [
            ("delete".to_owned(), 1, "token".to_owned(), token.clone()),
            ("delete_by_filter".to_owned(), 1, "token".to_owned(), token)
        ]
    );
}

/// The static `current` path has no DELETE, so DELETE `/profile/current` answers like an unknown route (Nightscout:
/// 400 `Invalid _id format`; docs/api/v1/profile.md).
#[tokio::test]
async fn delete_profile_current_is_unknown_route() {
    let h = Harness::open(true).await;
    let uri = format!("/api/v1/profile/current?token={FULL}");
    let served = raw_parts(send(h.app(), Method::DELETE, &uri, None).await).await;
    let unknown = raw_parts(send(h.unregistered(), Method::DELETE, &uri, None).await).await;
    assert_eq!(served, unknown);
    let a = h.send(Method::DELETE, &uri, None).await;
    assert_eq!(a.status, StatusCode::NOT_FOUND);
}

// ---- GET /profiles ----

/// The router state reads the system clock, so `/profiles` window tests date profiles back from now.
fn days_ago(days: f64) -> String {
    #[expect(clippy::cast_possible_truncation, reason = "a few days in ms")]
    let back = (days * 86_400_000.0) as i64;
    let at = jiff::Timestamp::from_millisecond(jiff::Timestamp::now().as_millisecond() - back)
        .expect("instant");
    format!("{}", at.strftime("%Y-%m-%dT%H:%M:%S%.3fZ"))
}

impl Harness {
    async fn profiles(&self, query: &str) -> Answer {
        let uri = format!("/api/v1/profiles?token={READ}&{query}");
        self.send(Method::GET, &uri, None).await
    }

    /// Posts one Trio profile per start date (with an `_id` when given) and answers the stored documents.
    async fn post_starts(&self, starts: &[(&str, Option<&str>)]) -> Value {
        let docs: Vec<Value> = starts
            .iter()
            .map(|(start, id)| {
                let mut doc = trio_profile(start);
                if let Some(id) = id {
                    doc["_id"] = json!(id);
                }
                doc
            })
            .collect();
        let a = self.post(&Value::Array(docs)).await;
        assert_eq!(a.status, StatusCode::OK);
        a.body
    }
}

fn assert_400(a: &Answer, message: &str) {
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert_eq!(a.content_type, JSON_UTF8);
    assert_eq!(a.body["message"], message, "{}", a.body);
}

#[tokio::test]
async fn profiles_default_window_hides_old_profiles() {
    let h = Harness::open(true).await;
    let old = days_ago(10.0);
    h.post_starts(&[(&old, None)]).await;
    let a = h.profiles("").await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.content_type, JSON_UTF8);
    assert_eq!(a.body, json!([]));
    let recent = days_ago(1.0);
    h.post_starts(&[(&recent, None)]).await;
    assert_eq!(start_dates(&h.profiles("").await), [recent.as_str()]);
}

#[tokio::test]
async fn profiles_start_date_constraint_skips_the_window() {
    let h = Harness::open(true).await;
    let old = days_ago(10.0);
    h.post_starts(&[(&old, None)]).await;
    let query = format!("find[startDate][$gte]={}", days_ago(11.0));
    assert_eq!(start_dates(&h.profiles(&query).await), [old.as_str()]);
}

#[tokio::test]
async fn profiles_id_constraint_skips_the_window() {
    let h = Harness::open(true).await;
    h.post_starts(&[(&days_ago(10.0), Some("65a0000000000000000000ab"))])
        .await;
    let a = h.profiles("find[_id]=65A0000000000000000000AB").await;
    assert_eq!(ids(&a), ["65a0000000000000000000ab"]);
}

#[tokio::test]
async fn profiles_default_count_is_ten() {
    let h = Harness::open(true).await;
    let starts: Vec<String> = (0..12)
        .map(|hour| days_ago(f64::from(hour) / 24.0))
        .collect();
    let pairs: Vec<(&str, Option<&str>)> = starts.iter().map(|s| (s.as_str(), None)).collect();
    h.post_starts(&pairs).await;
    assert_eq!(start_dates(&h.profiles("").await), starts[..10]);
}

#[tokio::test]
async fn profiles_sort_start_date_one_is_ascending_anything_else_descending() {
    let h = Harness::open(true).await;
    let (older, newer) = (days_ago(2.0), days_ago(1.0));
    h.post_starts(&[(&older, None), (&newer, None)]).await;
    let ascending = [older.as_str(), newer.as_str()];
    let descending = [newer.as_str(), older.as_str()];
    assert_eq!(
        start_dates(&h.profiles("sort[startDate]=1").await),
        ascending
    );
    for value in ["-1", "asc", "x"] {
        let query = format!("sort[startDate]={value}");
        assert_eq!(
            start_dates(&h.profiles(&query).await),
            descending,
            "{value}"
        );
    }
}

#[tokio::test]
async fn profiles_other_sort_key_is_400() {
    let h = Harness::open(true).await;
    for query in [
        "sort[created_at]=1",
        "sort[startDate]=1&sort[created_at]=-1",
    ] {
        assert_400(
            &h.profiles(query).await,
            "sort supports only one sort[startDate] key",
        );
    }
}

#[tokio::test]
async fn profiles_refused_operator_is_400() {
    let h = Harness::open(true).await;
    let a = h.profiles("find[startDate][$nor]=x").await;
    assert_400(
        &a,
        "Query operator $nor is not supported by the Nightscout API v1 field filter. Supported operators: $and $or \
         (top level), $eq $ne $gt $gte $lt $lte $in $nin $regex $options $exists $type (on a field).",
    );
}

#[tokio::test]
async fn profiles_server_side_javascript_is_400() {
    let h = Harness::open(true).await;
    let a = h.profiles("find[$where]=1").await;
    assert_400(
        &a,
        "Server-side JavaScript is not allowed in database queries",
    );
}

#[tokio::test]
async fn profiles_typed_server_stamps() {
    let h = Harness::open(true).await;
    let stored = h.post_starts(&[(&days_ago(1.0), None)]).await;
    let stamp = stored[0]["srvModified"].as_i64().expect("srvModified");
    let at = h
        .profiles(&format!("find[srvModified][$gte]={stamp}"))
        .await;
    assert_eq!(at.body.as_array().expect("array").len(), 1);
    let after = h.profiles(&format!("find[srvModified][$gt]={stamp}")).await;
    assert_eq!(after.body, json!([]));
}

#[tokio::test]
async fn profiles_loop_settings_and_utc_offset_filters_are_400() {
    let h = Harness::open(true).await;
    for query in ["find[loopSettings.dosingEnabled]=true", "find[utcOffset]=0"] {
        assert_400(&h.profiles(query).await, "unknown or unsupported field");
    }
}

#[tokio::test]
async fn profiles_uuid_id_matches_identifier() {
    let h = Harness::open(true).await;
    let uuid = "0b3c5a5e-1d2f-4a6b-8c9d-0e1f2a3b4c5d";
    let mut doc = trio_profile(&days_ago(10.0));
    doc["identifier"] = json!(uuid);
    assert_eq!(h.post(&doc).await.status, StatusCode::OK);
    h.post_starts(&[(&days_ago(1.0), None)]).await;
    let a = h.profiles(&format!("find[_id]={uuid}")).await;
    let found = a.body.as_array().expect("array");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["identifier"], uuid);
}

#[tokio::test]
async fn profiles_hide_soft_deleted() {
    let h = Harness::open(true).await;
    let mut deleted = trio_profile(&days_ago(1.0));
    deleted["isValid"] = json!(false);
    assert_eq!(h.post(&deleted).await.status, StatusCode::OK);
    assert_eq!(h.profiles("").await.body, json!([]));
}

/// Posts one live and one soft-deleted profile and answers their start dates (live, deleted).
async fn seed_live_and_deleted(h: &Harness) -> (String, String) {
    let live = days_ago(1.0);
    let gone = days_ago(2.0);
    h.post_starts(&[(&live, None)]).await;
    let mut deleted = trio_profile(&gone);
    deleted["isValid"] = json!(false);
    assert_eq!(h.post(&deleted).await.status, StatusCode::OK);
    (live, gone)
}

/// Naming `isValid` turns off the default hiding: `false` lists the soft-deleted profile only (v1-query-090), the
/// compat reset query.
#[tokio::test]
async fn profiles_is_valid_false_lists_soft_deleted() {
    let h = Harness::open(true).await;
    let (_, gone) = seed_live_and_deleted(&h).await;
    let a = h
        .profiles("find[isValid]=false&find[_id][$exists]=true")
        .await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(start_dates(&a), [gone.as_str()]);
}

/// `find[isValid]=true` lists the live profile only (query.md K2).
#[tokio::test]
async fn profiles_is_valid_true_lists_live_only() {
    let h = Harness::open(true).await;
    let (live, _) = seed_live_and_deleted(&h).await;
    let a = h.profiles("find[isValid]=true").await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(start_dates(&a), [live.as_str()]);
}

#[tokio::test]
async fn profiles_suffix_and_trailing_slash() {
    let h = Harness::open(true).await;
    let start = days_ago(1.0);
    h.post_starts(&[(&start, None)]).await;
    for path in ["/api/v1/profiles.json", "/api/v1/profiles/"] {
        let uri = format!("{path}?token={READ}");
        let a = h.send(Method::GET, &uri, None).await;
        assert_eq!(a.status, StatusCode::OK, "{path}");
        assert_eq!(start_dates(&a), [start.as_str()], "{path}");
    }
}

#[tokio::test]
async fn profiles_need_profile_read() {
    let h = Harness::open(true).await;
    let anonymous = h.send(Method::GET, "/api/v1/profiles", None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    let uri = format!("/api/v1/profiles?token={CREATE}&find[$where]=1");
    let create_only = h.send(Method::GET, &uri, None).await;
    assert_eq!(create_only.status, StatusCode::UNAUTHORIZED);
    assert_eq!(create_only.body, unauthorized());
}

#[path = "v1_profile_credentials_tests.rs"]
mod credentials;
