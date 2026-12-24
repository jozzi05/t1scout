//! One-time warn when a local peer sends X-Forwarded-For and no trusted list is set.
#![allow(clippy::expect_used, reason = "a failed expectation fails the test")]

mod common;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::Request;
use tower::ServiceExt;

use crate::common::{TestEnv, capture_logs, captured};

async fn send_xff(env: &TestEnv, peer: std::net::SocketAddr) {
    let mut request = Request::builder()
        .uri("/healthz")
        .header("x-forwarded-for", "198.51.100.1")
        .body(Body::empty())
        .expect("request");
    request.extensions_mut().insert(ConnectInfo(peer));
    env.router().oneshot(request).await.expect("response");
}

#[tokio::test]
async fn local_peer_warns_once_public_peer_never_warns() {
    let (capture, _guard) = capture_logs(tracing::Level::WARN);
    let env = TestEnv::new().await;
    send_xff(&env, std::net::SocketAddr::from(([203, 0, 113, 10], 40000))).await;
    send_xff(&env, std::net::SocketAddr::from(([203, 0, 113, 10], 40001))).await;
    let public_logs = captured(&capture);
    assert!(
        !public_logs.contains("T1SCOUT_TRUSTED_PROXIES"),
        "{public_logs}"
    );

    let private = std::net::SocketAddr::from(([172, 17, 0, 1], 40000));
    send_xff(&env, private).await;
    send_xff(&env, private).await;
    let logged = captured(&capture);
    let warns: Vec<_> = logged
        .lines()
        .filter(|line| line.contains("WARN") && line.contains("T1SCOUT_TRUSTED_PROXIES"))
        .collect();
    assert_eq!(warns.len(), 1, "{logged}");
    let warn = warns.first().copied().expect("warn");
    assert!(warn.contains("172.17.0.1"), "{warn}");
    assert!(
        warn.contains("if 172.17.0.1 is your reverse proxy"),
        "{warn}"
    );
    assert!(!warn.contains("198.51.100.1"), "{warn}");
}
