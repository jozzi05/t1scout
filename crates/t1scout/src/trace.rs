//! Request span for `tower_http::trace::TraceLayer`: never the raw URI, query string or credentials.

use axum::extract::{MatchedPath, Request};
use tracing::Span;

use crate::client_ip::ResolvedClientIp;

/// Longest client-supplied `x-request-id` that is logged.
const MAX_REQUEST_ID_LEN: usize = 64;

/// Records the method, the matched route template (or `<unmatched>`), the client IP and the request id.
/// Raw paths are never logged: they can carry tokens (`/api/v2/authorization/request/{token}`), and the
/// query string can carry `secret=` and `token=`.
pub fn make_span(request: &Request) -> Span {
    let path = request
        .extensions()
        .get::<MatchedPath>()
        .map_or("<unmatched>", MatchedPath::as_str);
    let client_ip = request
        .extensions()
        .get::<ResolvedClientIp>()
        .map_or_else(|| "-".to_owned(), |ResolvedClientIp(ip)| ip.to_string());
    let request_id = request
        .headers()
        .get("x-request-id")
        .and_then(|value| value.to_str().ok())
        .filter(|id| id.len() <= MAX_REQUEST_ID_LEN)
        .unwrap_or("-");
    tracing::info_span!(
        "request",
        method = %request.method(),
        path = %path,
        client_ip = %client_ip,
        request_id = %request_id,
    )
}
