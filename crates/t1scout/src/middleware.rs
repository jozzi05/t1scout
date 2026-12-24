//! Request middleware: resolve [`ClientIp`] / [`ClientKey`], then trace the matched path.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use axum::extract::{ConnectInfo, MatchedPath, Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use tracing::Instrument;

use crate::client_ip::{ClientIp, TrustedProxies, is_local_proxy_peer};
use crate::config::ENV_TRUSTED_PROXIES;

const MAX_TRACE_PATH_BYTES: usize = 256;
static MISSING_CONNECT_INFO_LOGGED: AtomicBool = AtomicBool::new(false);
static UNTRUSTED_FORWARDED_WARNED: AtomicBool = AtomicBool::new(false);
static NEXT_REQUEST_ID: AtomicU64 = AtomicU64::new(1);

/// Insert [`ClientIp`] and [`ClientKey`]. Missing [`ConnectInfo`] fails closed with 500.
pub async fn resolve_client_ip(
    State(trusted): State<TrustedProxies>,
    mut request: Request,
    next: Next,
) -> Response {
    let Some(ConnectInfo(peer)) = request
        .extensions()
        .get::<ConnectInfo<std::net::SocketAddr>>()
        .copied()
    else {
        if !MISSING_CONNECT_INFO_LOGGED.swap(true, Ordering::Relaxed) {
            tracing::error!("missing ConnectInfo on request");
        }
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };

    let peer_ip = peer.ip().to_canonical();
    if trusted.is_empty()
        && is_local_proxy_peer(peer_ip)
        && request.headers().contains_key("x-forwarded-for")
        && !UNTRUSTED_FORWARDED_WARNED.swap(true, Ordering::Relaxed)
    {
        tracing::warn!(
            peer = %peer_ip,
            "X-Forwarded-For received from {peer_ip}; if {peer_ip} is your reverse proxy, set {ENV_TRUSTED_PROXIES}"
        );
    }

    let client_ip = trusted.resolve(peer_ip, request.headers());
    request.extensions_mut().insert(client_ip);
    request.extensions_mut().insert(client_ip.key());
    next.run(request).await
}

/// Span records method, client IP, matched path and request id. Completion events record status and
/// latency. Never query, headers or bodies.
pub async fn trace_request(request: Request, next: Next) -> Response {
    let request_id = NEXT_REQUEST_ID.fetch_add(1, Ordering::Relaxed);
    let method = request.method().clone();
    let path = trace_path(&request);
    let client_ip = request
        .extensions()
        .get::<ClientIp>()
        .copied()
        .map(|ip| ip.to_string())
        .unwrap_or_else(|| "-".to_owned());
    let span = tracing::info_span!(
        "request",
        method = %method,
        path = %path,
        client_ip = %client_ip,
        request_id,
    );
    async move {
        let started = Instant::now();
        let response = next.run(request).await;
        let status = response.status();
        let latency_ms = started.elapsed().as_millis();
        if status.is_server_error() {
            tracing::error!(status = status.as_u16(), latency_ms, "request failed");
        } else {
            tracing::debug!(status = status.as_u16(), latency_ms, "request");
        }
        response
    }
    .instrument(span)
    .await
}

fn trace_path(request: &Request) -> String {
    if let Some(matched) = request.extensions().get::<MatchedPath>() {
        return matched.as_str().to_owned();
    }
    let path = request.uri().path();
    if unmatched_api_path(path) {
        "<unmatched>".to_owned()
    } else {
        truncate_path(path).to_owned()
    }
}

fn unmatched_api_path(path: &str) -> bool {
    if path.contains('%') {
        return true;
    }
    path.trim_start_matches('/')
        .split('/')
        .next()
        .is_some_and(|segment| segment.eq_ignore_ascii_case("api"))
}

fn truncate_path(path: &str) -> &str {
    if path.len() <= MAX_TRACE_PATH_BYTES {
        return path;
    }
    let mut end = MAX_TRACE_PATH_BYTES;
    while end > 0 && !path.is_char_boundary(end) {
        end -= 1;
    }
    path.get(..end).unwrap_or("")
}
