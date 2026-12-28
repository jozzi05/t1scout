//! Client IP: the TCP peer by default; a proxy header only when configured, falling back to the peer.
#![allow(clippy::expect_used, reason = "a failed expectation fails the test")]

mod common;

use std::net::SocketAddr;

use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, Extension};
use axum::http::{Request, StatusCode};
use axum::routing::get;
use http_body_util::BodyExt;
use tower::ServiceExt;

use t1scout::ClientIpSource;
use t1scout::client_ip::ResolvedClientIp;

use t1scout_core::test_db::capture_logs;

use crate::common::TestEnv;

const PEER: ([u8; 4], u16) = ([203, 0, 113, 10], 40000);

/// A UI fallback that answers with the resolved client IP.
fn echo_ip() -> Router {
    Router::new().route(
        "/ip",
        get(|Extension(ResolvedClientIp(ip)): Extension<ResolvedClientIp>| async move {
            ip.to_string()
        }),
    )
}

fn request(uri: &str, peer: SocketAddr, forwarded_for: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder().uri(uri);
    if let Some(value) = forwarded_for {
        builder = builder.header("x-forwarded-for", value);
    }
    let mut request = builder.body(Body::empty()).expect("request");
    request.extensions_mut().insert(ConnectInfo(peer));
    request
}

async fn resolved(source: ClientIpSource, forwarded_for: Option<&str>) -> (StatusCode, String) {
    let env = TestEnv::new().await;
    let app =
        t1scout::try_router_with_ui(env.state(), echo_ip(), source).expect("router should build");
    let response = app
        .oneshot(request("/ip", PEER.into(), forwarded_for))
        .await
        .expect("response");
    let status = response.status();
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    (status, String::from_utf8(body.to_vec()).expect("utf-8"))
}

#[tokio::test]
async fn default_source_ignores_spoofed_x_forwarded_for() {
    let (status, ip) = resolved(ClientIpSource::ConnectInfo, Some("198.51.100.1")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ip, "203.0.113.10");
}

#[tokio::test]
async fn rightmost_x_forwarded_for_uses_the_rightmost_address() {
    let (status, ip) = resolved(
        ClientIpSource::RightmostXForwardedFor,
        Some("198.51.100.1, 198.51.100.7"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ip, "198.51.100.7");
}

#[tokio::test]
async fn rightmost_x_forwarded_for_without_header_serves_healthz_and_logs_the_peer() {
    let env = TestEnv::new().await;
    let (capture, guard) = capture_logs();
    let app = t1scout::try_router(env.state(), ClientIpSource::RightmostXForwardedFor)
        .expect("router should build");
    let response = app
        .oneshot(request("/healthz", PEER.into(), None))
        .await
        .expect("response");
    drop(guard);
    assert_eq!(response.status(), StatusCode::OK);
    let text = capture.text();
    assert!(text.contains("client_ip=203.0.113.10"), "{text}");
}

#[tokio::test]
async fn malformed_x_forwarded_for_falls_back_to_the_peer_without_echoing_it() {
    let (status, body) = resolved(
        ClientIpSource::RightmostXForwardedFor,
        Some("test-not-an-address"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "203.0.113.10");
    assert!(!body.contains("test-not-an-address"));
}

#[tokio::test]
async fn ipv4_mapped_peer_is_logged_in_canonical_form() {
    let env = TestEnv::new().await;
    let peer: SocketAddr = "[::ffff:203.0.113.10]:40000".parse().expect("peer");
    let (capture, guard) = capture_logs();
    let response = env
        .router()
        .oneshot(request("/healthz", peer, None))
        .await
        .expect("response");
    drop(guard);
    assert_eq!(response.status(), StatusCode::OK);
    let text = capture.text();
    assert!(text.contains("client_ip=203.0.113.10"), "{text}");
    assert!(!text.contains("::ffff:"), "{text}");
}
