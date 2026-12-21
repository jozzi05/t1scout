//! The real web build embedded in the binary (`embed-ui` feature). Needs `web/dist`: run with
//! `mise run test:server:embedded` after `mise run build`.
#![cfg(feature = "embed-ui")]
#![allow(
    clippy::expect_used,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

mod common;

use axum::body::Body;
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

async fn text(response: Response) -> String {
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body should read")
        .to_bytes();
    String::from_utf8(bytes.to_vec()).expect("UTF-8 body")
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

#[tokio::test]
async fn every_asset_referenced_by_index_is_served() {
    let html = text(get("/").await).await;
    let referenced: Vec<&str> = attribute_values(&html, "src")
        .into_iter()
        .chain(attribute_values(&html, "href"))
        .filter(|value| value.starts_with("/assets/"))
        .collect();
    assert!(!referenced.is_empty(), "index.html references no assets");
    for path in referenced {
        let response = get(path).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        assert!(
            !content_type.starts_with("text/html"),
            "{path}: {content_type}"
        );
    }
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
