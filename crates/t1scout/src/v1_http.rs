//! In-crate probe for the v1 request and response layers: gzip inflate, body caps, CORS, formats.
#![allow(
    clippy::expect_used,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

use std::io::Write;

use axum::Json;
use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use axum::response::Response;
use axum::routing::{get, post};
use flate2::Compression;
use flate2::write::GzEncoder;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

use t1scout_nightscout::v1::{
    EntriesFormat, EntriesTextWriter, MAX_BODY_BYTES, TextCell, V1Body, V1Payload,
    negotiate_entries,
};

use crate::config::DATABASE_FILE_NAME;
use crate::store::Store;
use crate::{AppState, ClientIpSource, http_layers, with_v1_suffix};

const PROBE_PATH: &str = "/api/v1/probe-body";
const PROBE_ENTRIES: &str = "/api/v1/probe-entries";
const PROBE_JSON: &str = "/api/v1/probe-json";

async fn probe_post(V1Body(body): V1Body) -> Json<Value> {
    Json(json!({ "n": body.len() }))
}

fn probe_json() -> Value {
    json!([
        {
            "dateString": "2026-01-15T03:15:00.000Z",
            "date": 1768446900000_u64,
            "sgv": 106,
            "direction": "SingleUp",
            "device": "synthetic-cgm"
        },
        {
            "dateString": "2026-01-15T03:10:00.000Z",
            "date": 1768446600000_u64,
            "sgv": 96,
            "direction": "FortyFiveUp",
            "device": "synthetic-cgm"
        }
    ])
}

async fn probe_get(headers: HeaderMap) -> V1Payload {
    match negotiate_entries(headers.get(header::ACCEPT)) {
        EntriesFormat::Json => V1Payload::negotiated_json(probe_json()),
        EntriesFormat::Text(format) => {
            let date_a = serde_json::Number::from(1_768_446_900_000_u64);
            let sgv_a = serde_json::Number::from(106);
            let date_b = serde_json::Number::from(1_768_446_600_000_u64);
            let sgv_b = serde_json::Number::from(96);
            let mut writer = EntriesTextWriter::new(format);
            writer.push_row([
                TextCell::Text("2026-01-15T03:15:00.000Z"),
                TextCell::Number(&date_a),
                TextCell::Number(&sgv_a),
                TextCell::Text("SingleUp"),
                TextCell::Text("synthetic-cgm"),
            ]);
            writer.push_row([
                TextCell::Text("2026-01-15T03:10:00.000Z"),
                TextCell::Number(&date_b),
                TextCell::Number(&sgv_b),
                TextCell::Text("FortyFiveUp"),
                TextCell::Text("synthetic-cgm"),
            ]);
            V1Payload::text(format, Body::from(writer.finish()))
        }
    }
}

async fn probe_json_only() -> V1Payload {
    V1Payload::json(probe_json())
}

fn probe_app() -> Router {
    with_v1_suffix(http_layers(
        Router::new()
            .route(PROBE_PATH, post(probe_post))
            .route(PROBE_ENTRIES, get(probe_get))
            .route(PROBE_JSON, get(probe_json_only)),
    ))
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes).expect("gzip write");
    encoder.finish().expect("gzip finish")
}

async fn send(app: Router, request: Request<Body>) -> Response {
    app.oneshot(request).await.expect("router should respond")
}

async fn body_bytes(response: Response) -> Vec<u8> {
    response
        .into_body()
        .collect()
        .await
        .expect("body should read")
        .to_bytes()
        .to_vec()
}

async fn production_router() -> (TempDir, Router) {
    let dir = TempDir::new().expect("temp dir");
    let store = Store::open(&dir.path().join(DATABASE_FILE_NAME))
        .await
        .expect("store");
    let state = AppState::load(
        store,
        crate::auth::test_mac(1),
        crate::auth::ApiSecretState::none(),
        std::sync::Arc::new(t1scout_core::clock::DriftWarner::new()),
        None,
        t1scout_core::time::EpochMillis::new(1_768_464_000_000),
    )
    .await
    .expect("legacy flags");
    let app = crate::try_router(state, ClientIpSource::ConnectInfo).expect("router should build");
    (dir, app)
}

fn header_str(response: &Response, name: header::HeaderName) -> Option<&str> {
    response
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
}

#[tokio::test]
async fn gzip_post_body_is_inflated() {
    let plain = b"synthetic-gzip-body";
    let response = send(
        probe_app(),
        Request::builder()
            .method(Method::POST)
            .uri(PROBE_PATH)
            .header(header::CONTENT_ENCODING, "gzip")
            .body(Body::from(gzip(plain)))
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let json: Value = serde_json::from_slice(&body_bytes(response).await).expect("json");
    assert_eq!(json, json!({ "n": plain.len() }));
}

#[tokio::test]
async fn gzip_bomb_over_16_mib_is_413_json() {
    let inflated = vec![0_u8; MAX_BODY_BYTES + 1];
    let response = send(
        probe_app(),
        Request::builder()
            .method(Method::POST)
            .uri(PROBE_PATH)
            .header(header::CONTENT_ENCODING, "gzip")
            .body(Body::from(gzip(&inflated)))
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(
        header_str(&response, header::CONTENT_TYPE),
        Some("application/json; charset=utf-8")
    );
    let json: Value = serde_json::from_slice(&body_bytes(response).await).expect("json");
    assert_eq!(
        json,
        json!({"error":{"message":"request entity too large","status":413}})
    );
}

#[tokio::test]
async fn plain_body_over_16_mib_is_413() {
    let over = MAX_BODY_BYTES + 1;
    let response = send(
        probe_app(),
        Request::builder()
            .method(Method::POST)
            .uri(PROBE_PATH)
            .header(header::CONTENT_LENGTH, over)
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(
        header_str(&response, header::CONTENT_TYPE),
        Some("text/plain; charset=utf-8")
    );
    assert_eq!(body_bytes(response).await, b"length limit exceeded");
}

#[tokio::test]
async fn chunked_plain_body_over_16_mib_is_413_json() {
    let chunk = axum::body::Bytes::from(vec![0_u8; 1024 * 1024]);
    let stream = futures_util::stream::iter((0..17).map({
        let chunk = chunk.clone();
        move |_| Ok::<_, std::convert::Infallible>(chunk.clone())
    }));
    let response = send(
        probe_app(),
        Request::builder()
            .method(Method::POST)
            .uri(PROBE_PATH)
            .body(Body::from_stream(stream))
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(
        header_str(&response, header::CONTENT_TYPE),
        Some("application/json; charset=utf-8")
    );
    let json: Value = serde_json::from_slice(&body_bytes(response).await).expect("json");
    assert_eq!(
        json,
        json!({"error":{"message":"request entity too large","status":413}})
    );
}

#[tokio::test]
async fn corrupt_gzip_is_400_json() {
    let response = send(
        probe_app(),
        Request::builder()
            .method(Method::POST)
            .uri(PROBE_PATH)
            .header(header::CONTENT_ENCODING, "gzip")
            .body(Body::from("not-a-gzip-stream"))
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let json: Value = serde_json::from_slice(&body_bytes(response).await).expect("json");
    assert_eq!(
        json,
        json!({"error":{"message":"invalid request body","status":400}})
    );
}

#[tokio::test]
async fn unknown_content_encoding_is_415() {
    let response = send(
        probe_app(),
        Request::builder()
            .method(Method::POST)
            .uri(PROBE_PATH)
            .header(header::CONTENT_ENCODING, "deflate")
            .body(Body::from("synthetic"))
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    let accept = header_str(&response, header::ACCEPT_ENCODING).unwrap_or("");
    assert!(
        accept.split(',').any(|part| part.trim() == "gzip"),
        "Accept-Encoding should list gzip, got {accept}"
    );
    assert!(body_bytes(response).await.is_empty());
}

#[tokio::test]
async fn cors_get_sets_allow_origin() {
    let (_dir, app) = production_router().await;
    let response = send(
        app,
        Request::builder()
            .method(Method::GET)
            .uri("/healthz")
            .header(header::ORIGIN, "https://compat.example")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        header_str(&response, header::ACCESS_CONTROL_ALLOW_ORIGIN),
        Some("*")
    );
    assert!(
        response
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_CREDENTIALS)
            .is_none()
    );
    assert!(
        response
            .headers()
            .get("access-control-allow-private-network")
            .is_none()
    );
}

#[tokio::test]
async fn cors_options_returns_200_with_three_headers_no_credentials() {
    let (_dir, app) = production_router().await;
    let response = send(
        app,
        Request::builder()
            .method(Method::OPTIONS)
            .uri("/healthz")
            .header(header::ORIGIN, "https://compat.example")
            .header(header::ACCESS_CONTROL_REQUEST_METHOD, "GET")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        header_str(&response, header::ACCESS_CONTROL_ALLOW_ORIGIN),
        Some("*")
    );
    let methods = header_str(&response, header::ACCESS_CONTROL_ALLOW_METHODS).unwrap_or("");
    assert!(methods.contains("GET"), "{methods}");
    assert!(methods.contains("POST"), "{methods}");
    let headers = header_str(&response, header::ACCESS_CONTROL_ALLOW_HEADERS).unwrap_or("");
    assert!(
        headers.to_ascii_lowercase().contains("content-type"),
        "{headers}"
    );
    assert!(
        headers.to_ascii_lowercase().contains("authorization"),
        "{headers}"
    );
    assert!(
        headers.to_ascii_lowercase().contains("content-length"),
        "{headers}"
    );
    assert!(
        headers.to_ascii_lowercase().contains("x-requested-with"),
        "{headers}"
    );
    assert!(
        response
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_CREDENTIALS)
            .is_none()
    );
    assert!(
        response
            .headers()
            .get("access-control-allow-private-network")
            .is_none()
    );
}

#[tokio::test]
async fn limit_413_still_has_nosniff() {
    let (_dir, app) = production_router().await;
    let over = MAX_BODY_BYTES + 1;
    // The wire cap answers before routing, so `/healthz` is enough; the probe is not mounted here.
    let response = send(
        app,
        Request::builder()
            .method(Method::POST)
            .uri("/healthz")
            .header(header::CONTENT_LENGTH, over)
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(
        header_str(&response, header::X_CONTENT_TYPE_OPTIONS),
        Some("nosniff")
    );
}

#[tokio::test]
async fn healthz_still_ok_with_new_layers() {
    let (_dir, app) = production_router().await;
    let response = send(
        app,
        Request::builder()
            .uri("/healthz")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let json: Value = serde_json::from_slice(&body_bytes(response).await).expect("json");
    assert_eq!(json, json!({ "status": "ok" }));
}

#[tokio::test]
async fn api_unknown_path_still_404() {
    let (_dir, app) = production_router().await;
    let response = send(
        app,
        Request::builder()
            .uri("/api/v1/nope")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

const PROBE_TSV_BODY: &[u8] = b"\"2026-01-15T03:15:00.000Z\"\t1768446900000\t106\t\"SingleUp\"\t\"synthetic-cgm\"\r\n\"2026-01-15T03:10:00.000Z\"\t1768446600000\t96\t\"FortyFiveUp\"\t\"synthetic-cgm\"";
const PROBE_CSV_BODY: &[u8] = b"\"2026-01-15T03:15:00.000Z\",1768446900000,106,\"SingleUp\",\"synthetic-cgm\"\r\n\"2026-01-15T03:10:00.000Z\",1768446600000,96,\"FortyFiveUp\",\"synthetic-cgm\"";

#[tokio::test]
async fn probe_get_json_suffix_returns_json() {
    let response = send(
        probe_app(),
        Request::builder()
            .uri("/api/v1/probe-entries.json")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        header_str(&response, header::CONTENT_TYPE),
        Some("application/json; charset=utf-8")
    );
    let json: Value = serde_json::from_slice(&body_bytes(response).await).expect("json");
    assert_eq!(json, probe_json());
}

#[tokio::test]
async fn probe_get_no_accept_is_text_plain_tsv() {
    let response = send(
        probe_app(),
        Request::builder()
            .uri(PROBE_ENTRIES)
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        header_str(&response, header::CONTENT_TYPE),
        Some("text/plain; charset=utf-8")
    );
    assert_eq!(header_str(&response, header::VARY), Some("Accept"));
    assert_eq!(body_bytes(response).await, PROBE_TSV_BODY);
}

#[tokio::test]
async fn probe_get_csv_suffix_returns_csv() {
    let response = send(
        probe_app(),
        Request::builder()
            .uri("/api/v1/probe-entries.csv")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        header_str(&response, header::CONTENT_TYPE),
        Some("text/csv; charset=utf-8")
    );
    assert_eq!(body_bytes(response).await, PROBE_CSV_BODY);
}

#[tokio::test]
async fn probe_get_tsv_suffix_content_type() {
    let response = send(
        probe_app(),
        Request::builder()
            .uri("/api/v1/probe-entries.tsv")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        header_str(&response, header::CONTENT_TYPE),
        Some("text/tab-separated-values; charset=utf-8")
    );
    assert_eq!(body_bytes(response).await, PROBE_TSV_BODY);
}

#[tokio::test]
async fn probe_get_html_suffix_returns_json() {
    let response = send(
        probe_app(),
        Request::builder()
            .uri("/api/v1/probe-entries.html")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        header_str(&response, header::CONTENT_TYPE),
        Some("application/json; charset=utf-8")
    );
    let json: Value = serde_json::from_slice(&body_bytes(response).await).expect("json");
    assert_eq!(json, probe_json());
}

#[tokio::test]
async fn probe_get_accept_json_without_suffix() {
    let response = send(
        probe_app(),
        Request::builder()
            .uri(PROBE_ENTRIES)
            .header(header::ACCEPT, "application/json")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        header_str(&response, header::CONTENT_TYPE),
        Some("application/json; charset=utf-8")
    );
    let json: Value = serde_json::from_slice(&body_bytes(response).await).expect("json");
    assert_eq!(json, probe_json());
}

#[tokio::test]
async fn negotiated_response_has_vary_accept() {
    let response = send(
        probe_app(),
        Request::builder()
            .uri(PROBE_ENTRIES)
            .header(header::ACCEPT, "application/json")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(header_str(&response, header::VARY), Some("Accept"));
}

#[tokio::test]
async fn probe_json_only_ignores_csv_suffix() {
    let response = send(
        probe_app(),
        Request::builder()
            .uri("/api/v1/probe-json.csv")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        header_str(&response, header::CONTENT_TYPE),
        Some("application/json; charset=utf-8")
    );
    let json: Value = serde_json::from_slice(&body_bytes(response).await).expect("json");
    assert_eq!(json, probe_json());
}

#[tokio::test]
async fn disabled_v1_suffix_path_equals_unknown() {
    let (_dir, app) = production_router().await;
    let suffix = send(
        app.clone(),
        Request::builder()
            .uri("/api/v1/entries.json")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    let unknown = send(
        app,
        Request::builder()
            .uri("/api/v1/never-registered")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(suffix.status(), unknown.status());
    assert_eq!(suffix.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        header_str(&suffix, header::CONTENT_TYPE),
        header_str(&unknown, header::CONTENT_TYPE)
    );
    assert_eq!(
        header_str(&suffix, header::X_CONTENT_TYPE_OPTIONS),
        header_str(&unknown, header::X_CONTENT_TYPE_OPTIONS)
    );
    assert_eq!(
        header_str(&suffix, header::ACCESS_CONTROL_ALLOW_ORIGIN),
        header_str(&unknown, header::ACCESS_CONTROL_ALLOW_ORIGIN)
    );
    assert_eq!(body_bytes(suffix).await, body_bytes(unknown).await);
}
