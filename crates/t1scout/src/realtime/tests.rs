//! In-crate socket.io tests. CONNECT cases use a probe namespace on the production builder.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::Value;
use t1scout_core::audit::test_audit_context;
use t1scout_core::auth::{
    Origin, Permission, PermissionSet, RoleName, TokenName, assign_role, create_role, insert_token,
};
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::db::WriteTx;
use t1scout_core::id::IdSource;
use t1scout_core::test_db::capture_logs_with;
use t1scout_core::time::EpochMillis;
use t1scout_nightscout::legacy::{Flag, Group, Switch};
use tempfile::TempDir;
use tower::ServiceExt;
use tracing_subscriber::EnvFilter;

use super::MAX_PAYLOAD;
use crate::auth::StubTable;
use crate::auth::test_values::{S32, S32_SHA1};
use crate::auth::{
    ApiSecretState, Caller, CredentialResolver, Identity, bootstrap_api_secret, env_input, test_mac,
};
use crate::config::DATABASE_FILE_NAME;
use crate::store::Store;
use crate::trace::log_filter;
use crate::{AppState, ClientIpSource};
use socketioxide::extract::SocketRef;

const TOKEN: &str = "stub-tok-read";
const PROBE: &str = "/__auth_probe";
const T: i64 = 1_768_464_000_000;

struct Harness {
    _dir: TempDir,
    store: Store,
    state: AppState,
    read_perms: PermissionSet,
}

impl Harness {
    async fn pending() -> Self {
        Self::open(false, false, false, false).await
    }

    async fn stubs(public_read: bool, header: bool, query: bool) -> Self {
        Self::open(true, public_read, header, query).await
    }

    async fn open(stubs: bool, public_read: bool, header: bool, query: bool) -> Self {
        let dir = TempDir::new().expect("temp dir");
        let store = Store::open(&dir.path().join(DATABASE_FILE_NAME))
            .await
            .expect("store");
        let ids = IdSource::sequence(T as u64, 1);
        let begin = || WriteTx::begin_for_tests(store.pool(), ChangeFeed::new());
        let read_perms = PermissionSet::empty().with(Permission::EntriesRead);
        let mut tx = begin().await.expect("begin");
        let role_id = create_role(
            &mut tx,
            &ids,
            RoleName::new("R_read".to_owned()).expect("name"),
            Origin::T1scout,
            None,
            None,
            read_perms,
        )
        .await
        .expect("role")
        .id;
        tx.commit().await.expect("commit");
        let mut tx = begin().await.expect("begin");
        let token_id = insert_token(
            &mut tx,
            &ids,
            TokenName::new("T_read".to_owned()).expect("name"),
            None,
        )
        .await
        .expect("token")
        .id;
        tx.commit().await.expect("commit");
        let mut tx = begin().await.expect("begin");
        assign_role(&mut tx, token_id, role_id, Origin::T1scout)
            .await
            .expect("assign");
        tx.commit().await.expect("commit");

        let state = AppState::load(
            store.clone(),
            test_mac(1),
            ApiSecretState::none(),
            std::sync::Arc::new(t1scout_core::clock::DriftWarner::new()),
        )
        .await
        .expect("flags");
        if header || query {
            let actor = test_audit_context();
            let at = EpochMillis::new(T);
            state
                .legacy_flags()
                .set(Switch::Group(Group::ApiSecret), true, actor, at)
                .await
                .expect("group");
            if header {
                state
                    .legacy_flags()
                    .set(Switch::Flag(Flag::ApiSecretHeader), true, actor, at)
                    .await
                    .expect("header");
            }
            if query {
                state
                    .legacy_flags()
                    .set(Switch::Flag(Flag::ApiSecretQuery), true, actor, at)
                    .await
                    .expect("query");
            }
        }
        let state = if stubs {
            let mut access = HashMap::new();
            access.insert(TOKEN.into(), token_id);
            let api_secret = bootstrap_api_secret(
                &store,
                &test_mac(1),
                Some(env_input(S32).await),
                EpochMillis::new(T),
            )
            .await
            .expect("bootstrap");
            state.with_auth(
                CredentialResolver::with_stubs(
                    test_mac(1),
                    api_secret,
                    StubTable::new(access, HashMap::new()),
                ),
                public_read.then_some(role_id),
            )
        } else {
            state
        };
        Self {
            _dir: dir,
            store,
            state,
            read_perms,
        }
    }

    fn production(&self) -> Router {
        crate::try_router(self.state.clone(), ClientIpSource::ConnectInfo).expect("router")
    }

    fn probe(&self, slot: Arc<Mutex<Option<Caller>>>) -> Router {
        crate::build_router(
            self.state.clone(),
            Router::new(),
            ClientIpSource::ConnectInfo,
            crate::legacy_routes,
            move |io, state| {
                crate::realtime::register_namespaces(io, state);
                let slot = slot.clone();
                crate::realtime::namespace(io, PROBE, state.clone(), move |socket: SocketRef| {
                    let slot = slot.clone();
                    async move {
                        *slot.lock().expect("slot") = socket.extensions.get::<Caller>();
                    }
                });
            },
        )
        .expect("router")
    }
}

async fn body_text(response: axum::http::Response<Body>) -> String {
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    String::from_utf8(bytes.to_vec()).expect("utf8")
}

async fn send(app: &Router, req: Request<Body>) -> axum::http::Response<Body> {
    app.clone().oneshot(req).await.expect("oneshot")
}

async fn handshake(app: &Router, extra_query: &str) -> (StatusCode, axum::http::HeaderMap, String) {
    handshake_h(app, extra_query, &[]).await
}

async fn handshake_h(
    app: &Router,
    extra_query: &str,
    headers: &[(&str, &str)],
) -> (StatusCode, axum::http::HeaderMap, String) {
    let uri = if extra_query.is_empty() {
        "/socket.io/?EIO=4&transport=polling".to_owned()
    } else {
        format!("/socket.io/?EIO=4&transport=polling&{extra_query}")
    };
    let mut builder = Request::builder().uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let response = send(app, builder.body(Body::empty()).expect("req")).await;
    let status = response.status();
    let headers = response.headers().clone();
    (status, headers, body_text(response).await)
}

fn sid_of(open: &str) -> String {
    let json: Value = serde_json::from_str(open.trim_start_matches('0')).expect("open json");
    json["sid"].as_str().expect("sid").to_owned()
}

async fn post_msg(app: &Router, sid: &str, packet: &str) -> StatusCode {
    let req = Request::builder()
        .method("POST")
        .uri(format!("/socket.io/?EIO=4&transport=polling&sid={sid}"))
        .header(header::CONTENT_TYPE, "text/plain; charset=UTF-8")
        .body(Body::from(format!("4{packet}")))
        .expect("req");
    send(app, req).await.status()
}

async fn poll(app: &Router, sid: &str) -> (StatusCode, String) {
    let req = Request::builder()
        .uri(format!("/socket.io/?EIO=4&transport=polling&sid={sid}"))
        .body(Body::empty())
        .expect("req");
    let response = send(app, req).await;
    (response.status(), body_text(response).await)
}

/// Engine.IO v4 sends the first ping immediately. Keep polling until a Socket.IO message arrives.
async fn poll_message(app: &Router, sid: &str) -> String {
    loop {
        let (status, body) = poll(app, sid).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        if body.split('\u{1e}').any(|packet| packet.starts_with('4')) {
            return body;
        }
    }
}

async fn connect_probe(
    app: &Router,
    extra_query: &str,
    headers: &[(&str, &str)],
    auth: &str,
) -> (String, String) {
    let (_, _, open) = handshake_h(app, extra_query, headers).await;
    let sid = sid_of(&open);
    let packet = if auth.is_empty() {
        format!("0{PROBE},")
    } else {
        format!("0{PROBE},{auth}")
    };
    assert_eq!(post_msg(app, &sid, &packet).await, StatusCode::OK);
    let body = poll_message(app, &sid).await;
    (sid, body)
}

fn stored(slot: &Mutex<Option<Caller>>) -> Option<Caller> {
    *slot.lock().expect("slot")
}

#[tokio::test]
async fn eio4_polling_handshake_returns_open_packet() {
    let h = Harness::pending().await;
    let (status, _, body) = handshake(&h.production(), "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.starts_with('0'), "{body}");
    let json: Value = serde_json::from_str(body.trim_start_matches('0')).expect("json");
    assert!(json["sid"].as_str().is_some_and(|s| !s.is_empty()));
    let upgrades = json["upgrades"].as_array().expect("upgrades");
    assert!(upgrades.iter().any(|v| v.as_str() == Some("websocket")));
    assert_eq!(json["pingInterval"], 25_000);
    assert_eq!(json["pingTimeout"], 20_000);
    assert_eq!(json["maxPayload"], MAX_PAYLOAD as u64);
}

#[tokio::test]
async fn eio3_handshake_is_rejected() {
    let h = Harness::pending().await;
    let req = Request::builder()
        .uri("/socket.io/?EIO=3&transport=polling")
        .body(Body::empty())
        .expect("req");
    let response = send(&h.production(), req).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body_text(response).await,
        r#"{"code":"5","message":"Unsupported protocol version"}"#
    );
}

#[tokio::test]
async fn healthz_and_unknown_api_path_still_work_with_socketio_mounted() {
    let h = Harness::pending().await;
    let app = h.production();
    let health = send(
        &app,
        Request::builder()
            .uri("/healthz")
            .body(Body::empty())
            .expect("req"),
    )
    .await;
    assert_eq!(health.status(), StatusCode::OK);
    assert_eq!(body_text(health).await, r#"{"status":"ok"}"#);
    let missing = send(
        &app,
        Request::builder()
            .uri("/api/v1/no-such")
            .body(Body::empty())
            .expect("req"),
    )
    .await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    let body = body_text(missing).await;
    assert!(!body.contains("sid"), "{body}");
    assert!(!body.starts_with('0'), "{body}");
}

#[tokio::test]
async fn socketio_handshake_carries_nosniff_and_request_id() {
    let h = Harness::pending().await;
    let (status, headers, _) = handshake(&h.production(), "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    assert!(headers.get("x-request-id").is_some());
}

#[tokio::test]
async fn handshake_post_and_poll_share_one_session() {
    let h = Harness::pending().await;
    let app = h.production();
    let (_, _, open) = handshake(&app, "").await;
    let sid = sid_of(&open);
    assert_eq!(post_msg(&app, &sid, "0").await, StatusCode::OK);
    let body = poll_message(&app, &sid).await;
    assert!(!body.is_empty(), "{body}");
}

#[tokio::test]
async fn connect_without_credential_stores_anonymous_empty_caller() {
    let h = Harness::stubs(false, false, false).await;
    let slot = Arc::new(Mutex::new(None));
    let app = h.probe(slot.clone());
    let (_, body) = connect_probe(&app, "", &[], "").await;
    assert!(body.contains("0/__auth_probe"), "{body}");
    let caller = stored(&slot).expect("caller");
    assert_eq!(caller.identity, Identity::Anonymous);
    assert_eq!(caller.permissions, PermissionSet::empty());
}

#[tokio::test]
async fn connect_without_credential_public_read_on_stores_public_read_set() {
    let h = Harness::stubs(true, false, false).await;
    let slot = Arc::new(Mutex::new(None));
    let app = h.probe(slot.clone());
    let (_, body) = connect_probe(&app, "", &[], "").await;
    assert!(body.contains("0/__auth_probe"), "{body}");
    let caller = stored(&slot).expect("caller");
    assert_eq!(caller.identity, Identity::Anonymous);
    assert_eq!(caller.permissions, h.read_perms);
}

#[tokio::test]
async fn connect_with_valid_query_token_succeeds() {
    let h = Harness::stubs(false, false, false).await;
    let slot = Arc::new(Mutex::new(None));
    let app = h.probe(slot.clone());
    let (_, body) = connect_probe(&app, &format!("token={TOKEN}"), &[], "").await;
    assert!(body.contains("0/__auth_probe"), "{body}");
    assert!(matches!(
        stored(&slot).expect("caller").identity,
        Identity::Token(_)
    ));
}

#[tokio::test]
async fn connect_with_valid_api_secret_header_succeeds() {
    let h = Harness::stubs(false, true, false).await;
    let slot = Arc::new(Mutex::new(None));
    let app = h.probe(slot.clone());
    let (_, body) = connect_probe(&app, "", &[("api-secret", S32_SHA1)], "").await;
    assert!(body.contains("0/__auth_probe"), "{body}");
    assert_eq!(stored(&slot).expect("caller").identity, Identity::ApiSecret);
}

#[tokio::test]
async fn connect_with_wrong_credential_is_connect_error() {
    let h = Harness::stubs(false, false, false).await;
    let slot = Arc::new(Mutex::new(None));
    let app = h.probe(slot.clone());
    let (_, body) = connect_probe(&app, "token=wrong", &[], "").await;
    assert!(body.contains("4/__auth_probe"), "{body}");
    assert!(body.contains(r#""message":"Unauthorized""#), "{body}");
    assert!(!body.contains("wrong"), "{body}");
    assert!(stored(&slot).is_none());
}

#[tokio::test]
async fn connect_with_wrong_credential_does_not_get_public_read() {
    let h = Harness::stubs(true, false, false).await;
    let slot = Arc::new(Mutex::new(None));
    let app = h.probe(slot.clone());
    let (_, body) = connect_probe(&app, "token=wrong", &[], "").await;
    assert!(body.contains(r#""message":"Unauthorized""#), "{body}");
    assert!(stored(&slot).is_none());
}

#[tokio::test]
async fn connect_with_disabled_legacy_source_is_unauthorized() {
    let header_off = Harness::stubs(false, false, true).await;
    let slot = Arc::new(Mutex::new(None));
    let app = header_off.probe(slot.clone());
    let (_, body) = connect_probe(&app, "", &[("api-secret", S32_SHA1)], "").await;
    assert!(body.contains(r#""message":"Unauthorized""#), "{body}");
    assert!(stored(&slot).is_none());

    let query_off = Harness::stubs(false, true, false).await;
    let slot = Arc::new(Mutex::new(None));
    let app = query_off.probe(slot.clone());
    let (_, body) = connect_probe(&app, &format!("secret={S32_SHA1}"), &[], "").await;
    assert!(body.contains(r#""message":"Unauthorized""#), "{body}");
    assert!(stored(&slot).is_none());
}

#[tokio::test]
async fn connect_with_pending_resolver_and_presented_token_is_unauthorized() {
    let h = Harness::pending().await;
    let slot = Arc::new(Mutex::new(None));
    let app = h.probe(slot.clone());
    let (_, body) = connect_probe(&app, "token=presented", &[], "").await;
    assert!(body.contains(r#""message":"Unauthorized""#), "{body}");
    assert!(stored(&slot).is_none());
}

#[tokio::test]
async fn connect_storage_failure_is_internal_error() {
    let h = Harness::stubs(false, false, false).await;
    h.store.close().await;
    let slot = Arc::new(Mutex::new(None));
    let app = h.probe(slot.clone());
    let (_, body) = connect_probe(&app, &format!("token={TOKEN}"), &[], "").await;
    assert!(
        body.contains(r#""message":"Internal Server Error""#),
        "{body}"
    );
    assert!(stored(&slot).is_none());
}

#[tokio::test]
async fn slash_namespace_is_invalid() {
    let h = Harness::pending().await;
    let app = h.production();
    let (_, _, open) = handshake(&app, "").await;
    let sid = sid_of(&open);
    assert_eq!(post_msg(&app, &sid, "0").await, StatusCode::OK);
    let body = poll_message(&app, &sid).await;
    assert!(
        body.split('\u{1e}')
            .any(|packet| packet == r#"44{"message":"Invalid namespace"}"#),
        "{body}"
    );
}

#[tokio::test]
async fn oversize_polling_post_and_extra_binary_attachment_are_rejected() {
    let h = Harness::pending().await;
    let app = h.production();
    let (_, _, open) = handshake(&app, "").await;
    let sid = sid_of(&open);
    let oversize = "x".repeat(MAX_PAYLOAD + 1);
    let req = Request::builder()
        .method("POST")
        .uri(format!("/socket.io/?EIO=4&transport=polling&sid={sid}"))
        .header(header::CONTENT_TYPE, "text/plain; charset=UTF-8")
        .body(Body::from(oversize))
        .expect("req");
    assert_eq!(
        send(&app, req).await.status(),
        StatusCode::PAYLOAD_TOO_LARGE
    );

    let (_, _, open) = handshake(&app, "").await;
    let sid = sid_of(&open);
    assert_eq!(post_msg(&app, &sid, r#"52-["evt"]"#).await, StatusCode::OK);
    let (status, _) = poll(&app, &sid).await;
    assert_ne!(status, StatusCode::OK);
}

/// Current-thread runtime: `set_default` is thread-local, and CONNECT work is spawned.
#[tokio::test(flavor = "current_thread")]
async fn debug_filter_does_not_log_socketio_tokens() {
    const LEAK: &str = "sio-debug-token-value";
    const LEAK_EVT: &str = "sio-debug-event-token-value";
    let h = Harness::stubs(false, false, false).await;
    let slot = Arc::new(Mutex::new(None));
    let app = h.probe(slot);

    {
        let (capture, _guard) = capture_logs_with(EnvFilter::new("debug"));
        let (sid, _) = connect_probe(&app, "", &[], &format!(r#"{{"token":"{LEAK}"}}"#)).await;
        assert_eq!(
            post_msg(&app, &sid, &format!(r#"2{PROBE},["evt","{LEAK_EVT}"]"#)).await,
            StatusCode::OK
        );
        let text = capture.text();
        assert!(
            text.contains(LEAK),
            "positive control: debug must log CONNECT auth: {text}"
        );
        assert!(
            text.contains(LEAK_EVT),
            "positive control: debug must log event payloads: {text}"
        );
    }

    {
        let (capture, _guard) = capture_logs_with(log_filter("debug"));
        let (sid, _) = connect_probe(&app, "", &[], &format!(r#"{{"token":"{LEAK}"}}"#)).await;
        assert_eq!(
            post_msg(&app, &sid, &format!(r#"2{PROBE},["evt","{LEAK_EVT}"]"#)).await,
            StatusCode::OK
        );
        let text = capture.text();
        assert!(!text.contains(LEAK), "{text}");
        assert!(!text.contains(LEAK_EVT), "{text}");
    }
}

/// A refused CONNECT is a failed authentication like a refused HTTP request: counted once, under the
/// address of the handshake request.
#[tokio::test]
async fn connect_with_bad_secret_is_counted_once() {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use axum::extract::ConnectInfo;
    use t1scout_core::audit::AuthFailureKind;

    const PEER: IpAddr = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9));
    let h = Harness::stubs(false, true, false).await;
    let slot = Arc::new(Mutex::new(None));
    let app = h
        .probe(slot.clone())
        .layer(axum::Extension(ConnectInfo(SocketAddr::new(PEER, 50_000))));
    let wrong = "486a486a486a486a486a486a486a486a486a486a";
    let (_, body) = connect_probe(&app, "", &[("api-secret", wrong)], "").await;
    assert!(body.contains(r#""message":"Unauthorized""#), "{body}");
    assert!(stored(&slot).is_none());

    let groups = h.state.auth_failures.drain();
    assert_eq!(groups.len(), 1, "{groups:?}");
    assert_eq!(
        (groups[0].client_ip, groups[0].kind, groups[0].count),
        (Some(PEER), AuthFailureKind::ApiSecret, 1)
    );
}

/// A wrong secret next to a valid token: the CONNECT is accepted under the token as before, and the failed
/// secret is counted once (#547).
#[tokio::test]
async fn connect_with_valid_token_and_wrong_secret_is_counted_once() {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use axum::extract::ConnectInfo;
    use t1scout_core::audit::AuthFailureKind;

    const PEER: IpAddr = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9));
    let h = Harness::stubs(false, true, false).await;
    let slot = Arc::new(Mutex::new(None));
    let app = h
        .probe(slot.clone())
        .layer(axum::Extension(ConnectInfo(SocketAddr::new(PEER, 50_000))));
    let wrong = "486a486a486a486a486a486a486a486a486a486a";
    let (_, body) = connect_probe(
        &app,
        &format!("token={TOKEN}"),
        &[("api-secret", wrong)],
        "",
    )
    .await;
    assert!(body.contains("0/__auth_probe"), "{body}");
    assert!(matches!(
        stored(&slot).expect("caller").identity,
        Identity::Token(_)
    ));

    let groups = h.state.auth_failures.drain();
    assert_eq!(groups.len(), 1, "{groups:?}");
    assert_eq!(
        (groups[0].client_ip, groups[0].kind, groups[0].count),
        (Some(PEER), AuthFailureKind::ApiSecret, 1)
    );
}
