//! Socket.IO over the production router: WebSocket upgrade and request tracing.
#![allow(clippy::expect_used, reason = "a failed expectation fails the test")]

mod common;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

use t1scout::ClientIpSource;
use t1scout_core::test_db::capture_logs;

use crate::common::TestEnv;

#[tokio::test]
async fn websocket_upgrade_returns_101_with_nosniff() {
    let env = TestEnv::new().await;
    let app =
        t1scout::try_router(env.state(), ClientIpSource::ConnectInfo).expect("router should build");
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let (shutdown, rx) = oneshot::channel();
    let server = tokio::spawn(t1scout::serve(listener, app, async move {
        let _ = rx.await;
    }));

    let mut stream = TcpStream::connect(addr).await.expect("connect");
    let request = format!(
        "GET /socket.io/?EIO=4&transport=websocket HTTP/1.1\r\n\
         Host: {addr}\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
         Sec-WebSocket-Version: 13\r\n\
         \r\n"
    );
    stream.write_all(request.as_bytes()).await.expect("write");
    let mut buf = vec![0u8; 1024];
    let mut got = Vec::new();
    loop {
        let n = stream.read(&mut buf).await.expect("read");
        assert!(n > 0, "connection closed before headers");
        got.extend_from_slice(&buf[..n]);
        if got.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let headers = String::from_utf8_lossy(&got);
    assert!(headers.starts_with("HTTP/1.1 101"), "{headers}");
    assert!(
        headers
            .to_ascii_lowercase()
            .contains("x-content-type-options: nosniff"),
        "{headers}"
    );

    drop(stream);
    shutdown.send(()).expect("shutdown");
    server.await.expect("join").expect("serve");
}

#[tokio::test]
async fn socketio_request_is_traced_with_route_template() {
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    let env = TestEnv::new().await;
    let (capture, _guard) = capture_logs();
    let response = env
        .router()
        .oneshot(
            Request::builder()
                .uri("/socket.io/?EIO=4&transport=polling&token=SECRETVALUE")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let text = capture.text();
    // The trailing-slash trim runs before tracing (v1-query-003), so the span shows `/socket.io`.
    assert!(text.contains("path=/socket.io "), "{text}");
    assert!(!text.contains("SECRETVALUE"), "{text}");
}
