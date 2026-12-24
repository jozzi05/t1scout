//! Missing ConnectInfo fails closed. Isolated so the once-per-process error log starts clear.
#![allow(clippy::expect_used, reason = "a failed expectation fails the test")]

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt;

use crate::common::{TestEnv, capture_logs, captured};

#[tokio::test]
async fn missing_connect_info_returns_500_and_logs_once() {
    let (capture, _guard) = capture_logs(tracing::Level::ERROR);
    let env = TestEnv::new().await;
    for _ in 0..2 {
        let response = env
            .router()
            .oneshot(
                Request::builder()
                    .uri("/healthz")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }
    let logged = captured(&capture);
    assert_eq!(
        logged
            .lines()
            .filter(|line| line.contains("ERROR") && line.contains("missing ConnectInfo"))
            .count(),
        1,
        "{logged}"
    );
}
