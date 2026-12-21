//! The committed OpenAPI document matches the handlers, is valid OpenAPI 3.1, and covers `/healthz`.
#![allow(
    clippy::expect_used,
    clippy::panic,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

use std::env;
use std::fs;

const DOCUMENT_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/api/openapi.json");
const SCHEMA_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/openapi-3.1-schema.json"
);

fn generated_document_json() -> String {
    let mut json = t1scout::openapi::document()
        .to_pretty_json()
        .expect("OpenAPI document should serialize to JSON");
    json.push('\n');
    json
}

fn parse_generated_document() -> serde_json::Value {
    serde_json::from_str(&generated_document_json()).expect("generated document should be JSON")
}

#[test]
fn committed_document_is_up_to_date() {
    let generated = generated_document_json();
    if env::var("T1SCOUT_UPDATE_OPENAPI").ok().as_deref() == Some("1") {
        fs::write(DOCUMENT_PATH, generated).expect("docs/api/openapi.json should be writable");
        return;
    }

    let committed =
        fs::read_to_string(DOCUMENT_PATH).expect("docs/api/openapi.json should be readable");
    assert_eq!(
        committed, generated,
        "docs/api/openapi.json is out of date; run: mise run openapi"
    );
}

#[test]
fn document_is_valid_openapi_3_1() {
    let instance = parse_generated_document();
    let version = instance
        .get("openapi")
        .and_then(serde_json::Value::as_str)
        .expect("document should have an openapi version string");
    assert!(
        version.starts_with("3.1."),
        "openapi version should start with 3.1., got {version}"
    );

    let schema: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(SCHEMA_PATH).expect("vendored OpenAPI 3.1 schema should be readable"),
    )
    .expect("vendored OpenAPI 3.1 schema should be JSON");

    let validator = jsonschema::draft202012::options()
        .build(&schema)
        .expect("vendored OpenAPI 3.1 schema should compile");

    let errors: Vec<_> = validator.iter_errors(&instance).collect();
    if !errors.is_empty() {
        let mut report = String::from("generated OpenAPI document failed 3.1 schema validation:\n");
        for error in &errors {
            report.push_str(&format!("  {}: {error}\n", error.instance_path()));
        }
        panic!("{report}");
    }
}

#[test]
fn healthz_is_documented() {
    let document = parse_generated_document();
    let paths = document
        .get("paths")
        .and_then(serde_json::Value::as_object)
        .expect("document should have a paths object");

    for path in paths.keys() {
        assert!(
            !path.starts_with("/api"),
            "the /api catch-all must not appear in the OpenAPI document, found {path}"
        );
    }

    let get = document
        .pointer("/paths/~1healthz/get")
        .expect("GET /healthz should be documented");

    for status in ["200", "503"] {
        let response = get
            .pointer(&format!("/responses/{status}"))
            .unwrap_or_else(|| panic!("GET /healthz should document a {status} response"));
        let description = response
            .get("description")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        assert!(
            !description.is_empty(),
            "GET /healthz {status} response should have a non-empty description"
        );
        let schema_ref = response
            .pointer("/content/application~1json/schema/$ref")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_else(|| {
                panic!("GET /healthz {status} should reference HealthResponse as JSON")
            });
        assert_eq!(schema_ref, "#/components/schemas/HealthResponse");
    }

    let status_schema = document
        .pointer("/components/schemas/HealthResponse/properties/status")
        .expect("HealthResponse.properties.status should be present");
    assert_eq!(
        status_schema
            .get("$ref")
            .and_then(serde_json::Value::as_str),
        Some("#/components/schemas/HealthStatus"),
        "HealthResponse.properties.status should $ref HealthStatus"
    );

    let health_status = document
        .pointer("/components/schemas/HealthStatus")
        .expect("HealthStatus component should be present");
    let enum_values = health_status
        .get("enum")
        .and_then(serde_json::Value::as_array)
        .expect("HealthStatus should list enum values");
    assert_eq!(
        enum_values,
        &vec![
            serde_json::Value::String("ok".to_owned()),
            serde_json::Value::String("unavailable".to_owned()),
        ]
    );
}
