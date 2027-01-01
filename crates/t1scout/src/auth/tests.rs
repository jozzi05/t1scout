//! In-crate router tests for request authentication. Stubs exist only under cfg(test).

use std::collections::HashMap;
use std::time::Duration;

use axum::body::Body;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::{Request, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use http_body_util::BodyExt;
use secrecy::SecretString;
use serde::Deserialize;
use serde_json::{Value, json};
use t1scout_core::audit::{Actor, AuditContext, test_audit_context};
use t1scout_core::auth::{
    Origin, Permission, PermissionSet, RoleName, TokenName, assign_role, create_role, insert_token,
};
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::db::WriteTx;
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::test_db::capture_logs_with;
use t1scout_core::time::EpochMillis;
use t1scout_nightscout::legacy::{Flag, Group, Switch};
use tempfile::TempDir;
use tower::ServiceExt;
use tracing_subscriber::EnvFilter;

use super::secret::test_values::{S32, S32_SHA1, S32_SHA512};
use super::sources::{parse_query_for_test, slot_kind, slot_value};
use super::{
    ApiSecretInput, ApiSecretSources, ApiSecretState, Caller, CredentialResolver, DataPermission,
    Identity, V1Caller, V3Caller, audit_context_from_caller, bootstrap_api_secret, test_mac,
};
use crate::AppState;
use crate::auth::resolve::StubTable;
use crate::client_ip::ResolvedClientIp;
use crate::config::DATABASE_FILE_NAME;
use crate::keys::KeyInput;
use crate::store::Store;

pub(super) const V1_401: &str =
    r#"{"status":401,"message":"Unauthorized","description":"Invalid/Missing"}"#;
const V3_MISSING: &str = r#"{"status":401,"message":"Missing or bad access token or JWT"}"#;
const V3_BAD: &str = r#"{"status":401,"message":"Bad access token or JWT"}"#;
pub(super) const V1_500: &str = r#"{"error":{"message":"Internal Server Error","status":500}}"#;
const V3_500: &str = r#"{"status":500,"message":"Internal Server Error"}"#;
pub(super) const T: i64 = 1_768_464_000_000;

const ENTRIES_READ: DataPermission = DataPermission::new(Permission::EntriesRead);
const ENTRIES_CREATE: DataPermission = DataPermission::new(Permission::EntriesCreate);
const ENTRIES_UPDATE: DataPermission = DataPermission::new(Permission::EntriesUpdate);

#[derive(Clone, Copy)]
struct FlagsOn {
    header: bool,
    query: bool,
    group: bool,
}

impl FlagsOn {
    fn default_secret() -> Self {
        Self {
            header: true,
            query: false,
            group: true,
        }
    }
}

struct Harness {
    _dir: TempDir,
    store: Store,
    state: AppState,
    r_read: CoreId,
    t_read: CoreId,
}

#[derive(Deserialize)]
struct Limit {
    #[serde(default)]
    #[expect(
        dead_code,
        reason = "Query extractor must parse limit so a bad value is 400"
    )]
    limit: Option<u32>,
}

pub(super) fn perms(list: &[Permission]) -> PermissionSet {
    list.iter()
        .copied()
        .fold(PermissionSet::empty(), PermissionSet::with)
}

pub(super) async fn role_with_token(
    pool: &sqlx::SqlitePool,
    ids: &IdSource,
    name: &str,
    permissions: PermissionSet,
) -> (CoreId, CoreId) {
    let mut tx = WriteTx::begin_for_tests(pool, ChangeFeed::new())
        .await
        .expect("begin");
    let role_id = create_role(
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
    let mut tx = WriteTx::begin_for_tests(pool, ChangeFeed::new())
        .await
        .expect("begin");
    let token_id = insert_token(
        &mut tx,
        ids,
        TokenName::new(format!("T_{name}")).expect("name"),
        None,
    )
    .await
    .expect("token")
    .id;
    tx.commit().await.expect("commit");
    let mut tx = WriteTx::begin_for_tests(pool, ChangeFeed::new())
        .await
        .expect("begin");
    assign_role(&mut tx, token_id, role_id, Origin::T1scout)
        .await
        .expect("assign");
    tx.commit().await.expect("commit");
    (role_id, token_id)
}

fn test_router(state: AppState) -> Router {
    Router::new()
        .route("/api/v1/entries", get(v1_get_entries).post(v1_post_entries))
        .route("/api/v1/verifyauth-probe", get(v1_verifyauth_probe))
        .route("/api/v1/caller-probe", get(v1_caller_probe))
        .route("/api/v1/authenticated-probe", get(v1_authenticated_probe))
        .route(
            "/api/v2/authorization/debug/check/{permission}",
            get(v2_debug_check),
        )
        .route("/api/v3/entries", get(v3_get_entries).post(v3_post_entries))
        .route("/api/v3/version", get(v3_version))
        .route("/api/v1/pool-probe", get(v1_pool_probe))
        .with_state(state)
}

async fn v1_get_entries(
    caller: V1Caller,
    query: Result<Query<Limit>, QueryRejection>,
) -> Result<Json<Value>, Response> {
    caller
        .require(Permission::EntriesRead)
        .map_err(IntoResponse::into_response)?;
    let Query(_q) = query.map_err(IntoResponse::into_response)?;
    Ok(Json(json!([])))
}

async fn v1_post_entries(caller: V1Caller) -> Result<Json<Value>, super::AuthRejection> {
    caller.require_v1_write(Permission::EntriesCreate)?;
    Ok(Json(json!([])))
}

async fn v1_caller_probe(caller: V1Caller) -> Json<Value> {
    Json(json!({
        "identity": identity_name(caller.0.identity),
        "nightscout_admin": caller.0.permissions == PermissionSet::nightscout_admin(),
    }))
}

async fn v1_verifyauth_probe(caller: V1Caller) -> Json<Value> {
    Json(json!({ "identity": identity_name(caller.0.identity) }))
}

async fn v1_authenticated_probe(caller: V1Caller) -> Result<Json<Value>, super::AuthRejection> {
    caller.require_authenticated()?;
    Ok(Json(json!({ "ok": true })))
}

async fn v2_debug_check(caller: V1Caller) -> Result<Json<Value>, super::AuthRejection> {
    caller.require(Permission::EntriesRead)?;
    Ok(Json(json!({ "check": true })))
}

async fn v3_get_entries(
    caller: V3Caller,
    query: Result<Query<Limit>, QueryRejection>,
) -> Result<Json<Value>, Response> {
    caller
        .require(ENTRIES_READ)
        .map_err(IntoResponse::into_response)?;
    let Query(_q) = query.map_err(IntoResponse::into_response)?;
    Ok(Json(json!([])))
}

async fn v3_post_entries(caller: V3Caller) -> Result<Json<Value>, super::AuthRejection> {
    caller.require_any(&[ENTRIES_CREATE, ENTRIES_UPDATE], ENTRIES_CREATE)?;
    Ok(Json(json!([])))
}

async fn v3_version() -> Json<Value> {
    Json(json!({ "version": "test" }))
}

async fn v1_pool_probe(
    caller: V1Caller,
    State(state): State<AppState>,
) -> Result<Json<Value>, super::AuthRejection> {
    caller.require(Permission::EntriesRead)?;
    let _conn = state.store.pool().acquire().await.expect("handler acquire");
    Ok(Json(json!([])))
}

fn identity_name(identity: Identity) -> &'static str {
    match identity {
        Identity::Anonymous => "Anonymous",
        Identity::Unresolved => "Unresolved",
        Identity::ApiSecret => "ApiSecret",
        Identity::Token(_) => "Token",
    }
}

impl Harness {
    async fn new(public_read: PublicRead, flags: FlagsOn) -> Self {
        Self::open(public_read, flags, 4).await
    }

    async fn open(public_read: PublicRead, flags: FlagsOn, max_connections: u32) -> Self {
        let dir = TempDir::new().expect("temp dir");
        let path = dir.path().join(DATABASE_FILE_NAME);
        let store = if max_connections == 4 {
            Store::open(&path).await.expect("store")
        } else {
            Store::open_with_max_connections(&path, max_connections)
                .await
                .expect("store")
        };
        let ids = IdSource::sequence(T as u64, 1);
        let (r_read, t_read) = role_with_token(
            store.pool(),
            &ids,
            "read",
            perms(&[Permission::EntriesRead]),
        )
        .await;
        let (_r_rw, t_rw) = role_with_token(
            store.pool(),
            &ids,
            "rw",
            perms(&[Permission::EntriesRead, Permission::EntriesCreate]),
        )
        .await;
        let (_r_create, t_create) = role_with_token(
            store.pool(),
            &ids,
            "create",
            perms(&[Permission::EntriesCreate]),
        )
        .await;
        let (r_empty, t_none) =
            role_with_token(store.pool(), &ids, "empty", PermissionSet::empty()).await;
        let gone = ids.next_id();

        let mut access = HashMap::new();
        access.insert("stub-tok-read".into(), t_read);
        access.insert("stub-tok-rw".into(), t_rw);
        access.insert("stub-tok-create".into(), t_create);
        access.insert("stub-tok-none".into(), t_none);
        let mut jwts = HashMap::new();
        jwts.insert("stub-jwt-read".into(), t_read);
        jwts.insert("stub-jwt-rw".into(), t_rw);
        jwts.insert("stub-jwt-none".into(), t_none);
        jwts.insert("stub-jwt-create".into(), t_create);
        jwts.insert("stub-jwt-gone".into(), gone);

        let now = EpochMillis::new(T);
        let api_secret =
            bootstrap_api_secret(&store, &test_mac(1), Some(env_input(S32).await), now)
                .await
                .expect("bootstrap S32");
        let state = AppState::load(
            store.clone(),
            test_mac(1),
            ApiSecretState::none(),
            std::sync::Arc::new(t1scout_core::clock::DriftWarner::new()),
            None,
            t1scout_core::time::EpochMillis::new(1_768_464_000_000),
        )
        .await
        .expect("flags");
        let actor = test_audit_context();
        let at = EpochMillis::new(T);
        if flags.group {
            state
                .legacy_flags()
                .set(Switch::Group(Group::ApiSecret), true, actor, at)
                .await
                .expect("group");
        }
        if flags.header {
            state
                .legacy_flags()
                .set(Switch::Flag(Flag::ApiSecretHeader), true, actor, at)
                .await
                .expect("header flag");
        }
        if flags.query {
            state
                .legacy_flags()
                .set(Switch::Flag(Flag::ApiSecretQuery), true, actor, at)
                .await
                .expect("query flag");
        }
        let public_read_role = match public_read {
            PublicRead::Off => None,
            PublicRead::Read => Some(r_read),
            PublicRead::Empty => Some(r_empty),
            PublicRead::Missing => Some(gone),
        };
        let state = state.with_auth(
            CredentialResolver::with_stubs(test_mac(1), api_secret, StubTable::new(access, jwts)),
            public_read_role,
        );
        Self {
            _dir: dir,
            store,
            state,
            r_read,
            t_read,
        }
    }

    fn router(&self) -> Router {
        test_router(self.state.clone())
    }

    async fn send(&self, req: Request<Body>) -> (StatusCode, String) {
        let response = self.router().oneshot(req).await.expect("oneshot");
        let status = response.status();
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        (status, String::from_utf8(bytes.to_vec()).expect("utf8"))
    }

    async fn get(&self, uri: &str) -> (StatusCode, String) {
        self.send(
            Request::builder()
                .uri(uri)
                .body(Body::empty())
                .expect("req"),
        )
        .await
    }

    async fn get_h(&self, uri: &str, headers: &[(&str, &str)]) -> (StatusCode, String) {
        let mut builder = Request::builder().uri(uri);
        for (k, v) in headers {
            builder = builder.header(*k, *v);
        }
        self.send(builder.body(Body::empty()).expect("req")).await
    }

    async fn post(&self, uri: &str) -> (StatusCode, String) {
        self.send(
            Request::builder()
                .method("POST")
                .uri(uri)
                .body(Body::empty())
                .expect("req"),
        )
        .await
    }

    async fn post_h(&self, uri: &str, headers: &[(&str, &str)]) -> (StatusCode, String) {
        let mut builder = Request::builder().method("POST").uri(uri);
        for (k, v) in headers {
            builder = builder.header(*k, *v);
        }
        self.send(builder.body(Body::empty()).expect("req")).await
    }
}

#[derive(Clone, Copy)]
enum PublicRead {
    Off,
    Read,
    Empty,
    Missing,
}

fn assert_v1_401(status: StatusCode, body: &str) {
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body, V1_401);
}

fn assert_ok(status: StatusCode) {
    assert_eq!(status, StatusCode::OK);
}

/// `value` as if it came from `API_SECRET`.
pub(crate) async fn env_input(value: &str) -> ApiSecretInput {
    ApiSecretInput::read(ApiSecretSources {
        value: Some(KeyInput::Text(SecretString::from(value))),
        file: None,
    })
    .await
    .expect("read")
    .expect("set")
}

/// Neither the test secret nor its SHA-1 / SHA-512 hex (either case) appears in `text`.
fn assert_no_secret_material(text: &str) {
    for needle in [
        S32.to_owned(),
        S32_SHA1.to_owned(),
        S32_SHA1.to_uppercase(),
        S32_SHA512.to_owned(),
        S32_SHA512.to_uppercase(),
    ] {
        assert!(!text.contains(&needle), "leaked {needle} in {text}");
    }
}

fn assert_no_secrets(text: &str) {
    assert_no_secret_material(text);
    for needle in ["stub-tok", "stub-jwt", "stub-wrong", "?token=", "?secret="] {
        assert!(!text.contains(needle), "leaked {needle} in {text}");
    }
}

// --- tests 1–52 ---

#[tokio::test]
async fn t01_auth_perm_004_v1_no_credential_public_read_off() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, body) = h.get("/api/v1/entries").await;
    assert_v1_401(status, &body);
}

#[tokio::test]
async fn t02_v1_no_credential_public_read_on() {
    let h = Harness::new(PublicRead::Read, FlagsOn::default_secret()).await;
    let (status, _) = h.get("/api/v1/entries").await;
    assert_ok(status);
}

#[tokio::test]
async fn t03_v1_public_read_empty_role() {
    let h = Harness::new(PublicRead::Empty, FlagsOn::default_secret()).await;
    let (status, body) = h.get("/api/v1/entries").await;
    assert_v1_401(status, &body);
}

#[tokio::test]
async fn t04_v1_post_no_credential_public_read_on() {
    let h = Harness::new(PublicRead::Read, FlagsOn::default_secret()).await;
    let (status, body) = h.post("/api/v1/entries").await;
    assert_v1_401(status, &body);
}

#[tokio::test]
async fn t05_auth_perm_004_v1_token_none_public_read_on() {
    let h = Harness::new(PublicRead::Read, FlagsOn::default_secret()).await;
    let (status, body) = h.get("/api/v1/entries?token=stub-tok-none").await;
    assert_v1_401(status, &body);
}

#[tokio::test]
async fn t06_auth_perm_004_v1_wrong_token_public_read_on() {
    let h = Harness::new(PublicRead::Read, FlagsOn::default_secret()).await;
    let (status, body) = h.get("/api/v1/entries?token=wrong").await;
    assert_v1_401(status, &body);
}

#[tokio::test]
async fn t07_missing_public_read_role_logs_each_request() {
    let h = Harness::new(PublicRead::Missing, FlagsOn::default_secret()).await;
    let (buf, _guard) = capture_logs_with(EnvFilter::new("trace"));
    let (s1, b1) = h.get("/api/v1/entries").await;
    let (s2, b2) = h.get("/api/v1/entries").await;
    assert_v1_401(s1, &b1);
    assert_v1_401(s2, &b2);
    let text = buf.text();
    assert_eq!(text.matches("public-read role is missing").count(), 2);
}

#[tokio::test]
async fn t08_auth_secret_009_api_secret_header_on() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, _) = h
        .get_h("/api/v1/entries", &[("api-secret", S32_SHA1)])
        .await;
    assert_ok(status);
    let (status, _) = h
        .post_h("/api/v1/entries", &[("api-secret", S32_SHA1)])
        .await;
    assert_ok(status);
    let (status, body) = h
        .get_h("/api/v1/verifyauth-probe", &[("api-secret", S32_SHA1)])
        .await;
    assert_ok(status);
    assert!(body.contains("ApiSecret"));
}

#[tokio::test]
async fn t09_api_secret_header_flag_off_warns_each_request() {
    let h = Harness::new(
        PublicRead::Read,
        FlagsOn {
            header: false,
            query: false,
            group: true,
        },
    )
    .await;
    let (buf, _guard) = capture_logs_with(EnvFilter::new("trace"));
    let (s1, b1) = h
        .get_h("/api/v1/entries", &[("api-secret", S32_SHA1)])
        .await;
    let (s2, b2) = h
        .get_h("/api/v1/entries", &[("api-secret", S32_SHA1)])
        .await;
    assert_v1_401(s1, &b1);
    assert_v1_401(s2, &b2);
    let text = buf.text();
    assert_eq!(text.matches("api-secret.header").count(), 2);
    assert_no_secret_material(&text);
}

#[tokio::test]
async fn t10_auth_secret_010_api_secret_header_token() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, _) = h
        .get_h("/api/v1/entries", &[("api-secret", "stub-tok-read")])
        .await;
    assert_ok(status);
    let (status, body) = h
        .post_h("/api/v1/entries", &[("api-secret", "stub-tok-read")])
        .await;
    assert_v1_401(status, &body);
}

#[tokio::test]
async fn t11_api_secret_header_token_flag_off() {
    let h = Harness::new(
        PublicRead::Off,
        FlagsOn {
            header: false,
            query: false,
            group: true,
        },
    )
    .await;
    let (status, body) = h
        .get_h("/api/v1/entries", &[("api-secret", "stub-tok-read")])
        .await;
    assert_v1_401(status, &body);
}

#[tokio::test]
async fn t12_query_secret_default_off_then_on() {
    let off = Harness::new(PublicRead::Read, FlagsOn::default_secret()).await;
    let (buf, _guard) = capture_logs_with(EnvFilter::new("trace"));
    let (s1, b1) = off.get(&format!("/api/v1/entries?secret={S32_SHA1}")).await;
    let (s2, b2) = off.get(&format!("/api/v1/entries?secret={S32_SHA1}")).await;
    assert_v1_401(s1, &b1);
    assert_v1_401(s2, &b2);
    let text = buf.text();
    assert_eq!(text.matches("api-secret.query").count(), 2);
    assert_no_secret_material(&text);
    drop(_guard);

    let on = Harness::new(
        PublicRead::Off,
        FlagsOn {
            header: true,
            query: true,
            group: true,
        },
    )
    .await;
    let (status, _) = on.get(&format!("/api/v1/entries?secret={S32_SHA1}")).await;
    assert_ok(status);

    let (status, body) = off
        .get_h(
            &format!("/api/v1/entries?secret={S32_SHA1}"),
            &[("api-secret", S32_SHA1)],
        )
        .await;
    assert_v1_401(status, &body);
}

#[tokio::test]
async fn t13_auth_secret_007_query_secret_wins() {
    let flags = FlagsOn {
        header: true,
        query: true,
        group: true,
    };
    let h = Harness::new(PublicRead::Off, flags).await;
    let (status, _) = h
        .get_h(
            &format!("/api/v1/entries?secret={S32_SHA1}"),
            &[("api-secret", "garbage")],
        )
        .await;
    assert_ok(status);
    let (status, body) = h
        .get_h(
            "/api/v1/entries?secret=garbage",
            &[("api-secret", S32_SHA1)],
        )
        .await;
    assert_v1_401(status, &body);
}

#[tokio::test]
async fn t14_auth_secret_008_null_and_empty_header_are_absent() {
    let h = Harness::new(PublicRead::Read, FlagsOn::default_secret()).await;
    let (status, body) = h
        .get_h("/api/v1/verifyauth-probe", &[("api-secret", "null")])
        .await;
    assert_ok(status);
    assert_eq!(body, r#"{"identity":"Anonymous"}"#);
    let (status, body) = h
        .get_h("/api/v1/verifyauth-probe", &[("api-secret", "")])
        .await;
    assert_ok(status);
    assert_eq!(body, r#"{"identity":"Anonymous"}"#);
}

#[tokio::test]
async fn t15_two_api_secret_headers_unresolved() {
    let h = Harness::new(PublicRead::Read, FlagsOn::default_secret()).await;
    let req = Request::builder()
        .uri("/api/v1/entries")
        .header("api-secret", S32_SHA1)
        .header("api-secret", S32_SHA1)
        .body(Body::empty())
        .expect("req");
    let (status, body) = h.send(req).await;
    assert_v1_401(status, &body);
    let req = Request::builder()
        .uri("/api/v1/entries")
        .header("authorization", "Bearer stub-jwt-read")
        .header("authorization", "Bearer stub-jwt-read")
        .body(Body::empty())
        .expect("req");
    let (status, body) = h.send(req).await;
    assert_v1_401(status, &body);
}

#[tokio::test]
async fn t16_query_token_read() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, _) = h.get("/api/v1/entries?token=stub-tok-read").await;
    assert_ok(status);
    let (status, body) = h.post("/api/v1/entries?token=stub-tok-read").await;
    assert_v1_401(status, &body);
}

#[tokio::test]
async fn t17_query_token_jwt() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, _) = h.get("/api/v1/entries?token=stub-jwt-read").await;
    assert_ok(status);
}

#[tokio::test]
async fn t18_auth_v1_003_bearer_jwt_not_raw_token() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, _) = h
        .get_h(
            "/api/v1/entries",
            &[("authorization", "Bearer stub-jwt-read")],
        )
        .await;
    assert_ok(status);
    let (status, body) = h
        .get_h(
            "/api/v1/entries",
            &[("authorization", "Bearer stub-tok-read")],
        )
        .await;
    assert_v1_401(status, &body);
}

#[tokio::test]
async fn t19_auth_v1_003_bearer_blocks_query_token() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, body) = h
        .get_h(
            "/api/v1/entries?token=stub-tok-read",
            &[("authorization", "Bearer stub-jwt-wrong")],
        )
        .await;
    assert_v1_401(status, &body);
}

#[tokio::test]
async fn t20_auth_v1_004_empty_bearer() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, _) = h
        .get_h(
            "/api/v1/entries?token=stub-tok-read",
            &[("authorization", "Bearer ")],
        )
        .await;
    assert_ok(status);
    let on = Harness::new(PublicRead::Read, FlagsOn::default_secret()).await;
    let (status, body) = on
        .get_h("/api/v1/verifyauth-probe", &[("authorization", "Bearer ")])
        .await;
    assert_ok(status);
    assert_eq!(body, r#"{"identity":"Anonymous"}"#);
    let (status, body) = h
        .get_h("/api/v1/entries", &[("authorization", "Bearer ")])
        .await;
    assert_v1_401(status, &body);
}

#[tokio::test]
async fn t21_auth_v1_002_wrong_case_and_basic_ignored() {
    let on = Harness::new(PublicRead::Read, FlagsOn::default_secret()).await;
    let (status, body) = on
        .get_h(
            "/api/v1/verifyauth-probe",
            &[("authorization", "bearer stub-jwt-read")],
        )
        .await;
    assert_ok(status);
    assert_eq!(body, r#"{"identity":"Anonymous"}"#);
    let (status, body) = on
        .get_h(
            "/api/v1/verifyauth-probe",
            &[("authorization", "Basic dXNlcjpwYXNz")],
        )
        .await;
    assert_ok(status);
    assert_eq!(body, r#"{"identity":"Anonymous"}"#);
    let off = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, body) = off
        .get_h(
            "/api/v1/entries",
            &[("authorization", "bearer stub-jwt-read")],
        )
        .await;
    assert_v1_401(status, &body);
    let (status, body) = off
        .get_h(
            "/api/v1/entries",
            &[("authorization", "Basic dXNlcjpwYXNz")],
        )
        .await;
    assert_v1_401(status, &body);
}

#[tokio::test]
async fn t22_empty_query_token_absent() {
    let h = Harness::new(PublicRead::Read, FlagsOn::default_secret()).await;
    let (status, body) = h.get("/api/v1/verifyauth-probe?token=").await;
    assert_ok(status);
    assert_eq!(body, r#"{"identity":"Anonymous"}"#);
}

#[tokio::test]
async fn t23_query_arrays_and_duplicates_unresolved() {
    let flags = FlagsOn {
        header: true,
        query: true,
        group: true,
    };
    let h = Harness::new(PublicRead::Read, flags).await;
    for uri in [
        "/api/v1/entries?token=a&token=a",
        "/api/v1/entries?token[]=",
        "/api/v1/entries?token[0]=",
        "/api/v1/entries?secret=a&secret=a",
        "/api/v1/entries?secret[]=",
        "/api/v1/entries?secret[0]=",
    ] {
        let (status, body) = h.get(uri).await;
        assert_v1_401(status, &body);
    }
}

#[tokio::test]
async fn t24_auth_secret_010_failed_bearer_falls_back_to_header_token() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, _) = h
        .get_h(
            "/api/v1/entries",
            &[
                ("authorization", "Bearer stub-jwt-wrong"),
                ("api-secret", "stub-tok-read"),
            ],
        )
        .await;
    assert_ok(status);
}

#[tokio::test]
async fn t25_valid_bearer_wins_over_header_token() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, _) = h
        .post_h(
            "/api/v1/entries",
            &[
                ("authorization", "Bearer stub-jwt-rw"),
                ("api-secret", "stub-tok-read"),
            ],
        )
        .await;
    assert_ok(status);
}

#[tokio::test]
async fn t26_bearer_jwt_deleted_token_is_401() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, body) = h
        .get_h(
            "/api/v1/entries",
            &[("authorization", "Bearer stub-jwt-gone")],
        )
        .await;
    assert_v1_401(status, &body);
}

#[tokio::test]
async fn t27_credential_length_cap() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let long = "x".repeat(4097);
    let ok_len = format!(
        "{}{}",
        "stub-tok-read",
        "y".repeat(4096 - "stub-tok-read".len())
    );
    assert_eq!(ok_len.len(), 4096);
    let (status, body) = h.get(&format!("/api/v1/entries?token={long}")).await;
    assert_v1_401(status, &body);
    let (status, body) = h.get_h("/api/v1/entries", &[("api-secret", &long)]).await;
    assert_v1_401(status, &body);
    assert_eq!(h.state.resolver.stub_calls(), 0);
    let _ = h.get(&format!("/api/v1/entries?token={ok_len}")).await;
    assert!(h.state.resolver.stub_calls() > 0);
}

#[tokio::test]
async fn t28_v1_write_needs_read() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, body) = h.post("/api/v1/entries?token=stub-tok-create").await;
    assert_v1_401(status, &body);
    let (status, _) = h.post("/api/v1/entries?token=stub-tok-rw").await;
    assert_ok(status);
}

#[tokio::test]
async fn t29_auth_v1_005_missing_permission_is_401_never_403() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, body) = h.get("/api/v1/entries?token=stub-tok-none").await;
    assert_v1_401(status, &body);
    assert_ne!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn t30_require_authenticated_probe() {
    let on = Harness::new(PublicRead::Read, FlagsOn::default_secret()).await;
    let (status, body) = on.get("/api/v1/authenticated-probe").await;
    assert_v1_401(status, &body);
    let (status, _) = on
        .get("/api/v1/authenticated-probe?token=stub-tok-none")
        .await;
    assert_ok(status);
}

#[tokio::test]
async fn t31_auth_v2_002_v2_uses_v1_401() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, body) = h.get("/api/v2/authorization/debug/check/x").await;
    assert_v1_401(status, &body);
}

#[tokio::test]
async fn t32_auth_v3_003_no_authorization_public_read_on() {
    let h = Harness::new(PublicRead::Read, FlagsOn::default_secret()).await;
    let (status, body) = h.get("/api/v3/entries").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body, V3_MISSING);
    let (status, _) = h.get("/api/v3/version").await;
    assert_ok(status);
}

#[tokio::test]
async fn t33_auth_v3_003_malformed_authorization() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    for value in [
        "Bearer ",
        "Bearer  stub-jwt-read",
        "stub-jwt-read",
        "Basic x",
    ] {
        let (status, body) = h
            .get_h("/api/v3/entries", &[("authorization", value)])
            .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body, V3_MISSING);
    }
}

#[tokio::test]
async fn t34_auth_v3_002_bearer_scheme_case_insensitive() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, _) = h
        .get_h(
            "/api/v3/entries",
            &[("authorization", "BEARER stub-jwt-read")],
        )
        .await;
    assert_ok(status);
}

#[tokio::test]
async fn t35_auth_v3_002_query_and_header_ignored() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, body) = h.get("/api/v3/entries?token=stub-tok-read").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body, V3_MISSING);
    let (status, body) = h
        .get_h("/api/v3/entries", &[("api-secret", S32_SHA1)])
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body, V3_MISSING);
}

#[tokio::test]
async fn t36_auth_v3_004_unresolved_bearer() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, body) = h
        .get_h(
            "/api/v3/entries",
            &[("authorization", "Bearer stub-tok-read")],
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body, V3_BAD);
    let (status, body) = h
        .get_h(
            "/api/v3/entries",
            &[("authorization", "Bearer stub-jwt-gone")],
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body, V3_BAD);
    let req = Request::builder()
        .uri("/api/v3/entries")
        .header(
            header::AUTHORIZATION,
            axum::http::HeaderValue::from_bytes(b"Bearer \xff\xfe").expect("header"),
        )
        .body(Body::empty())
        .expect("req");
    let (status, body) = h.send(req).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body, V3_BAD);
    let req = Request::builder()
        .uri("/api/v3/entries")
        .header("authorization", "Bearer stub-jwt-read")
        .header("authorization", "Bearer stub-jwt-read")
        .body(Body::empty())
        .expect("req");
    let (status, body) = h.send(req).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body, V3_BAD);
}

#[tokio::test]
async fn t37_auth_v3_005_missing_permission_403() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, body) = h
        .get_h(
            "/api/v3/entries",
            &[("authorization", "Bearer stub-jwt-none")],
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        body,
        r#"{"status":403,"message":"Missing permission api:entries:read"}"#
    );
}

#[tokio::test]
async fn t38_auth_v3_007_create_or_update() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, body) = h
        .post_h(
            "/api/v3/entries",
            &[("authorization", "Bearer stub-jwt-none")],
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        body,
        r#"{"status":403,"message":"Missing permission api:entries:create"}"#
    );
    let (status, _) = h
        .post_h(
            "/api/v3/entries",
            &[("authorization", "Bearer stub-jwt-create")],
        )
        .await;
    assert_ok(status);
}

#[tokio::test]
async fn t39_auth_extractor_runs_before_query() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, body) = h.get("/api/v3/entries?limit=notanumber").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body, V3_MISSING);
    let (status, body) = h.get("/api/v1/entries?limit=notanumber").await;
    assert_v1_401(status, &body);
}

#[tokio::test]
async fn t39b_v3_forbidden_before_query_400() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, body) = h
        .get_h(
            "/api/v3/entries?limit=notanumber",
            &[("authorization", "Bearer stub-jwt-none")],
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        body,
        r#"{"status":403,"message":"Missing permission api:entries:read"}"#
    );
}

#[tokio::test]
async fn t40_corrupt_token_permission_is_500() {
    let h = Harness::new(PublicRead::Read, FlagsOn::default_secret()).await;
    let mut conn = h.store.pool().acquire().await.expect("acquire");
    sqlx::query("PRAGMA ignore_check_constraints = ON")
        .execute(&mut *conn)
        .await
        .expect("ignore");
    sqlx::query("UPDATE role_permissions SET permission = 'entries:fly' WHERE role_id = ?1")
        .bind(h.r_read.as_bytes().to_vec())
        .execute(&mut *conn)
        .await
        .expect("corrupt");
    drop(conn);
    let (buf, _guard) = capture_logs_with(EnvFilter::new("trace"));
    let (status, body) = h
        .get_h(
            "/api/v3/entries",
            &[("authorization", "Bearer stub-jwt-read")],
        )
        .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body, V3_500);
    assert!(!body.contains("entries:fly"));
    assert!(!body.contains("stub-jwt"));
    let (status, body) = h.get("/api/v1/entries?token=stub-tok-read").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body, V1_500);
    let text = buf.text();
    let column_hits =
        text.matches("column=\"permission\"").count() + text.matches("column=permission").count();
    assert_eq!(column_hits, 2);
    assert!(!text.contains("entries:fly"));
}

#[tokio::test]
async fn t41_corrupt_public_read_role_is_500() {
    let h = Harness::new(PublicRead::Read, FlagsOn::default_secret()).await;
    let mut conn = h.store.pool().acquire().await.expect("acquire");
    sqlx::query("PRAGMA ignore_check_constraints = ON")
        .execute(&mut *conn)
        .await
        .expect("ignore");
    sqlx::query("UPDATE role_permissions SET permission = 'entries:fly' WHERE role_id = ?1")
        .bind(h.r_read.as_bytes().to_vec())
        .execute(&mut *conn)
        .await
        .expect("corrupt");
    drop(conn);
    let (status, body) = h.get("/api/v1/entries").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body, V1_500);
    let (status, body) = h.get("/api/v3/entries").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body, V3_MISSING);
}

#[tokio::test]
async fn t42_db_error_closed_pool_is_500() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    h.store.close().await;
    let (status, body) = h.get("/api/v1/entries?token=stub-tok-read").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body, V1_500);
    assert!(!body.to_lowercase().contains("sqlx"));
    assert!(!body.to_lowercase().contains("sqlite"));
}

#[tokio::test]
async fn t43_logs_and_bodies_do_not_leak_credentials() {
    let h = Harness::new(PublicRead::Read, FlagsOn::default_secret()).await;
    let (buf, _guard) = capture_logs_with(EnvFilter::new("trace"));
    let cases = [
        h.get("/api/v1/entries?token=wrong").await,
        h.get_h("/api/v1/entries", &[("api-secret", S32_SHA1)])
            .await,
        h.get_h(
            "/api/v1/entries",
            &[("authorization", "Bearer stub-jwt-read")],
        )
        .await,
        h.get_h("/api/v3/entries", &[("authorization", "Bearer ")])
            .await,
        h.get_h(
            "/api/v3/entries",
            &[("authorization", "Bearer stub-tok-read")],
        )
        .await,
    ];
    let text = buf.text();
    assert_no_secrets(&text);
    for (_, body) in cases {
        assert_no_secrets(&body);
    }
}

#[tokio::test]
async fn t44_resolve_releases_pool_connection() {
    let h = Harness::open(PublicRead::Off, FlagsOn::default_secret(), 1).await;
    let fut = h.get("/api/v1/pool-probe?token=stub-tok-read");
    let (status, _) = tokio::time::timeout(Duration::from_secs(2), fut)
        .await
        .expect("completed");
    assert_ok(status);
    let fut = h.get_h("/api/v1/pool-probe", &[("api-secret", S32_SHA1)]);
    let (status, _) = tokio::time::timeout(Duration::from_secs(2), fut)
        .await
        .expect("completed");
    assert_ok(status);
}

#[test]
fn t45_data_permission_rejects_t1scout_only() {
    let _ = DataPermission::new(Permission::EntriesRead);
    for p in Permission::ALL {
        if p.is_t1scout_only() {
            let rejected = std::panic::catch_unwind(|| DataPermission::new(p));
            assert!(rejected.is_err(), "{}", p.as_str());
        } else {
            let _ = DataPermission::new(p);
        }
    }
}

#[test]
fn t47_query_source_parser() {
    assert_eq!(
        slot_kind(&parse_query_for_test("token=abc", "token", false)),
        "value"
    );
    assert_eq!(
        slot_value(&parse_query_for_test("token=abc", "token", false)).as_deref(),
        Some("abc")
    );
    assert_eq!(
        slot_kind(&parse_query_for_test("token[]=abc", "token", false)),
        "unresolved"
    );
    assert_eq!(
        slot_kind(&parse_query_for_test("token[0]=abc", "token", false)),
        "unresolved"
    );
    assert_eq!(
        slot_kind(&parse_query_for_test("token[a]=abc", "token", false)),
        "unresolved"
    );
    assert_eq!(
        slot_kind(&parse_query_for_test("token=a&token=b", "token", false)),
        "unresolved"
    );
    assert_eq!(
        slot_value(&parse_query_for_test("token=%61bc", "token", false)).as_deref(),
        Some("abc")
    );
    assert_eq!(
        slot_kind(&parse_query_for_test("secret=null", "secret", true)),
        "absent"
    );
    assert_eq!(
        slot_kind(&parse_query_for_test("secret=", "secret", true)),
        "absent"
    );
    assert_eq!(
        slot_kind(&parse_query_for_test("tokens=abc", "token", false)),
        "absent"
    );
    assert_eq!(
        slot_kind(&parse_query_for_test("secret[]=x", "secret", true)),
        "unresolved"
    );
    assert_eq!(
        slot_kind(&parse_query_for_test("secret[0]=x", "secret", true)),
        "unresolved"
    );
}

#[tokio::test]
async fn t48_flag_checked_per_request() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let (status, _) = h
        .get_h("/api/v1/entries", &[("api-secret", S32_SHA1)])
        .await;
    assert_ok(status);
    let actor = test_audit_context();
    h.state
        .legacy_flags()
        .set(
            Switch::Flag(Flag::ApiSecretHeader),
            false,
            actor,
            EpochMillis::new(T),
        )
        .await
        .expect("flag off");
    let (status, body) = h
        .get_h("/api/v1/entries", &[("api-secret", S32_SHA1)])
        .await;
    assert_v1_401(status, &body);

    let q = Harness::new(
        PublicRead::Off,
        FlagsOn {
            header: true,
            query: true,
            group: true,
        },
    )
    .await;
    let (status, _) = q.get(&format!("/api/v1/entries?secret={S32_SHA1}")).await;
    assert_ok(status);
    q.state
        .legacy_flags()
        .set(
            Switch::Flag(Flag::ApiSecretQuery),
            false,
            actor,
            EpochMillis::new(T),
        )
        .await
        .expect("flag off");
    let (status, body) = q.get(&format!("/api/v1/entries?secret={S32_SHA1}")).await;
    assert_v1_401(status, &body);
}

#[tokio::test]
async fn t49_api_secret_group_off_header_flag_on() {
    let h = Harness::new(
        PublicRead::Read,
        FlagsOn {
            header: true,
            query: false,
            group: false,
        },
    )
    .await;
    let (buf, _guard) = capture_logs_with(EnvFilter::new("trace"));
    let (status, body) = h
        .get_h("/api/v1/entries", &[("api-secret", S32_SHA1)])
        .await;
    assert_v1_401(status, &body);
    let text = buf.text();
    assert!(text.contains("api-secret.header"));
}

#[tokio::test]
async fn t50_v3_length_cap() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let long = format!("Bearer {}", "x".repeat(4097));
    let (status, body) = h
        .get_h("/api/v3/entries", &[("authorization", &long)])
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body, V3_BAD);
    assert_eq!(h.state.resolver.stub_calls(), 0);
    let padded = format!(
        "Bearer stub-jwt-read{}",
        "y".repeat(4096 - "stub-jwt-read".len())
    );
    let value = padded.strip_prefix("Bearer ").expect("bearer");
    assert_eq!(value.len(), 4096);
    let _ = h
        .get_h("/api/v3/entries", &[("authorization", &padded)])
        .await;
    assert!(h.state.resolver.stub_calls() > 0);
}

#[tokio::test]
async fn t51_v1_extractor_succeeds_unresolved_and_anonymous() {
    let h = Harness::new(PublicRead::Read, FlagsOn::default_secret()).await;
    let (status, body) = h.get("/api/v1/verifyauth-probe?token=wrong").await;
    assert_ok(status);
    assert_eq!(body, r#"{"identity":"Unresolved"}"#);
    let (status, body) = h.get("/api/v1/verifyauth-probe").await;
    assert_ok(status);
    assert_eq!(body, r#"{"identity":"Anonymous"}"#);
}

#[tokio::test]
async fn closed_pool_skips_db_for_secret_and_anonymous() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    h.store.close().await;
    let (status, _) = h
        .get_h("/api/v1/entries", &[("api-secret", S32_SHA1)])
        .await;
    assert_ok(status);
    let (status, body) = h.get("/api/v1/entries").await;
    assert_v1_401(status, &body);
}

#[test]
fn audit_context_from_token_caller_uses_token_id_and_resolved_ip() {
    let token_id = CoreId::from_bytes([7; 16]);
    let ip = "192.0.2.10".parse().expect("ip");
    let ctx = audit_context_from_caller(
        Caller {
            permissions: PermissionSet::empty(),
            identity: Identity::Token(token_id),
        },
        Some(ResolvedClientIp(ip)),
    );
    assert_eq!(
        ctx,
        AuditContext {
            actor: Actor::Token(token_id),
            client_ip: Some(ip),
        }
    );
}

#[test]
fn audit_context_from_api_secret_has_no_actor_id() {
    let ip = "192.0.2.20".parse().expect("ip");
    let ctx = audit_context_from_caller(
        Caller {
            permissions: PermissionSet::empty(),
            identity: Identity::ApiSecret,
        },
        Some(ResolvedClientIp(ip)),
    );
    assert_eq!(ctx.actor, Actor::ApiSecret);
    assert_eq!(ctx.actor.actor_id(), None);
    assert_eq!(ctx.client_ip, Some(ip));
}

#[tokio::test]
async fn t27_auth_secret_006_009_real_secret_forms() {
    let h = Harness::new(PublicRead::Read, FlagsOn::default_secret()).await;
    let (status, body) = h
        .get_h("/api/v1/caller-probe", &[("api-secret", S32_SHA1)])
        .await;
    assert_ok(status);
    assert_eq!(body, r#"{"identity":"ApiSecret","nightscout_admin":true}"#);
    let upper = S32_SHA512.to_uppercase();
    for refused in [upper.as_str(), S32] {
        let (status, body) = h.get_h("/api/v1/entries", &[("api-secret", refused)]).await;
        assert_v1_401(status, &body);
    }
}

#[tokio::test]
async fn t31_secret_wins_over_a_token_with_the_same_text() {
    let h = Harness::new(PublicRead::Off, FlagsOn::default_secret()).await;
    let mut access = HashMap::new();
    access.insert("stub-tok-read".to_owned(), h.t_read);
    access.insert(S32_SHA1.to_owned(), h.t_read);
    let stored = bootstrap_api_secret(&h.store, &test_mac(1), None, EpochMillis::new(T))
        .await
        .expect("stored secret");
    let state = h.state.clone().with_auth(
        CredentialResolver::with_stubs(test_mac(1), stored, StubTable::new(access, HashMap::new())),
        None,
    );
    let probe = |value: &'static str| {
        let router = test_router(state.clone());
        async move {
            let req = Request::builder()
                .uri("/api/v1/caller-probe")
                .header("api-secret", value)
                .body(Body::empty())
                .expect("req");
            let response = router.oneshot(req).await.expect("oneshot");
            let bytes = response
                .into_body()
                .collect()
                .await
                .expect("body")
                .to_bytes();
            String::from_utf8(bytes.to_vec()).expect("utf8")
        }
    };
    assert_eq!(
        probe("stub-tok-read").await,
        r#"{"identity":"Token","nightscout_admin":false}"#
    );
    assert_eq!(
        probe(S32_SHA1).await,
        r#"{"identity":"ApiSecret","nightscout_admin":true}"#
    );
}
