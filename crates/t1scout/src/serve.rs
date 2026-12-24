//! HTTP/1 accept loop with a header-read timeout and axum 0.8.9 graceful shutdown.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::pin;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tower::Service;

use crate::config::HEADER_READ_TIMEOUT;

/// Serve `app` on `listener` until `shutdown` resolves, then wait for connections to finish.
pub async fn serve(
    listener: TcpListener,
    app: Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> io::Result<()> {
    serve_with(listener, app, shutdown, HEADER_READ_TIMEOUT).await
}

/// Serve with an explicit header-read and idle keep-alive timeout.
pub(crate) async fn serve_with(
    listener: TcpListener,
    app: Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
    header_read_timeout: Duration,
) -> io::Result<()> {
    let (signal_tx, signal_rx) = watch::channel(());
    tokio::spawn(async move {
        shutdown.await;
        drop(signal_rx);
    });
    let (close_tx, close_rx) = watch::channel(());
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, peer)) => spawn_connection(
                    app.clone(),
                    stream,
                    peer,
                    &signal_tx,
                    &close_rx,
                    header_read_timeout,
                ),
                Err(err) => handle_accept_error(err).await,
            },
            () = signal_tx.closed() => break,
        }
    }
    drop(close_rx);
    drop(listener);
    close_tx.closed().await;
    Ok(())
}

fn spawn_connection(
    app: Router,
    stream: TcpStream,
    peer: SocketAddr,
    signal_tx: &watch::Sender<()>,
    close_rx: &watch::Receiver<()>,
    header_read_timeout: Duration,
) {
    let service = tower::service_fn(move |req: hyper::Request<Incoming>| {
        let mut app = app.clone();
        async move {
            let mut req = req.map(Body::new);
            req.extensions_mut().insert(ConnectInfo(peer));
            Service::<hyper::Request<Body>>::call(&mut app, req).await
        }
    });
    let hyper_service = TowerToHyperService::new(service);
    let signal_tx = signal_tx.clone();
    let close_rx = close_rx.clone();
    tokio::spawn(async move {
        let mut builder = http1::Builder::new();
        builder.timer(TokioTimer::new());
        builder.header_read_timeout(header_read_timeout);
        let mut conn = pin!(
            builder
                .serve_connection(TokioIo::new(stream), hyper_service)
                .with_upgrades()
        );
        let mut draining = false;
        loop {
            tokio::select! {
                result = conn.as_mut() => {
                    if let Err(err) = result {
                        tracing::debug!(error = %err, "failed to serve connection");
                    }
                    break;
                }
                () = signal_tx.closed(), if !draining => {
                    draining = true;
                    conn.as_mut().graceful_shutdown();
                }
            }
        }
        drop(close_rx);
    });
}

async fn handle_accept_error(err: io::Error) {
    if matches!(
        err.kind(),
        io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
    ) {
        return;
    }
    tracing::error!(error = %err, "accept error");
    tokio::time::sleep(Duration::from_secs(1)).await;
}
