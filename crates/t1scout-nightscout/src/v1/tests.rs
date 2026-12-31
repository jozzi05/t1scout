use axum::body::to_bytes;
use axum::http::{HeaderValue, Uri, header};
use axum::response::IntoResponse;
use serde_json::Number;

use super::suffix::{Suffix, rewrite_uri, rewrite_v1_suffix};
use super::{
    EntriesFormat, EntriesTextWriter, TextCell, TextFormat, V1Error, V1Payload, negotiate_entries,
};
use crate::pipeline::PipelineError;
use crate::v1_query::ParseError;
use crate::v1_query::error::OperatorWhere;

async fn json_of(error: V1Error) -> (u16, String, serde_json::Value) {
    let response = error.into_response();
    let status = response.status().as_u16();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let bytes = to_bytes(response.into_body(), 64 * 1024)
        .await
        .expect("error body");
    let json = serde_json::from_slice(&bytes).expect("error JSON");
    (status, content_type, json)
}

fn accept(value: &'static str) -> HeaderValue {
    HeaderValue::from_static(value)
}

fn recorded_csv_rows() -> [(&'static str, Number, Number, &'static str, &'static str); 3] {
    [
        (
            "2026-01-15T03:15:00.000Z",
            Number::from(1_768_446_900_000_u64),
            Number::from(106),
            "SingleUp",
            "synthetic-cgm",
        ),
        (
            "2026-01-15T03:10:00.000Z",
            Number::from(1_768_446_600_000_u64),
            Number::from(96),
            "FortyFiveUp",
            "synthetic-cgm",
        ),
        (
            "2026-01-15T03:05:00.000Z",
            Number::from(1_768_446_300_000_u64),
            Number::from(89),
            "Flat",
            "synthetic-cgm",
        ),
    ]
}

fn encode_rows(format: TextFormat) -> Vec<u8> {
    let mut writer = EntriesTextWriter::new(format);
    for (date_string, date, sgv, direction, device) in recorded_csv_rows() {
        writer.push_row([
            TextCell::Text(date_string),
            TextCell::Number(&date),
            TextCell::Number(&sgv),
            TextCell::Text(direction),
            TextCell::Text(device),
        ]);
    }
    writer.finish()
}

#[test]
fn suffix_json_maps_to_application_json() {
    assert_eq!(
        rewrite_v1_suffix("/api/v1/entries.json"),
        Some(("/api/v1/entries".to_owned(), "application/json"))
    );
    assert_eq!(Suffix::parse("json"), Some(Suffix::Json));
    assert_eq!(Suffix::Json.accept_value(), "application/json");
}

#[test]
fn suffix_tsv_csv_txt_html_map() {
    assert_eq!(
        rewrite_v1_suffix("/api/v1/entries.tsv"),
        Some(("/api/v1/entries".to_owned(), "text/tab-separated-values"))
    );
    assert_eq!(
        rewrite_v1_suffix("/api/v1/entries.csv"),
        Some(("/api/v1/entries".to_owned(), "text/csv"))
    );
    assert_eq!(
        rewrite_v1_suffix("/api/v1/entries.txt"),
        Some(("/api/v1/entries".to_owned(), "text/plain"))
    );
    assert_eq!(
        rewrite_v1_suffix("/api/v1/entries.html"),
        Some(("/api/v1/entries".to_owned(), "text/html"))
    );
}

#[test]
fn suffix_uppercase_left_in_path() {
    // Nightscout looks up `getType[match[1]]` with lower-case keys, so `.JSON` is left in the path.
    assert_eq!(rewrite_v1_suffix("/api/v1/entries.JSON"), None);
    assert_eq!(Suffix::parse("JSON"), None);
}

#[test]
fn suffix_unknown_left_in_path() {
    assert_eq!(rewrite_v1_suffix("/api/v1/entries.foo"), None);
    assert_eq!(Suffix::parse("foo"), None);
}

#[test]
fn suffix_only_on_last_segment() {
    assert_eq!(
        rewrite_v1_suffix("/api/v1/entries/sgv.json"),
        Some(("/api/v1/entries/sgv".to_owned(), "application/json"))
    );
    assert_eq!(rewrite_v1_suffix("/api/v1/entries.json/sgv"), None);
    assert_eq!(rewrite_v1_suffix("/api/v1/"), None);
}

#[test]
fn suffix_keeps_query_string() {
    let uri: Uri = "/api/v1/entries.json?count=2&find[date][$gte]=1768435200000"
        .parse()
        .expect("uri");
    let (rewritten, accept) = rewrite_uri(&uri).expect("rewrite");
    assert_eq!(rewritten.path(), "/api/v1/entries");
    assert_eq!(
        rewritten.query(),
        Some("count=2&find[date][$gte]=1768435200000")
    );
    assert_eq!(accept, "application/json");
}

#[test]
fn negotiate_missing_or_empty_accept_is_plain() {
    assert_eq!(
        negotiate_entries(None),
        EntriesFormat::Text(TextFormat::Plain)
    );
    assert_eq!(
        negotiate_entries(Some(&HeaderValue::from_static(""))),
        EntriesFormat::Text(TextFormat::Plain)
    );
}

#[test]
fn negotiate_star_is_plain() {
    assert_eq!(
        negotiate_entries(Some(&accept("*/*"))),
        EntriesFormat::Text(TextFormat::Plain)
    );
}

#[test]
fn negotiate_application_json_is_json() {
    assert_eq!(
        negotiate_entries(Some(&accept("application/json"))),
        EntriesFormat::Json
    );
}

#[test]
fn negotiate_axios_default_is_json() {
    assert_eq!(
        negotiate_entries(Some(&accept("application/json, text/plain, */*"))),
        EntriesFormat::Json
    );
}

#[test]
fn negotiate_text_html_is_json() {
    assert_eq!(
        negotiate_entries(Some(&accept("text/html"))),
        EntriesFormat::Json
    );
}

#[test]
fn negotiate_tsv_csv_plain() {
    assert_eq!(
        negotiate_entries(Some(&accept("text/tab-separated-values"))),
        EntriesFormat::Text(TextFormat::Tsv)
    );
    assert_eq!(
        negotiate_entries(Some(&accept("text/csv"))),
        EntriesFormat::Text(TextFormat::Csv)
    );
    assert_eq!(
        negotiate_entries(Some(&accept("text/plain"))),
        EntriesFormat::Text(TextFormat::Plain)
    );
}

#[test]
fn negotiate_unparsable_accept_is_json() {
    assert_eq!(
        negotiate_entries(Some(&accept("not a media type"))),
        EntriesFormat::Json
    );
}

#[test]
fn render_csv_matches_recorded_v1_entries_021() {
    let body = encode_rows(TextFormat::Csv);
    assert_eq!(
        body,
        b"\"2026-01-15T03:15:00.000Z\",1768446900000,106,\"SingleUp\",\"synthetic-cgm\"\r\n\"2026-01-15T03:10:00.000Z\",1768446600000,96,\"FortyFiveUp\",\"synthetic-cgm\"\r\n\"2026-01-15T03:05:00.000Z\",1768446300000,89,\"Flat\",\"synthetic-cgm\""
    );
}

#[test]
fn render_tab_separator() {
    let body = encode_rows(TextFormat::Tsv);
    assert_eq!(
        body,
        b"\"2026-01-15T03:15:00.000Z\"\t1768446900000\t106\t\"SingleUp\"\t\"synthetic-cgm\"\r\n\"2026-01-15T03:10:00.000Z\"\t1768446600000\t96\t\"FortyFiveUp\"\t\"synthetic-cgm\"\r\n\"2026-01-15T03:05:00.000Z\"\t1768446300000\t89\t\"Flat\"\t\"synthetic-cgm\""
    );
}

#[test]
fn render_null_is_two_quotes() {
    let mut writer = EntriesTextWriter::new(TextFormat::Csv);
    writer.push_row([
        TextCell::Text("2026-01-15T03:15:00.000Z"),
        TextCell::Null,
        TextCell::Null,
        TextCell::Null,
        TextCell::Null,
    ]);
    assert_eq!(
        writer.finish(),
        b"\"2026-01-15T03:15:00.000Z\",\"\",\"\",\"\",\"\""
    );
}

#[test]
fn render_missing_is_empty() {
    let mut writer = EntriesTextWriter::new(TextFormat::Csv);
    writer.push_row([
        TextCell::Text("2026-01-15T03:15:00.000Z"),
        TextCell::Missing,
        TextCell::Missing,
        TextCell::Missing,
        TextCell::Missing,
    ]);
    assert_eq!(writer.finish(), b"\"2026-01-15T03:15:00.000Z\",,,,");
}

#[test]
fn render_zero_rows_is_empty_body() {
    let writer = EntriesTextWriter::new(TextFormat::Plain);
    assert!(writer.finish().is_empty());
}

#[tokio::test]
async fn error_query_bad_count_has_description() {
    let (status, content_type, body) = json_of(V1Error::Query(ParseError::BadCountRead)).await;
    assert_eq!(status, 400);
    assert_eq!(content_type, "application/json; charset=utf-8");
    assert_eq!(
        body,
        serde_json::json!({
            "status": 400,
            "message": "Bad count",
            "description": "count must be a whole number of documents, 0 or greater"
        })
    );
}

#[tokio::test]
async fn error_query_operator_omits_description() {
    let (status, content_type, body) = json_of(V1Error::Query(ParseError::unsupported(
        "$nor",
        OperatorWhere::Query,
    )))
    .await;
    assert_eq!(status, 400);
    assert_eq!(content_type, "application/json; charset=utf-8");
    assert_eq!(body["status"], 400);
    assert!(body.get("description").is_none());
    assert!(
        body["message"]
            .as_str()
            .is_some_and(|message| message.contains("$nor"))
    );
}

#[tokio::test]
async fn error_syntax_uses_parser_shape() {
    let (status, content_type, body) = json_of(V1Error::Pipeline(PipelineError::Syntax {
        line: 1,
        column: 9,
    }))
    .await;
    assert_eq!(status, 400);
    assert_eq!(content_type, "application/json; charset=utf-8");
    assert_eq!(
        body,
        serde_json::json!({"error":{"message":"malformed JSON at line 1 column 9","status":400}})
    );
}

#[tokio::test]
async fn error_never_echoes_token() {
    let error = V1Error::Query(ParseError::BadValue);
    let text = error.to_string();
    let (_, _, body) = json_of(error).await;
    let json = body.to_string();
    for haystack in [&text, &json] {
        assert!(!haystack.contains("token"));
        assert!(!haystack.contains("secret"));
        assert!(!haystack.contains("not-a-real-token"));
    }
}

#[tokio::test]
async fn error_413_shape() {
    let (status, content_type, body) = json_of(V1Error::PayloadTooLarge).await;
    assert_eq!(status, 413);
    assert_eq!(content_type, "application/json; charset=utf-8");
    assert_eq!(
        body,
        serde_json::json!({"error":{"message":"request entity too large","status":413}})
    );
}

#[tokio::test]
async fn error_corrupt_body_400_shape() {
    let (status, content_type, body) = json_of(V1Error::CorruptBody).await;
    assert_eq!(status, 400);
    assert_eq!(content_type, "application/json; charset=utf-8");
    assert_eq!(
        body,
        serde_json::json!({"error":{"message":"invalid request body","status":400}})
    );
}

#[tokio::test]
async fn error_500_hides_internals() {
    let (status, content_type, body) = json_of(V1Error::Internal(
        "sqlite exploded: token=not-a-real-secret".into(),
    ))
    .await;
    assert_eq!(status, 500);
    assert_eq!(content_type, "application/json; charset=utf-8");
    assert_eq!(
        body,
        serde_json::json!({"error":{"message":"Internal Server Error","status":500}})
    );
    let text = body.to_string();
    assert!(!text.contains("sqlite"));
    assert!(!text.contains("token"));
    assert!(!text.contains("secret"));
}

#[tokio::test]
async fn error_mongo_shape() {
    let (status, content_type, body) = json_of(V1Error::Mongo).await;
    assert_eq!(status, 500);
    assert!(
        content_type.starts_with("application/json"),
        "{content_type}"
    );
    assert_eq!(
        body,
        serde_json::json!({"status": 500, "message": "Mongo Error", "description": "storage error"})
    );
}

#[tokio::test]
async fn payload_defaults_to_200_json_without_vary() {
    let response = V1Payload::json(serde_json::json!([])).into_response();
    assert_eq!(response.status().as_u16(), 200);
    assert!(response.headers().get(header::VARY).is_none());
    let content_type = response.headers().get(header::CONTENT_TYPE).expect("type");
    assert!(
        content_type
            .to_str()
            .expect("ascii")
            .starts_with("application/json")
    );
}

#[tokio::test]
async fn payload_status_and_headers_are_applied() {
    let response = V1Payload::negotiated_json(serde_json::json!({}))
        .with_status(axum::http::StatusCode::NOT_MODIFIED)
        .with_header(
            header::LAST_MODIFIED,
            accept("Thu, 15 Jan 2026 08:00:00 GMT"),
        )
        .with_header(header::VARY, accept("Accept, Origin"))
        .into_response();
    assert_eq!(response.status().as_u16(), 304);
    assert_eq!(
        response.headers().get(header::LAST_MODIFIED),
        Some(&accept("Thu, 15 Jan 2026 08:00:00 GMT"))
    );
    let vary: Vec<_> = response.headers().get_all(header::VARY).iter().collect();
    assert_eq!(
        vary,
        [&accept("Accept, Origin")],
        "a set header replaces the body kind's"
    );
}
