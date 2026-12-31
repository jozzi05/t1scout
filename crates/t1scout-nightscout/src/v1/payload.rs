//! Handler return value. `IntoResponse` writes Content-Type and, on negotiated answers, `Vary: Accept`, then the
//! status and the extra headers the endpoint set.

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

use super::JSON_CONTENT_TYPE;
use super::TextFormat;
use crate::v1_query::Deprecation;

const LEADING_NUMBER_WARNING: &str = "299 - \"a count followed by other text is deprecated \
     (API_V1_COUNT_LEADING_NUMBER) and may be refused by a future major release; send count as a whole number only\"";
const COUNT_ZERO_WARNING: &str = "299 - \"count=0 is deprecated (API_V1_COUNT_ZERO_WINDOW) and may be refused by a \
     future major release; send a whole number of documents, 1 or greater\"";

/// One v1 answer: status (200 unless set), extra headers, and the body. Documents are passed once.
pub struct V1Payload {
    status: StatusCode,
    headers: HeaderMap,
    body: PayloadBody,
}

enum PayloadBody {
    Json(Value),
    /// JSON body plus `Vary: Accept`.
    NegotiatedJson(Value),
    /// JSON already serialised (a v1 entries read, possibly streamed page by page) plus `Vary: Accept`.
    JsonStream(Body),
    /// JSON already serialised, no `Vary`.
    JsonBytes(Bytes),
    Text {
        format: TextFormat,
        body: Body,
    },
    /// 304: no body and no Content-Type; `Vary: Accept` stays, the endpoint adds `Last-Modified`.
    NotModified,
}

impl V1Payload {
    /// JSON-only answer (no `Vary`).
    pub fn json(value: Value) -> Self {
        Self::with_body(PayloadBody::Json(value))
    }

    /// JSON chosen by `Accept`: adds `Vary: Accept`.
    pub fn negotiated_json(value: Value) -> Self {
        Self::with_body(PayloadBody::NegotiatedJson(value))
    }

    /// Text rows chosen by `Accept`: the format's Content-Type and `Vary: Accept`.
    pub fn text(format: TextFormat, body: Body) -> Self {
        Self::with_body(PayloadBody::Text { format, body })
    }

    /// Serialised JSON chosen by `Accept` (a streamed v1 entries read): JSON Content-Type and `Vary: Accept`.
    pub fn json_stream(body: Body) -> Self {
        Self::with_body(PayloadBody::JsonStream(body))
    }

    /// JSON-only answer already serialised (a v1 profile read): JSON Content-Type, no `Vary`.
    pub fn json_bytes(body: Bytes) -> Self {
        Self::with_body(PayloadBody::JsonBytes(body))
    }

    /// `Deprecation` and `Warning` headers when a legacy `count` rewrite fired (v1-query-034/035). Nightscout sets
    /// both rewrites' headers in turn, so `count=0?…` answers the `count=0` warning.
    pub(crate) fn with_count_deprecation(self, deprecation: Deprecation) -> Self {
        let warning = if deprecation.count_zero {
            COUNT_ZERO_WARNING
        } else if deprecation.leading_number {
            LEADING_NUMBER_WARNING
        } else {
            return self;
        };
        self.with_header(
            HeaderName::from_static("deprecation"),
            HeaderValue::from_static("true"),
        )
        .with_header(header::WARNING, HeaderValue::from_static(warning))
    }

    /// 304 Not Modified (v1-entries-014): empty body.
    pub fn not_modified() -> Self {
        let mut payload = Self::with_body(PayloadBody::NotModified);
        payload.status = StatusCode::NOT_MODIFIED;
        payload
    }

    /// Replaces the 200 status.
    pub fn with_status(mut self, status: StatusCode) -> Self {
        self.status = status;
        self
    }

    /// Adds a header (Last-Modified, Deprecation, Warning, …). It replaces a header the body kind sets.
    pub fn with_header(mut self, name: HeaderName, value: HeaderValue) -> Self {
        self.headers.insert(name, value);
        self
    }

    fn with_body(body: PayloadBody) -> Self {
        Self {
            status: StatusCode::OK,
            headers: HeaderMap::new(),
            body,
        }
    }
}

impl IntoResponse for V1Payload {
    fn into_response(self) -> Response {
        let mut response = match self.body {
            PayloadBody::Json(value) => json_response(value, false),
            PayloadBody::NegotiatedJson(value) => json_response(value, true),
            PayloadBody::JsonStream(body) => negotiated(body, Some(JSON_CONTENT_TYPE)),
            PayloadBody::JsonBytes(body) => (
                [(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static(JSON_CONTENT_TYPE),
                )],
                body,
            )
                .into_response(),
            PayloadBody::Text { format, body } => negotiated(body, Some(format.content_type())),
            PayloadBody::NotModified => negotiated(Body::empty(), None),
        };
        *response.status_mut() = self.status;
        response.headers_mut().extend(self.headers);
        response
    }
}

/// A negotiated answer: `Vary: Accept`, and the Content-Type when there is a body.
fn negotiated(body: Body, content_type: Option<&'static str>) -> Response {
    let mut response = Response::new(body);
    if let Some(content_type) = content_type {
        response
            .headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    }
    response
        .headers_mut()
        .insert(header::VARY, HeaderValue::from_static("Accept"));
    response
}

fn json_response(value: Value, vary: bool) -> Response {
    let mut response = (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static(JSON_CONTENT_TYPE),
        )],
        value.to_string(),
    )
        .into_response();
    if vary {
        response
            .headers_mut()
            .insert(header::VARY, HeaderValue::from_static("Accept"));
    }
    response
}
