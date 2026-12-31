//! The UI router against a small fixture embed (tests/fixtures/ui), composed with the server's routes the
//! same way the release binary composes it with the real web build.
#![allow(
    clippy::expect_used,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

mod common;

use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use axum::response::Response;
use http_body_util::BodyExt;
use rust_embed::RustEmbed;
use tower::ServiceExt;

use crate::common::TestEnv;

#[derive(RustEmbed)]
#[folder = "tests/fixtures/ui"]
struct Fixture;

const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self'; \
font-src 'self'; connect-src 'self'; worker-src 'self'; manifest-src 'self'; object-src 'none'; \
base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

async fn send(method: Method, uri: &str, headers: &[(header::HeaderName, &str)]) -> Response {
    let env = TestEnv::new().await;
    let mut request = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        request = request.header(name, *value);
    }
    env.router_with_ui(t1scout::ui::router::<Fixture>())
        .oneshot(request.body(Body::empty()).expect("request should build"))
        .await
        .expect("router should respond")
}

async fn get(uri: &str) -> Response {
    send(Method::GET, uri, &[]).await
}

fn header(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

async fn body(response: Response) -> Vec<u8> {
    response
        .into_body()
        .collect()
        .await
        .expect("body should read")
        .to_bytes()
        .to_vec()
}

fn fixture(name: &str) -> Vec<u8> {
    Fixture::get(name).expect("fixture file").data.into_owned()
}

fn assert_security_headers(headers: &HeaderMap) {
    for (name, expected) in [
        (header::CONTENT_SECURITY_POLICY, CSP),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_FRAME_OPTIONS, "DENY"),
    ] {
        assert_eq!(header(headers, name.clone()), Some(expected), "{name}");
        assert_eq!(headers.get_all(&name).iter().count(), 1, "{name}");
    }
}

#[tokio::test]
async fn root_serves_index_html_without_caching() {
    let response = get("/").await;
    assert_eq!(response.status(), StatusCode::OK);
    let headers = response.headers().clone();
    assert_eq!(
        header(&headers, header::CONTENT_TYPE),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(header(&headers, header::CACHE_CONTROL), Some("no-cache"));
    assert!(header(&headers, header::ETAG).is_some());
    assert_security_headers(&headers);
    assert_eq!(body(response).await, fixture("index.html"));
}

#[tokio::test]
async fn hashed_assets_are_cached_for_a_year() {
    for (path, content_type) in [
        ("/assets/app-abc123.js", "text/javascript; charset=utf-8"),
        ("/assets/app-abc123.css", "text/css; charset=utf-8"),
    ] {
        let response = get(path).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let headers = response.headers().clone();
        assert_eq!(
            header(&headers, header::CONTENT_TYPE),
            Some(content_type),
            "{path}"
        );
        assert_eq!(
            header(&headers, header::CACHE_CONTROL),
            Some("public, max-age=31536000, immutable"),
            "{path}"
        );
        assert_security_headers(&headers);
        let name = path.trim_start_matches('/');
        assert_eq!(body(response).await, fixture(name), "{path}");
    }
}

#[tokio::test]
async fn unhashed_files_revalidate() {
    let response = get("/favicon.svg").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        header(response.headers(), header::CONTENT_TYPE),
        Some("image/svg+xml")
    );
    assert_eq!(
        header(response.headers(), header::CACHE_CONTROL),
        Some("no-cache")
    );
}

#[tokio::test]
async fn web_app_manifest_is_served_as_a_manifest_and_revalidates() {
    let response = get("/manifest.webmanifest").await;
    assert_eq!(response.status(), StatusCode::OK);
    let headers = response.headers().clone();
    assert_eq!(
        header(&headers, header::CONTENT_TYPE),
        Some("application/manifest+json")
    );
    assert_eq!(header(&headers, header::CACHE_CONTROL), Some("no-cache"));
    assert!(header(&headers, header::ETAG).is_some());
    assert_security_headers(&headers);
    assert_eq!(body(response).await, fixture("manifest.webmanifest"));
}

#[tokio::test]
async fn app_icons_are_served_as_png_and_revalidate() {
    let response = get("/icons/icon-192.png").await;
    assert_eq!(response.status(), StatusCode::OK);
    let headers = response.headers().clone();
    assert_eq!(header(&headers, header::CONTENT_TYPE), Some("image/png"));
    assert_eq!(header(&headers, header::CACHE_CONTROL), Some("no-cache"));
    assert_security_headers(&headers);
    assert_eq!(body(response).await, fixture("icons/icon-192.png"));
}

#[tokio::test]
async fn service_worker_is_served_as_javascript_and_revalidates() {
    let response = get("/sw.js").await;
    assert_eq!(response.status(), StatusCode::OK);
    let headers = response.headers().clone();
    assert_eq!(
        header(&headers, header::CONTENT_TYPE),
        Some("text/javascript; charset=utf-8")
    );
    assert_eq!(header(&headers, header::CACHE_CONTROL), Some("no-cache"));
    assert!(header(&headers, header::ETAG).is_some());
    assert_security_headers(&headers);
    assert_eq!(body(response).await, fixture("sw.js"));
}

#[tokio::test]
async fn client_routes_fall_back_to_index_html() {
    for path in ["/settings/x", "/settings/profile/", "/apiary"] {
        let response = get(path).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert_eq!(
            header(response.headers(), header::CONTENT_TYPE),
            Some("text/html; charset=utf-8"),
            "{path}"
        );
        assert_eq!(
            header(response.headers(), header::CACHE_CONTROL),
            Some("no-cache"),
            "{path}"
        );
        assert_security_headers(response.headers());
        assert_eq!(body(response).await, fixture("index.html"), "{path}");
    }
}

#[tokio::test]
async fn api_404s_are_not_swallowed_by_the_ui() {
    for method in [Method::GET, Method::POST] {
        for path in [
            "/api",
            "/api/",
            "/api/v1/nope",
            "/api/v3/nope",
            "/api/v1/entries.json",
            "//api/v1/entries",
            "/API/v1/entries",
        ] {
            let response = send(method.clone(), path, &[]).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{method} {path}");
            let content_type = header(response.headers(), header::CONTENT_TYPE).map(str::to_owned);
            assert!(
                !content_type.is_some_and(|t| t.contains("html")),
                "{method} {path}"
            );
            assert!(body(response).await.is_empty(), "{method} {path}");
        }
    }
}

/// The trailing-slash trim in front of routing (v1-query-003) applies to every path: a file with a trailing slash is
/// that file, never `index.html`.
#[tokio::test]
async fn file_with_trailing_slash_is_that_file_not_html() {
    for name in ["favicon.svg", "manifest.webmanifest", "sw.js"] {
        let response = get(&format!("/{name}/")).await;
        assert_eq!(response.status(), StatusCode::OK, "{name}");
        let content_type = header(response.headers(), header::CONTENT_TYPE);
        assert!(
            !content_type.is_some_and(|value| value.contains("text/html")),
            "{name}: {content_type:?}"
        );
        assert_security_headers(response.headers());
        assert_eq!(body(response).await, fixture(name), "{name}");
    }
}

#[tokio::test]
async fn hidden_build_manifest_is_404_and_not_stored() {
    for method in [Method::GET, Method::HEAD] {
        let response = send(method.clone(), "/.vite/manifest.json", &[]).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{method}");
        assert_eq!(
            header(response.headers(), header::CACHE_CONTROL),
            Some("no-store"),
            "{method}"
        );
        assert_security_headers(response.headers());
        assert!(body(response).await.is_empty(), "{method}");
    }

    let post = send(Method::POST, "/.vite/manifest.json", &[]).await;
    assert_eq!(post.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        header(post.headers(), header::CACHE_CONTROL),
        Some("no-store")
    );
    assert_security_headers(post.headers());
    assert!(body(post).await.is_empty());
}

#[tokio::test]
async fn reserved_prefixes_and_missing_files_are_404_and_not_stored() {
    for path in [
        "/pebble",
        "/healthz/x",
        "/missing.js",
        "/assets/missing-abc123.js",
        "/assets/",
        "/assets/foo",
        "/Pebble",
        "/settings//x",
        "/../index.html",
        "/%2e%2e/index.html",
        "/missing.js/",
        "/icons/missing.png",
    ] {
        let response = get(path).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        assert_eq!(
            header(response.headers(), header::CACHE_CONTROL),
            Some("no-store"),
            "{path}"
        );
        let content_type = header(response.headers(), header::CONTENT_TYPE);
        assert!(
            !content_type.is_some_and(|value| value.contains("html")),
            "{path}: {content_type:?}"
        );
        assert_security_headers(response.headers());
        assert!(body(response).await.is_empty(), "{path}");
    }
}

#[tokio::test]
async fn socketio_unknown_path_is_not_index_html() {
    let response = get("/socket.io/x").await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let content_type = header(response.headers(), header::CONTENT_TYPE);
    assert!(
        !content_type.is_some_and(|value| value.contains("html")),
        "{content_type:?}"
    );
    let body = body(response).await;
    assert!(
        !String::from_utf8_lossy(&body).contains("index.html"),
        "{}",
        String::from_utf8_lossy(&body)
    );
}

#[tokio::test]
async fn head_has_headers_and_an_empty_body() {
    let response = send(Method::HEAD, "/assets/app-abc123.js", &[]).await;
    assert_eq!(response.status(), StatusCode::OK);
    let length = fixture("assets/app-abc123.js").len().to_string();
    assert_eq!(
        header(response.headers(), header::CONTENT_LENGTH),
        Some(length.as_str())
    );
    assert_eq!(
        header(response.headers(), header::CACHE_CONTROL),
        Some("public, max-age=31536000, immutable")
    );
    assert_security_headers(response.headers());
    assert!(body(response).await.is_empty());
}

#[tokio::test]
async fn other_methods_are_405() {
    // OPTIONS is answered by the router-wide CORS layer (200) before the UI sees it.
    for method in [Method::POST, Method::PUT, Method::DELETE] {
        for path in ["/", "/settings/x"] {
            let response = send(method.clone(), path, &[]).await;
            assert_eq!(
                response.status(),
                StatusCode::METHOD_NOT_ALLOWED,
                "{method} {path}"
            );
            assert_eq!(header(response.headers(), header::ALLOW), Some("GET, HEAD"));
            assert_eq!(
                header(response.headers(), header::CACHE_CONTROL),
                Some("no-store")
            );
            assert!(header(response.headers(), header::ETAG).is_none());
            assert_security_headers(response.headers());
        }
    }
}

#[tokio::test]
async fn matching_etag_is_304() {
    let first = get("/assets/app-abc123.js").await;
    let etag = header(first.headers(), header::ETAG)
        .expect("etag")
        .to_owned();
    assert!(
        etag.starts_with('"') && etag.ends_with('"') && etag.len() == 66,
        "{etag}"
    );

    let weak = format!("W/{etag}");
    let list = format!("\"other\", {etag}");
    for value in [etag.as_str(), weak.as_str(), list.as_str(), "*"] {
        let response = send(
            Method::GET,
            "/assets/app-abc123.js",
            &[(header::IF_NONE_MATCH, value)],
        )
        .await;
        assert_eq!(response.status(), StatusCode::NOT_MODIFIED, "{value}");
        assert_eq!(
            header(response.headers(), header::ETAG),
            Some(etag.as_str())
        );
        assert_eq!(
            header(response.headers(), header::CACHE_CONTROL),
            Some("public, max-age=31536000, immutable")
        );
        assert_security_headers(response.headers());
        assert!(body(response).await.is_empty());
    }

    let stale = send(
        Method::GET,
        "/assets/app-abc123.js",
        &[(header::IF_NONE_MATCH, "\"other\"")],
    )
    .await;
    assert_eq!(stale.status(), StatusCode::OK);
}

#[tokio::test]
async fn never_304_for_404_or_405() {
    let missing = send(Method::GET, "/missing.js", &[(header::IF_NONE_MATCH, "*")]).await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    let post = send(Method::POST, "/", &[(header::IF_NONE_MATCH, "*")]).await;
    assert_eq!(post.status(), StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn healthz_is_unaffected_by_the_ui() {
    let response = get("/healthz").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        header(response.headers(), header::CONTENT_TYPE),
        Some("application/json")
    );
    assert!(header(response.headers(), header::CONTENT_SECURITY_POLICY).is_none());
    let json: serde_json::Value = serde_json::from_slice(&body(response).await).expect("JSON body");
    assert_eq!(json, serde_json::json!({ "status": "ok" }));
}
