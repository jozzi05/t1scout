//! Handler return value. `IntoResponse` writes Content-Type and, on negotiated answers, `Vary: Accept`.

use axum::body::Body;
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

use super::JSON_CONTENT_TYPE;
use super::TextFormat;

/// Documents are passed once. JSON-only handlers return [`Self::Json`].
pub enum V1Payload {
    Json(Value),
    /// JSON body plus `Vary: Accept`.
    NegotiatedJson(Value),
    Text {
        format: TextFormat,
        body: Body,
    },
}

impl IntoResponse for V1Payload {
    fn into_response(self) -> Response {
        match self {
            Self::Json(value) => json_response(value, false),
            Self::NegotiatedJson(value) => json_response(value, true),
            Self::Text { format, body } => {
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
        }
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
