//! Nightscout API v1 HTTP mapping: error bodies, `IntoResponse`, and the request-body extractor.
//!
//! Handlers return [`V1Error`] (or later a payload type). Conversion to HTTP happens here, in one
//! place. The 16 MiB cap is [`MAX_BODY_BYTES`] after decompression (ADR 0006 §7).

use axum::body::Bytes;
use axum::extract::FromRequest;
use axum::extract::rejection::{BytesRejection, FailedToBufferBody};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

/// 16 MiB after decompression (ADR 0006 §7). Also the wire-byte cap in front of gzip inflate.
pub const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;

/// One error type for v1 HTTP mapping.
#[derive(Debug, thiserror::Error)]
pub enum V1Error {
    /// Inflated body over [`MAX_BODY_BYTES`]. Nightscout raw-body text.
    #[error("request entity too large")]
    PayloadTooLarge,
    /// Body could not be buffered (corrupt gzip or an aborted read). Neutral text: the cases are
    /// not distinguished. A wire-limit trip is `PayloadTooLarge`, chunked or not.
    #[error("invalid request body")]
    CorruptBody,
    /// Unhandled failure. The client body never includes the cause.
    #[error("internal server error")]
    Internal(#[source] Box<dyn std::error::Error + Send + Sync>),
}

impl V1Error {
    fn status(&self) -> StatusCode {
        match self {
            Self::PayloadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::CorruptBody => StatusCode::BAD_REQUEST,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// v1-query-104 / v1-query-112 JSON shape. The 500 text is Nightscout's; the cause stays in logs.
    fn json_body(&self) -> Value {
        let message = match self {
            Self::PayloadTooLarge => "request entity too large",
            Self::CorruptBody => "invalid request body",
            Self::Internal(_) => "Internal Server Error",
        };
        json!({
            "error": {
                "message": message,
                "status": self.status().as_u16(),
            }
        })
    }
}

impl IntoResponse for V1Error {
    fn into_response(self) -> Response {
        if let Self::Internal(source) = &self {
            tracing::error!(error = source.as_ref(), "v1 request failed");
        }
        (
            self.status(),
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json; charset=utf-8"),
            )],
            self.json_body().to_string(),
        )
            .into_response()
    }
}

/// v1 request body. Maps axum's buffer failures onto [`V1Error`].
pub struct V1Body(pub Bytes);

impl<S: Send + Sync> FromRequest<S> for V1Body {
    type Rejection = V1Error;

    async fn from_request(req: axum::extract::Request, state: &S) -> Result<Self, Self::Rejection> {
        match Bytes::from_request(req, state).await {
            Ok(bytes) => Ok(Self(bytes)),
            Err(rejection) if buffer_failure_is_length_limit(&rejection) => {
                Err(V1Error::PayloadTooLarge)
            }
            Err(_) => Err(V1Error::CorruptBody),
        }
    }
}

/// axum-core 0.5.6 `FailedToBufferBody::from_err` unwraps two `axum_core::Error` layers when
/// classifying `LengthLimitError`. A chunked body over the wire cap passes through identity
/// decompression and `DefaultBodyLimit`, which leaves a third wrap, so the rejection arrives as
/// `UnknownBodyError`. Walk the source chain for the library error. Pinned by the router test
/// `chunked_plain_body_over_16_mib_is_413_json`.
fn buffer_failure_is_length_limit(rejection: &BytesRejection) -> bool {
    if matches!(
        rejection,
        BytesRejection::FailedToBufferBody(FailedToBufferBody::LengthLimitError(_))
    ) {
        return true;
    }
    let mut source = std::error::Error::source(rejection);
    while let Some(err) = source {
        if err
            .downcast_ref::<http_body_util::LengthLimitError>()
            .is_some()
        {
            return true;
        }
        source = err.source();
    }
    false
}

#[cfg(test)]
mod tests {
    use axum::body::to_bytes;
    use axum::http::header;
    use axum::response::IntoResponse;

    use super::V1Error;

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
}
