//! The client IP of a request, resolved once from the configured `ClientIpSource`.

use std::net::{IpAddr, SocketAddr};

use axum::extract::{ConnectInfo, Request};
use axum::middleware::Next;
use axum::response::Response;
use axum_client_ip::{ClientIp, Rejection};

/// Client IP stored as a request extension for logging and, later, rate limiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedClientIp(pub IpAddr);

/// Insert [`ResolvedClientIp`]. When the configured header is missing or malformed, falls back to the TCP
/// peer, so such a request is never rejected and the header is never echoed.
pub async fn resolve_client_ip(
    from_source: Result<ClientIp, Rejection>,
    mut request: Request,
    next: Next,
) -> Response {
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(addr)| addr.ip());
    if let Some(ip) = from_source.ok().map(|ClientIp(ip)| ip).or(peer) {
        request
            .extensions_mut()
            .insert(ResolvedClientIp(ip.to_canonical()));
    }
    next.run(request).await
}
