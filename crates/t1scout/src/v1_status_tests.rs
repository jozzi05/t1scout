//! Router tests for v1 status on the production builder: flag gate, `status:read` before negotiation, the suffix and
//! `Accept` variants, and the 503 while the site's units are not set.
#![allow(
    clippy::expect_used,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

use std::collections::HashMap;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};
use t1scout_core::audit::test_audit_context;
use t1scout_core::auth::{Origin, Permission, PermissionSet, RoleName, create_role};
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
use crate::v1_entries::tests::{raw_parts, token_with, unauthorized};
use crate::{AppState, ClientIpSource};

const STATUS: &str = "stub-status";
const ENTRIES: &str = "stub-entries";
const T: i64 = 1_768_464_000_000;
const JSON_UTF8: &str = "application/json; charset=utf-8";

struct Harness {
    _dir: TempDir,
    state: AppState,
}

#[derive(Clone, Copy)]
struct Setup {
    group: bool,
    flag: bool,
    public_read: bool,
}

const SERVED: Setup = Setup {
    group: true,
    flag: true,
    public_read: false,
};

impl Harness {
    /// No API secret. `v1.entries.read` is on whenever the group is, so `.js` on entries is checked on a served path.
    async fn open(setup: Setup) -> Self {
        let dir = TempDir::new().expect("temp dir");
        let store = Store::open(&dir.path().join(DATABASE_FILE_NAME))
            .await
            .expect("store");
        let ids = IdSource::sequence(T as u64, 1);
        let mut tokens = HashMap::new();
        for (name, permissions) in [
            (STATUS, PermissionSet::empty().with(Permission::StatusRead)),
            (
                ENTRIES,
                PermissionSet::empty().with(Permission::EntriesRead),
            ),
        ] {
            let id = token_with(&store, &ids, name, permissions).await;
            tokens.insert(name.to_owned(), id);
        }
        let public_read = if setup.public_read {
            Some(status_role(&store, &ids).await)
        } else {
            None
        };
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
            public_read,
        );
        let mut switches = Vec::new();
        if setup.group {
            switches.push(Switch::Group(Group::V1));
            switches.push(Switch::Flag(Flag::V1EntriesRead));
        }
        if setup.flag {
            switches.push(Switch::Flag(Flag::V1Status));
        }
        for switch in switches {
            state
                .legacy_flags()
                .set(switch, true, test_audit_context(), EpochMillis::new(T))
                .await
                .expect("flag");
        }
        Self { _dir: dir, state }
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

    async fn request(&self, method: Method, uri: &str, headers: &[(&str, &str)]) -> Reply {
        reply(self.app(), method, uri, headers).await
    }

    async fn get(&self, uri: &str) -> Reply {
        self.request(Method::GET, uri, &[]).await
    }

    /// The production answer equals the answer of a router with no legacy route at all.
    async fn assert_unknown(&self, method: Method, uri: &str) {
        let served = reply(self.app(), method.clone(), uri, &[]).await;
        let unknown = reply(self.unregistered(), method, uri, &[]).await;
        assert_eq!(served.status, StatusCode::NOT_FOUND, "{uri}");
        assert_eq!(served, unknown, "{uri}");
    }
}

/// A role with `status:read`, for public read.
async fn status_role(store: &Store, ids: &IdSource) -> CoreId {
    let mut tx = WriteTx::begin_for_tests(store.pool(), ChangeFeed::new())
        .await
        .expect("begin");
    let role = create_role(
        &mut tx,
        ids,
        RoleName::new("R_public".to_owned()).expect("name"),
        Origin::T1scout,
        None,
        None,
        PermissionSet::empty().with(Permission::StatusRead),
    )
    .await
    .expect("role")
    .id;
    tx.commit().await.expect("commit");
    role
}

#[derive(Debug, PartialEq)]
struct Reply {
    status: StatusCode,
    content_type: String,
    vary: Option<String>,
    body: Vec<u8>,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("json body")
    }
}

async fn reply(app: Router, method: Method, uri: &str, headers: &[(&str, &str)]) -> Reply {
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let response = app
        .oneshot(builder.body(Body::empty()).expect("request"))
        .await
        .expect("router should respond");
    let vary = response
        .headers()
        .get(header::VARY)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let (status, content_type, body) = raw_parts(response).await;
    Reply {
        status,
        content_type,
        vary,
        body,
    }
}

fn site_settings_missing() -> Value {
    json!({"status": 503, "message": "Service Unavailable", "description": "Site settings are not set"})
}

fn assert_status_ok_html(reply: &Reply) {
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.content_type, "text/html; charset=utf-8");
    assert_eq!(reply.body, b"<h1>STATUS OK</h1>");
}

fn assert_503(reply: &Reply) {
    assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(reply.content_type, JSON_UTF8);
    assert_eq!(reply.json(), site_settings_missing());
}

fn assert_406(reply: &Reply) {
    assert_eq!(reply.status, StatusCode::NOT_ACCEPTABLE);
    assert_eq!(reply.content_type, "text/plain; charset=utf-8");
    assert_eq!(reply.body, b"406 Not Acceptable\n");
}

fn with_token(path: &str) -> String {
    format!("{path}?token={STATUS}")
}

// Flag gate.

#[tokio::test]
async fn status_disabled_matches_unknown_route() {
    let h = Harness::open(Setup {
        flag: false,
        ..SERVED
    })
    .await;
    h.assert_unknown(Method::GET, &with_token("/api/v1/status.json"))
        .await;
}

#[tokio::test]
async fn status_group_off_matches_unknown_route() {
    let h = Harness::open(Setup {
        group: false,
        ..SERVED
    })
    .await;
    h.assert_unknown(Method::GET, &with_token("/api/v1/status"))
        .await;
}

#[tokio::test]
async fn status_js_disabled_matches_unknown_route() {
    let h = Harness::open(Setup {
        flag: false,
        ..SERVED
    })
    .await;
    h.assert_unknown(Method::GET, &with_token("/api/v1/status.js"))
        .await;
}

#[tokio::test]
async fn post_status_matches_unknown_route() {
    let h = Harness::open(SERVED).await;
    h.assert_unknown(Method::POST, &with_token("/api/v1/status.json"))
        .await;
}

#[tokio::test]
async fn uppercase_json_suffix_is_unknown() {
    let h = Harness::open(SERVED).await;
    h.assert_unknown(Method::GET, &with_token("/api/v1/status.JSON"))
        .await;
}

#[tokio::test]
async fn uppercase_js_suffix_is_unknown() {
    let h = Harness::open(SERVED).await;
    h.assert_unknown(Method::GET, &with_token("/api/v1/status.JS"))
        .await;
}

#[tokio::test]
async fn entries_js_is_still_unknown() {
    let h = Harness::open(SERVED).await;
    h.assert_unknown(Method::GET, "/api/v1/entries.js?token=stub-entries")
        .await;
}

// Caller checks come first.

#[tokio::test]
async fn anonymous_is_401_v1_json() {
    let h = Harness::open(SERVED).await;
    let reply = h.get("/api/v1/status.json").await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(reply.content_type, JSON_UTF8);
    assert_eq!(reply.json(), unauthorized());
}

#[tokio::test]
async fn token_without_status_read_is_401() {
    let h = Harness::open(SERVED).await;
    let reply = h.get("/api/v1/status.json?token=stub-entries").await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(reply.json(), unauthorized());
}

#[tokio::test]
async fn anonymous_with_unacceptable_accept_is_401() {
    let h = Harness::open(SERVED).await;
    let reply = h
        .request(
            Method::GET,
            "/api/v1/status",
            &[("accept", "application/xml")],
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(reply.json(), unauthorized());
}

#[tokio::test]
async fn cookie_without_token_is_401() {
    let h = Harness::open(SERVED).await;
    let reply = h
        .request(
            Method::GET,
            "/api/v1/status.js",
            &[("cookie", "session=stub-status")],
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(reply.json(), unauthorized());
}

#[tokio::test]
async fn anonymous_with_public_read_role_is_200() {
    let h = Harness::open(Setup {
        public_read: true,
        ..SERVED
    })
    .await;
    assert_status_ok_html(&h.get("/api/v1/status").await);
}

// Formats (v1-status-001…005).

#[tokio::test]
async fn status_only_token_no_accept_is_html() {
    let h = Harness::open(SERVED).await;
    let reply = h.get(&with_token("/api/v1/status")).await;
    assert_status_ok_html(&reply);
    assert_eq!(reply.vary.as_deref(), Some("accept"));
}

#[tokio::test]
async fn html_suffix_is_status_ok() {
    let h = Harness::open(SERVED).await;
    assert_status_ok_html(&h.get(&with_token("/api/v1/status.html")).await);
}

#[tokio::test]
async fn txt_suffix_is_status_ok() {
    let h = Harness::open(SERVED).await;
    let reply = h.get(&with_token("/api/v1/status.txt")).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.content_type, "text/plain; charset=utf-8");
    assert_eq!(reply.body, b"STATUS OK");
}

#[tokio::test]
async fn json_suffix_without_site_is_503() {
    let h = Harness::open(SERVED).await;
    assert_503(&h.get(&with_token("/api/v1/status.json")).await);
}

#[tokio::test]
async fn accept_json_without_site_is_503() {
    let h = Harness::open(SERVED).await;
    let reply = h
        .request(
            Method::GET,
            &with_token("/api/v1/status"),
            &[("accept", "application/json")],
        )
        .await;
    assert_503(&reply);
}

#[tokio::test]
async fn js_path_without_site_is_503() {
    let h = Harness::open(SERVED).await;
    assert_503(&h.get(&with_token("/api/v1/status.js")).await);
}

#[tokio::test]
async fn json_after_js_reaches_the_js_route() {
    let h = Harness::open(SERVED).await;
    assert_503(&h.get(&with_token("/api/v1/status.js.json")).await);
}

#[tokio::test]
async fn token_is_not_echoed() {
    let h = Harness::open(SERVED).await;
    let reply = h.get(&with_token("/api/v1/status.json")).await;
    let body = String::from_utf8(reply.body).expect("utf-8");
    assert!(!body.contains(STATUS));
}

#[tokio::test]
async fn png_suffix_is_406() {
    let h = Harness::open(SERVED).await;
    assert_406(&h.get(&with_token("/api/v1/status.png")).await);
}

#[tokio::test]
async fn svg_suffix_is_406() {
    let h = Harness::open(SERVED).await;
    assert_406(&h.get(&with_token("/api/v1/status.svg")).await);
}

#[tokio::test]
async fn csv_suffix_is_406() {
    let h = Harness::open(SERVED).await;
    assert_406(&h.get(&with_token("/api/v1/status.csv")).await);
}

#[tokio::test]
async fn trailing_slash_is_status() {
    let h = Harness::open(SERVED).await;
    assert_status_ok_html(&h.get(&with_token("/api/v1/status/")).await);
}

#[tokio::test]
async fn head_json_suffix_answers_like_get() {
    let h = Harness::open(SERVED).await;
    let head = h
        .request(Method::HEAD, &with_token("/api/v1/status.json"), &[])
        .await;
    assert_eq!(head.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(head.content_type, JSON_UTF8);
    assert!(head.body.is_empty());
}

#[tokio::test]
async fn head_js_answers_like_get() {
    let h = Harness::open(SERVED).await;
    let head = h
        .request(Method::HEAD, &with_token("/api/v1/status.js"), &[])
        .await;
    assert_eq!(head.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(head.body.is_empty());
}

// Facts the document reports.

#[tokio::test]
async fn api_enabled_is_off_without_a_served_write_flag() {
    let h = Harness::open(SERVED).await;
    assert!(!super::facts(&h.state).api_enabled);
}

#[tokio::test]
async fn api_enabled_follows_a_served_write_flag() {
    let h = Harness::open(SERVED).await;
    h.state
        .legacy_flags()
        .set(
            Switch::Flag(Flag::V1ProfileWrite),
            true,
            test_audit_context(),
            EpochMillis::new(T),
        )
        .await
        .expect("flag");
    assert!(super::facts(&h.state).api_enabled);
}

#[tokio::test]
async fn public_read_fact_follows_the_role() {
    let h = Harness::open(Setup {
        public_read: true,
        ..SERVED
    })
    .await;
    assert!(super::facts(&h.state).public_read);
    let off = Harness::open(SERVED).await;
    assert!(!super::facts(&off.state).public_read);
}

#[tokio::test]
async fn careportal_is_off_while_no_flag_creates_treatments() {
    let h = Harness::open(SERVED).await;
    assert!(!super::facts(&h.state).careportal);
}

/// Deleting treatments turns `apiEnabled` on but is not the careportal, which creates them.
#[tokio::test]
async fn treatment_deletes_enable_the_api_but_not_the_careportal() {
    let h = Harness::open(SERVED).await;
    h.state
        .legacy_flags()
        .set(
            Switch::Flag(Flag::V1TreatmentsWrite),
            true,
            test_audit_context(),
            EpochMillis::new(T),
        )
        .await
        .expect("flag");
    let facts = super::facts(&h.state);
    assert!(facts.api_enabled);
    assert!(!facts.careportal);
}

#[test]
fn write_flags_are_the_v1_flags_with_a_write_route() {
    let from_catalogue: Vec<Flag> = Flag::ALL
        .into_iter()
        .filter(|flag| flag.info().group == Group::V1)
        .filter(|flag| flag.info().routes.iter().any(|r| r.method != Method::GET))
        .collect();
    assert_eq!(super::WRITE_FLAGS.to_vec(), from_catalogue);
}
