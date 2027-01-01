//! Router tests for the v1 entries on the production builder: flag gate, caller checks before parsing, the read formats
//! and paths, and the uploader and follower request shapes from docs/api/clients (xDrip+ X2 and F2, Juggluco J1, Trio T8,
//! xDrip4iOS X3/X4, NightWear).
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
use http_body_util::BodyExt;
use serde_json::{Value, json};
use t1scout_core::audit::test_audit_context;
use t1scout_core::auth::{
    Origin, Permission, PermissionSet, RoleName, TokenName, assign_role, create_role, insert_token,
};
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::DriftWarner;
use t1scout_core::db::WriteTx;
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::time::EpochMillis;
use t1scout_nightscout::legacy::{Flag, Group, Switch};
use tempfile::TempDir;
use tower::ServiceExt;

use crate::auth::{ApiSecretState, CredentialResolver, StubTable, test_mac};
use crate::config::DATABASE_FILE_NAME;
use crate::store::Store;
use crate::{AppState, ClientIpSource};

const FULL: &str = "stub-full";
const READ: &str = "stub-read";
const CREATE: &str = "stub-create";
const DELETE: &str = "stub-delete";
const T: i64 = 1_768_464_000_000;

struct Harness {
    _dir: TempDir,
    store: Store,
    state: AppState,
}

pub(crate) struct Answer {
    pub(crate) status: StatusCode,
    pub(crate) content_type: String,
    pub(crate) body: Value,
}

pub(crate) async fn token_with(
    store: &Store,
    ids: &IdSource,
    name: &str,
    permissions: PermissionSet,
) -> CoreId {
    let begin = || WriteTx::begin_for_tests(store.pool(), ChangeFeed::new());
    let mut tx = begin().await.expect("begin");
    let role = create_role(
        &mut tx,
        ids,
        RoleName::new(format!("R_{name}")).expect("name"),
        Origin::T1scout,
        None,
        None,
        permissions,
    )
    .await
    .expect("role")
    .id;
    tx.commit().await.expect("commit");
    let mut tx = begin().await.expect("begin");
    let token = insert_token(
        &mut tx,
        ids,
        TokenName::new(format!("T_{name}")).expect("name"),
        None,
    )
    .await
    .expect("token")
    .id;
    tx.commit().await.expect("commit");
    let mut tx = begin().await.expect("begin");
    assign_role(&mut tx, token, role, Origin::T1scout)
        .await
        .expect("assign");
    tx.commit().await.expect("commit");
    token
}

impl Harness {
    /// No API secret configured (v1-query-002 differs: write routes exist without one). `served` turns on the `v1`
    /// group, `v1.entries.read` and `v1.entries.write`.
    async fn open(served: bool) -> Self {
        let dir = TempDir::new().expect("temp dir");
        let store = Store::open(&dir.path().join(DATABASE_FILE_NAME))
            .await
            .expect("store");
        let ids = IdSource::sequence(T as u64, 1);
        let read = PermissionSet::empty().with(Permission::EntriesRead);
        let mut tokens = HashMap::new();
        for (name, permissions) in [
            (
                FULL,
                read.with(Permission::EntriesCreate)
                    .with(Permission::EntriesDelete),
            ),
            (READ, read),
            (
                CREATE,
                PermissionSet::empty().with(Permission::EntriesCreate),
            ),
            (
                DELETE,
                PermissionSet::empty().with(Permission::EntriesDelete),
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
            None,
            t1scout_core::time::EpochMillis::new(1_768_464_000_000),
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
                Switch::Flag(Flag::V1EntriesRead),
                Switch::Flag(Flag::V1EntriesWrite),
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

    async fn post(&self, token: &str, body: &Value) -> Answer {
        self.send(
            Method::POST,
            &format!("/api/v1/entries?token={token}"),
            Some(body),
        )
        .await
    }

    async fn delete(&self, uri: &str) -> Answer {
        let sep = if uri.contains('?') { '&' } else { '?' };
        self.send(Method::DELETE, &format!("{uri}{sep}token={FULL}"), None)
            .await
    }

    async fn rows(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM entries")
            .fetch_one(self.store.pool())
            .await
            .expect("count")
    }

    /// Entries audit rows only: the flag switches above record `legacy_flags` rows.
    async fn entries_audit_rows(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE subject = 'entries'")
            .fetch_one(self.store.pool())
            .await
            .expect("audit")
    }
}

pub(crate) async fn send(
    app: Router,
    method: Method,
    uri: &str,
    body: Option<&Value>,
) -> axum::response::Response {
    let builder = Request::builder().method(method).uri(uri);
    let request = match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string())),
        None => builder.body(Body::empty()),
    }
    .expect("request");
    app.oneshot(request).await.expect("router should respond")
}

pub(crate) async fn raw_parts(response: axum::response::Response) -> (StatusCode, String, Vec<u8>) {
    let status = response.status();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes()
        .to_vec();
    (status, content_type, bytes)
}

pub(crate) async fn answer(response: axum::response::Response) -> Answer {
    let (status, content_type, bytes) = raw_parts(response).await;
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Answer {
        status,
        content_type,
        body,
    }
}

fn now_ms() -> i64 {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("after 1970");
    i64::try_from(since.as_millis()).expect("ms fit")
}

pub(crate) fn unauthorized() -> Value {
    json!({"status": 401, "message": "Unauthorized", "description": "Invalid/Missing"})
}

fn deleted(n: u64) -> Value {
    json!({"acknowledged": true, "deletedCount": n, "n": n})
}

/// Readings five minutes apart ending now, newest first (the production clock is the system clock).
fn sgvs(n: i64) -> Value {
    let now = now_ms();
    Value::Array(
        (0..n)
            .map(|i| json!({"type": "sgv", "sgv": 100 + i % 50, "date": now - i * 300_000, "device": "synthetic-cgm"}))
            .collect(),
    )
}

// ---- gate and caller checks ----

#[tokio::test]
async fn flag_off_answers_like_an_unknown_route() {
    let h = Harness::open(false).await;
    for (method, uri) in [
        (Method::POST, "/api/v1/entries"),
        (Method::POST, "/api/v1/entries.json"),
        (Method::GET, "/api/v1/entries.json"),
        (Method::GET, "/api/v1/entries/sgv"),
        (Method::GET, "/api/v1/entries/current.json"),
        (Method::DELETE, "/api/v1/entries.json?find[type]=sgv"),
    ] {
        let body = json!([]);
        let gated = raw_parts(send(h.app(), method.clone(), uri, Some(&body)).await).await;
        let unknown =
            raw_parts(send(h.unregistered(), method.clone(), uri, Some(&body)).await).await;
        assert_eq!(gated, unknown, "{method} {uri}");
    }
}

#[tokio::test]
async fn no_credential_is_401_on_every_write() {
    let h = Harness::open(true).await;
    for (method, uri) in [
        (Method::POST, "/api/v1/entries"),
        (Method::DELETE, "/api/v1/entries?find[date][$gte]=0"),
    ] {
        let a = h.send(method.clone(), uri, Some(&sgvs(1))).await;
        assert_eq!(a.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
        assert_eq!(a.body, unauthorized());
    }
    assert_eq!(h.entries_audit_rows().await, 0);
}

#[tokio::test]
async fn read_only_token_is_401() {
    let h = Harness::open(true).await;
    assert_eq!(h.post(READ, &sgvs(1)).await.body, unauthorized());
    let a = h
        .send(
            Method::DELETE,
            &format!("/api/v1/entries?find[date][$gte]=0&token={READ}"),
            None,
        )
        .await;
    assert_eq!(a.body, unauthorized());
}

#[tokio::test]
async fn write_without_read_is_401() {
    let h = Harness::open(true).await;
    assert_eq!(h.post(CREATE, &sgvs(1)).await.body, unauthorized());
    let a = h
        .send(
            Method::DELETE,
            &format!("/api/v1/entries?find[date][$gte]=0&token={DELETE}"),
            None,
        )
        .await;
    assert_eq!(a.body, unauthorized());
    assert_eq!(h.rows().await, 0);
}

#[tokio::test]
async fn caller_check_runs_before_body_and_query_parsing() {
    let h = Harness::open(true).await;
    let response = send(h.app(), Method::POST, "/api/v1/entries", None).await;
    assert_eq!(answer(response).await.body, unauthorized());
    let malformed = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/entries")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("[{"))
        .expect("request");
    let a = answer(h.app().oneshot(malformed).await.expect("respond")).await;
    assert_eq!(a.status, StatusCode::UNAUTHORIZED);
    let a = h
        .send(
            Method::DELETE,
            "/api/v1/entries?count=0&find[$where]=1",
            None,
        )
        .await;
    assert_eq!(a.body, unauthorized());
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
        .uri("/api/v1/entries")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from_stream(stream))
        .expect("request");
    let a = answer(h.app().oneshot(request).await.expect("respond")).await;
    assert_eq!(a.status, StatusCode::UNAUTHORIZED);
    assert_eq!(a.body, unauthorized());
    assert!(!polled.load(Ordering::SeqCst), "the body was read");
}

/// v1-query-002 differs: Nightscout registers write routes only with an API secret; t1scout serves them to any
/// caller with the permission, with or without one.
#[tokio::test]
async fn writes_are_served_without_an_api_secret() {
    let h = Harness::open(true).await;
    let a = h.post(FULL, &sgvs(1)).await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(h.rows().await, 1);
}

// ---- uploads ----

#[tokio::test]
async fn xdrip_mixed_upload_answers_json_array_regardless_of_accept() {
    let h = Harness::open(true).await;
    let now = now_ms();
    // xDrip+ X2: sgv, mbg and cal in one array, device-local `dateString` with a `+0100` offset.
    let body = json!([
        {"device": "xDrip-synthetic", "date": now, "dateString": "2026-01-15T09:00:00.000+0100", "sgv": 104,
         "delta": -1.5, "direction": "Flat", "type": "sgv", "filtered": 104000, "unfiltered": 104000, "rssi": 100,
         "noise": 1, "sysTime": "2026-01-15T09:00:00.000+0100"},
        {"device": "xDrip-synthetic", "type": "mbg", "date": now - 1, "mbg": 110},
        {"device": "xDrip-synthetic", "type": "cal", "date": now - 2, "slope": 1000.5, "intercept": 2.5, "scale": 1},
    ]);
    let request = Request::builder()
        .method(Method::POST)
        .uri(format!("/api/v1/entries?token={FULL}"))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "text/plain")
        .body(Body::from(body.to_string()))
        .expect("request");
    let a = answer(h.app().oneshot(request).await.expect("respond")).await;
    assert_eq!(a.status, StatusCode::OK);
    assert!(
        a.content_type.starts_with("application/json"),
        "{}",
        a.content_type
    );
    let docs = a.body.as_array().expect("array");
    assert_eq!(docs.len(), 3);
    assert_eq!(
        docs[0]["sgv"],
        json!(104),
        "integral numbers render without a fraction"
    );
    assert_eq!(docs[2]["type"], "cal");
    assert_eq!(h.rows().await, 3);
}

#[tokio::test]
async fn post_ignores_count_and_sort() {
    let h = Harness::open(true).await;
    let a = h
        .send(
            Method::POST,
            &format!("/api/v1/entries.json?count=0&sort[date]=sideways&token={FULL}"),
            Some(&sgvs(2)),
        )
        .await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.body.as_array().expect("array").len(), 2);
}

#[tokio::test]
async fn juggluco_5000_upload_is_one_audit_row_and_repeats_idempotently() {
    let h = Harness::open(true).await;
    let body = sgvs(5_000);
    let a = h.post(FULL, &body).await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.body.as_array().expect("array").len(), 5_000);
    assert_eq!(h.rows().await, 5_000);
    assert_eq!(h.entries_audit_rows().await, 1);
    let again = h.post(FULL, &body).await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(h.rows().await, 5_000, "same date and type merge");
}

// ---- deletes ----

#[tokio::test]
async fn trio_t8_delete_by_client_id_or_date_string() {
    let h = Harness::open(true).await;
    let now = now_ms();
    h.post(
        FULL,
        &json!([
            {"type": "sgv", "sgv": 120, "date": now, "id": "trio-reading-1"},
            {"type": "sgv", "sgv": 121, "date": now - 300_000, "dateString": "2026-01-15T08:00:00.000Z"},
            {"type": "sgv", "sgv": 122, "date": now - 600_000},
        ]),
    )
    .await;
    let a = h
        .delete(
            "/api/v1/entries.json?find[$or][0][id][$eq]=trio-reading-1\
             &find[$or][1][dateString][$eq]=2026-01-15T08:00:00.000Z",
        )
        .await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.body, deleted(2));
    assert_eq!(h.rows().await, 1);
}

#[tokio::test]
async fn xdrip4ios_window_and_in_list_deletes() {
    let h = Harness::open(true).await;
    let now = now_ms();
    h.post(FULL, &sgvs(6)).await;
    h.post(FULL, &json!([{"type": "mbg", "mbg": 110, "date": now}]))
        .await;
    // X3: ± 2.4 min around the newest reading; the mbg at the same instant stays.
    let a = h
        .delete(&format!(
            "/api/v1/entries.json?find[type]=sgv&find[date][$gte]={}&find[date][$lte]={}",
            now - 144_000,
            now + 144_000
        ))
        .await;
    assert_eq!(a.body, deleted(1));
    // X4: exact readings.
    let a = h
        .delete(&format!(
            "/api/v1/entries.json?find[type]=sgv&find[date][$in][]={}&find[date][$in][]={}",
            now - 300_000,
            now - 600_000
        ))
        .await;
    assert_eq!(a.body, deleted(2));
    assert_eq!(h.rows().await, 4);
}

#[tokio::test]
async fn delete_by_date_counts_and_records_one_audit_row() {
    let h = Harness::open(true).await;
    h.post(FULL, &sgvs(4)).await;
    let before = h.entries_audit_rows().await;
    let a = h
        .delete(&format!(
            "/api/v1/entries.json?find[date][$lte]={}",
            now_ms() - 450_000
        ))
        .await;
    assert_eq!(a.body, deleted(2));
    assert_eq!(h.entries_audit_rows().await - before, 1);
}

/// `find[isValid]=false` on DELETE removes only the soft-deleted entry (v1-entries-072, v1-query-091).
#[tokio::test]
async fn delete_by_is_valid_false_removes_only_soft_deleted() {
    let h = Harness::open(true).await;
    let (live, _) = seed_live_and_deleted(&h).await;
    let before = h.entries_audit_rows().await;
    let a = h.delete("/api/v1/entries.json?find[isValid]=false").await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.body, deleted(1));
    let listed = get_json(&h, "/api/v1/entries.json").await;
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(ids(&listed.body), [live.as_str()]);
    let gone = get_json(&h, "/api/v1/entries.json?find[isValid]=false").await;
    assert_eq!(gone.status, StatusCode::OK);
    assert_eq!(gone.body, json!([]));
    assert_eq!(h.entries_audit_rows().await - before, 1);
}

#[tokio::test]
async fn delete_refused_operator_and_bad_count_are_400() {
    let h = Harness::open(true).await;
    h.post(FULL, &sgvs(2)).await;
    for uri in [
        "/api/v1/entries.json?find[sgv][$where]=1",
        "/api/v1/entries.json?count=0",
    ] {
        let a = h.delete(uri).await;
        assert_eq!(a.status, StatusCode::BAD_REQUEST, "{uri}");
    }
    assert_eq!(h.rows().await, 2);
}

// ---- reads ----

/// GET `uri` as the read-only token, with `headers`.
async fn get(
    h: &Harness,
    uri: &str,
    headers: &[(header::HeaderName, &str)],
) -> axum::response::Response {
    let sep = if uri.contains('?') { '&' } else { '?' };
    let mut builder = Request::builder()
        .method(Method::GET)
        .uri(format!("{uri}{sep}token={READ}"));
    for (name, value) in headers {
        builder = builder.header(name, *value);
    }
    let request = builder.body(Body::empty()).expect("request");
    h.app()
        .oneshot(request)
        .await
        .expect("router should respond")
}

async fn get_json(h: &Harness, uri: &str) -> Answer {
    answer(get(h, uri, &[]).await).await
}

/// The `_id`s of a JSON answer, in answer order.
fn ids(docs: &Value) -> Vec<&str> {
    docs.as_array()
        .expect("array")
        .iter()
        .map(|doc| doc["_id"].as_str().expect("_id"))
        .collect()
}

/// Posts one live entry and one entry with `isValid: false`, both inside the default read window, and answers
/// their `_id`s (live, deleted). The live entry is newer, so a default list that returned both would put it first.
async fn seed_live_and_deleted(h: &Harness) -> (String, String) {
    let now = now_ms();
    let live = h
        .post(
            FULL,
            &json!([{"type": "sgv", "sgv": 120, "date": now, "device": "synthetic-cgm"}]),
        )
        .await;
    assert_eq!(live.status, StatusCode::OK);
    let deleted = h
        .post(
            FULL,
            &json!([{
                "type": "sgv",
                "sgv": 121,
                "date": now - 300_000,
                "device": "synthetic-cgm",
                "isValid": false
            }]),
        )
        .await;
    assert_eq!(deleted.status, StatusCode::OK);
    (
        ids(&live.body)[0].to_owned(),
        ids(&deleted.body)[0].to_owned(),
    )
}

/// Text rows split into cells (v1-entries-021: `\r\n` between rows, no trailing newline).
fn rows(body: &[u8], separator: char) -> Vec<Vec<String>> {
    let text = std::str::from_utf8(body).expect("utf8");
    text.split("\r\n")
        .map(|row| row.split(separator).map(str::to_owned).collect())
        .collect()
}

#[tokio::test]
async fn reads_need_the_read_permission_checked_before_the_query() {
    let h = Harness::open(true).await;
    h.post(FULL, &sgvs(2)).await;
    for uri in [
        "/api/v1/entries.json",
        "/api/v1/entries.json?count=abc",
        "/api/v1/entries.json?sort[date]=sideways",
        "/api/v1/entries/current.json",
        "/api/v1/entries/sgv",
    ] {
        let a = h.send(Method::GET, uri, None).await;
        assert_eq!(a.status, StatusCode::UNAUTHORIZED, "{uri}");
        assert_eq!(a.body, unauthorized(), "{uri}");
    }
    let a = h
        .send(
            Method::GET,
            &format!("/api/v1/entries.json?token={CREATE}"),
            None,
        )
        .await;
    assert_eq!(a.body, unauthorized());
    let a = get_json(&h, "/api/v1/entries.json?count=abc").await;
    assert_eq!(a.status, StatusCode::BAD_REQUEST);
}

/// v1-entries-020/021: no suffix and no `Accept` answers tab-separated text, newest first, five cells per row.
#[tokio::test]
async fn default_read_is_tab_separated_text() {
    let h = Harness::open(true).await;
    let mut upload = sgvs(2);
    for doc in upload.as_array_mut().expect("array") {
        let date = doc["date"].as_i64().expect("date");
        let iso = jiff::Timestamp::from_millisecond(date).expect("instant");
        doc["dateString"] = json!(iso.to_string());
    }
    let posted = h.post(FULL, &upload).await.body;
    let (status, content_type, body) = raw_parts(get(&h, "/api/v1/entries", &[]).await).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(content_type, "text/plain; charset=utf-8");
    let rows = rows(&body, '\t');
    assert_eq!(rows.len(), 2);
    for (row, doc) in rows.iter().zip(posted.as_array().expect("array")) {
        assert_eq!(row.len(), 5, "{row:?}");
        assert!(doc["dateString"].is_string(), "{doc}");
        assert_eq!(row[0], doc["dateString"].to_string());
        assert_eq!(row[1], doc["date"].to_string());
        assert_eq!(row[2], doc["sgv"].to_string());
        assert_eq!(row[4], "\"synthetic-cgm\"");
    }
}

/// v1-query-010: the suffix sets `Accept`; `.html` answers JSON like `.json` (v1-entries-020-html-suffix).
#[tokio::test]
async fn suffixes_choose_the_format() {
    let h = Harness::open(true).await;
    h.post(FULL, &sgvs(2)).await;
    for suffix in [".json", ".html"] {
        let a = get_json(&h, &format!("/api/v1/entries{suffix}")).await;
        assert_eq!(a.status, StatusCode::OK, "{suffix}");
        assert_eq!(
            a.content_type, "application/json; charset=utf-8",
            "{suffix}"
        );
        assert_eq!(a.body.as_array().expect("array").len(), 2, "{suffix}");
    }
    for (suffix, content_type, separator) in [
        (".csv", "text/csv; charset=utf-8", ','),
        (".tsv", "text/tab-separated-values; charset=utf-8", '\t'),
        (".txt", "text/plain; charset=utf-8", '\t'),
    ] {
        let (status, got, body) =
            raw_parts(get(&h, &format!("/api/v1/entries{suffix}"), &[]).await).await;
        assert_eq!(status, StatusCode::OK, "{suffix}");
        assert_eq!(got, content_type, "{suffix}");
        let rows = rows(&body, separator);
        assert_eq!(rows.len(), 2, "{suffix}");
        assert!(rows.iter().all(|row| row.len() == 5), "{suffix}: {rows:?}");
    }
}

/// `/entries/{type}` selects that type (v1-entries-002), `/entries/current` the newest of any type (030), and a 24-hex
/// id in upper case finds the entry (040).
#[tokio::test]
async fn type_current_and_id_paths() {
    let h = Harness::open(true).await;
    let now = now_ms();
    let posted = h
        .post(
            FULL,
            &json!([
                {"type": "sgv", "sgv": 120, "date": now - 600_000},
                {"type": "sgv", "sgv": 121, "date": now - 300_000},
                {"type": "mbg", "mbg": 130, "date": now},
            ]),
        )
        .await
        .body;
    let posted = ids(&posted);

    let sgv = get_json(&h, "/api/v1/entries/sgv.json").await;
    assert_eq!(ids(&sgv.body), [posted[1], posted[0]]);
    let current = get_json(&h, "/api/v1/entries/current.json").await;
    assert_eq!(ids(&current.body), [posted[2]]);
    assert_eq!(current.body[0]["type"], "mbg");
    let by_id = get_json(
        &h,
        &format!("/api/v1/entries/{}.json", posted[0].to_ascii_uppercase()),
    )
    .await;
    assert_eq!(ids(&by_id.body), [posted[0]]);
    assert_eq!(by_id.body[0]["sgv"], 120);
}

/// NightWear W2: `GET /api/v1/entries/sgv` without suffix or `Accept` answers ten tab-separated rows.
#[tokio::test]
async fn nightwear_sgv_without_suffix_is_ten_text_rows() {
    let h = Harness::open(true).await;
    h.post(FULL, &sgvs(12)).await;
    let (status, content_type, body) = raw_parts(get(&h, "/api/v1/entries/sgv", &[]).await).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(content_type, "text/plain; charset=utf-8");
    assert_eq!(rows(&body, '\t').len(), 10);
}

/// xDrip+ X2 upload (sgv, mbg, cal) read back by the follower poll F2, unencoded `$` and the `rr` cache-buster
/// included: every entry, newest first, with the `_id` the upload answered.
#[tokio::test]
async fn xdrip_follower_reads_back_an_x2_upload() {
    let h = Harness::open(true).await;
    let now = now_ms();
    let posted = h
        .post(
            FULL,
            &json!([
                {"device": "xDrip-synthetic", "type": "sgv", "date": now, "sgv": 104, "direction": "Flat"},
                {"device": "xDrip-synthetic", "type": "mbg", "date": now - 1, "mbg": 110},
                {"device": "xDrip-synthetic", "type": "cal", "date": now - 2, "slope": 1000.5, "intercept": 2.5, "scale": 1},
            ]),
        )
        .await
        .body;
    let since = now - 24 * 3_600_000;
    let a = get_json(
        &h,
        &format!("/api/v1/entries.json?count=2880&find[date][$gt]={since}&rr={now}"),
    )
    .await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(ids(&a.body), ids(&posted));
    assert_eq!(a.body[0]["sgv"], 104);
    assert_eq!(a.body[2]["slope"], 1000.5);
}

/// A follower read larger than one page streams through the router as one complete JSON array.
#[tokio::test]
async fn follower_read_over_several_pages_is_one_array() {
    let h = Harness::open(true).await;
    h.post(FULL, &sgvs(2_500)).await;
    let a = get_json(&h, "/api/v1/entries.json?count=2880&find[date][$gt]=1").await;
    assert_eq!(a.status, StatusCode::OK);
    let dates: Vec<i64> = a
        .body
        .as_array()
        .expect("a complete array")
        .iter()
        .map(|doc| doc["date"].as_i64().expect("date"))
        .collect();
    assert_eq!(dates.len(), 2_500);
    assert!(
        dates.windows(2).all(|w| w[0] > w[1]),
        "newest first, no repeats"
    );
}

/// v1-entries-014 through the router: the `Last-Modified` of one answer sent back as `If-Modified-Since` → 304. The
/// newest `date` is a whole second: the compare is full ms against the whole-second header, as upstream.
#[tokio::test]
async fn if_modified_since_from_last_modified_answers_304() {
    let h = Harness::open(true).await;
    let second = now_ms() / 1_000 * 1_000;
    h.post(FULL, &json!([{"type": "sgv", "sgv": 100, "date": second}]))
        .await;
    let first = get(&h, "/api/v1/entries.json", &[]).await;
    let modified = first
        .headers()
        .get(header::LAST_MODIFIED)
        .and_then(|value| value.to_str().ok())
        .expect("Last-Modified")
        .to_owned();
    let response = get(
        &h,
        "/api/v1/entries.json",
        &[(header::IF_MODIFIED_SINCE, modified.as_str())],
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(
        response
            .headers()
            .get(header::LAST_MODIFIED)
            .and_then(|v| v.to_str().ok()),
        Some(modified.as_str())
    );
    let (_, _, body) = raw_parts(response).await;
    assert!(body.is_empty());
}

#[tokio::test]
async fn head_answers_the_headers_without_a_body() {
    let h = Harness::open(true).await;
    h.post(FULL, &sgvs(2)).await;
    let request = Request::builder()
        .method(Method::HEAD)
        .uri(format!("/api/v1/entries.json?token={READ}"))
        .body(Body::empty())
        .expect("request");
    let (status, content_type, body) =
        raw_parts(h.app().oneshot(request).await.expect("respond")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(content_type, "application/json; charset=utf-8");
    assert!(body.is_empty());
}

/// A default list hides the soft-deleted entry (v1-query-090).
#[tokio::test]
async fn entries_hide_soft_deleted() {
    let h = Harness::open(true).await;
    let (live, _) = seed_live_and_deleted(&h).await;
    let a = get_json(&h, "/api/v1/entries.json").await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(ids(&a.body), [live.as_str()]);
}

/// Naming `isValid` turns off the default hiding: `false` lists the soft-deleted entry only (v1-query-090).
#[tokio::test]
async fn entries_is_valid_false_lists_soft_deleted() {
    let h = Harness::open(true).await;
    let (_, gone) = seed_live_and_deleted(&h).await;
    let a = get_json(&h, "/api/v1/entries.json?find[isValid]=false").await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(ids(&a.body), [gone.as_str()]);
    assert_eq!(a.body[0]["isValid"], json!(false));
}

/// `find[isValid]=true` lists the live entry only (query.md K2).
#[tokio::test]
async fn entries_is_valid_true_lists_live_only() {
    let h = Harness::open(true).await;
    let (live, _) = seed_live_and_deleted(&h).await;
    let a = get_json(&h, "/api/v1/entries.json?find[isValid]=true").await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(ids(&a.body), [live.as_str()]);
}

/// `find[isValid][$ne]=false` lists the live entry only.
#[tokio::test]
async fn entries_is_valid_ne_false_lists_live_only() {
    let h = Harness::open(true).await;
    let (live, _) = seed_live_and_deleted(&h).await;
    let a = get_json(&h, "/api/v1/entries.json?find[isValid][$ne]=false").await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(ids(&a.body), [live.as_str()]);
}

/// `find[isValid][$exists]=true` lists every row (query.md K2).
#[tokio::test]
async fn entries_is_valid_exists_lists_every_row() {
    let h = Harness::open(true).await;
    let (live, gone) = seed_live_and_deleted(&h).await;
    let a = get_json(&h, "/api/v1/entries.json?find[isValid][$exists]=true").await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(ids(&a.body), [live.as_str(), gone.as_str()]);
}

/// `find[isValid][$exists]=false` lists no rows (query.md K2).
#[tokio::test]
async fn entries_is_valid_exists_false_lists_none() {
    let h = Harness::open(true).await;
    seed_live_and_deleted(&h).await;
    let a = get_json(&h, "/api/v1/entries.json?find[isValid][$exists]=false").await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.body, json!([]));
}

// ---- trailing slash (v1-query-003) ----

/// `/api/v1/entries/` is `/api/v1/entries`, for reads in every path form and for uploads.
#[tokio::test]
async fn trailing_slash_paths_answer_like_the_bare_paths() {
    let h = Harness::open(true).await;
    let a = h
        .send(
            Method::POST,
            &format!("/api/v1/entries/?token={FULL}"),
            Some(&sgvs(3)),
        )
        .await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(h.rows().await, 3);
    for (bare, slashed) in [
        ("/api/v1/entries", "/api/v1/entries/"),
        ("/api/v1/entries.json", "/api/v1/entries.json/"),
        ("/api/v1/entries/sgv", "/api/v1/entries/sgv/"),
        (
            "/api/v1/entries/current.json",
            "/api/v1/entries/current.json/",
        ),
        (
            "/api/v1/entries.json?count=2",
            "/api/v1/entries.json/?count=2",
        ),
    ] {
        let want = raw_parts(get(&h, bare, &[]).await).await;
        let got = raw_parts(get(&h, slashed, &[]).await).await;
        assert_eq!(want.0, StatusCode::OK, "{bare}");
        assert_eq!(got, want, "{slashed}");
    }
}

/// The trim does not open a gated route: with the flags off, a slashed path still answers like an unknown route.
#[tokio::test]
async fn trailing_slash_on_a_gated_route_is_still_unknown() {
    let h = Harness::open(false).await;
    for uri in ["/api/v1/entries/", "/api/v1/entries/sgv/"] {
        let gated = raw_parts(send(h.app(), Method::GET, uri, None).await).await;
        let unknown = raw_parts(send(h.unregistered(), Method::GET, uri, None).await).await;
        assert_eq!(gated, unknown, "{uri}");
        assert_eq!(gated.0, StatusCode::NOT_FOUND, "{uri}");
    }
}
