//! Disabled legacy endpoints answer like unknown routes, through the real outer stack.
#![allow(
    clippy::expect_used,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

mod common;

use axum::Router;
use axum::body::Body;
use axum::extract::{FromRequestParts, MatchedPath};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, Request, StatusCode, header};
use axum::response::Response;
use http_body_util::BodyExt;
use rust_embed::RustEmbed;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tower::ServiceExt;

use t1scout::AppState;
use t1scout::ClientIpSource;
use t1scout::legacy::{Flag, Group, LegacyRouteError, LegacyRoutes, Switch, route};
use t1scout_core::audit::{AuditContext, test_audit_context};
use t1scout_core::time::EpochMillis;
use t1scout_nightscout::v1::{MAX_BODY_BYTES, V1Body};

use crate::common::TestEnv;

#[derive(RustEmbed)]
#[folder = "tests/fixtures/ui"]
struct Fixture;

const AT: EpochMillis = EpochMillis::new(1_768_464_000_000);
const STUB_BODY: &str = "legacy-stub";
const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

const PROBE_METHODS: [Method; 7] = [
    Method::GET,
    Method::HEAD,
    Method::POST,
    Method::PUT,
    Method::PATCH,
    Method::DELETE,
    Method::OPTIONS,
];

/// Nightscout paths a later ticket might mount without a catalogue flag.
const KNOWN_LEGACY_PATHS: [&str; 24] = [
    "/api/v1/entries",
    "/api/v1/entries.json",
    "/api/v1/entries/sample",
    "/api/v1/treatments",
    "/api/v1/treatments.json",
    "/api/v1/treatments/sample",
    "/api/v1/devicestatus",
    "/api/v1/devicestatus.json",
    "/api/v1/devicestatus/sample",
    "/api/v1/profile",
    "/api/v1/profile.json",
    "/api/v1/profile/current",
    "/api/v1/profile/sample",
    "/api/v1/status",
    "/api/v1/status.json",
    "/api/v1/status.js",
    "/api/v1/food",
    "/api/v1/activity",
    "/api/v1/verifyauth",
    "/api/v1/experiments/test",
    "/api/v2/properties",
    "/api/v2/authorization/request/sample",
    "/api/v2/ddata/at",
    "/pebble",
];

struct Captured {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

fn actor() -> AuditContext {
    test_audit_context()
}

fn ui_fixture() -> Router {
    t1scout::ui::router::<Fixture>()
}

/// Same unmatched 404 as `try_router` without the embedded UI: a handler fallback that sets
/// `content-length` the way unknown `/api` paths do.
fn no_ui() -> Router {
    Router::new().fallback(|| async {
        (
            StatusCode::NOT_FOUND,
            [(header::CONTENT_LENGTH, HeaderValue::from_static("0"))],
        )
    })
}

async fn stub_ok() -> (StatusCode, &'static str) {
    (StatusCode::OK, STUB_BODY)
}

fn bind_none(routes: LegacyRoutes<AppState>) -> Result<LegacyRoutes<AppState>, LegacyRouteError> {
    Ok(routes)
}

fn bind_stubs(routes: LegacyRoutes<AppState>) -> Result<LegacyRoutes<AppState>, LegacyRouteError> {
    routes
        .handle(route::V1_ENTRIES_GET, stub_ok)?
        .handle(route::V1_ENTRIES_SPEC_GET, stub_ok)?
        .handle(route::V1_ENTRIES_POST, stub_ok)?
        .handle(route::V2_AUTHORIZATION_REQUEST_GET, stub_ok)?
        .handle(route::WATCH_PEBBLE_GET, stub_ok)
}

struct RejectUnauthorized;

impl<S: Send + Sync> FromRequestParts<S> for RejectUnauthorized {
    type Rejection = StatusCode;

    async fn from_request_parts(_parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Err(StatusCode::UNAUTHORIZED)
    }
}

async fn stub_post_with_extractors(_auth: RejectUnauthorized, _body: V1Body) -> StatusCode {
    StatusCode::OK
}

fn bind_extracting_post(
    routes: LegacyRoutes<AppState>,
) -> Result<LegacyRoutes<AppState>, LegacyRouteError> {
    routes.handle(route::V1_ENTRIES_POST, stub_post_with_extractors)
}

fn gated(env: &TestEnv, ui: Router) -> Router {
    t1scout::try_router_with(env.state(), ui, ClientIpSource::ConnectInfo, bind_stubs)
        .expect("stub router should build")
}

fn empty_register(env: &TestEnv, ui: Router) -> Router {
    t1scout::try_router_with(env.state(), ui, ClientIpSource::ConnectInfo, bind_none)
        .expect("empty-register router should build")
}

fn bypass(ui: Router) -> Router {
    t1scout::with_outer_layers(t1scout::unrouted(ui), ClientIpSource::ConnectInfo)
}

async fn set_switch(env: &TestEnv, switch: Switch, enabled: bool) {
    env.state()
        .legacy_flags()
        .set(switch, enabled, actor(), AT)
        .await
        .expect("flag set should succeed");
}

async fn enable_v1_entries_read(env: &TestEnv) {
    set_switch(env, Switch::Group(Group::V1), true).await;
    set_switch(env, Switch::Flag(Flag::V1EntriesRead), true).await;
}

async fn capture(response: Response) -> Captured {
    let status = response.status();
    let headers = response.headers().clone();
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body should read")
        .to_bytes()
        .to_vec();
    Captured {
        status,
        headers,
        body,
    }
}

async fn send(app: Router, request: Request<Body>) -> Captured {
    capture(app.oneshot(request).await.expect("router should respond")).await
}

fn request(method: Method, uri: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .body(Body::empty())
        .expect("request should build")
}

fn assert_side_invariants(captured: &Captured) {
    assert_eq!(
        captured.headers.get_all(&REQUEST_ID).iter().count(),
        1,
        "exactly one x-request-id"
    );
    assert_eq!(
        captured
            .headers
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .and_then(|value| value.to_str().ok()),
        Some("nosniff")
    );
    assert_eq!(
        captured
            .headers
            .get_all(header::X_CONTENT_TYPE_OPTIONS)
            .iter()
            .count(),
        1,
        "exactly one nosniff"
    );
    assert!(
        !captured.headers.contains_key(header::ALLOW),
        "Allow header must be absent"
    );
}

fn headers_without_request_id(headers: &HeaderMap) -> HeaderMap {
    let mut headers = headers.clone();
    headers.remove(&REQUEST_ID);
    headers
}

fn headers_in_order_without_request_id(headers: &HeaderMap) -> Vec<(HeaderName, HeaderValue)> {
    headers
        .iter()
        .filter(|(name, _)| *name != REQUEST_ID)
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

fn assert_same(left: &Captured, right: &Captured) {
    assert_side_invariants(left);
    assert_side_invariants(right);
    assert_eq!(left.status, right.status);
    assert_eq!(left.body, right.body);
    assert_eq!(
        headers_without_request_id(&left.headers),
        headers_without_request_id(&right.headers)
    );
    assert_eq!(
        headers_in_order_without_request_id(&left.headers),
        headers_in_order_without_request_id(&right.headers)
    );
}

async fn assert_matches_unknown(app: Router, reference: Router, method: Method, uri: &str) {
    let left = send(app, request(method.clone(), uri)).await;
    let right = send(reference, request(method, uri)).await;
    assert_same(&left, &right);
}

fn filled_catalogue_path(path: &str) -> String {
    path.replace("{spec}", "sample")
        .replace("{token}", "sample")
}

fn catalogue_probe_paths() -> Vec<String> {
    let mut paths = Vec::new();
    for flag in Flag::ALL {
        for route in flag.info().routes {
            let filled = filled_catalogue_path(route.path);
            if !paths.iter().any(|existing| existing == &filled) {
                paths.push(filled);
            }
        }
    }
    paths
}

async fn probe_against_bypass(app: Router, ui: Router) {
    let reference = bypass(ui);
    for path in catalogue_probe_paths() {
        for method in &PROBE_METHODS {
            assert_matches_unknown(app.clone(), reference.clone(), method.clone(), &path).await;
        }
    }
}

#[tokio::test]
async fn try_router_builds_with_production_routes() {
    let env = TestEnv::new().await;
    let _app = t1scout::try_router(env.state(), ClientIpSource::ConnectInfo)
        .expect("production router should build");
}

#[tokio::test]
async fn duplicate_legacy_bind_fails_router_build() {
    let env = TestEnv::new().await;
    match t1scout::try_router_with(
        env.state(),
        no_ui(),
        ClientIpSource::ConnectInfo,
        |routes| {
            routes
                .handle(route::V1_ENTRIES_GET, stub_ok)?
                .handle(route::V1_ENTRIES_GET, stub_ok)
        },
    ) {
        Ok(_) => panic!("duplicate bind should fail router build"),
        Err(err) => assert!(
            matches!(err, LegacyRouteError::Duplicate { .. }),
            "expected Duplicate, got {err:?}"
        ),
    }
}

#[test]
fn native_routes_have_no_legacy_paths() {
    let document = t1scout::openapi::document();
    for path in document.paths.paths.keys() {
        assert!(
            !path.starts_with("/api/v1"),
            "native OpenAPI path {path} starts with /api/v1"
        );
        assert!(
            !path.starts_with("/api/v2"),
            "native OpenAPI path {path} starts with /api/v2"
        );
        assert_ne!(path, "/pebble", "native OpenAPI must not list /pebble");
    }
}

async fn default_state_against_empty_register(ui: Router) {
    let env = TestEnv::new().await;
    let app = gated(&env, ui.clone());
    let reference = empty_register(&env, ui);
    let probes = [
        (Method::GET, "/api/v1/entries"),
        (Method::GET, "/api/v1/entries.json"),
        (Method::GET, "/api/v1/entries/sample"),
        (Method::POST, "/api/v1/entries"),
        (Method::GET, "/api/v2/authorization/request/sample"),
        (Method::GET, "/pebble"),
    ];
    for (method, path) in probes {
        assert_matches_unknown(app.clone(), reference.clone(), method, path).await;
    }
}

#[tokio::test]
async fn default_state_matches_unknown_routes() {
    default_state_against_empty_register(no_ui()).await;
    default_state_against_empty_register(ui_fixture()).await;
}

#[tokio::test]
async fn served_only_with_group_and_flag_off_off() {
    let env = TestEnv::new().await;
    let app = gated(&env, no_ui());
    let reference = empty_register(&env, no_ui());
    assert_matches_unknown(app, reference, Method::GET, "/api/v1/entries.json").await;
}

#[tokio::test]
async fn served_only_with_group_and_flag_off_on() {
    let env = TestEnv::new().await;
    set_switch(&env, Switch::Flag(Flag::V1EntriesRead), true).await;
    let app = gated(&env, no_ui());
    let reference = empty_register(&env, no_ui());
    assert_matches_unknown(app, reference, Method::GET, "/api/v1/entries.json").await;
}

#[tokio::test]
async fn served_only_with_group_and_flag_on_off() {
    let env = TestEnv::new().await;
    set_switch(&env, Switch::Group(Group::V1), true).await;
    let app = gated(&env, no_ui());
    let reference = empty_register(&env, no_ui());
    assert_matches_unknown(app, reference, Method::GET, "/api/v1/entries.json").await;
}

#[tokio::test]
async fn served_only_with_group_and_flag_on_on() {
    let env = TestEnv::new().await;
    enable_v1_entries_read(&env).await;
    let app = gated(&env, no_ui());
    let reference = empty_register(&env, no_ui());
    let served = send(app, request(Method::GET, "/api/v1/entries.json")).await;
    let unknown = send(reference, request(Method::GET, "/api/v1/entries.json")).await;
    assert_eq!(served.status, StatusCode::OK);
    assert_eq!(served.body, STUB_BODY.as_bytes());
    assert_ne!(served.status, unknown.status);
}

#[tokio::test]
async fn group_toggle_restores_endpoint() {
    let env = TestEnv::new().await;
    enable_v1_entries_read(&env).await;
    let app = gated(&env, no_ui());
    let reference = empty_register(&env, no_ui());

    let on = send(app.clone(), request(Method::GET, "/api/v1/entries.json")).await;
    assert_eq!(on.status, StatusCode::OK);
    assert_eq!(on.body, STUB_BODY.as_bytes());

    set_switch(&env, Switch::Group(Group::V1), false).await;
    assert!(
        env.state()
            .legacy_flags()
            .is_enabled(Switch::Flag(Flag::V1EntriesRead))
    );
    assert_matches_unknown(
        app.clone(),
        reference.clone(),
        Method::GET,
        "/api/v1/entries.json",
    )
    .await;

    set_switch(&env, Switch::Group(Group::V1), true).await;
    assert!(
        env.state()
            .legacy_flags()
            .is_enabled(Switch::Flag(Flag::V1EntriesRead))
    );
    let restored = send(app, request(Method::GET, "/api/v1/entries.json")).await;
    assert_eq!(restored.status, StatusCode::OK);
    assert_eq!(restored.body, STUB_BODY.as_bytes());
}

#[tokio::test]
async fn same_path_read_and_write_flags_are_independent() {
    let env = TestEnv::new().await;
    set_switch(&env, Switch::Group(Group::V1), true).await;
    set_switch(&env, Switch::Flag(Flag::V1EntriesRead), true).await;
    let app = gated(&env, no_ui());
    let reference = empty_register(&env, no_ui());

    let get = send(app.clone(), request(Method::GET, "/api/v1/entries")).await;
    assert_eq!(get.status, StatusCode::OK);
    assert_eq!(get.body, STUB_BODY.as_bytes());
    assert_matches_unknown(
        app.clone(),
        reference.clone(),
        Method::POST,
        "/api/v1/entries",
    )
    .await;

    set_switch(&env, Switch::Flag(Flag::V1EntriesRead), false).await;
    set_switch(&env, Switch::Flag(Flag::V1EntriesWrite), true).await;
    assert_matches_unknown(
        app.clone(),
        reference.clone(),
        Method::GET,
        "/api/v1/entries",
    )
    .await;
    let post = send(app, request(Method::POST, "/api/v1/entries")).await;
    assert_eq!(post.status, StatusCode::OK);
    assert_eq!(post.body, STUB_BODY.as_bytes());
}

async fn disabled_method_matches_unknown(method: Method) {
    let env = TestEnv::new().await;
    let app = gated(&env, no_ui());
    let reference = empty_register(&env, no_ui());
    let left = send(app, request(method.clone(), "/api/v1/entries.json")).await;
    let right = send(reference, request(method, "/api/v1/entries.json")).await;
    assert_same(&left, &right);
}

#[tokio::test]
async fn disabled_get_matches_unknown_route() {
    disabled_method_matches_unknown(Method::GET).await;
}

#[tokio::test]
async fn disabled_head_matches_unknown_route() {
    disabled_method_matches_unknown(Method::HEAD).await;
}

#[tokio::test]
async fn disabled_post_matches_unknown_route() {
    disabled_method_matches_unknown(Method::POST).await;
}

#[tokio::test]
async fn disabled_put_matches_unknown_route() {
    let env = TestEnv::new().await;
    let app = gated(&env, no_ui());
    let reference = empty_register(&env, no_ui());
    let left = send(app, request(Method::PUT, "/api/v1/entries.json")).await;
    let right = send(reference, request(Method::PUT, "/api/v1/entries.json")).await;
    assert!(!left.headers.contains_key(header::ALLOW));
    assert!(!right.headers.contains_key(header::ALLOW));
    assert_same(&left, &right);
}

#[tokio::test]
async fn disabled_patch_matches_unknown_route() {
    let env = TestEnv::new().await;
    let app = gated(&env, no_ui());
    let reference = empty_register(&env, no_ui());
    let left = send(app, request(Method::PATCH, "/api/v1/entries.json")).await;
    let right = send(reference, request(Method::PATCH, "/api/v1/entries.json")).await;
    assert!(!left.headers.contains_key(header::ALLOW));
    assert!(!right.headers.contains_key(header::ALLOW));
    assert_same(&left, &right);
}

#[tokio::test]
async fn disabled_delete_matches_unknown_route() {
    let env = TestEnv::new().await;
    let app = gated(&env, no_ui());
    let reference = empty_register(&env, no_ui());
    let left = send(app, request(Method::DELETE, "/api/v1/entries.json")).await;
    let right = send(reference, request(Method::DELETE, "/api/v1/entries.json")).await;
    assert!(!left.headers.contains_key(header::ALLOW));
    assert!(!right.headers.contains_key(header::ALLOW));
    assert_same(&left, &right);
}

#[tokio::test]
async fn disabled_options_matches_unknown_route() {
    disabled_method_matches_unknown(Method::OPTIONS).await;
}

#[tokio::test]
async fn disabled_options_preflight_matches_unknown_route() {
    let env = TestEnv::new().await;
    let app = gated(&env, no_ui());
    let reference = empty_register(&env, no_ui());
    let build = || {
        Request::builder()
            .method(Method::OPTIONS)
            .uri("/api/v1/entries.json")
            .header(header::ORIGIN, "https://compat.example")
            .header(header::ACCESS_CONTROL_REQUEST_METHOD, "GET")
            .body(Body::empty())
            .expect("request should build")
    };
    let left = send(app, build()).await;
    let right = send(reference, build()).await;
    assert_eq!(left.status, StatusCode::OK);
    assert_eq!(right.status, StatusCode::OK);
    assert_same(&left, &right);
}

#[tokio::test]
async fn disabled_get_with_origin_matches_unknown_route() {
    let env = TestEnv::new().await;
    let app = gated(&env, no_ui());
    let reference = empty_register(&env, no_ui());
    let build = || {
        Request::builder()
            .method(Method::GET)
            .uri("/api/v1/entries.json")
            .header(header::ORIGIN, "https://compat.example")
            .body(Body::empty())
            .expect("request should build")
    };
    let left = send(app, build()).await;
    let right = send(reference, build()).await;
    assert_eq!(
        left.headers
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .and_then(|value| value.to_str().ok()),
        Some("*")
    );
    assert_same(&left, &right);
}

#[tokio::test]
async fn disabled_trailing_slash_matches_unknown_route() {
    let env = TestEnv::new().await;
    let app = gated(&env, no_ui());
    let reference = empty_register(&env, no_ui());
    assert_matches_unknown(app, reference, Method::GET, "/api/v1/entries.json/").await;
}

#[tokio::test]
async fn disabled_uppercase_path_matches_unknown_route() {
    let env = TestEnv::new().await;
    let app = gated(&env, no_ui());
    let reference = empty_register(&env, no_ui());
    assert_matches_unknown(app, reference, Method::GET, "/API/V1/entries.json").await;
}

#[tokio::test]
async fn disabled_pebble_head_matches_unknown_route_with_ui() {
    let env = TestEnv::new().await;
    let ui = ui_fixture();
    let app = gated(&env, ui.clone());
    let reference = empty_register(&env, ui);
    assert_matches_unknown(app, reference, Method::HEAD, "/pebble").await;
}

#[tokio::test]
async fn disabled_pebble_post_matches_unknown_route_with_ui() {
    let env = TestEnv::new().await;
    let ui = ui_fixture();
    let app = gated(&env, ui.clone());
    let reference = empty_register(&env, ui);
    assert_matches_unknown(app, reference, Method::POST, "/pebble").await;
}

#[tokio::test]
async fn enabled_route_wrong_method_matches_unknown_route() {
    let env = TestEnv::new().await;
    enable_v1_entries_read(&env).await;
    let app = gated(&env, no_ui());
    let reference = empty_register(&env, no_ui());
    for method in [Method::PUT, Method::POST] {
        let left = send(app.clone(), request(method.clone(), "/api/v1/entries.json")).await;
        let right = send(reference.clone(), request(method, "/api/v1/entries.json")).await;
        assert_ne!(left.status, StatusCode::METHOD_NOT_ALLOWED);
        assert_ne!(right.status, StatusCode::METHOD_NOT_ALLOWED);
        assert!(!left.headers.contains_key(header::ALLOW));
        assert!(!right.headers.contains_key(header::ALLOW));
        assert_same(&left, &right);
    }
}

#[tokio::test]
async fn enabled_get_route_answers_head() {
    let env = TestEnv::new().await;
    enable_v1_entries_read(&env).await;
    let app = gated(&env, no_ui());
    let response = send(app, request(Method::HEAD, "/api/v1/entries.json")).await;
    assert_eq!(response.status, StatusCode::OK);
    assert!(response.body.is_empty());
}

#[tokio::test]
async fn disabled_route_runs_no_extractor() {
    let env = TestEnv::new().await;
    let app = t1scout::try_router_with(
        env.state(),
        no_ui(),
        ClientIpSource::ConnectInfo,
        bind_extracting_post,
    )
    .expect("extracting stub router should build");
    let reference = empty_register(&env, no_ui());

    let gzip = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/entries")
        .header(header::CONTENT_ENCODING, "gzip")
        .body(Body::from("not-a-gzip-stream"))
        .expect("request should build");
    let gzip_ref = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/entries")
        .header(header::CONTENT_ENCODING, "gzip")
        .body(Body::from("not-a-gzip-stream"))
        .expect("request should build");
    let disabled_gzip = send(app.clone(), gzip).await;
    let unknown_gzip = send(reference.clone(), gzip_ref).await;
    assert_eq!(disabled_gzip.status, StatusCode::NOT_FOUND);
    assert_same(&disabled_gzip, &unknown_gzip);

    let disabled_plain = send(app.clone(), request(Method::POST, "/api/v1/entries")).await;
    let unknown_plain = send(reference, request(Method::POST, "/api/v1/entries")).await;
    assert_eq!(disabled_plain.status, StatusCode::NOT_FOUND);
    assert_same(&disabled_plain, &unknown_plain);

    set_switch(&env, Switch::Group(Group::V1), true).await;
    set_switch(&env, Switch::Flag(Flag::V1EntriesWrite), true).await;
    let enabled = send(app, request(Method::POST, "/api/v1/entries")).await;
    assert_eq!(enabled.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn disabled_oversize_body_matches_unknown_route() {
    let env = TestEnv::new().await;
    let app = gated(&env, no_ui());
    let over = MAX_BODY_BYTES + 1;
    let build = |uri: &'static str| {
        Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::CONTENT_LENGTH, over)
            .body(Body::empty())
            .expect("request should build")
    };
    let left = send(app, build("/api/v1/entries")).await;
    let right = send(bypass(no_ui()), build("/api/v1/no-such-legacy")).await;
    assert_eq!(left.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(right.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_same(&left, &right);
}

#[tokio::test]
async fn flag_change_takes_effect_on_the_next_request() {
    let env = TestEnv::new().await;
    let app = gated(&env, no_ui());
    let reference = empty_register(&env, no_ui());
    assert_matches_unknown(
        app.clone(),
        reference.clone(),
        Method::GET,
        "/api/v1/entries.json",
    )
    .await;

    enable_v1_entries_read(&env).await;
    let served = send(app.clone(), request(Method::GET, "/api/v1/entries.json")).await;
    assert_eq!(served.status, StatusCode::OK);
    assert_eq!(served.body, STUB_BODY.as_bytes());

    set_switch(&env, Switch::Group(Group::V1), false).await;
    assert_matches_unknown(app, reference, Method::GET, "/api/v1/entries.json").await;
}

#[tokio::test]
async fn catalogue_paths_with_all_flags_off_match_unknown_routes() {
    let env = TestEnv::new().await;
    let app = t1scout::try_router(env.state(), ClientIpSource::ConnectInfo)
        .expect("production router should build");
    probe_against_bypass(app, no_ui()).await;

    let env = TestEnv::new().await;
    let ui = ui_fixture();
    let app = t1scout::try_router_with_ui(env.state(), ui.clone(), ClientIpSource::ConnectInfo)
        .expect("production UI router should build");
    probe_against_bypass(app, ui).await;
}

#[tokio::test]
async fn known_legacy_paths_are_unknown_with_all_flags_off() {
    let env = TestEnv::new().await;
    let ui = ui_fixture();
    let app = t1scout::try_router_with_ui(env.state(), ui.clone(), ClientIpSource::ConnectInfo)
        .expect("production UI router should build");
    let reference = bypass(ui);
    for path in KNOWN_LEGACY_PATHS {
        for method in &PROBE_METHODS {
            assert_matches_unknown(app.clone(), reference.clone(), method.clone(), path).await;
        }
    }
}

const MATCHED_PATH: HeaderName = HeaderName::from_static("x-matched-path");

async fn report_matched_path(
    matched: Option<MatchedPath>,
) -> (StatusCode, [(HeaderName, HeaderValue); 1]) {
    let value = if matched.is_some() {
        HeaderValue::from_static("present")
    } else {
        HeaderValue::from_static("absent")
    };
    (StatusCode::NOT_FOUND, [(MATCHED_PATH, value)])
}

fn matched_path_ui() -> Router {
    Router::new().fallback(report_matched_path)
}

#[tokio::test]
async fn disabled_forward_strips_matched_path() {
    let env = TestEnv::new().await;
    let ui = matched_path_ui();
    let app = gated(&env, ui.clone());
    let reference = empty_register(&env, ui);
    let disabled = send(app, request(Method::GET, "/pebble")).await;
    let unknown = send(reference, request(Method::GET, "/pebble")).await;
    assert_eq!(
        disabled
            .headers
            .get(&MATCHED_PATH)
            .and_then(|value| value.to_str().ok()),
        Some("absent")
    );
    assert_eq!(
        unknown
            .headers
            .get(&MATCHED_PATH)
            .and_then(|value| value.to_str().ok()),
        Some("absent")
    );
    assert_same(&disabled, &unknown);
}

fn response_without_date_and_request_id(raw: &[u8]) -> Vec<u8> {
    let Some(header_end) = raw.windows(4).position(|window| window == b"\r\n\r\n") else {
        return raw.to_vec();
    };
    let (headers, rest) = raw.split_at(header_end);
    let mut out = Vec::new();
    for line in headers.split(|byte| *byte == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let mut lower = line.to_vec();
        lower.make_ascii_lowercase();
        if lower.starts_with(b"date:") || lower.starts_with(b"x-request-id:") {
            continue;
        }
        if !out.is_empty() {
            out.extend_from_slice(b"\r\n");
        }
        out.extend_from_slice(line);
    }
    out.extend_from_slice(b"\r\n\r\n");
    out.extend_from_slice(rest.get(4..).unwrap_or_default());
    out
}

async fn serve_raw(app: Router, method: &str, path: &str) -> Vec<u8> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("should bind ephemeral port");
    let addr = listener.local_addr().expect("should have local addr");
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let server = tokio::spawn(async move {
        t1scout::serve(listener, app, async {
            let _ = shutdown_rx.await;
        })
        .await
    });

    let mut stream = TcpStream::connect(addr)
        .await
        .expect("should connect to server");
    let request =
        format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    stream
        .write_all(request.as_bytes())
        .await
        .expect("should write HTTP request");
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .await
        .expect("should read HTTP response");

    shutdown_tx.send(()).expect("shutdown");
    server.await.expect("join").expect("serve");
    response
}

#[tokio::test]
async fn disabled_matches_unknown_on_the_wire() {
    let env = TestEnv::new().await;
    let ui = ui_fixture();
    let app = gated(&env, ui.clone());
    let reference = bypass(ui);
    for method in ["HEAD", "GET"] {
        for path in ["/api/v1/entries.json", "/pebble"] {
            let disabled = serve_raw(app.clone(), method, path).await;
            let unknown = serve_raw(reference.clone(), method, path).await;
            assert_eq!(
                response_without_date_and_request_id(&disabled),
                response_without_date_and_request_id(&unknown),
                "{method} {path}"
            );
        }
    }
}
