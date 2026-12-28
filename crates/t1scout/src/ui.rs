//! Serves the web UI embedded in the binary: static files, the SPA fallback for client routes, caching and
//! the UI-only security headers (CSP, referrer policy, frame options; `nosniff` is router-wide in `lib.rs`).
//!
//! The UI router is the server's fallback: explicit routes (`/healthz`, `/api/...`) are matched first, and
//! reserved Nightscout prefixes never fall back to `index.html`.

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;
use tower_http::set_header::SetResponseHeaderLayer;

/// The built web UI (`web/dist`). Missing at compile time is allowed (lint and plain test builds don't need a
/// web build); [`check_embedded`] makes such a binary fail at start-up instead of serving 404s.
#[cfg(feature = "embed-ui")]
#[derive(RustEmbed)]
#[folder = "../../web/dist"]
#[allow_missing = true]
pub(crate) struct WebDist;

/// Content Security Policy for every UI response. Keep it strict:
/// - React's `style` prop is allowed (it sets styles through the CSSOM), but `<style>` injection and `style`
///   attributes in markup are not, and there are no inline scripts or `eval`.
/// - Same-origin websockets (realtime) are covered by `connect-src 'self'`.
/// - No `upgrade-insecure-requests`: self-hosters run t1scout over plain HTTP on their LAN.
/// - `worker-src 'self'` and `manifest-src 'self'` (installable PWA) are explicit, with no change in effect:
///   they would fall back to `script-src` and `default-src`. Spelled out, they keep service workers and the
///   web app manifest same-origin even if `script-src` or `default-src` change. Never add `blob:` or `data:`
///   to `worker-src`.
///
/// Loosening it needs a review finding and a note in the frontend ADR; the CSP smoke test
/// (`web/e2e/csp-smoke.test.js`) proves the built app runs under it. The literal is mirrored, in the same
/// directive order, by `CSP` in `tests/ui.rs` and in `web/e2e/csp-smoke.test.js`.
const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self'; \
img-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'self'; manifest-src 'self'; \
object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

/// The UI-only security headers set on every UI response, including 304, 404 and 405.
/// `X-Content-Type-Options: nosniff` is covered by the router-wide layer in `lib.rs`.
const UI_SECURITY_HEADERS: [(HeaderName, HeaderValue); 3] = [
    (
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CONTENT_SECURITY_POLICY),
    ),
    (
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    ),
    // For browsers that don't support CSP `frame-ancestors`.
    (header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY")),
];

/// First path segments that belong to the server, never to the UI: an unknown path below them is a 404,
/// never `index.html`. Each new Nightscout root route goes here or is registered before the UI fallback.
const RESERVED_PREFIXES: [&str; 4] = ["api", "pebble", "socket.io", "healthz"];

/// Longest path the UI answers; longer ones are 404.
const MAX_PATH_LEN: usize = 1024;

/// Vite's output directory for content-hashed files (`build.assetsDir` in web/vite.base.ts).
const HASHED_ASSETS_DIR: &str = "assets/";

const INDEX: &str = "index.html";

const CACHE_IMMUTABLE: &str = "public, max-age=31536000, immutable";
const CACHE_REVALIDATE: &str = "no-cache";
const CACHE_NONE: &str = "no-store";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resolution<'a> {
    /// An embedded file, by its name in the embed (no leading `/`).
    Asset(&'a str),
    /// `index.html`: the root or a client route.
    Index,
    NotFound,
}

/// Maps a request path to what the UI serves. No percent-decoding: any `%`, `\`, NUL, empty segment
/// (`//`; only a trailing `/` is allowed) or over-long path is a 404. Any `.`-prefixed segment (hidden
/// file or folder, including `.well-known`) is a 404 even when the file is embedded; a future
/// `.well-known` need must be an explicit route registered before the UI fallback, not a file in
/// `web/public`. Reserved prefixes and the hashed-assets folder are matched ignoring ASCII case, so
/// `/API/...` and `//api/...` never get `index.html`. `is_embedded` tells whether a file name exists
/// in the embed.
fn resolve(path: &str, is_embedded: impl Fn(&str) -> bool) -> Resolution<'_> {
    if path.len() > MAX_PATH_LEN || path.contains(['%', '\\', '\0']) {
        return Resolution::NotFound;
    }
    let name = path.strip_prefix('/').unwrap_or(path);
    if name.is_empty() {
        return Resolution::Index;
    }
    let segments = name.strip_suffix('/').unwrap_or(name);
    if segments
        .split('/')
        .any(|segment| segment.is_empty() || segment.starts_with('.'))
    {
        return Resolution::NotFound;
    }
    let first = segments.split('/').next().unwrap_or_default();
    if RESERVED_PREFIXES
        .iter()
        .any(|prefix| first.eq_ignore_ascii_case(prefix))
    {
        return Resolution::NotFound;
    }
    if is_embedded(name) {
        return Resolution::Asset(name);
    }
    // Everything under assets/ is build output: a missing file there is a 404, never HTML.
    if first.eq_ignore_ascii_case(HASHED_ASSETS_DIR.trim_end_matches('/')) {
        return Resolution::NotFound;
    }
    // Client routes never contain dots (docs/process/ui.md), so a dotted last segment is a missing file:
    // a 404, never HTML that a browser would try to run as a script or stylesheet. `segments` already has
    // the trailing slash stripped, so `/favicon.svg/` is still a dotted last segment.
    let last = segments.rsplit('/').next().unwrap_or_default();
    if last.contains('.') {
        return Resolution::NotFound;
    }
    Resolution::Index
}

/// `Cache-Control` for a successful UI response.
fn cache_control(resolution: Resolution<'_>) -> &'static str {
    match resolution {
        Resolution::Asset(name) if name.starts_with(HASHED_ASSETS_DIR) => CACHE_IMMUTABLE,
        Resolution::Asset(_) | Resolution::Index => CACHE_REVALIDATE,
        Resolution::NotFound => CACHE_NONE,
    }
}

/// Strong, quoted ETag from the file's SHA-256.
fn etag(hash: &[u8; 32]) -> String {
    format!("\"{:x}\"", base16ct::HexDisplay(hash))
}

/// Whether an `If-None-Match` header value matches `etag` (weak comparison, as RFC 9110 requires for
/// `If-None-Match`): `*`, or a comma-separated list of entity tags with or without `W/`.
fn if_none_match_matches(value: &[u8], etag: &str) -> bool {
    let Ok(value) = std::str::from_utf8(value) else {
        return false;
    };
    if value.trim() == "*" {
        return true;
    }
    value.split(',').any(|candidate| {
        let candidate = candidate.trim();
        candidate.strip_prefix("W/").unwrap_or(candidate) == etag
    })
}

fn not_modified(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .any(|value| if_none_match_matches(value.as_bytes(), etag))
}

fn empty(status: StatusCode, cache: &'static str) -> Response {
    (status, [(header::CACHE_CONTROL, cache)]).into_response()
}

/// Content type of an embedded file; text types are UTF-8.
fn content_type(mimetype: &str) -> HeaderValue {
    let value = if mimetype.starts_with("text/") && !mimetype.contains("charset") {
        HeaderValue::from_str(&format!("{mimetype}; charset=utf-8"))
    } else {
        HeaderValue::from_str(mimetype)
    };
    value.unwrap_or(HeaderValue::from_static("application/octet-stream"))
}

async fn serve<A: RustEmbed>(method: Method, uri: Uri, headers: HeaderMap) -> Response {
    // Resolved before the method check, so a path the UI never serves (`//api/...`, `/API/...`) is a 404
    // for every method, like the API's own 404s.
    let resolution = resolve(uri.path(), |name| A::get(name).is_some());
    if resolution == Resolution::NotFound {
        return empty(StatusCode::NOT_FOUND, CACHE_NONE);
    }
    if method != Method::GET && method != Method::HEAD {
        let mut response = empty(StatusCode::METHOD_NOT_ALLOWED, CACHE_NONE);
        response
            .headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("GET, HEAD"));
        return response;
    }

    let file = match resolution {
        Resolution::Asset(name) => A::get(name),
        Resolution::Index => A::get(INDEX),
        Resolution::NotFound => None,
    };
    let Some(file) = file else {
        return empty(StatusCode::NOT_FOUND, CACHE_NONE);
    };

    let etag = etag(&file.metadata.sha256_hash());
    let cache = cache_control(resolution);
    let etag_value = HeaderValue::from_str(&etag).unwrap_or(HeaderValue::from_static("\"\""));
    if not_modified(&headers, &etag) {
        return (
            StatusCode::NOT_MODIFIED,
            [
                (header::ETAG, etag_value),
                (header::CACHE_CONTROL, HeaderValue::from_static(cache)),
            ],
        )
            .into_response();
    }

    let length = HeaderValue::from(file.data.len());
    let body = if method == Method::HEAD {
        Body::empty()
    } else {
        Body::from(file.data)
    };
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, content_type(file.metadata.mimetype())),
            (header::CONTENT_LENGTH, length),
            (header::ETAG, etag_value),
            (header::CACHE_CONTROL, HeaderValue::from_static(cache)),
        ],
        body,
    )
        .into_response()
}

/// Adds each `UI_SECURITY_HEADERS` entry as an overriding layer, so a handler can neither weaken nor duplicate them.
fn with_security_headers(router: Router) -> Router {
    UI_SECURITY_HEADERS
        .into_iter()
        .fold(router, |router, (name, value)| {
            router.layer(SetResponseHeaderLayer::overriding(name, value))
        })
}

/// The UI router for the files of `A`: GET and HEAD on any path, meant as the server's fallback. Generic so
/// tests can embed a small fixture instead of a real web build. Mount it through `crate::try_router_with_ui`, which adds
/// `X-Content-Type-Options: nosniff` router-wide; this router alone does not send it.
pub fn router<A: RustEmbed + Send + Sync + 'static>() -> Router {
    with_security_headers(Router::new().fallback(serve::<A>))
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UiError {
    #[error(
        "the embedded web UI has no index.html: build it first (`mise run build` builds the UI and the binary)"
    )]
    MissingIndex,
}

#[cfg_attr(
    not(feature = "embed-ui"),
    allow(
        dead_code,
        reason = "used by check_embedded with the embed-ui feature, and by tests"
    )
)]
fn check<A: RustEmbed>() -> Result<(), UiError> {
    A::get(INDEX).map(|_| ()).ok_or(UiError::MissingIndex)
}

/// Fails when the binary was built with the `embed-ui` feature but without a web build, so a release without
/// UI stops at start-up instead of serving 404s. Always `Ok` without the feature.
pub fn check_embedded() -> Result<(), UiError> {
    #[cfg(feature = "embed-ui")]
    return check::<WebDist>();
    #[cfg(not(feature = "embed-ui"))]
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(RustEmbed)]
    #[folder = "tests/fixtures/ui"]
    struct Fixture;

    /// Embeds only the fixture's `assets/`, so it has no index.html.
    #[derive(RustEmbed)]
    #[folder = "tests/fixtures/ui/assets"]
    struct NoIndex;

    fn embedded(name: &str) -> bool {
        Fixture::get(name).is_some()
    }

    #[test]
    fn resolves_paths() {
        let long_route = format!("/{}", "a".repeat(MAX_PATH_LEN));
        let cases: &[(&str, Resolution<'_>)] = &[
            ("", Resolution::Index),
            ("/", Resolution::Index),
            ("/index.html", Resolution::Asset("index.html")),
            ("/favicon.svg", Resolution::Asset("favicon.svg")),
            ("/sw.js", Resolution::Asset("sw.js")),
            ("/sw.js/", Resolution::NotFound),
            (
                "/manifest.webmanifest",
                Resolution::Asset("manifest.webmanifest"),
            ),
            (
                "/icons/icon-192.png",
                Resolution::Asset("icons/icon-192.png"),
            ),
            ("/manifest.webmanifest/", Resolution::NotFound),
            ("/icons/missing.png", Resolution::NotFound),
            ("/icons", Resolution::Index),
            (
                "/assets/app-abc123.js",
                Resolution::Asset("assets/app-abc123.js"),
            ),
            ("/settings/profile", Resolution::Index),
            ("/settings/", Resolution::Index),
            ("/v1.2/settings/", Resolution::Index),
            ("/apiary", Resolution::Index),
            ("/api", Resolution::NotFound),
            ("/api/", Resolution::NotFound),
            ("/api/v1/entries", Resolution::NotFound),
            ("/pebble", Resolution::NotFound),
            ("/healthz/x", Resolution::NotFound),
            ("/socket.io/x", Resolution::NotFound),
            ("//api/v1/entries", Resolution::NotFound),
            ("//", Resolution::NotFound),
            ("/settings//x", Resolution::NotFound),
            ("/settings//", Resolution::NotFound),
            ("/API/v1/entries", Resolution::NotFound),
            ("/Api", Resolution::NotFound),
            ("/PEBBLE", Resolution::NotFound),
            ("/Socket.IO/x", Resolution::NotFound),
            ("/HealthZ", Resolution::NotFound),
            ("/assets", Resolution::NotFound),
            ("/assets/", Resolution::NotFound),
            ("/assets/foo", Resolution::NotFound),
            ("/Assets/foo", Resolution::NotFound),
            ("/missing.js", Resolution::NotFound),
            ("/favicon.svg/", Resolution::NotFound),
            ("/missing.js/", Resolution::NotFound),
            ("/assets/app-abc123.js/", Resolution::NotFound),
            ("/index.html/", Resolution::NotFound),
            ("/assets/missing-abc123.js", Resolution::NotFound),
            ("/../etc/passwd", Resolution::NotFound),
            ("/assets/../index.html", Resolution::NotFound),
            ("/./index.html", Resolution::NotFound),
            ("/.vite/manifest.json", Resolution::NotFound),
            ("/.vite/", Resolution::NotFound),
            ("/.vite", Resolution::NotFound),
            ("/assets/.hidden.js", Resolution::NotFound),
            ("/assets/.hidden.js/", Resolution::NotFound),
            ("/.well-known/x", Resolution::NotFound),
            ("/%2e%2e/x", Resolution::NotFound),
            ("/a%2fb", Resolution::NotFound),
            ("/a\\b", Resolution::NotFound),
            ("/a\0b", Resolution::NotFound),
            (long_route.as_str(), Resolution::NotFound),
        ];
        for (path, expected) in cases {
            assert_eq!(resolve(path, embedded), *expected, "path {path:?}");
        }
        assert!(Fixture::get(".vite/manifest.json").is_some());
    }

    #[test]
    fn longest_allowed_path_still_resolves() {
        let route = format!("/{}", "a".repeat(MAX_PATH_LEN - 1));
        assert_eq!(resolve(&route, embedded), Resolution::Index);
    }

    #[test]
    fn cache_policy_per_resolution() {
        assert_eq!(
            cache_control(Resolution::Asset("assets/app-abc123.js")),
            CACHE_IMMUTABLE
        );
        assert_eq!(
            cache_control(Resolution::Asset("index.html")),
            CACHE_REVALIDATE
        );
        assert_eq!(
            cache_control(Resolution::Asset("favicon.svg")),
            CACHE_REVALIDATE
        );
        assert_eq!(cache_control(Resolution::Asset("sw.js")), CACHE_REVALIDATE);
        assert_eq!(cache_control(Resolution::Index), CACHE_REVALIDATE);
        assert_eq!(cache_control(Resolution::NotFound), CACHE_NONE);
    }

    #[test]
    fn etag_is_quoted_lowercase_hex() {
        let hash: [u8; 32] = std::array::from_fn(|i| u8::try_from(i).unwrap());
        assert_eq!(
            etag(&hash),
            "\"000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f\""
        );
        assert_eq!(
            etag(&[0xab; 32]),
            "\"abababababababababababababababababababababababababababababababab\""
        );
    }

    #[test]
    fn if_none_match() {
        let tag = "\"abc\"";
        let cases: &[(&[u8], bool)] = &[
            (b"\"abc\"", true),
            (b"  \"abc\"  ", true),
            (b"\"x\", \"abc\"", true),
            (b"\"x\",\"y\"", false),
            (b"*", true),
            (b" * ", true),
            (b"W/\"abc\"", true),
            (b"\"x\", W/\"abc\"", true),
            (b"abc", false),
            (b"\"ab\"", false),
            (b"", false),
            (b"garbage, , ,", false),
            (b"\xff\xfe", false),
        ];
        for (value, expected) in cases {
            assert_eq!(
                if_none_match_matches(value, tag),
                *expected,
                "If-None-Match {:?}",
                String::from_utf8_lossy(value)
            );
        }
    }

    #[test]
    fn text_types_are_utf8() {
        assert_eq!(content_type("text/html"), "text/html; charset=utf-8");
        assert_eq!(content_type("text/css"), "text/css; charset=utf-8");
        assert_eq!(content_type("image/svg+xml"), "image/svg+xml");
    }

    #[test]
    fn check_requires_index() {
        assert_eq!(check::<Fixture>(), Ok(()));
        assert_eq!(check::<NoIndex>(), Err(UiError::MissingIndex));
    }

    #[tokio::test]
    async fn with_security_headers_overrides_handler_headers() {
        use axum::http::Request;
        use axum::routing::get;
        use tower::ServiceExt;

        let app = with_security_headers(Router::new().route(
            "/",
            get(|| async {
                (
                    [
                        (header::CONTENT_SECURITY_POLICY, "bogus"),
                        (header::X_FRAME_OPTIONS, "SAMEORIGIN"),
                    ],
                    "ok",
                )
            }),
        ));

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/")
                    .body(Body::empty())
                    .expect("request should build"),
            )
            .await
            .expect("router should respond");

        assert_eq!(response.status(), StatusCode::OK);
        for (name, expected) in UI_SECURITY_HEADERS {
            let values: Vec<_> = response.headers().get_all(&name).iter().collect();
            assert_eq!(values, vec![&expected], "header {name}");
        }
    }
}
