//! Request logs record the route template and request id, never query strings, path tokens or credentials.
#![allow(clippy::expect_used, reason = "a failed expectation fails the test")]

mod common;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderValue, Request, Response, header};
use axum::routing::get;
use tower::ServiceExt;

use t1scout_core::test_db::capture_logs;

use crate::common::TestEnv;

async fn logged_response(app: Router, request: Request<Body>) -> (String, Response<Body>) {
    let (capture, _guard) = capture_logs();
    let response = app.oneshot(request).await.expect("response");
    (capture.text(), response)
}

async fn logged(app: Router, request: Request<Body>) -> String {
    logged_response(app, request).await.0
}

fn get_uri(uri: &str) -> Request<Body> {
    Request::builder()
        .uri(uri)
        .body(Body::empty())
        .expect("request")
}

/// A UI fallback with one route that logs from inside the handler.
fn logging_ui() -> Router {
    Router::new().route(
        "/log",
        get(|| async {
            tracing::info!("inside handler");
            "ok"
        }),
    )
}

#[tokio::test]
async fn secret_and_token_query_values_are_not_logged() {
    let env = TestEnv::new().await;
    let text = logged(
        env.router(),
        get_uri("/healthz?secret=test-secret-value&token=test-token-value"),
    )
    .await;
    assert!(text.contains("path=/healthz"), "{text}");
    for leaked in ["test-secret-value", "test-token-value", "secret=", "token="] {
        assert!(!text.contains(leaked), "{leaked:?} logged: {text}");
    }
}

#[tokio::test]
async fn authorization_request_token_in_path_is_not_logged() {
    let env = TestEnv::new().await;
    let text = logged(
        env.router(),
        get_uri("/api/v2/authorization/request/test-token-value"),
    )
    .await;
    assert!(text.contains("path=/api/{*rest}"), "{text}");
    assert!(!text.contains("test-token-value"), "{text}");
}

#[tokio::test]
async fn api_secret_and_bearer_header_values_are_not_logged() {
    let env = TestEnv::new().await;
    let request = Request::builder()
        .uri("/healthz")
        .header("api-secret", "test-api-secret-hash")
        .header(header::AUTHORIZATION, "Bearer test-bearer-token")
        .body(Body::empty())
        .expect("request");
    let text = logged(env.router(), request).await;
    assert!(text.contains("path=/healthz"), "{text}");
    assert!(!text.contains("test-api-secret-hash"), "{text}");
    assert!(!text.contains("test-bearer-token"), "{text}");
}

#[tokio::test]
async fn matched_route_template_is_logged() {
    let env = TestEnv::new().await;
    let text = logged(env.router(), get_uri("/healthz")).await;
    assert!(text.contains("method=GET"), "{text}");
    assert!(text.contains("path=/healthz"), "{text}");
}

#[tokio::test]
async fn unknown_ui_path_is_logged_as_unmatched() {
    let env = TestEnv::new().await;
    let text = logged(
        env.router_with_ui(Router::new()),
        get_uri("/settings/test-path-value"),
    )
    .await;
    assert!(text.contains("path=<unmatched>"), "{text}");
    assert!(!text.contains("test-path-value"), "{text}");
}

#[tokio::test]
async fn unknown_api_path_is_logged_as_the_api_catch_all() {
    let env = TestEnv::new().await;
    let text = logged(env.router(), get_uri("/api/v1/test-path-value")).await;
    assert!(text.contains("path=/api/{*rest}"), "{text}");
    assert!(!text.contains("test-path-value"), "{text}");
}

#[tokio::test]
async fn suffixed_api_path_logs_matched_template() {
    let env = TestEnv::new().await;
    let text = logged(
        env.router(),
        get_uri("/api/v1/test-path-value.json?token=test-token-value"),
    )
    .await;
    assert!(text.contains("path=/api/{*rest}"), "{text}");
    assert!(!text.contains("<unmatched>"), "{text}");
    for leaked in ["test-path-value", ".json", "test-token-value"] {
        assert!(!text.contains(leaked), "{leaked:?} logged: {text}");
    }
}

#[tokio::test]
async fn handler_log_lines_carry_the_response_request_id() {
    let env = TestEnv::new().await;
    let (text, response) = logged_response(env.router_with_ui(logging_ui()), get_uri("/log")).await;
    let id = response
        .headers()
        .get("x-request-id")
        .and_then(|value| value.to_str().ok())
        .expect("x-request-id response header");
    let line = text
        .lines()
        .find(|line| line.contains("inside handler"))
        .expect("handler log line");
    assert!(line.contains(&format!("request_id={id}")), "{line}");
}

#[tokio::test]
async fn oversized_client_request_id_is_not_logged() {
    let env = TestEnv::new().await;
    let oversized = "r".repeat(65);
    let mut request = get_uri("/log");
    request.headers_mut().insert(
        "x-request-id",
        HeaderValue::from_str(&oversized).expect("header"),
    );
    let text = logged(env.router_with_ui(logging_ui()), request).await;
    let line = text
        .lines()
        .find(|line| line.contains("inside handler"))
        .expect("handler log line");
    assert!(line.contains("request_id=-"), "{line}");
    assert!(!text.contains(&oversized), "{text}");
}

fn emit_probe() {
    tracing::debug!("capture probe");
}

/// A sibling thread with no subscriber must not cache this callsite as never, or capture sees nothing.
#[test]
fn capture_sees_events_whose_callsite_was_first_hit_on_another_thread() {
    let (capture, guard) = capture_logs();
    std::thread::spawn(emit_probe).join().expect("probe thread");
    emit_probe();
    drop(guard);
    assert!(
        capture.text().contains("capture probe"),
        "{}",
        capture.text()
    );
}
