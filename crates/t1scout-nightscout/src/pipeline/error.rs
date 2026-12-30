//! The pipeline's error type, step 5's field-path mapping and step 6's v1/v3 bodies (ADR 0006 §3).
//!
//! Messages name the field and the reason, never the value. Paths and level names can hold client text (map keys
//! under `store`), so they are capped at [`MAX_ERROR_TEXT`] chars; #126 logs a `PipelineError` only at `debug`, with
//! `{:?}`.

use std::borrow::Cow;
use std::fmt;

use axum::http::StatusCode;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::caps::CapError;
use super::extra::ExtraError;
use super::parse::MAX_BODY_VALUES;
use crate::cast::CastError;

/// Longest client-derived text (paths, level names) in an error, in chars, including the trailing `…`.
pub(crate) const MAX_ERROR_TEXT: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum PipelineError {
    /// Not JSON, not UTF-8, or a scalar or whitespace-only body (body-parser strict mode). Our own text (KD-13).
    #[error("malformed JSON at line {line} column {column}")]
    Syntax { line: usize, column: usize },
    #[error("request body has more than {MAX_BODY_VALUES} JSON values")]
    BodyTooComplex,
    /// `doc` = index in a v1 array body.
    #[error("{}{cap}", cap_prefix(*.doc))]
    Cap { doc: Option<usize>, cap: CapError },
    #[error("{}{err}", extra_prefix(*.doc))]
    Extra { doc: Option<usize>, err: ExtraError },
    #[error("bad value in {path}: {reason}")]
    Field { path: FieldPath, reason: Reason },
    /// v1-query-101: more than [`super::MAX_V1_WRITE_DOCUMENTS`] documents. `what` is the collection label
    /// (`entries`, `devicestatus records`, `food records`, `treatments`).
    #[error("too many {what}")]
    TooManyDocuments { what: &'static str },
    /// v1-query-101: the body is neither one object nor an array of objects.
    #[error("invalid {what} payload")]
    InvalidPayload { what: &'static str },
}

fn cap_prefix(doc: Option<usize>) -> String {
    doc.map_or_else(|| "document ".to_owned(), |i| format!("document [{i}] "))
}

fn extra_prefix(doc: Option<usize>) -> String {
    doc.map_or_else(String::new, |i| format!("document [{i}]: "))
}

/// Where a step-5 error happened. Display: `field <path>` or `the document`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FieldPath {
    /// The root of a single-object (v1) or v3 document.
    Document,
    /// A rendered, capped path: `sgv`, `[3].sgv`, `store.Default.basal[2].value`, or `[3]` for the root of document 3.
    At(String),
}

impl fmt::Display for FieldPath {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            FieldPath::Document => f.write_str("the document"),
            FieldPath::At(path) => write!(f, "field {path}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Reason {
    /// Display: the CastError's own text, nothing added.
    Cast(CastError),
    /// serde's `missing field `x``; `field` is the DTO's static field name, never client text.
    Missing { field: String },
    /// Any other serde error (its messages echo the value).
    Invalid,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Reason::Cast(err) => err.fmt(f),
            Reason::Missing { field } => write!(f, "required field {field} is missing"),
            Reason::Invalid => f.write_str("invalid value"),
        }
    }
}

impl Reason {
    /// From the message of the error a `Value` deserializer gave (no position is added there).
    pub(crate) fn from_message(msg: &str) -> Reason {
        if let Some(err) = CastError::from_message(msg) {
            return Reason::Cast(err);
        }
        // Anchored like `CastError::from_message`: the whole message, a plain identifier as the name.
        match msg
            .strip_prefix("missing field `")
            .and_then(|rest| rest.strip_suffix('`'))
        {
            Some(field)
                if !field.is_empty()
                    && field
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_') =>
            {
                Reason::Missing {
                    field: field.to_owned(),
                }
            }
            _ => Reason::Invalid,
        }
    }
}

/// Step 5: deserialise one document into its DTO. `doc` = index in a v1 array body, `None` for a single object / v3.
/// `#[serde(flatten)]` belongs only on the DTO's `extra` map, so the modelled fields keep their paths.
pub(crate) fn deserialize_document<T: DeserializeOwned>(
    value: Value,
    doc: Option<usize>,
) -> Result<T, PipelineError> {
    serde_path_to_error::deserialize(value).map_err(|err| {
        let path = err.path();
        let path = match (path.iter().next().is_some(), doc) {
            (false, None) => FieldPath::Document,
            (false, Some(i)) => FieldPath::At(format!("[{i}]")),
            (true, None) => FieldPath::At(cap_text(&path.to_string())),
            (true, Some(i)) => FieldPath::At(cap_text(&format!("[{i}].{path}"))),
        };
        PipelineError::Field {
            path,
            reason: Reason::from_message(&err.inner().to_string()),
        }
    })
}

/// `text` cut to [`MAX_ERROR_TEXT`] chars on a char boundary, the trailing `…` included.
pub(crate) fn cap_text(text: &str) -> String {
    if text.chars().count() <= MAX_ERROR_TEXT {
        return text.to_owned();
    }
    let mut capped: String = text.chars().take(MAX_ERROR_TEXT - 1).collect();
    capped.push('…');
    capped
}

impl PipelineError {
    pub(crate) fn v1_body(&self) -> (StatusCode, V1ErrorBody) {
        match self {
            // v1-query-104's shape with our wording (KD-13, KD-15).
            PipelineError::Syntax { .. } => (
                StatusCode::BAD_REQUEST,
                V1ErrorBody::Parser {
                    error: V1ParserError {
                        message: self.to_string(),
                        status: StatusCode::BAD_REQUEST.as_u16(),
                    },
                },
            ),
            PipelineError::TooManyDocuments { what } => (
                StatusCode::BAD_REQUEST,
                V1ErrorBody::Status {
                    status: StatusCode::BAD_REQUEST.as_u16(),
                    message: Cow::Owned(format!("Too many {what}")),
                    description: format!(
                        "Maximum records per request: {}",
                        super::MAX_V1_WRITE_DOCUMENTS
                    ),
                },
            ),
            PipelineError::InvalidPayload { what } => (
                StatusCode::BAD_REQUEST,
                V1ErrorBody::Status {
                    status: StatusCode::BAD_REQUEST.as_u16(),
                    message: Cow::Owned(format!("Invalid {what} payload")),
                    description: "Expected an object or array of objects".to_owned(),
                },
            ),
            // v1-query-110.
            PipelineError::BodyTooComplex
            | PipelineError::Cap { .. }
            | PipelineError::Extra { .. }
            | PipelineError::Field { .. } => (
                StatusCode::BAD_REQUEST,
                V1ErrorBody::Status {
                    status: StatusCode::BAD_REQUEST.as_u16(),
                    message: Cow::Borrowed("Bad Request"),
                    description: self.to_string(),
                },
            ),
        }
    }

    /// Never carries a document index (v3 bodies are single documents).
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "first used by the v3 write routes")
    )]
    pub(crate) fn v3_body(&self) -> (StatusCode, V3ErrorBody) {
        let message = match self {
            // v3-common-011: a body-parser error is Nightscout's 500.
            PipelineError::Syntax { .. } => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    V3ErrorBody {
                        status: StatusCode::INTERNAL_SERVER_ERROR.as_u16(),
                        message: "Internal Server Error".to_owned(),
                    },
                );
            }
            PipelineError::Cap { cap, .. } => PipelineError::Cap {
                doc: None,
                cap: *cap,
            }
            .to_string(),
            PipelineError::Extra { err, .. } => err.to_string(),
            PipelineError::BodyTooComplex
            | PipelineError::Field { .. }
            | PipelineError::TooManyDocuments { .. }
            | PipelineError::InvalidPayload { .. } => self.to_string(),
        };
        (
            StatusCode::BAD_REQUEST,
            V3ErrorBody {
                status: StatusCode::BAD_REQUEST.as_u16(),
                message,
            },
        )
    }
}

#[derive(Debug, serde::Serialize)]
#[serde(untagged)]
pub(crate) enum V1ErrorBody {
    /// v1-query-110.
    Status {
        status: u16,
        message: Cow<'static, str>,
        description: String,
    },
    /// v1-query-104.
    Parser { error: V1ParserError },
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct V1ParserError {
    message: String,
    status: u16,
}

/// v3-common-030.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the v3 write routes")
)]
#[derive(Debug, serde::Serialize)]
pub(crate) struct V3ErrorBody {
    status: u16,
    message: String,
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde::Deserialize;
    use serde_json::{Map, json};

    use super::*;
    use crate::cast::Real;
    use crate::pipeline::extra::ExtraError;

    #[derive(Debug, Deserialize)]
    struct T {
        #[serde(default)]
        #[expect(dead_code, reason = "the tests inspect errors and extra")]
        sgv: Option<Real>,
        #[serde(default)]
        #[expect(dead_code, reason = "the tests inspect errors and extra")]
        kind: Option<K>,
        #[expect(dead_code, reason = "the tests inspect errors and extra")]
        date: String,
        #[serde(default)]
        #[expect(dead_code, reason = "the tests inspect errors and extra")]
        store: Option<BTreeMap<String, S>>,
        #[serde(flatten)]
        extra: Map<String, Value>,
    }

    #[derive(Debug, Deserialize)]
    struct S {
        #[expect(dead_code, reason = "the tests inspect errors")]
        value: Real,
    }

    #[derive(Debug, Deserialize)]
    enum K {
        #[serde(rename = "sgv")]
        Sgv,
    }

    fn field_err(value: Value, doc: Option<usize>) -> PipelineError {
        deserialize_document::<T>(value, doc).expect_err("should fail step 5")
    }

    fn at(path: &str, reason: Reason) -> PipelineError {
        PipelineError::Field {
            path: FieldPath::At(path.to_owned()),
            reason,
        }
    }

    fn v1_json(err: &PipelineError) -> (u16, Value) {
        let (status, body) = err.v1_body();
        (
            status.as_u16(),
            serde_json::to_value(body).expect("serialisable"),
        )
    }

    fn v3_json(err: &PipelineError) -> (u16, Value) {
        let (status, body) = err.v3_body();
        (
            status.as_u16(),
            serde_json::to_value(body).expect("serialisable"),
        )
    }

    fn assert_no_echo(err: &PipelineError, secrets: &[&str]) {
        let texts = [
            err.to_string(),
            v1_json(err).1.to_string(),
            v3_json(err).1.to_string(),
        ];
        for text in &texts {
            for secret in secrets {
                assert!(!text.contains(secret), "{text} contains {secret}");
            }
        }
    }

    #[test]
    fn cast_error_names_field_with_bare_cast_text() {
        let err = field_err(json!({"date":"x","sgv":"abc"}), None);
        assert_eq!(err, at("sgv", Reason::Cast(CastError::NotANumber)));
        assert_eq!(err.to_string(), "bad value in field sgv: expected a number");
        assert_eq!(
            Reason::Cast(CastError::NotANumber).to_string(),
            CastError::NotANumber.to_string()
        );
    }

    #[test]
    fn document_index_prefixes_path() {
        let err = field_err(json!({"date":"x","sgv":"abc"}), Some(3));
        assert_eq!(err, at("[3].sgv", Reason::Cast(CastError::NotANumber)));
    }

    #[test]
    fn nested_map_path() {
        let err = field_err(json!({"date":"x","store":{"Default":{"value":true}}}), None);
        assert_eq!(
            err,
            at("store.Default.value", Reason::Cast(CastError::NotANumber))
        );
    }

    #[test]
    fn wrong_container_type_is_invalid() {
        let err = field_err(json!({"date":"x","store":5}), None);
        assert_eq!(err, at("store", Reason::Invalid));
        assert!(!err.to_string().contains('5'), "{err}");
    }

    #[test]
    fn unknown_enum_value_is_not_echoed() {
        let err = field_err(json!({"date":"x","kind":"secret-value"}), None);
        assert_eq!(err, at("kind", Reason::Invalid));
        assert_no_echo(&err, &["secret"]);
    }

    #[test]
    fn long_path_is_capped() {
        let key = "k".repeat(500);
        let err = field_err(json!({"date":"x","store":{ key: {"value":true} }}), None);
        let PipelineError::Field {
            path: FieldPath::At(path),
            ..
        } = err
        else {
            panic!("expected a field path, got {err:?}");
        };
        assert_eq!(path.chars().count(), MAX_ERROR_TEXT);
        assert!(path.starts_with("store.kkk"));
        assert!(path.ends_with('…'));
    }

    #[test]
    fn flatten_keeps_unknown_keys_and_paths() {
        let t: T =
            deserialize_document(json!({"date":"x","sgv":1,"zzz":{"q":1}}), None).expect("valid");
        assert_eq!(Value::Object(t.extra), json!({"zzz":{"q":1}}));
        // A modelled field still has its path next to unknown keys.
        let err = field_err(json!({"zzz":{"q":1},"date":"x","sgv":"abc"}), None);
        assert_eq!(err, at("sgv", Reason::Cast(CastError::NotANumber)));
    }

    /// One sample per variant; the `match` has no wildcard, so a new variant fails to compile until it is added.
    fn every_cast_error() -> Vec<CastError> {
        let samples = [
            CastError::NotANumber,
            CastError::NotFinite,
            CastError::NotWhole,
            CastError::OutOfRange,
            CastError::NotADate,
            CastError::NotABoolean,
            CastError::NotText,
            CastError::TooLong { max: 1024 },
            CastError::UnknownUnit,
            CastError::TooManyStores,
            CastError::TooManyScheduleItems,
            CastError::BadTime,
            CastError::GlucoseOutOfRange,
        ];
        for sample in &samples {
            match sample {
                CastError::NotANumber
                | CastError::NotFinite
                | CastError::NotWhole
                | CastError::OutOfRange
                | CastError::NotADate
                | CastError::NotABoolean
                | CastError::NotText
                | CastError::TooLong { .. }
                | CastError::UnknownUnit
                | CastError::TooManyStores
                | CastError::TooManyScheduleItems
                | CastError::BadTime
                | CastError::GlucoseOutOfRange => {}
            }
        }
        samples.to_vec()
    }

    #[test]
    fn from_message_round_trips_every_variant() {
        let all = every_cast_error();
        assert_eq!(
            all.len(),
            13,
            "add new CastError variants to every_cast_error"
        );
        for err in all {
            assert_eq!(CastError::from_message(&err.to_string()), Some(err));
        }
        assert_eq!(
            CastError::from_message("text is longer than 0 characters"),
            Some(CastError::TooLong { max: 0 })
        );
    }

    #[test]
    fn from_message_is_anchored() {
        for msg in [
            "expected a number at line 1 column 5",
            "xexpected a number",
            "expected a number ",
            "text is longer than 1e3 characters",
            "text is longer than  characters",
            "text is longer than 007 characters",
            "text is longer than +7 characters",
            "missing field `x`",
        ] {
            assert_eq!(CastError::from_message(msg), None, "{msg}");
        }
    }

    #[test]
    fn root_error_path() {
        let err = field_err(json!(5), Some(3));
        assert_eq!(err, at("[3]", Reason::Invalid));
        assert_eq!(err.to_string(), "bad value in field [3]: invalid value");
        let err = field_err(json!(5), None);
        assert_eq!(
            err,
            PipelineError::Field {
                path: FieldPath::Document,
                reason: Reason::Invalid
            }
        );
        assert_eq!(err.to_string(), "bad value in the document: invalid value");
    }

    #[test]
    fn invalid_reason_never_carries_values() {
        let secrets = ["secret", "12345", "424242", "987", "true"];
        let cases = [
            (json!({"date":"x","kind":true}), "kind"),
            (json!({"date":"x","kind":12345}), "kind"),
            (json!({"date":"x","kind":[987]}), "kind"),
            (json!({"date":"x","kind":{"q":"secret-obj"}}), "kind"),
            (json!({"date":"x","kind":"secret-variant"}), "kind"),
            (json!({"date":"x","store":"secret-str"}), "store"),
            (json!({"date":"x","store":424242}), "store"),
        ];
        for (value, field) in cases {
            let err = field_err(value, None);
            assert_eq!(err, at(field, Reason::Invalid));
            assert_no_echo(&err, &secrets);
        }
    }

    #[test]
    fn missing_required_field() {
        let err = field_err(json!({"sgv":1}), Some(0));
        assert_eq!(
            err,
            at(
                "[0]",
                Reason::Missing {
                    field: "date".to_owned()
                }
            )
        );
        assert_eq!(
            err.to_string(),
            "bad value in field [0]: required field date is missing"
        );
    }

    #[test]
    fn syntax_v1_body() {
        let err = PipelineError::Syntax { line: 1, column: 9 };
        assert_eq!(
            v1_json(&err),
            (
                400,
                json!({"error":{"message":"malformed JSON at line 1 column 9","status":400}})
            )
        );
    }

    #[test]
    fn syntax_v3_body() {
        let err = PipelineError::Syntax { line: 1, column: 9 };
        assert_eq!(
            v3_json(&err),
            (500, json!({"status":500,"message":"Internal Server Error"}))
        );
    }

    #[test]
    fn cap_v1_body_names_document() {
        let err = PipelineError::Cap {
            doc: Some(3),
            cap: CapError::TooDeep,
        };
        assert_eq!(
            v1_json(&err),
            (
                400,
                json!({"status":400,"message":"Bad Request","description":"document [3] nests deeper than 32 levels"})
            )
        );
    }

    #[test]
    fn cap_v3_body() {
        let err = PipelineError::Cap {
            doc: None,
            cap: CapError::TooManyObjects,
        };
        assert_eq!(
            v3_json(&err),
            (
                400,
                json!({"status":400,"message":"document has more than 10240 objects"})
            )
        );
        let err = PipelineError::Cap {
            doc: Some(3),
            cap: CapError::TooDeep,
        };
        assert_eq!(
            v3_json(&err),
            (
                400,
                json!({"status":400,"message":"document nests deeper than 32 levels"})
            )
        );
    }

    #[test]
    fn field_bodies() {
        let v1 = field_err(json!({"date":"x","sgv":"abc"}), Some(0));
        assert_eq!(
            v1_json(&v1),
            (
                400,
                json!({"status":400,"message":"Bad Request","description":"bad value in field [0].sgv: expected a number"})
            )
        );
        let v3 = field_err(json!({"date":"x","sgv":"abc"}), None);
        assert_eq!(
            v3_json(&v3),
            (
                400,
                json!({"status":400,"message":"bad value in field sgv: expected a number"})
            )
        );
        let root = field_err(json!(5), Some(3));
        assert_eq!(
            v1_json(&root),
            (
                400,
                json!({"status":400,"message":"Bad Request","description":"bad value in field [3]: invalid value"})
            )
        );
        let root = field_err(json!(5), None);
        assert_eq!(
            v3_json(&root),
            (
                400,
                json!({"status":400,"message":"bad value in the document: invalid value"})
            )
        );
    }

    fn loop_too_large(doc: Option<usize>) -> PipelineError {
        PipelineError::Extra {
            doc,
            err: ExtraError::LevelTooLarge {
                level: "loop".to_owned(),
                max: 131_072,
            },
        }
    }

    #[test]
    fn extra_v3_body() {
        assert_eq!(
            v3_json(&loop_too_large(None)),
            (
                400,
                json!({"status":400,"message":"unknown fields in loop exceed 131072 bytes"})
            )
        );
        assert_eq!(
            v3_json(&loop_too_large(Some(2))),
            (
                400,
                json!({"status":400,"message":"unknown fields in loop exceed 131072 bytes"})
            )
        );
    }

    #[test]
    fn body_too_complex_bodies() {
        let err = PipelineError::BodyTooComplex;
        assert_eq!(
            v1_json(&err),
            (
                400,
                json!({"status":400,"message":"Bad Request","description":"request body has more than 1048576 JSON values"})
            )
        );
        assert_eq!(
            v3_json(&err),
            (
                400,
                json!({"status":400,"message":"request body has more than 1048576 JSON values"})
            )
        );
    }

    #[test]
    fn extra_v1_body_names_document() {
        assert_eq!(
            v1_json(&loop_too_large(Some(2))),
            (
                400,
                json!({"status":400,"message":"Bad Request","description":"document [2]: unknown fields in loop exceed 131072 bytes"})
            )
        );
    }

    #[test]
    fn a72_too_many_documents_v1_body() {
        let err = PipelineError::TooManyDocuments { what: "entries" };
        let (status, body) = err.v1_body();
        assert_eq!(status.as_u16(), 400);
        let text = serde_json::to_string(&body).expect("json");
        assert_eq!(
            text,
            r#"{"status":400,"message":"Too many entries","description":"Maximum records per request: 10000"}"#
        );
    }

    #[test]
    fn a73_invalid_payload_v1_body() {
        let err = PipelineError::InvalidPayload { what: "entries" };
        assert_eq!(
            v1_json(&err),
            (
                400,
                json!({"status":400,"message":"Invalid entries payload","description":"Expected an object or array of objects"})
            )
        );
    }

    #[test]
    fn a74_field_error_keeps_bad_request_message() {
        let err = PipelineError::Field {
            path: FieldPath::At("sgv".to_owned()),
            reason: Reason::Cast(CastError::NotANumber),
        };
        let (status, body) = err.v1_body();
        assert_eq!(status.as_u16(), 400);
        let text = serde_json::to_string(&body).expect("json");
        assert_eq!(
            text,
            r#"{"status":400,"message":"Bad Request","description":"bad value in field sgv: expected a number"}"#
        );
    }

    #[test]
    fn a75_too_many_documents_v3_body() {
        let err = PipelineError::TooManyDocuments { what: "entries" };
        assert_eq!(err.to_string(), "too many entries");
        assert_eq!(
            v3_json(&err),
            (400, json!({"status":400,"message":"too many entries"}))
        );
        assert!(!err.to_string().contains('['));
    }

    #[test]
    fn a76_invalid_payload_v3_body() {
        let err = PipelineError::InvalidPayload { what: "entries" };
        assert_eq!(err.to_string(), "invalid entries payload");
        assert_eq!(
            v3_json(&err),
            (
                400,
                json!({"status":400,"message":"invalid entries payload"})
            )
        );
        assert!(!err.to_string().contains('['));
    }

    #[test]
    fn markup_too_long_v1_body() {
        let err = PipelineError::Cap {
            doc: Some(1),
            cap: CapError::MarkupTooLong,
        };
        assert_eq!(
            v1_json(&err),
            (
                400,
                json!({"status":400,"message":"Bad Request","description":"document [1] has more than 65536 markup-bearing text units"})
            )
        );
    }

    #[test]
    fn markup_too_long_v3_body() {
        let err = PipelineError::Cap {
            doc: Some(1),
            cap: CapError::MarkupTooLong,
        };
        assert_eq!(
            v3_json(&err),
            (
                400,
                json!({"status":400,"message":"document has more than 65536 markup-bearing text units"})
            )
        );
        assert!(!v3_json(&err).1.to_string().contains("[1]"));
    }
}
