//! Request span for `tower_http::trace::TraceLayer`: never the raw URI, query string or credentials.

use axum::extract::{MatchedPath, Request};
use tracing::Span;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;

use crate::client_ip::ResolvedClientIp;

/// Process log filter. Empty `directive` means `info`. Invalid directives are skipped.
///
/// `socketioxide`, `engineioxide` and `tungstenite` stay at `info` when the process directive is
/// global (`debug`, `trace`) or names the crate: CONNECT `auth` and event payloads can hold tokens,
/// and tungstenite logs whole WebSocket frames (including those payloads) at `trace`. A directive
/// that names one of their modules (e.g. `tungstenite::protocol=trace`) is more specific and wins:
/// that is the operator's explicit choice.
///
/// The process directive is parsed first. `EnvFilter` applies the default `info` only when that
/// parse yields no directives; appending the crate filters first would leave an all-invalid
/// `RUST_LOG` with only those crate filters and silence the rest of the process.
pub fn log_filter(directive: &str) -> EnvFilter {
    let filter = EnvFilter::builder()
        .with_default_directive(LevelFilter::INFO.into())
        .parse_lossy(directive);
    let filter = pin_info(filter, "socketioxide=info");
    let filter = pin_info(filter, "engineioxide=info");
    pin_info(filter, "tungstenite=info")
}

fn pin_info(filter: EnvFilter, directive: &'static str) -> EnvFilter {
    match directive.parse() {
        Ok(parsed) => filter.add_directive(parsed),
        Err(_) => filter,
    }
}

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

#[cfg(test)]
mod tests {
    use t1scout_core::test_db::capture_logs_with;
    use tracing_subscriber::EnvFilter;

    use super::log_filter;

    fn emit_t1scout_info_and_debug() {
        tracing::info!(target: "t1scout", "t1scout-info-kept");
        tracing::debug!(target: "t1scout", "t1scout-debug-dropped");
    }

    fn assert_info_default(text: &str) {
        assert!(text.contains("t1scout-info-kept"), "{text}");
        assert!(!text.contains("t1scout-debug-dropped"), "{text}");
    }

    #[test]
    fn log_filter_empty_keeps_info_and_drops_debug() {
        let (capture, _guard) = capture_logs_with(log_filter(""));
        emit_t1scout_info_and_debug();
        assert_info_default(&capture.text());
    }

    #[test]
    fn log_filter_invalid_keeps_info_and_drops_debug() {
        let (capture, _guard) = capture_logs_with(log_filter("!!bad"));
        emit_t1scout_info_and_debug();
        assert_info_default(&capture.text());
    }

    #[test]
    fn log_filter_pins_socketioxide_even_when_operator_asks_for_debug() {
        let (capture, _guard) = capture_logs_with(log_filter("socketioxide=debug"));
        tracing::debug!(target: "socketioxide::client", "socketioxide-debug-dropped");
        let text = capture.text();
        assert!(!text.contains("socketioxide-debug-dropped"), "{text}");
    }

    #[test]
    fn log_filter_trace_does_not_capture_tungstenite_frames() {
        const LEAK: &str = "tungstenite-frame-payload";

        {
            let (capture, _guard) = capture_logs_with(EnvFilter::new("trace"));
            tracing::trace!(target: "tungstenite::protocol::frame", "{LEAK}");
            let text = capture.text();
            assert!(
                text.contains(LEAK),
                "positive control: trace must log tungstenite frames: {text}"
            );
        }

        {
            let (capture, _guard) = capture_logs_with(log_filter("trace"));
            tracing::trace!(target: "tungstenite::protocol::frame", "{LEAK}");
            let text = capture.text();
            assert!(!text.contains(LEAK), "{text}");
        }
    }
}
