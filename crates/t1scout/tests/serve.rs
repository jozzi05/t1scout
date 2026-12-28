//! The server over real TCP: header-read timeout, idle keep-alive, and graceful shutdown with a grace period.
#![allow(clippy::expect_used, reason = "a failed expectation fails the test")]

mod common;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::routing::get;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, oneshot};
use tokio::task::JoinHandle;

use t1scout::ClientIpSource;

use t1scout_core::test_db::capture_logs;

use crate::common::TestEnv;

const HEADER_TIMEOUT: Duration = Duration::from_millis(300);
const GRACE: Duration = Duration::from_millis(300);
const MARGIN: Duration = Duration::from_secs(2);

struct Running {
    addr: SocketAddr,
    shutdown: oneshot::Sender<()>,
    server: JoinHandle<std::io::Result<()>>,
}

async fn start(app: Router) -> Running {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let (shutdown, rx) = oneshot::channel();
    let server = tokio::spawn(t1scout::serve_with(
        listener,
        app,
        async move {
            let _ = rx.await;
        },
        HEADER_TIMEOUT,
        GRACE,
    ));
    Running {
        addr,
        shutdown,
        server,
    }
}

async fn app() -> (TestEnv, Router) {
    let env = TestEnv::new().await;
    let app =
        t1scout::try_router(env.state(), ClientIpSource::ConnectInfo).expect("router should build");
    (env, app)
}

/// Waits until the server closes `stream` and returns how long that took from `started`.
async fn closed_after(stream: &mut TcpStream, started: Instant) -> Duration {
    let mut buf = [0u8; 1024];
    tokio::time::timeout(HEADER_TIMEOUT + MARGIN, async {
        while stream.read(&mut buf).await.expect("read") != 0 {}
    })
    .await
    .expect("server should close the connection");
    started.elapsed()
}

async fn stop(running: Running) {
    running.shutdown.send(()).expect("shutdown");
    running.server.await.expect("join").expect("serve");
}

fn slow_app(entered: Arc<Notify>, release: Arc<Notify>) -> Router {
    Router::new().route(
        "/slow",
        get(move || {
            let (entered, release) = (entered.clone(), release.clone());
            async move {
                entered.notify_one();
                release.notified().await;
                "done"
            }
        }),
    )
}

async fn send_slow(addr: SocketAddr) -> JoinHandle<String> {
    tokio::spawn(async move {
        let mut stream = TcpStream::connect(addr).await.expect("connect");
        stream
            .write_all(b"GET /slow HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .expect("write");
        let mut response = Vec::new();
        let _ = stream.read_to_end(&mut response).await;
        String::from_utf8_lossy(&response).into_owned()
    })
}

#[tokio::test]
async fn connection_sending_nothing_is_closed_after_header_timeout() {
    let (_env, app) = app().await;
    let running = start(app).await;
    let started = Instant::now();
    let mut stream = TcpStream::connect(running.addr).await.expect("connect");
    let elapsed = closed_after(&mut stream, started).await;
    assert!(elapsed >= HEADER_TIMEOUT, "closed too early: {elapsed:?}");
    stop(running).await;
}

#[tokio::test]
async fn partial_request_line_is_closed_after_header_timeout() {
    let (_env, app) = app().await;
    let running = start(app).await;
    let started = Instant::now();
    let mut stream = TcpStream::connect(running.addr).await.expect("connect");
    stream
        .write_all(b"GET /healthz HTTP/1.1\r\nHost: ")
        .await
        .expect("write");
    let elapsed = closed_after(&mut stream, started).await;
    assert!(elapsed >= HEADER_TIMEOUT, "closed too early: {elapsed:?}");
    stop(running).await;
}

#[tokio::test]
async fn idle_keep_alive_connection_is_closed_after_header_timeout() {
    let (_env, app) = app().await;
    let running = start(app).await;
    let mut stream = TcpStream::connect(running.addr).await.expect("connect");
    stream
        .write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .await
        .expect("write");
    let mut buf = [0u8; 1024];
    let n = stream.read(&mut buf).await.expect("read");
    assert!(
        buf.get(..n)
            .unwrap_or_default()
            .starts_with(b"HTTP/1.1 200"),
        "{}",
        String::from_utf8_lossy(buf.get(..n).unwrap_or_default())
    );
    let started = Instant::now();
    let elapsed = closed_after(&mut stream, started).await;
    assert!(
        elapsed >= HEADER_TIMEOUT / 2,
        "closed too early: {elapsed:?}"
    );
    stop(running).await;
}

#[tokio::test]
async fn shutdown_lets_in_flight_request_finish_and_refuses_new_connections() {
    let (entered, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let running = start(slow_app(entered.clone(), release.clone())).await;
    let addr = running.addr;
    let request = send_slow(addr).await;
    entered.notified().await;

    running.shutdown.send(()).expect("shutdown");
    let mut server = running.server;
    let deadline = Instant::now() + MARGIN;
    while TcpStream::connect(addr).await.is_ok() {
        assert!(Instant::now() < deadline, "still accepting after shutdown");
        tokio::task::yield_now().await;
    }
    release.notify_one();

    let response = request.await.expect("request task");
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.ends_with("done"), "{response}");
    tokio::time::timeout(MARGIN, &mut server)
        .await
        .expect("serve should return")
        .expect("join")
        .expect("serve");
    assert!(TcpStream::connect(addr).await.is_err());
}

#[tokio::test]
async fn request_outlasting_grace_is_cut_off_and_serve_returns() {
    let (logs, _guard) = capture_logs();
    let (entered, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let running = start(slow_app(entered.clone(), release)).await;
    let request = send_slow(running.addr).await;
    entered.notified().await;

    let started = Instant::now();
    running.shutdown.send(()).expect("shutdown");
    tokio::time::timeout(GRACE + MARGIN, running.server)
        .await
        .expect("serve should return within the grace period plus margin")
        .expect("join")
        .expect("serve");
    let elapsed = started.elapsed();
    assert!(
        elapsed >= GRACE,
        "returned before the grace period: {elapsed:?}"
    );

    let response = request.await.expect("request task");
    assert!(!response.contains("done"), "{response}");
    assert!(
        logs.text().contains("shutdown grace period expired"),
        "{}",
        logs.text()
    );
}
