//! Serve loop: header-read timeout, idle keep-alive, and graceful shutdown.
#![allow(clippy::expect_used, reason = "a failed expectation fails the test")]

mod common;

use std::time::Duration;

use axum::Router;
use axum::routing::get;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, oneshot};

use crate::common::TestEnv;

const TEST_HEADER_TIMEOUT: Duration = Duration::from_millis(300);

async fn spawn_server(
    app: Router,
) -> (
    std::net::SocketAddr,
    oneshot::Sender<()>,
    tokio::task::JoinHandle<std::io::Result<()>>,
) {
    spawn_server_with(app, None).await
}

async fn spawn_server_with(
    app: Router,
    header_read_timeout: Option<Duration>,
) -> (
    std::net::SocketAddr,
    oneshot::Sender<()>,
    tokio::task::JoinHandle<std::io::Result<()>>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let (tx, rx) = oneshot::channel();
    let shutdown = async move {
        let _ = rx.await;
    };
    let server = match header_read_timeout {
        Some(timeout) => tokio::spawn(t1scout::serve_with(listener, app, shutdown, timeout)),
        None => tokio::spawn(t1scout::serve(listener, app, shutdown)),
    };
    (addr, tx, server)
}

async fn healthz_ok(stream: &mut TcpStream) {
    stream
        .write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .await
        .expect("write");
    let mut buf = Vec::new();
    let mut tmp = [0u8; 512];
    while !buf.windows(15).any(|w| w == br#"{"status":"ok"}"#) {
        let n = stream.read(&mut tmp).await.expect("read");
        assert_ne!(n, 0, "connection closed before healthz body");
        buf.extend_from_slice(tmp.get(..n).unwrap_or(&[]));
    }
    assert!(buf.starts_with(b"HTTP/1.1 200"));
}

async fn closed(stream: &mut TcpStream) {
    let mut buf = [0u8; 8];
    assert_eq!(stream.read(&mut buf).await.expect("read"), 0);
}

#[tokio::test]
async fn stalled_request_line_closes_at_header_timeout() {
    let env = TestEnv::new().await;
    let (addr, shutdown, server) =
        spawn_server_with(t1scout::router(env.state()), Some(TEST_HEADER_TIMEOUT)).await;
    let started = std::time::Instant::now();
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    stream
        .write_all(b"GET /healthz HTTP/1.1\r\nHost: ")
        .await
        .expect("write");
    tokio::time::timeout(
        TEST_HEADER_TIMEOUT + Duration::from_secs(2),
        closed(&mut stream),
    )
    .await
    .expect("closed before timeout + 2s");
    let elapsed = started.elapsed();
    assert!(
        elapsed >= TEST_HEADER_TIMEOUT,
        "closed too early: {elapsed:?}"
    );
    assert!(
        elapsed < TEST_HEADER_TIMEOUT + Duration::from_secs(2),
        "closed too late: {elapsed:?}"
    );
    shutdown.send(()).expect("shutdown");
    server.await.expect("join").expect("serve");
}

#[tokio::test]
async fn idle_keep_alive_closes_at_header_timeout() {
    let env = TestEnv::new().await;
    let (addr, shutdown, server) =
        spawn_server_with(t1scout::router(env.state()), Some(TEST_HEADER_TIMEOUT)).await;
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    let started = std::time::Instant::now();
    healthz_ok(&mut stream).await;
    tokio::time::timeout(
        TEST_HEADER_TIMEOUT + Duration::from_secs(2),
        closed(&mut stream),
    )
    .await
    .expect("closed before timeout + 2s");
    let elapsed = started.elapsed();
    assert!(
        elapsed >= TEST_HEADER_TIMEOUT,
        "closed too early: {elapsed:?}"
    );
    assert!(
        elapsed < TEST_HEADER_TIMEOUT + Duration::from_secs(2),
        "closed too late: {elapsed:?}"
    );
    shutdown.send(()).expect("shutdown");
    server.await.expect("join").expect("serve");
}

#[tokio::test]
async fn in_flight_request_completes_after_shutdown_signal() {
    let entered = std::sync::Arc::new(Notify::new());
    let release = std::sync::Arc::new(Notify::new());
    let (e, r) = (entered.clone(), release.clone());
    let app = Router::new().route(
        "/slow",
        get(move || {
            let (entered, release) = (e.clone(), r.clone());
            async move {
                entered.notify_one();
                release.notified().await;
                "ok"
            }
        }),
    );
    let (addr, shutdown, mut server) = spawn_server(app).await;
    let request = tokio::spawn(async move {
        let mut stream = TcpStream::connect(addr).await.expect("connect");
        stream
            .write_all(b"GET /slow HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .expect("write");
        let mut response = String::new();
        stream.read_to_string(&mut response).await.expect("read");
        response
    });
    entered.notified().await;
    shutdown.send(()).expect("shutdown");
    let started = tokio::time::Instant::now();
    loop {
        if TcpStream::connect(addr).await.is_err() {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "accept loop still running after shutdown"
        );
        tokio::task::yield_now().await;
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(200), &mut server)
            .await
            .is_err(),
        "serve should wait for the in-flight request"
    );
    release.notify_one();
    let response = request.await.expect("request");
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.contains("ok"), "{response}");
    server.await.expect("join").expect("serve");
}

#[tokio::test]
async fn idle_keep_alive_closes_promptly_on_shutdown() {
    let env = TestEnv::new().await;
    let (addr, shutdown, server) = spawn_server(t1scout::router(env.state())).await;
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    healthz_ok(&mut stream).await;
    shutdown.send(()).expect("shutdown");
    tokio::time::timeout(Duration::from_secs(2), closed(&mut stream))
        .await
        .expect("prompt");
    server.await.expect("join").expect("serve");
    assert!(TcpStream::connect(addr).await.is_err());
}
