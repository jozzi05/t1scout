//! Handler return value. `IntoResponse` writes Content-Type and, on negotiated answers, `Vary: Accept`, then the
//! status and the extra headers the endpoint set.

use axum::body::Body;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

use super::JSON_CONTENT_TYPE;
use super::TextFormat;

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
    Text {
        format: TextFormat,
        body: Body,
    },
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
            PayloadBody::Text { format, body } => {
                let mut response = Response::new(body);
                response.headers_mut().insert(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static(format.content_type()),
                );
                response
                    .headers_mut()
                    .insert(header::VARY, HeaderValue::from_static("Accept"));
                response
            }
        };
        *response.status_mut() = self.status;
        response.headers_mut().extend(self.headers);
        response
    }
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
