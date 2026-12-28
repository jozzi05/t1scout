//! The real web build embedded in the binary (`embed-ui` feature). Needs `web/dist`: run with
//! `mise run test:server:embedded` after `mise run build`.
#![cfg(feature = "embed-ui")]
#![allow(
    clippy::expect_used,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

mod common;

use axum::body::{Body, Bytes};
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use http_body_util::BodyExt;
use rust_embed::RustEmbed;
use tower::ServiceExt;

use crate::common::TestEnv;

/// Same folder as the binary's embed, read here to list what was built.
#[derive(RustEmbed)]
#[folder = "../../web/dist"]
#[allow_missing = true]
struct Dist;

async fn get(uri: &str) -> Response {
    let env = TestEnv::new().await;
    env.router()
        .oneshot(
            Request::builder()
                .uri(uri)
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("router should respond")
}

async fn bytes(response: Response) -> Bytes {
    response
        .into_body()
        .collect()
        .await
        .expect("body should read")
        .to_bytes()
}

async fn text(response: Response) -> String {
    String::from_utf8(bytes(response).await.to_vec()).expect("UTF-8 body")
}

/// Values of `attr="..."` in `html`.
fn attribute_values<'a>(html: &'a str, attr: &str) -> Vec<&'a str> {
    let needle = format!("{attr}=\"");
    html.match_indices(&needle)
        .filter_map(|(at, _)| {
            let rest = html.get(at + needle.len()..)?;
            rest.split_once('"').map(|(value, _)| value)
        })
        .collect()
}

#[test]
fn embedded_ui_is_complete() {
    assert_eq!(t1scout::ui::check_embedded(), Ok(()));
}

#[tokio::test]
async fn root_serves_the_built_index() {
    let response = get("/").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(text(response).await.contains("<div id=\"root\"></div>"));
}

fn content_type(response: &Response) -> String {
    response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned()
}

/// Every root-absolute `src`/`href` in index.html (manifest, icons, scripts, styles) is served as a file,
/// never as the HTML fallback.
#[tokio::test]
async fn every_file_referenced_by_index_is_served() {
    let html = text(get("/").await).await;
    let referenced: Vec<&str> = attribute_values(&html, "src")
        .into_iter()
        .chain(attribute_values(&html, "href"))
        .filter(|value| value.starts_with('/') && !value.starts_with("//"))
        .collect();
    assert!(
        referenced.iter().any(|path| path.starts_with("/assets/")),
        "index.html references no hashed assets: {referenced:?}"
    );
    assert_eq!(
        referenced
            .iter()
            .filter(|path| **path == "/manifest.webmanifest")
            .count(),
        1,
        "index.html must link the manifest exactly once: {referenced:?}"
    );
    for path in referenced {
        let response = get(path).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let content_type = content_type(&response);
        assert!(!content_type.contains("html"), "{path}: {content_type}");
    }
}

#[tokio::test]
async fn manifest_and_every_icon_it_lists_are_embedded() {
    let manifest = Dist::get("manifest.webmanifest").expect("manifest.webmanifest is embedded");
    let manifest: serde_json::Value =
        serde_json::from_slice(&manifest.data).expect("manifest is JSON");
    assert_eq!(
        manifest.get("lang").and_then(serde_json::Value::as_str),
        Some("en"),
        "shipped manifest lang"
    );
    assert!(
        manifest.get("description").is_none(),
        "shipped manifest must not include description"
    );
    let icons = manifest
        .get("icons")
        .and_then(serde_json::Value::as_array)
        .expect("manifest lists icons");
    assert!(!icons.is_empty(), "manifest lists no icons");
    for icon in icons {
        let src = icon
            .get("src")
            .and_then(serde_json::Value::as_str)
            .expect("icon has a src");
        let name = src.strip_prefix('/').expect("icon src is root-absolute");
        assert!(Dist::get(name).is_some(), "{src} is not embedded");
        let response = get(src).await;
        assert_eq!(response.status(), StatusCode::OK, "{src}");
        let content_type = content_type(&response);
        assert!(
            content_type == "image/png" || content_type == "image/svg+xml",
            "{src}: {content_type}"
        );
    }
}

#[tokio::test]
async fn vite_build_manifest_is_embedded_but_not_served() {
    assert!(
        Dist::get(".vite/manifest.json").is_some(),
        ".vite/manifest.json is not embedded"
    );
    let response = get("/.vite/manifest.json").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn service_worker_is_embedded_and_served_with_js_content_type() {
    assert!(Dist::get("sw.js").is_some(), "sw.js is not embedded");
    let response = get("/sw.js").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(content_type(&response), "text/javascript; charset=utf-8");
    assert_eq!(
        response
            .headers()
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("no-cache")
    );
}

#[tokio::test]
async fn every_embedded_file_is_served() {
    let names: Vec<String> = Dist::iter().map(|name| name.into_owned()).collect();
    assert!(
        names.iter().any(|name| name == "index.html"),
        "index.html is not embedded: {names:?}"
    );
    assert!(
        names.iter().any(|name| name == "sw.js"),
        "sw.js is not embedded: {names:?}"
    );
    // Hidden paths such as `.vite/manifest.json` are embedded but not served (see above).
    for name in names
        .into_iter()
        .filter(|name| !name.split('/').any(|segment| segment.starts_with('.')))
    {
        let file = Dist::get(&name).expect("embedded file");
        let response = get(&format!("/{name}")).await;
        assert_eq!(response.status(), StatusCode::OK, "{name}");
        let body = bytes(response).await;
        assert_eq!(body.as_ref(), file.data.as_ref(), "{name}");
    }
}

#[test]
fn service_worker_has_its_precache_list_injected() {
    let sw = Dist::get("sw.js").expect("sw.js is embedded");
    let source = std::str::from_utf8(&sw.data).expect("sw.js is UTF-8");
    assert!(
        !source.contains("self.__WB_MANIFEST"),
        "sw.js still contains the injectManifest placeholder"
    );
    assert!(
        !source.contains(".vite/"),
        "sw.js precaches the Vite build manifest"
    );
}

#[test]
fn hashed_assets_only_and_no_source_maps() {
    let names: Vec<String> = Dist::iter().map(|name| name.into_owned()).collect();
    assert!(names.iter().any(|name| name == "index.html"));
    for name in &names {
        assert!(!name.ends_with(".map"), "source map embedded: {name}");
        if let Some(file) = name.strip_prefix("assets/") {
            let (stem, extension) = file.rsplit_once('.').expect("asset has an extension");
            // Vite's `[name]-[hash]`: the hash may itself contain `-` and `_`.
            let hashed = stem.match_indices('-').any(|(at, _)| {
                stem.get(at + 1..).is_some_and(|hash| {
                    hash.len() >= 8
                        && hash
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                })
            });
            assert!(
                hashed
                    && !extension.is_empty()
                    && extension
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()),
                "asset name is not content-hashed: {name}"
            );
        }
    }
}

#[tokio::test]
async fn index_has_no_inline_scripts() {
    let html = text(get("/").await).await;
    for (at, _) in html.match_indices("<script") {
        let tag_end = html
            .get(at..)
            .and_then(|rest| rest.find('>'))
            .expect("tag ends");
        let tag = html.get(at..at + tag_end).expect("tag");
        assert!(
            tag.contains(" src=\""),
            "inline script in index.html: {tag}"
        );
    }
}
