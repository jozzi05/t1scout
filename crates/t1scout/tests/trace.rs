//! Request tracing records the matched path and never query strings or path tokens.
#![allow(clippy::expect_used, reason = "a failed expectation fails the test")]

mod common;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use axum::middleware::{from_fn, from_fn_with_state};
use tower::ServiceExt;

use t1scout::TrustedProxies;
use t1scout::middleware::{resolve_client_ip, trace_request};

use crate::common::{TestEnv, capture_logs, captured, with_connect_info};

async fn logged(app: Router, method: Method, uri: &str) -> String {
    let (capture, _guard) = capture_logs(tracing::Level::DEBUG);
    app.oneshot(with_connect_info(
        Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .expect("request"),
    ))
    .await
    .expect("response");
    captured(&capture)
}

fn assert_redacted(text: &str) {
    for secret in ["test-secret-value", "test-token-value", "secret=", "token="] {
        assert!(
            !text.contains(secret),
            "trace must not contain {secret:?}: {text}"
        );
    }
}

#[tokio::test]
async fn query_path_405_and_unmatched_api_are_traced_without_credentials() {
    let env = TestEnv::new().await;
    for uri in [
        "/api/v1/entries.json?secret=test-secret-value&token=test-token-value",
        "/api/v2/authorization/request/test-token-value",
        "/api/v1/nope",
    ] {
        let text = logged(env.router(), Method::GET, uri).await;
        assert!(text.contains("/api/{*rest}"), "{text}");
        assert_redacted(&text);
    }
    let text = logged(env.router(), Method::POST, "/healthz").await;
    assert!(text.contains("/healthz"), "{text}");

    let app = Router::new()
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(from_fn(trace_request))
        .layer(from_fn_with_state(
            TrustedProxies::default(),
            resolve_client_ip,
        ));
    let text = logged(
        app.clone(),
        Method::GET,
        "/api/v2/authorization/request/test-token-value",
    )
    .await;
    assert!(text.contains("<unmatched>"), "{text}");
    assert_redacted(&text);

    let text = logged(
        app.clone(),
        Method::GET,
        "/API/v2/authorization/request/test-token-value",
    )
    .await;
    assert!(text.contains("<unmatched>"), "{text}");
    assert_redacted(&text);

    let text = logged(
        app,
        Method::GET,
        "/%61pi/v2/authorization/request/test-token-value",
    )
    .await;
    assert!(text.contains("<unmatched>"), "{text}");
    assert_redacted(&text);
}

#[tokio::test]
async fn handler_log_carries_request_id() {
    let app = Router::new()
        .route(
            "/log",
            axum::routing::get(|| async {
                tracing::info!("inside handler");
                "ok"
            }),
        )
        .layer(from_fn(trace_request))
        .layer(from_fn_with_state(
            TrustedProxies::default(),
            resolve_client_ip,
        ));
    let text = logged(app, Method::GET, "/log").await;
    let line = text
        .lines()
        .find(|line| line.contains("inside handler"))
        .expect("handler log line");
    assert!(line.contains("request_id"), "{line}");
    assert!(line.contains("/log"), "{line}");
}
