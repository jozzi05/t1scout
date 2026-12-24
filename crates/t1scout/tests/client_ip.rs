//! Client IP: ignore forwarding headers unless the peer is a configured trusted proxy.
#![allow(clippy::expect_used, reason = "a failed expectation fails the test")]

use std::net::SocketAddr;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use axum::middleware::from_fn_with_state;
use axum::routing::get;
use http_body_util::BodyExt;
use tower::ServiceExt;

use t1scout::ClientIp;
use t1scout::client_ip::TrustedProxies;
use t1scout::middleware::resolve_client_ip;

async fn resolved(trusted: TrustedProxies, peer: SocketAddr, headers: &[(&str, &str)]) -> String {
    let app = Router::new()
        .route(
            "/client-ip",
            get(|req: Request<Body>| async move {
                req.extensions()
                    .get::<ClientIp>()
                    .map(ToString::to_string)
                    .unwrap_or_default()
            }),
        )
        .layer(from_fn_with_state(trusted, resolve_client_ip));
    let mut builder = Request::builder().uri("/client-ip");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let mut request = builder.body(Body::empty()).expect("request");
    request.extensions_mut().insert(ConnectInfo(peer));
    let response = app.oneshot(request).await.expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    String::from_utf8(
        response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes()
            .to_vec(),
    )
    .expect("utf-8")
}

#[tokio::test]
async fn forwarding_headers_ignored_without_trusted_list() {
    let body = resolved(
        TrustedProxies::default(),
        SocketAddr::from(([203, 0, 113, 10], 40000)),
        &[
            ("x-forwarded-for", "198.51.100.1"),
            ("forwarded", "for=198.51.100.1"),
        ],
    )
    .await;
    assert_eq!(body, "203.0.113.10");
}

#[tokio::test]
async fn trusted_proxy_uses_xff_and_ignores_forwarded_and_x_real_ip() {
    let trusted: TrustedProxies = "192.0.2.1".parse().expect("proxy");
    let peer = SocketAddr::from(([192, 0, 2, 1], 40000));
    assert_eq!(
        resolved(
            trusted.clone(),
            peer,
            &[
                ("forwarded", "for=198.51.100.99"),
                ("x-forwarded-for", "198.51.100.7")
            ]
        )
        .await,
        "198.51.100.7"
    );
    assert_eq!(
        resolved(trusted.clone(), peer, &[("forwarded", "for=198.51.100.99")]).await,
        "192.0.2.1"
    );
    assert_eq!(
        resolved(trusted, peer, &[("x-real-ip", "198.51.100.99")]).await,
        "192.0.2.1"
    );
}
