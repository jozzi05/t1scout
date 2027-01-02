//! Router tests for GET, POST, PUT and DELETE `/api/v1/treatments` on the production builder: flag gates, caller checks before the
//! query and the path, the follower and uploader read shapes from docs/api/clients (xDrip4iOS X7/X11, Trio T2, urchin
//! U2/U5), the delete shapes (Loop L5, Trio T7/T10), the upload shapes (Loop L3, Trio T5, xDrip4iOS X7, Zightscout
//! Z4) and their audit rows. GET and DELETE rows are seeded with SQL. Generated values only.
#![allow(
    clippy::expect_used,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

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

const READ: &str = "stub-read";
const ENTRIES_READ: &str = "stub-entries-read";
/// `treatments:delete` + `treatments:read`.
const WRITE: &str = "stub-write";
/// `treatments:delete` without `treatments:read`.
const DELETE_ONLY: &str = "stub-delete-only";
/// `treatments:create`, `:update`, `:delete` and `:read`.
const FULL: &str = "stub-full";
/// `treatments:create` and `:update` without `treatments:read`.
const UPLOAD_ONLY: &str = "stub-upload-only";
const JSON_UTF8: &str = "application/json; charset=utf-8";
const T: i64 = 1_768_464_000_000;
const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;
const HEX: &str = "65a4f00000000000000000b1";
const UUID: &str = "a1b2c3d4-0000-4000-8000-0000000000aa";

fn now_ms() -> i64 {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("after 1970");
    i64::try_from(since.as_millis()).expect("ms fit")
}

fn iso(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(ms)
        .expect("in range")
        .strftime("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}

/// One seeded treatment. `n` makes the core id and the default 24-hex `_id`.
#[derive(Default)]
struct Row {
    n: u32,
    at: i64,
    event: Option<&'static str>,
    carbs: Option<f64>,
    insulin: Option<f64>,
    author: Option<&'static str>,
    duration: Option<f64>,
    /// Trio's `id`.
    client_id: Option<&'static str>,
    ns_id: Option<&'static str>,
    identifier: Option<&'static str>,
    deleted: bool,
}

struct Harness {
    _dir: TempDir,
    store: Store,
    state: AppState,
    tokens: HashMap<String, CoreId>,
}

impl Harness {
    /// No API secret configured. `served` turns on the `v1` group, `v1.treatments.read` and `v1.treatments.write`.
    async fn open(served: bool) -> Self {
        let dir = TempDir::new().expect("temp dir");
        let store = Store::open(&dir.path().join(DATABASE_FILE_NAME))
            .await
            .expect("store");
        let ids = IdSource::sequence(T as u64, 1);
        let mut tokens = HashMap::new();
        for (name, permissions) in [
            (
                READ,
                PermissionSet::empty().with(Permission::TreatmentsRead),
            ),
            (
                ENTRIES_READ,
                PermissionSet::empty().with(Permission::EntriesRead),
            ),
            (
                WRITE,
                PermissionSet::empty()
                    .with(Permission::TreatmentsDelete)
                    .with(Permission::TreatmentsRead),
            ),
            (
                FULL,
                PermissionSet::empty()
                    .with(Permission::TreatmentsCreate)
                    .with(Permission::TreatmentsUpdate)
                    .with(Permission::TreatmentsDelete)
                    .with(Permission::TreatmentsRead),
            ),
            (
                UPLOAD_ONLY,
                PermissionSet::empty()
                    .with(Permission::TreatmentsCreate)
                    .with(Permission::TreatmentsUpdate),
            ),
            (
                DELETE_ONLY,
                PermissionSet::empty().with(Permission::TreatmentsDelete),
            ),
        ] {
            let id: CoreId = token_with(&store, &ids, name, permissions).await;
            tokens.insert(name.to_owned(), id);
        }
        let token_ids = tokens.clone();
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
                StubTable::new(tokens, HashMap::new()),
            ),
            None,
        );
        if served {
            for switch in [
                Switch::Group(Group::V1),
                Switch::Flag(Flag::V1TreatmentsRead),
                Switch::Flag(Flag::V1TreatmentsWrite),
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
            tokens: token_ids,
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

    /// GET `path?query&token=…` with the read token.
    async fn get(&self, path: &str, query: &str) -> Answer {
        let uri = format!("{path}?{query}&token={READ}");
        answer(send(self.app(), Method::GET, &uri, None).await).await
    }

    /// DELETE `path?query&token=…` with the write token.
    async fn delete(&self, path: &str, query: &str) -> Answer {
        let uri = format!("{path}?{query}&token={WRITE}");
        answer(send(self.app(), Method::DELETE, &uri, None).await).await
    }

    /// Treatments rows left, soft-deleted included.
    async fn rows(&self) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM treatments")
            .fetch_one(self.store.pool())
            .await
            .expect("count")
    }

    /// Treatments audit rows: the flag switches above record `legacy_flags` rows.
    async fn audit(&self) -> Vec<(String, i64, String, Option<Vec<u8>>)> {
        sqlx::query_as(
            "SELECT action, count, actor_kind, actor_id FROM audit_log WHERE subject = 'treatments' ORDER BY id",
        )
        .fetch_all(self.store.pool())
        .await
        .expect("audit")
    }

    async fn seed(&self, rows: &[Row]) {
        for row in rows {
            let id = format!("{:032x}", row.n);
            sqlx::query(
                "INSERT INTO treatments (id, modified_at, server_created_at, deleted_at, occurred_at, utc_offset_min,
                                         event_type, carbs, insulin, author, duration_min)
                 VALUES (unhex(?1), ?2, ?2, ?3, ?4, 0, ?5, ?6, ?7, ?8, ?9)",
            )
            .bind(&id)
            .bind(row.at)
            .bind(row.deleted.then_some(row.at))
            .bind(row.at)
            .bind(row.event)
            .bind(row.carbs)
            .bind(row.insulin)
            .bind(row.author)
            .bind(row.duration)
            .execute(self.store.pool())
            .await
            .expect("seed treatment");
            let ns_id = row
                .ns_id
                .map_or_else(|| format!("{:024x}", row.n), str::to_owned);
            sqlx::query(
                "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, identifier, client_id) VALUES (unhex(?1), ?2, 0, ?3, ?4)",
            )
            .bind(&id)
            .bind(ns_id)
            .bind(row.identifier)
            .bind(row.client_id)
            .execute(self.store.pool())
            .await
            .expect("seed ns treatment");
        }
    }
}

fn array(a: &Answer) -> &Vec<Value> {
    a.body.as_array().expect("JSON array")
}

fn events(a: &Answer) -> Vec<&str> {
    array(a)
        .iter()
        .map(|doc| doc["eventType"].as_str().unwrap_or(""))
        .collect()
}

fn note(n: u32, at: i64) -> Row {
    Row {
        n,
        at,
        event: Some("Note"),
        ..Row::default()
    }
}

fn event(n: u32, at: i64, event: &'static str) -> Row {
    Row {
        n,
        at,
        event: Some(event),
        ..Row::default()
    }
}

// ---- gate and auth ----

#[tokio::test]
async fn treatments_flags_off_answer_like_an_unknown_route() {
    let h = Harness::open(false).await;
    for (method, uri) in [
        (Method::GET, "/api/v1/treatments"),
        (Method::GET, "/api/v1/treatments.json"),
        (Method::HEAD, "/api/v1/treatments"),
        (Method::HEAD, "/api/v1/treatments.json"),
        (Method::POST, "/api/v1/treatments"),
        (Method::POST, "/api/v1/treatments.json"),
        (Method::PUT, "/api/v1/treatments"),
        (Method::PUT, "/api/v1/treatments.json"),
        (Method::DELETE, "/api/v1/treatments"),
        (Method::DELETE, "/api/v1/treatments.json"),
        (
            Method::DELETE,
            "/api/v1/treatments/65a4f00000000000000000b1",
        ),
        (
            Method::DELETE,
            "/api/v1/treatments/65a4f00000000000000000b1.json",
        ),
        (Method::DELETE, "/api/v1/treatments/*"),
    ] {
        let gated = raw_parts(send(h.app(), method.clone(), uri, None).await).await;
        let unknown = raw_parts(send(h.unregistered(), method.clone(), uri, None).await).await;
        assert_eq!(gated, unknown, "{method} {uri}");
    }
}

#[tokio::test]
async fn read_needs_treatments_read_checked_before_the_query() {
    let h = Harness::open(true).await;
    let anonymous = answer(
        send(
            h.app(),
            Method::GET,
            "/api/v1/treatments?count=x&find[x][$not]=1",
            None,
        )
        .await,
    )
    .await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    assert_eq!(anonymous.body, unauthorized());
    let uri = format!("/api/v1/treatments?count=x&token={ENTRIES_READ}");
    let other = answer(send(h.app(), Method::GET, &uri, None).await).await;
    assert_eq!(other.status, StatusCode::UNAUTHORIZED);
    assert_eq!(other.body, unauthorized());
    let refused = h.get("/api/v1/treatments", "count=x").await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
}

// ---- GET ----

#[tokio::test]
async fn xdrip4ios_x7_no_suffix_no_find_answers_json_newest_first() {
    let h = Harness::open(true).await;
    let now = now_ms();
    let mut rows: Vec<Row> = (0..105)
        .map(|i| note(i + 1, now - i64::from(i) * MINUTE))
        .collect();
    // Outside the 4-day window (v1-treatments-003).
    rows.push(note(200, now - 5 * DAY));
    h.seed(&rows).await;
    let a = h.get("/api/v1/treatments", "").await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.content_type, JSON_UTF8);
    let got: Vec<&str> = array(&a)
        .iter()
        .map(|doc| doc["created_at"].as_str().expect("created_at"))
        .collect();
    let want: Vec<String> = (0..100).map(|i| iso(now - i * MINUTE)).collect();
    assert_eq!(got, want);
}

#[tokio::test]
async fn csv_suffix_answers_json() {
    let h = Harness::open(true).await;
    h.seed(&[note(1, now_ms())]).await;
    let a = h.get("/api/v1/treatments.csv", "").await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.content_type, JSON_UTF8);
    assert_eq!(events(&a), ["Note"]);
}

#[tokio::test]
async fn carbs_and_insulin_are_null_when_absent() {
    let h = Harness::open(true).await;
    h.seed(&[note(1, now_ms())]).await;
    let a = h.get("/api/v1/treatments.json", "").await;
    let doc = &array(&a)[0];
    assert_eq!(doc["_id"], format!("{:024x}", 1));
    assert_eq!(doc["carbs"], Value::Null);
    assert_eq!(doc["insulin"], Value::Null);
    assert!(doc.get("carbs").is_some() && doc.get("insulin").is_some());
}

#[tokio::test]
async fn trio_t2_exists_and_ne_list_filters() {
    let h = Harness::open(true).await;
    let now = now_ms();
    h.seed(&[
        Row {
            n: 1,
            at: now,
            event: Some("Carb Correction"),
            carbs: Some(20.0),
            author: Some("synthetic-phone"),
            ..Row::default()
        },
        Row {
            n: 2,
            at: now - MINUTE,
            event: Some("Carb Correction"),
            carbs: Some(10.0),
            author: Some("Trio"),
            ..Row::default()
        },
        Row {
            n: 3,
            at: now - 2 * MINUTE,
            event: Some("Note"),
            author: Some("synthetic-phone"),
            ..Row::default()
        },
        Row {
            n: 4,
            at: now - 3 * DAY,
            event: Some("Carb Correction"),
            carbs: Some(5.0),
            author: Some("synthetic-phone"),
            ..Row::default()
        },
    ])
    .await;
    let query = format!(
        "find[carbs][$exists]=true&find[$and][0][enteredBy][$ne]=Trio\
         &find[$and][1][enteredBy][$ne]=iAPS+Remote&find[created_at][$gt]={}",
        iso(now - DAY)
    );
    let a = h.get("/api/v1/treatments.json", &query).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    let carbs: Vec<&Value> = array(&a).iter().map(|doc| &doc["carbs"]).collect();
    assert_eq!(carbs, [&json!(20)]);
}

#[tokio::test]
async fn urchin_u2_temp_basal_plus_is_space() {
    let h = Harness::open(true).await;
    let now = now_ms();
    h.seed(&[
        event(1, now, "Temp Basal"),
        event(2, now - MINUTE, "Note"),
        event(3, now - 2 * MINUTE, "Temp Basal"),
    ])
    .await;
    let a = h
        .get(
            "/api/v1/treatments.json",
            "find[eventType]=Temp+Basal&count=1",
        )
        .await;
    assert_eq!(events(&a), ["Temp Basal"]);
    assert_eq!(array(&a)[0]["_id"], format!("{:024x}", 1));
}

#[tokio::test]
async fn urchin_u5_insulin_exists() {
    let h = Harness::open(true).await;
    let now = now_ms();
    h.seed(&[
        Row {
            n: 1,
            at: now,
            event: Some("Correction Bolus"),
            insulin: Some(1.5),
            ..Row::default()
        },
        note(2, now - MINUTE),
    ])
    .await;
    let a = h
        .get(
            "/api/v1/treatments.json",
            "find[insulin][$exists]=true&count=10",
        )
        .await;
    assert_eq!(events(&a), ["Correction Bolus"]);
    assert_eq!(array(&a)[0]["insulin"], json!(1.5));
}

#[tokio::test]
async fn or_branches_match_either() {
    let h = Harness::open(true).await;
    let now = now_ms();
    h.seed(&[
        note(1, now),
        Row {
            n: 2,
            at: now - MINUTE,
            event: Some("Meal Bolus"),
            carbs: Some(30.0),
            ..Row::default()
        },
        Row {
            n: 3,
            at: now - 2 * MINUTE,
            event: Some("Meal Bolus"),
            carbs: Some(5.0),
            ..Row::default()
        },
    ])
    .await;
    let a = h
        .get(
            "/api/v1/treatments.json",
            "find[$or][0][eventType]=Note&find[$or][1][carbs][$gte]=10",
        )
        .await;
    assert_eq!(events(&a), ["Note", "Meal Bolus"]);
}

#[tokio::test]
async fn not_operator_is_400_like_nightscout() {
    let h = Harness::open(true).await;
    let a = h
        .get("/api/v1/treatments.json", "find[carbs][$not]=5")
        .await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert_eq!(a.content_type, JSON_UTF8);
    assert_eq!(
        a.body,
        json!({
            "status": 400,
            "message": "Query operator $not is not supported by the Nightscout API v1 field filter. Supported \
                        operators: $and $or (top level), $eq $ne $gt $gte $lt $lte $in $nin $regex $options \
                        $exists $type (on a field)."
        })
    );
}

#[tokio::test]
async fn event_type_slash_regex_is_case_insensitive() {
    let h = Harness::open(true).await;
    let now = now_ms();
    h.seed(&[
        event(1, now, "Temp Basal"),
        event(2, now - MINUTE, "Note"),
        event(3, now - 2 * MINUTE, "Temporary Target"),
    ])
    .await;
    let a = h
        .get("/api/v1/treatments.json", "find[eventType]=/^temp/i")
        .await;
    assert_eq!(events(&a), ["Temp Basal", "Temporary Target"]);
}

#[tokio::test]
async fn unmapped_field_is_400() {
    let h = Harness::open(true).await;
    let a = h.get("/api/v1/treatments.json", "find[amount]=1").await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        a.body,
        json!({"status": 400, "message": "unknown or unsupported field"})
    );
}

#[tokio::test]
async fn xdrip4ios_x11_find_id_without_window() {
    let h = Harness::open(true).await;
    let now = now_ms();
    h.seed(&[
        Row {
            ns_id: Some(HEX),
            ..note(1, now - 30 * DAY)
        },
        note(2, now),
    ])
    .await;
    let query = format!("find[_id]={HEX}&count=1");
    let a = h.get("/api/v1/treatments.json", &query).await;
    assert_eq!(array(&a).len(), 1);
    assert_eq!(array(&a)[0]["_id"], HEX);
}

#[tokio::test]
async fn uuid_find_id_matches_identifier() {
    let h = Harness::open(true).await;
    let now = now_ms();
    h.seed(&[
        Row {
            identifier: Some(UUID),
            ..note(1, now - 10 * DAY)
        },
        note(2, now),
    ])
    .await;
    let a = h
        .get("/api/v1/treatments.json", &format!("find[_id]={UUID}"))
        .await;
    assert_eq!(array(&a).len(), 1);
    assert_eq!(array(&a)[0]["identifier"], UUID);
}

#[tokio::test]
async fn is_valid_false_lists_soft_deleted() {
    let h = Harness::open(true).await;
    let now = now_ms();
    h.seed(&[
        note(1, now),
        Row {
            deleted: true,
            ..event(2, now - MINUTE, "Site Change")
        },
    ])
    .await;
    assert_eq!(
        events(&h.get("/api/v1/treatments.json", "").await),
        ["Note"]
    );
    let gone = h
        .get("/api/v1/treatments.json", "find[isValid]=false")
        .await;
    assert_eq!(events(&gone), ["Site Change"]);
    assert_eq!(array(&gone)[0]["isValid"], false);
}

#[tokio::test]
async fn is_valid_exists_lists_every_row() {
    let h = Harness::open(true).await;
    let now = now_ms();
    h.seed(&[
        note(1, now),
        Row {
            deleted: true,
            ..event(2, now - MINUTE, "Site Change")
        },
    ])
    .await;
    let a = h
        .get("/api/v1/treatments.json", "find[isValid][$exists]=true")
        .await;
    assert_eq!(events(&a), ["Note", "Site Change"]);
}

#[tokio::test]
async fn sort_created_at_ascending_answers_oldest_first() {
    let h = Harness::open(true).await;
    let now = now_ms();
    h.seed(&[
        event(1, now, "C"),
        event(2, now - MINUTE, "B"),
        event(3, now - 2 * MINUTE, "A"),
    ])
    .await;
    let a = h
        .get("/api/v1/treatments.json", "sort[created_at]=1&count=2")
        .await;
    assert_eq!(events(&a), ["A", "B"]);
}

#[tokio::test]
async fn sort_other_field_is_400() {
    let h = Harness::open(true).await;
    let a = h.get("/api/v1/treatments.json", "sort[carbs]=1").await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        a.body,
        json!({"status": 400, "message": "sort supports only one sort[created_at] key, with 1, -1, asc, desc, ascending or descending"})
    );
}

#[tokio::test]
async fn if_modified_since_from_last_modified_answers_304() {
    let h = Harness::open(true).await;
    // Whole seconds, so the header round-trips exactly.
    let newest = now_ms() / 1_000 * 1_000;
    h.seed(&[note(1, newest), note(2, newest - MINUTE)]).await;
    let first = send(
        h.app(),
        Method::GET,
        &format!("/api/v1/treatments.json?token={READ}"),
        None,
    )
    .await;
    assert_eq!(first.status(), StatusCode::OK);
    let modified = first
        .headers()
        .get(header::LAST_MODIFIED)
        .expect("Last-Modified")
        .clone();
    let request = Request::builder()
        .method(Method::GET)
        .uri(format!("/api/v1/treatments.json?token={READ}"))
        .header(header::IF_MODIFIED_SINCE, modified)
        .body(Body::empty())
        .expect("request");
    let (status, _, body) = raw_parts(h.app().oneshot(request).await.expect("response")).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());
}

#[tokio::test]
async fn count_zero_has_deprecation_headers() {
    let h = Harness::open(true).await;
    let now = now_ms();
    h.seed(&[note(1, now)]).await;
    let uri = format!(
        "/api/v1/treatments.json?count=0&find[created_at][$gte]={}&find[created_at][$lte]={}&token={READ}",
        iso(now - DAY),
        iso(now + DAY)
    );
    let response = send(h.app(), Method::GET, &uri, None).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["deprecation"], "true");
    assert!(
        response.headers()[header::WARNING]
            .to_str()
            .expect("ascii")
            .contains("API_V1_COUNT_ZERO_WINDOW")
    );
    let a = answer(response).await;
    assert_eq!(events(&a), ["Note"]);
}

// ---- DELETE: auth ----

fn deleted(n: u64) -> Value {
    json!({"acknowledged": true, "deletedCount": n, "n": n})
}

impl Harness {
    /// The `delete` audit row of one write-token request deleting `n` rows by id.
    fn delete_row(&self, action: &str, n: i64) -> (String, i64, String, Option<Vec<u8>>) {
        (
            action.to_owned(),
            n,
            "token".to_owned(),
            Some(self.tokens[WRITE].as_bytes().to_vec()),
        )
    }
}

/// `treatments:delete` alone, `treatments:read` alone or no credential → 401, on both paths; nothing is deleted.
#[tokio::test]
async fn deletes_need_the_delete_and_the_read_permission() {
    let h = Harness::open(true).await;
    h.seed(&[note(1, now_ms())]).await;
    let id = format!("{:024x}", 1);
    for path in [
        "/api/v1/treatments.json?find[eventType]=Note".to_owned(),
        format!("/api/v1/treatments/{id}?x=1"),
    ] {
        for token in [Some(DELETE_ONLY), Some(READ), None] {
            let uri = token.map_or_else(|| path.clone(), |t| format!("{path}&token={t}"));
            let a = answer(send(h.app(), Method::DELETE, &uri, None).await).await;
            assert_eq!(a.status, StatusCode::UNAUTHORIZED, "{uri}");
            assert_eq!(a.body, unauthorized(), "{uri}");
        }
    }
    assert_eq!(h.rows().await, 1);
    assert!(h.audit().await.is_empty());
}

/// The caller is checked before the path (`%FF` is not UTF-8: a path rejection) and before a bad `count`.
#[tokio::test]
async fn delete_id_caller_check_runs_before_the_path() {
    let h = Harness::open(true).await;
    let anonymous = answer(
        send(
            h.app(),
            Method::DELETE,
            "/api/v1/treatments/%FF?count=0",
            None,
        )
        .await,
    )
    .await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    assert_eq!(anonymous.body, unauthorized());
    let uri = format!("/api/v1/treatments/%FF?token={WRITE}");
    let (status, _, _) = raw_parts(send(h.app(), Method::DELETE, &uri, None).await).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

// ---- DELETE /treatments/{id} ----

#[tokio::test]
async fn loop_l5_delete_by_24_hex_id() {
    let h = Harness::open(true).await;
    h.seed(&[
        Row {
            ns_id: Some(HEX),
            ..note(1, now_ms())
        },
        note(2, now_ms()),
    ])
    .await;
    // v1-treatments-050: either hex case matches.
    let a = h
        .delete(&format!("/api/v1/treatments/{}", HEX.to_uppercase()), "")
        .await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.content_type, JSON_UTF8);
    assert_eq!(a.body, deleted(1));
    assert_eq!(h.rows().await, 1);
    assert_eq!(h.audit().await, [h.delete_row("delete", 1)]);
}

/// v1-treatments-050, KD-25: a UUID matches the stored `identifier`.
#[tokio::test]
async fn loop_l5_delete_by_uuid_matches_identifier() {
    let h = Harness::open(true).await;
    h.seed(&[
        Row {
            event: Some("Temporary Override"),
            identifier: Some(UUID),
            ..note(1, now_ms())
        },
        note(2, now_ms()),
    ])
    .await;
    let a = h
        .delete(&format!("/api/v1/treatments/{UUID}.json"), "")
        .await;
    assert_eq!(a.body, deleted(1));
    assert_eq!(h.rows().await, 1);
    assert_eq!(h.audit().await, [h.delete_row("delete", 1)]);
}

/// v1-treatments-052: Nightguard and Loop also delete ids that do not exist.
#[tokio::test]
async fn unknown_id_is_deleted_count_0_without_audit() {
    let h = Harness::open(true).await;
    h.seed(&[note(1, now_ms())]).await;
    for id in [HEX, UUID, "not-an-object-id"] {
        let a = h.delete(&format!("/api/v1/treatments/{id}"), "").await;
        assert_eq!(a.status, StatusCode::OK, "{id}");
        assert_eq!(a.body, deleted(0), "{id}");
    }
    assert_eq!(h.rows().await, 1);
    assert!(h.audit().await.is_empty());
}

/// Without a `find` the id path has no window: a treatment older than 4 days is deleted, and `count` is not a `find`.
#[tokio::test]
async fn delete_id_without_find_uses_the_id_path() {
    let h = Harness::open(true).await;
    h.seed(&[Row {
        ns_id: Some(HEX),
        ..note(1, now_ms() - 10 * DAY)
    }])
    .await;
    let a = h
        .delete(&format!("/api/v1/treatments/{HEX}"), "count=5")
        .await;
    assert_eq!(a.body, deleted(1));
    assert_eq!(h.rows().await, 0);
    assert_eq!(h.audit().await, [h.delete_row("delete", 1)]);
}

/// D6: a `find` is ANDed with the id, like Nightscout's `find._id = id`.
#[tokio::test]
async fn delete_id_with_other_find_keys_ands_them() {
    let h = Harness::open(true).await;
    h.seed(&[
        Row {
            ns_id: Some(HEX),
            ..note(1, now_ms() - 10 * DAY)
        },
        note(2, now_ms()),
    ])
    .await;
    let path = format!("/api/v1/treatments/{HEX}");
    let miss = h.delete(&path, "find[eventType]=Meal+Bolus").await;
    assert_eq!(miss.body, deleted(0));
    assert_eq!(h.rows().await, 2);
    assert!(h.audit().await.is_empty());
    // The id lifts the 4-day window, and the other Note is not matched.
    let hit = h.delete(&path, "find[eventType]=Note").await;
    assert_eq!(hit.body, deleted(1));
    assert_eq!(h.rows().await, 1);
    assert_eq!(h.audit().await, [h.delete_row("delete_by_filter", 1)]);
}

/// v1-query-032: a bad `count` answers 400 on the id path too, and nothing is deleted.
#[tokio::test]
async fn delete_id_bad_count_is_400() {
    let h = Harness::open(true).await;
    h.seed(&[Row {
        ns_id: Some(HEX),
        ..note(1, now_ms())
    }])
    .await;
    let a = h
        .delete(&format!("/api/v1/treatments/{HEX}"), "count=0")
        .await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        a.body["description"],
        "count must be a whole number of documents, 1 or greater"
    );
    assert_eq!(h.rows().await, 1);
}

// ---- DELETE /treatments?find… and /treatments/* ----

#[tokio::test]
async fn trio_t7_delete_by_client_id() {
    let h = Harness::open(true).await;
    let now = now_ms();
    h.seed(&[
        Row {
            client_id: Some("synthetic-trio-1"),
            carbs: Some(20.0),
            ..event(1, now, "Carb Correction")
        },
        Row {
            client_id: Some("synthetic-trio-2"),
            carbs: Some(10.0),
            ..event(2, now, "Carb Correction")
        },
    ])
    .await;
    let a = h
        .delete("/api/v1/treatments.json", "find[id][$eq]=synthetic-trio-1")
        .await;
    assert_eq!(a.body, deleted(1));
    assert_eq!(h.rows().await, 1);
    assert_eq!(h.audit().await, [h.delete_row("delete_by_filter", 1)]);
}

/// v1-treatments-051: `created_at` pins the date, so the default window does not apply.
#[tokio::test]
async fn trio_t10_delete_by_created_at_and_event_type() {
    let h = Harness::open(true).await;
    let at = now_ms() - 10 * DAY;
    h.seed(&[
        event(1, at, "Exercise"),
        event(2, at, "Note"),
        event(3, at + MINUTE, "Exercise"),
    ])
    .await;
    let query = format!(
        "find[created_at][$eq]={}&find[eventType][$eq]=Exercise",
        iso(at)
    );
    let a = h.delete("/api/v1/treatments.json", &query).await;
    assert_eq!(a.body, deleted(1));
    assert_eq!(h.rows().await, 2);
}

/// `/*` deletes what `find` matches, within the 4-day window when `find` has no date (v1-treatments-051).
#[tokio::test]
async fn delete_star_uses_the_query_find() {
    let h = Harness::open(true).await;
    let now = now_ms();
    h.seed(&[
        note(1, now),
        event(2, now, "Exercise"),
        note(3, now - 10 * DAY),
    ])
    .await;
    let a = h
        .delete("/api/v1/treatments/*", "find[eventType]=Note")
        .await;
    assert_eq!(a.body, deleted(1));
    assert_eq!(h.rows().await, 2);
    // Everything since 1970. A bare `1970` is a number below the smallest epoch-ms date and answers 400, so the bound is
    // a date string.
    let reset = h
        .delete("/api/v1/treatments/*", "find[created_at][$gte]=1970-01-01")
        .await;
    assert_eq!(reset.body, deleted(2));
    assert_eq!(h.rows().await, 0);
}

/// v1-query-091: DELETE is not filtered by `isValid`.
#[tokio::test]
async fn delete_includes_soft_deleted() {
    let h = Harness::open(true).await;
    let now = now_ms();
    h.seed(&[
        note(1, now),
        Row {
            deleted: true,
            ..note(2, now)
        },
    ])
    .await;
    let a = h.delete("/api/v1/treatments", "find[eventType]=Note").await;
    assert_eq!(a.body, deleted(2));
    assert_eq!(h.rows().await, 0);
}

#[tokio::test]
async fn delete_refused_operator_and_bad_count_are_400() {
    let h = Harness::open(true).await;
    h.seed(&[note(1, now_ms())]).await;
    for query in [
        "find[eventType][$not]=Note",
        "find[eventType][$where]=1",
        "count=0&find[eventType]=Note",
        "count=x&find[eventType]=Note",
        "find[unmapped]=1",
    ] {
        let a = h.delete("/api/v1/treatments", query).await;
        assert_eq!(a.status, StatusCode::BAD_REQUEST, "{query}");
    }
    assert_eq!(h.rows().await, 1);
    assert!(h.audit().await.is_empty());
}

/// One audit row per committed chunk of 5 000 rows: 5 001 matching rows → 2 rows.
#[tokio::test]
async fn delete_by_find_records_one_audit_row_per_chunk() {
    let h = Harness::open(true).await;
    let now = now_ms();
    sqlx::query(
        "INSERT INTO treatments (id, modified_at, server_created_at, occurred_at, event_type)
         WITH RECURSIVE seq(x) AS (SELECT 0 UNION ALL SELECT x + 1 FROM seq WHERE x + 1 < 5001)
         SELECT unhex(printf('%032x', 100000 + x)), ?1, ?1, ?1 - x, 'Note' FROM seq",
    )
    .bind(now)
    .execute(h.store.pool())
    .await
    .expect("seed treatments");
    let a = h.delete("/api/v1/treatments", "find[eventType]=Note").await;
    assert_eq!(a.body, deleted(5_001));
    assert_eq!(
        h.audit().await,
        [
            h.delete_row("delete_by_filter", 5_000),
            h.delete_row("delete_by_filter", 1)
        ]
    );
}

// ---- POST and PUT ----

impl Harness {
    async fn upload(&self, method: Method, token: &str, body: &Value) -> Answer {
        let uri = format!("/api/v1/treatments?token={token}");
        answer(send(self.app(), method, &uri, Some(body)).await).await
    }

    /// A POST that must answer 200 and a JSON array; returns its documents.
    async fn post_ok(&self, body: &Value) -> Vec<Value> {
        let a = self.upload(Method::POST, FULL, body).await;
        assert_eq!(a.status, StatusCode::OK, "{}", a.body);
        assert_eq!(a.content_type, JSON_UTF8);
        array(&a).clone()
    }

    /// A PUT that must answer 200 and one JSON object.
    async fn put_ok(&self, body: &Value) -> Value {
        let a = self.upload(Method::PUT, FULL, body).await;
        assert_eq!(a.status, StatusCode::OK, "{}", a.body);
        assert_eq!(a.content_type, JSON_UTF8);
        assert!(a.body.is_object(), "{}", a.body);
        a.body
    }

    /// Every stored treatment, newest first.
    async fn stored(&self) -> Vec<Value> {
        array(&self.get("/api/v1/treatments", "count=1000").await).clone()
    }

    /// The audit row of one write of `n` treatments with the full token.
    fn write_row(&self, n: i64) -> (String, i64, String, Option<Vec<u8>>) {
        (
            "write".to_owned(),
            n,
            "token".to_owned(),
            Some(self.tokens[FULL].as_bytes().to_vec()),
        )
    }
}

fn total_carbs(docs: &[Value]) -> f64 {
    docs.iter().filter_map(|doc| doc["carbs"].as_f64()).sum()
}

/// A meal eaten `minutes` after the bolus at `at`.
fn prebolus(at: i64, minutes: i64) -> Value {
    json!({
        "eventType": "Meal Bolus", "created_at": iso(at), "enteredBy": "synthetic-tester",
        "carbs": 30, "insulin": 1, "preBolus": minutes
    })
}

/// Create and update without `treatments:read`, other permissions and no credential → 401; nothing is stored.
#[tokio::test]
async fn uploads_need_the_write_and_the_read_permission() {
    let h = Harness::open(true).await;
    let body = json!({"eventType": "Note"});
    for method in [Method::POST, Method::PUT] {
        for token in [UPLOAD_ONLY, READ, WRITE] {
            let a = h.upload(method.clone(), token, &body).await;
            assert_eq!(a.status, StatusCode::UNAUTHORIZED, "{method} {token}");
            assert_eq!(a.body, unauthorized(), "{method} {token}");
        }
        let uri = "/api/v1/treatments";
        let a = answer(send(h.app(), method.clone(), uri, Some(&body)).await).await;
        assert_eq!(a.status, StatusCode::UNAUTHORIZED, "{method}");
    }
    assert_eq!(h.rows().await, 0);
    assert!(h.audit().await.is_empty());
}

/// Zightscout Z4 and Nightguard read 401 as "read-only token".
#[tokio::test]
async fn read_only_token_post_is_401() {
    let h = Harness::open(true).await;
    let uri = format!("/api/v1/treatments.json?token={READ}");
    let body = json!([{"eventType": "Note", "notes": "verify"}]);
    let a = answer(send(h.app(), Method::POST, &uri, Some(&body)).await).await;
    assert_eq!(a.status, StatusCode::UNAUTHORIZED);
    assert_eq!(a.body, unauthorized());
    assert_eq!(h.rows().await, 0);
}

/// A chunked body has no Content-Length, so only reading it can hit the cap: 401 and an unpolled stream show that the
/// caller is checked first.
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
        .uri("/api/v1/treatments")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from_stream(stream))
        .expect("request");
    let a = answer(h.app().oneshot(request).await.expect("respond")).await;
    assert_eq!(a.status, StatusCode::UNAUTHORIZED);
    assert!(!polled.load(Ordering::SeqCst), "the body was read");
}

/// Loop matches the answer to its request by position and keeps each `_id`; a UUID `_id` becomes the identifier.
#[tokio::test]
async fn loop_l3_array_answers_same_length_with_ids() {
    let h = Harness::open(true).await;
    let now = now_ms();
    let docs = h
        .post_ok(&json!([
            {"eventType": "Temporary Override", "created_at": iso(now), "enteredBy": "Loop", "_id": UUID,
             "duration": 60, "insulinNeedsScaleFactor": 1.2},
            {"eventType": "Correction Bolus", "created_at": iso(now - 2 * MINUTE), "enteredBy": "Loop",
             "insulin": 0.5, "syncIdentifier": "sync-1"},
            {"eventType": "Carb Correction", "created_at": iso(now - MINUTE), "enteredBy": "Loop", "carbs": 20,
             "absorptionTime": 180}
        ]))
        .await;
    let sent: Vec<&str> = docs
        .iter()
        .map(|doc| doc["eventType"].as_str().expect("eventType"))
        .collect();
    assert_eq!(
        sent,
        ["Temporary Override", "Correction Bolus", "Carb Correction"]
    );
    for doc in &docs {
        assert_eq!(doc["_id"].as_str().expect("_id").len(), 24, "{doc}");
    }
    assert_eq!(docs[0]["identifier"], UUID);
    assert_eq!(h.rows().await, 3);
}

/// Trio's connection check: a single object still answers an array.
#[tokio::test]
async fn trio_t5_single_note_answers_array() {
    let h = Harness::open(true).await;
    let docs = h
        .post_ok(&json!({"eventType": "Note", "enteredBy": "Trio", "notes": "Trio connected"}))
        .await;
    assert_eq!(docs.len(), 1);
    assert_eq!(docs[0]["notes"], "Trio connected");
}

#[tokio::test]
async fn prebolus_companion_follows_its_parent() {
    let h = Harness::open(true).await;
    let at = now_ms();
    let note = json!({"eventType": "Note", "created_at": iso(at)});
    let docs = h.post_ok(&json!([prebolus(at, 15), note])).await;
    assert_eq!(docs.len(), 3);
    assert_eq!(docs[0]["insulin"], 1);
    assert_eq!(docs[0].get("carbs"), None);
    assert_eq!(docs[1]["carbs"], 30);
    assert_eq!(docs[1]["created_at"], iso(at + 15 * MINUTE));
    assert_eq!(docs[2]["eventType"], "Note");
}

/// KD-31.
#[tokio::test]
async fn prebolus_without_carbs_writes_no_companion() {
    let h = Harness::open(true).await;
    let docs = h
        .post_ok(&json!({"eventType": "Meal Bolus", "insulin": 1, "preBolus": 15}))
        .await;
    assert_eq!(docs.len(), 1);
    assert_eq!(h.rows().await, 1);
}

#[tokio::test]
async fn prebolus_posted_twice_keeps_one_companion() {
    let h = Harness::open(true).await;
    let body = prebolus(now_ms(), 15);
    h.post_ok(&body).await;
    h.post_ok(&body).await;
    let stored = h.stored().await;
    assert_eq!(stored.len(), 2);
    assert!((total_carbs(&stored) - 30.0).abs() < f64::EPSILON);
}

/// Nightscout keeps the old companion too (recorded `v1-treatments-031-prebolus-changed-minutes`).
#[tokio::test]
async fn prebolus_changed_minutes_adds_a_companion_at_the_new_time() {
    let h = Harness::open(true).await;
    let at = now_ms();
    h.post_ok(&prebolus(at, 15)).await;
    h.post_ok(&prebolus(at, 30)).await;
    let stored = h.stored().await;
    let times: Vec<&str> = stored
        .iter()
        .map(|doc| doc["created_at"].as_str().expect("created_at"))
        .collect();
    assert_eq!(
        times,
        [iso(at + 30 * MINUTE), iso(at + 15 * MINUTE), iso(at)]
    );
    assert!((total_carbs(&stored) - 60.0).abs() < f64::EPSILON);
}

#[tokio::test]
async fn prebolus_post_then_put_of_the_read_back_parent_keeps_carbs_once() {
    let h = Harness::open(true).await;
    h.post_ok(&prebolus(now_ms(), 15)).await;
    let parent = h.stored().await.remove(1);
    assert_eq!(parent["insulin"], 1);
    h.put_ok(&parent).await;
    let stored = h.stored().await;
    assert_eq!(stored.len(), 2);
    assert_eq!(stored[1]["carbs"], Value::Null);
    assert!((total_carbs(&stored) - 30.0).abs() < f64::EPSILON);
}

/// PUT keeps the carbs on the parent (KD-72) and never touches the companion of an earlier POST.
#[tokio::test]
async fn prebolus_post_then_put_with_carbs_counts_them_twice_kd72() {
    let h = Harness::open(true).await;
    let mut body = prebolus(now_ms(), 15);
    let posted = h.post_ok(&body).await;
    body["_id"] = posted[0]["_id"].clone();
    h.put_ok(&body).await;
    let stored = h.stored().await;
    assert_eq!(stored.len(), 2);
    assert!((total_carbs(&stored) - 60.0).abs() < f64::EPSILON);
}

/// v1-treatments-028.
#[tokio::test]
async fn repost_by_identifier_replaces_and_drops_unsent_fields() {
    let h = Harness::open(true).await;
    let now = now_ms();
    let first = h
        .post_ok(&json!({"identifier": UUID, "eventType": "Note", "created_at": iso(now), "notes": "old"}))
        .await;
    let second = h
        .post_ok(&json!({"identifier": UUID, "eventType": "Note", "created_at": iso(now - MINUTE)}))
        .await;
    assert_eq!(second[0]["_id"], first[0]["_id"]);
    let stored = h.stored().await;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].get("notes"), None);
    assert_eq!(stored[0]["created_at"], iso(now - MINUTE));
}

/// v1-treatments-032.
#[tokio::test]
async fn fallback_replace_answers_without_id() {
    let h = Harness::open(true).await;
    let body = json!({"eventType": "Meal Bolus", "created_at": iso(now_ms()), "carbs": 30, "insulin": 2.5});
    assert!(h.post_ok(&body).await[0]["_id"].is_string());
    assert_eq!(h.post_ok(&body).await[0].get("_id"), None);
    assert_eq!(h.rows().await, 1);
}

/// v1-treatments-030: nothing of the batch is stored.
#[tokio::test]
async fn event_type_number_is_500_mongo_error() {
    let h = Harness::open(true).await;
    let body = json!([{"eventType": "Note"}, {"eventType": 1}]);
    let a = h.upload(Method::POST, FULL, &body).await;
    assert_eq!(a.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(a.body["message"], "Mongo Error");
    assert_eq!(h.rows().await, 0);
}

/// Trio edits a meal by deleting its own `id` and posting the new amount.
#[tokio::test]
async fn trio_meal_edit_delete_by_id_then_post_keeps_only_the_new_amount() {
    let h = Harness::open(true).await;
    let at = iso(now_ms() - MINUTE);
    let meal = |carbs: i64| json!([{"eventType": "Carb Correction", "created_at": at, "enteredBy": "Trio", "id": "trio-1", "carbs": carbs}]);
    h.post_ok(&meal(30)).await;
    let a = h
        .delete("/api/v1/treatments.json", "find[id][$eq]=trio-1")
        .await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.body, deleted(1));
    h.post_ok(&meal(45)).await;
    let stored = h.stored().await;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0]["carbs"], 45);
}

#[tokio::test]
async fn post_writes_one_write_audit_row() {
    let h = Harness::open(true).await;
    let now = now_ms();
    h.post_ok(&json!([
        {"eventType": "Note", "created_at": iso(now)},
        {"eventType": "Exercise", "created_at": iso(now)}
    ]))
    .await;
    assert_eq!(h.audit().await, [h.write_row(2)]);
}

#[tokio::test]
async fn post_empty_array_answers_empty_array_without_audit() {
    let h = Harness::open(true).await;
    assert!(h.post_ok(&json!([])).await.is_empty());
    assert!(h.audit().await.is_empty());
}

/// v1-query-033.
#[tokio::test]
async fn post_ignores_count_and_sort() {
    let h = Harness::open(true).await;
    let uri = format!("/api/v1/treatments.json?count=abc&sort[x]=1&token={FULL}");
    let body = json!([{"eventType": "Note"}]);
    let a = answer(send(h.app(), Method::POST, &uri, Some(&body)).await).await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(array(&a).len(), 1);
}

/// v1-treatments-041.
#[tokio::test]
async fn xdrip4ios_x7_put_with_id_replaces_and_answers_one_object() {
    let h = Harness::open(true).await;
    let now = now_ms();
    let doc = |carbs: i64| json!({"_id": HEX, "eventType": "Carbs", "created_at": iso(now), "enteredBy": "xDrip4iOS", "carbs": carbs});
    h.post_ok(&doc(20)).await;
    let put = h.put_ok(&doc(25)).await;
    assert_eq!(put["_id"], HEX);
    assert_eq!(put["carbs"], 25);
    let stored = h.stored().await;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0]["carbs"], 25);
}

/// v1-treatments-042.
#[tokio::test]
async fn put_without_match_inserts() {
    let h = Harness::open(true).await;
    let put = h
        .put_ok(&json!({"eventType": "Note", "notes": "synthetic"}))
        .await;
    assert!(put["_id"].is_string(), "{put}");
    assert_eq!(h.rows().await, 1);
}

/// KD-72.
#[tokio::test]
async fn put_prebolus_keeps_carbs_on_parent() {
    let h = Harness::open(true).await;
    let put = h.put_ok(&prebolus(now_ms(), 15)).await;
    assert_eq!(put["carbs"], 30);
    assert_eq!(h.rows().await, 1);
}

/// KD-74.
#[tokio::test]
async fn put_array_is_400() {
    let h = Harness::open(true).await;
    let body = json!([{"eventType": "Note"}]);
    let a = h.upload(Method::PUT, FULL, &body).await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
    assert_eq!(h.rows().await, 0);
}

#[tokio::test]
async fn put_writes_one_write_audit_row() {
    let h = Harness::open(true).await;
    h.put_ok(&json!({"eventType": "Note"})).await;
    assert_eq!(h.audit().await, [h.write_row(1)]);
}

/// GET adds only the two amounts a read always has (v1-treatments-007). mmol/L glucose reads back as sent.
#[tokio::test]
async fn post_then_get_round_trips_the_document() {
    let h = Harness::open(true).await;
    let mut posted = h
        .post_ok(&json!({
            "eventType": "BG Check", "created_at": iso(now_ms()), "glucose": 5.5, "glucoseType": "Finger",
            "units": "mmol", "notes": "synthetic", "reason": "unmodelled field"
        }))
        .await
        .remove(0);
    posted["carbs"] = Value::Null;
    posted["insulin"] = Value::Null;
    assert_eq!(h.stored().await, [posted]);
}
