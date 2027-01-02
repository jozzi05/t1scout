//! Nightscout API v1 HTTP mapping: error bodies, `IntoResponse`, format negotiation, and the
//! request-body extractor.
//!
//! Handlers return [`V1Error`] or [`V1Payload`]. Conversion to HTTP happens here, in one place.
//! The 16 MiB cap is [`MAX_BODY_BYTES`] after decompression (ADR 0006 §7).

pub mod devicestatus;
pub mod entries;
mod failure;
mod format;
mod payload;
pub mod profile;
pub mod status;
mod stream;
mod suffix;
mod text;
pub mod treatments;
pub mod verifyauth;

use axum::body::Bytes;
use axum::extract::FromRequest;
use axum::extract::rejection::{BytesRejection, FailedToBufferBody};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::pipeline::PipelineError;
use crate::pipeline::error::V1ErrorBody;
use crate::v1_query::ParseError;
use crate::v1_query::error::ErrorBody;

pub use format::{EntriesFormat, TextFormat, negotiate_entries};
pub use payload::V1Payload;
pub use suffix::strip_suffix;
pub use text::{EntriesTextWriter, TextCell};

/// 16 MiB after decompression (ADR 0006 §7). Also the wire-byte cap in front of gzip inflate.
pub const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;

/// Nightscout JSON responses, including v1 errors.
pub const JSON_CONTENT_TYPE: &str = "application/json; charset=utf-8";

const INTERNAL_ERROR_JSON: &str = r#"{"error":{"message":"Internal Server Error","status":500}}"#;

/// Fixed `description` of [`V1Error::Mongo`]. Nightscout puts the serialised driver error there (U-query-3).
const MONGO_ERROR_DESCRIPTION: &str = "storage error";

/// Parser-shaped v1 error (`error.message` / `error.status`).
#[derive(serde::Serialize)]
struct ParserErrorBody {
    message: &'static str,
    status: u16,
}

/// One JSON value for every v1 error. Query and pipeline bodies keep Nightscout's shapes.
#[derive(serde::Serialize)]
#[serde(untagged)]
enum V1JsonBody {
    Query(ErrorBody),
    Pipeline(V1ErrorBody),
    Plain { error: ParserErrorBody },
}

/// One error type for v1 HTTP mapping.
#[derive(Debug, thiserror::Error)]
#[allow(
    private_interfaces,
    reason = "Query and Pipeline wrap crate-private parser errors; v1 handlers live in this crate"
)]
pub enum V1Error {
    /// Query-string, `count` or `find` refusal.
    #[error(transparent)]
    Query(#[from] ParseError),
    /// Write-pipeline refusal.
    #[error(transparent)]
    Pipeline(#[from] PipelineError),
    /// Inflated body over [`MAX_BODY_BYTES`]. Nightscout raw-body text.
    #[error("request entity too large")]
    PayloadTooLarge,
    /// Body could not be buffered (corrupt gzip or an aborted read). Neutral text: the cases are
    /// not distinguished. A wire-limit trip is `PayloadTooLarge`, chunked or not.
    #[error("invalid request body")]
    CorruptBody,
    /// Storage or server failure of a collection endpoint: Nightscout's `{"status":500,"message":"Mongo Error",…}`
    /// (v1-entries-056) with a fixed `description`. The conversion that produced it logged the cause.
    #[error("storage error")]
    Mongo,
    /// Nightscout `sendJSONStatus` with a fixed text: `{"status":…,"message":…[,"description":…]}` (v1 profile
    /// `Invalid _id format` 400, `/profile/current` 500 `Internal Server Error`).
    #[error("{message}")]
    Status {
        status: StatusCode,
        message: &'static str,
        description: Option<&'static str>,
    },
    /// Unhandled failure. The client body never includes the cause.
    #[error("internal server error")]
    Internal(#[source] Box<dyn std::error::Error + Send + Sync>),
}

impl V1Error {
    fn status(&self) -> StatusCode {
        match self {
            Self::Query(error) => {
                StatusCode::from_u16(error.body().status).unwrap_or(StatusCode::BAD_REQUEST)
            }
            Self::Pipeline(error) => error.v1_body().0,
            Self::CorruptBody => StatusCode::BAD_REQUEST,
            Self::PayloadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::Status { status, .. } => *status,
            Self::Mongo | Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// v1-query-104 / v1-query-110 / v1-query-111 / v1-query-112 JSON shape. The 500 text is
    /// Nightscout's; the cause stays in logs.
    fn json_body(&self) -> V1JsonBody {
        match self {
            Self::Query(error) => V1JsonBody::Query(error.body()),
            Self::Pipeline(error) => V1JsonBody::Pipeline(error.v1_body().1),
            Self::PayloadTooLarge => V1JsonBody::Plain {
                error: ParserErrorBody {
                    message: "request entity too large",
                    status: StatusCode::PAYLOAD_TOO_LARGE.as_u16(),
                },
            },
            Self::CorruptBody => V1JsonBody::Plain {
                error: ParserErrorBody {
                    message: "invalid request body",
                    status: StatusCode::BAD_REQUEST.as_u16(),
                },
            },
            Self::Mongo => V1JsonBody::Query(ErrorBody {
                status: StatusCode::INTERNAL_SERVER_ERROR.as_u16(),
                message: "Mongo Error".to_owned(),
                description: Some(MONGO_ERROR_DESCRIPTION.to_owned()),
            }),
            Self::Status {
                status,
                message,
                description,
            } => V1JsonBody::Query(ErrorBody {
                status: status.as_u16(),
                message: (*message).to_owned(),
                description: description.map(str::to_owned),
            }),
            Self::Internal(_) => V1JsonBody::Plain {
                error: ParserErrorBody {
                    message: "Internal Server Error",
                    status: StatusCode::INTERNAL_SERVER_ERROR.as_u16(),
                },
            },
        }
    }
}

impl V1Error {
    /// Tests: the status and the JSON body this error answers with.
    #[cfg(test)]
    pub(crate) fn status_and_body(&self) -> (u16, serde_json::Value) {
        let body = serde_json::to_value(self.json_body()).unwrap_or_default();
        (self.status().as_u16(), body)
    }
}

impl IntoResponse for V1Error {
    fn into_response(self) -> Response {
        if let Self::Internal(source) = &self {
            tracing::error!(error = source.as_ref(), "v1 request failed");
        }
        let (status, body) = match serde_json::to_string(&self.json_body()) {
            Ok(body) => (self.status(), body),
            Err(err) => {
                tracing::error!(error = %err, "v1 error body failed to serialize");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    INTERNAL_ERROR_JSON.to_owned(),
                )
            }
        };
        (
            status,
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static(JSON_CONTENT_TYPE),
            )],
            body,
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

/// A refused v1 query string: `warn` with the reason (the request span names the route). `ParseError`'s text is
/// static by contract (no values, regex source, `token` or `secret`).
fn query_refused(err: ParseError) -> V1Error {
    tracing::warn!(variant = "Query", reason = %err, "v1 query refused");
    V1Error::Query(err)
}

/// A refused v1 body: log at `warn` through [`log_pipeline_refusal`], then [`V1Error::Pipeline`].
fn pipeline_refused(err: PipelineError) -> V1Error {
    log_pipeline_refusal(&err);
    V1Error::Pipeline(err)
}

/// A refused v1 body: `warn` with the variant, the document index and the field path, never values (an uploader
/// stuck retrying a 400 must be visible to the operator; the request span names the route).
fn log_pipeline_refusal(err: &PipelineError) {
    const MESSAGE: &str = "v1 body refused";
    match err {
        PipelineError::Syntax { line, column } => {
            tracing::warn!(variant = "Syntax", line, column, "{MESSAGE}");
        }
        PipelineError::BodyTooComplex => tracing::warn!(variant = "BodyTooComplex", "{MESSAGE}"),
        PipelineError::Cap { doc, .. } => tracing::warn!(variant = "Cap", doc, "{MESSAGE}"),
        PipelineError::Extra { doc, .. } => tracing::warn!(variant = "Extra", doc, "{MESSAGE}"),
        PipelineError::Field { path, .. } => {
            tracing::warn!(variant = "Field", path = %path, "{MESSAGE}");
        }
        PipelineError::TooManyDocuments { .. } => {
            tracing::warn!(variant = "TooManyDocuments", "{MESSAGE}");
        }
        PipelineError::InvalidPayload { .. } => {
            tracing::warn!(variant = "InvalidPayload", "{MESSAGE}");
        }
    }
}

#[cfg(test)]
mod parity_tests;
#[cfg(test)]
mod tests;
