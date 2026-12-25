//! The HTTP server: `axum-server` with a header-read timeout and a bounded graceful shutdown.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use axum::Router;
use axum_server::{Handle, Server};
use tokio::net::TcpListener;

/// Time a client gets to send a complete request head, and how long an idle keep-alive connection stays open.
pub const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);
/// How long shutdown waits for in-flight requests; below Docker's default 10 s stop timeout.
pub const SHUTDOWN_GRACE: Duration = Duration::from_secs(8);

/// Serve `app` on `listener` until `shutdown` resolves, then let in-flight requests finish for up to
/// `grace` before closing the remaining connections.
pub async fn serve_with(
    listener: TcpListener,
    app: Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
    header_read_timeout: Duration,
    grace: Duration,
) -> io::Result<()> {
    let handle = Handle::new();
    let signal = handle.clone();
    let watcher = tokio::spawn(async move {
        shutdown.await;
        let started = Instant::now();
        signal.graceful_shutdown(Some(grace));
        started
    });
    let mut server = Server::<SocketAddr>::from_listener(listener).handle(handle);
    server
        .http_builder()
        .http1()
        .header_read_timeout(header_read_timeout);
    let result = server
        .serve(app.into_make_service_with_connect_info::<SocketAddr>())
        .await;
    if result.is_err() {
        watcher.abort();
        return result;
    }
    // The server only stops cleanly after the watcher started the shutdown, so this resolves at once.
    if let Ok(started) = watcher.await
        && started.elapsed() >= grace
    {
        tracing::warn!(
            grace_secs = grace.as_secs(),
            "shutdown grace period expired, closed open connections"
        );
    }
    result
}
