//! Router-wide `X-Content-Type-Options: nosniff`: every response carries the header once, including
//! `/healthz`, `/api` 404s, method-not-allowed, unknown paths without the UI, and a UI response.
#![allow(
    clippy::expect_used,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

mod common;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use rust_embed::RustEmbed;
use tower::ServiceExt;

use crate::common::{TestEnv, with_connect_info};

#[derive(RustEmbed)]
#[folder = "tests/fixtures/ui"]
struct Fixture;

async fn send(app: Router, method: Method, uri: &str) -> Response {
    app.oneshot(with_connect_info(
        Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .expect("request should build"),
    ))
    .await
    .expect("router should respond")
}

fn assert_one_nosniff(response: &Response) {
    assert_eq!(
        response
            .headers()
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .and_then(|value| value.to_str().ok()),
        Some("nosniff")
    );
    assert_eq!(
        response
            .headers()
            .get_all(header::X_CONTENT_TYPE_OPTIONS)
            .iter()
            .count(),
        1
    );
}

#[tokio::test]
async fn healthz_carries_one_nosniff() {
    let env = TestEnv::new().await;
    let response = send(env.router(), Method::GET, "/healthz").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_one_nosniff(&response);
}

#[tokio::test]
async fn unknown_api_path_carries_one_nosniff() {
    let env = TestEnv::new().await;
    let response = send(env.router(), Method::GET, "/api/nope").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_one_nosniff(&response);
}

#[tokio::test]
async fn post_healthz_carries_one_nosniff() {
    let env = TestEnv::new().await;
    let response = send(env.router(), Method::POST, "/healthz").await;
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_one_nosniff(&response);
}

#[tokio::test]
async fn unknown_path_without_ui_carries_one_nosniff() {
    let env = TestEnv::new().await;
    // An empty UI router: `router()` serves the embedded UI here when built with `embed-ui`.
    let response = send(env.router_with_ui(Router::new()), Method::GET, "/nope").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_one_nosniff(&response);
}

fn assert_no_ui_headers(response: &Response) {
    for name in [
        header::CONTENT_SECURITY_POLICY,
        header::REFERRER_POLICY,
        header::X_FRAME_OPTIONS,
    ] {
        assert!(
            response.headers().get(&name).is_none(),
            "unexpected UI-only header {name}"
        );
    }
}

#[tokio::test]
async fn ui_response_carries_one_nosniff() {
    let env = TestEnv::new().await;
    let app = env.router_with_ui(t1scout::ui::router::<Fixture>());
    let response = send(app, Method::GET, "/").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_one_nosniff(&response);
}

#[tokio::test]
async fn server_responses_carry_no_ui_only_headers() {
    let env = TestEnv::new().await;
    let cases = [
        (env.router(), Method::GET, "/healthz", StatusCode::OK),
        (
            env.router(),
            Method::POST,
            "/healthz",
            StatusCode::METHOD_NOT_ALLOWED,
        ),
        (
            env.router(),
            Method::GET,
            "/api/v1/nope",
            StatusCode::NOT_FOUND,
        ),
        (
            env.router(),
            Method::POST,
            "/api/v1/nope",
            StatusCode::NOT_FOUND,
        ),
        (
            env.router_with_ui(Router::new()),
            Method::GET,
            "/nope",
            StatusCode::NOT_FOUND,
        ),
    ];

    for (app, method, path, expected_status) in cases {
        let response = send(app, method.clone(), path).await;
        assert_eq!(response.status(), expected_status, "{method} {path}");
        assert_one_nosniff(&response);
        assert_no_ui_headers(&response);
    }
}

#[tokio::test]
async fn nosniff_layer_overrides_handler_header() {
    let env = TestEnv::new().await;
    let ui = Router::new().route(
        "/custom",
        get(|| async { ([(header::X_CONTENT_TYPE_OPTIONS, "bogus")], "ok") }),
    );
    let response = send(env.router_with_ui(ui), Method::GET, "/custom").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_one_nosniff(&response);
}
