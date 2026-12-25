mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tower::ServiceExt;

use crate::common::TestEnv;

#[tokio::test]
async fn healthz_router_returns_ok_json() {
    let env = TestEnv::new().await;
    let response = env
        .router()
        .oneshot(
            Request::builder()
                .uri("/healthz")
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("router should respond");

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/json")
    );

    let body = response
        .into_body()
        .collect()
        .await
        .expect("body should read")
        .to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).expect("body should be valid JSON");
    assert_eq!(json, serde_json::json!({ "status": "ok" }));
}

#[tokio::test]
async fn server_serves_healthz_and_shuts_down_gracefully() {
    let env = TestEnv::new().await;
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("should bind ephemeral port");
    let addr = listener.local_addr().expect("should have local addr");

    let state = env.state();
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let server_task = tokio::spawn(async move {
        t1scout::serve(
            listener,
            t1scout::router(state, t1scout::ClientIpSource::ConnectInfo),
            async {
                let _ = shutdown_rx.await;
            },
        )
        .await
    });

    let mut stream = TcpStream::connect(addr)
        .await
        .expect("should connect to server");
    stream
        .write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await
        .expect("should write HTTP request");

    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .await
        .expect("should read HTTP response");

    assert!(
        response.starts_with("HTTP/1.1 200 OK\r\n"),
        "expected 200 OK, got: {response}"
    );
    let body = response
        .split_once("\r\n\r\n")
        .map(|(_, b)| b)
        .expect("response should have HTTP headers and body");
    let json: serde_json::Value = serde_json::from_str(body).expect("body should be valid JSON");
    assert_eq!(json, serde_json::json!({ "status": "ok" }));

    shutdown_tx.send(()).expect("should send shutdown signal");
    server_task
        .await
        .expect("server task should not panic")
        .expect("server should shut down cleanly");
    env.store.close().await;
}
