//! HTTP rejection bodies for authentication and permission checks.

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use t1scout_nightscout::v1::JSON_CONTENT_TYPE;

use super::ApiSurface;
use super::resolve::{ResolveError, StorageKind};

/// Why a request was refused. Bodies never include presented values.
#[derive(Debug, Clone, Copy)]
pub enum AuthRejection {
    UnauthorizedV1,
    V3Missing,
    V3Bad,
    V3Forbidden { nightscout: &'static str },
    Internal { surface: ApiSurface },
}

impl AuthRejection {
    pub(crate) fn from_storage(surface: ApiSurface, err: ResolveError) -> Self {
        let ResolveError::Storage { kind, column } = err;
        // Db already logged its cause in `acquire` or `storage_error`.
        if kind != StorageKind::Db {
            tracing::error!(
                kind = ?kind,
                column = column.unwrap_or(""),
                "auth storage failed"
            );
        }
        Self::Internal { surface }
    }
}

#[derive(Serialize)]
struct V1Unauthorized {
    status: u16,
    message: &'static str,
    description: &'static str,
}

#[derive(Serialize)]
struct StatusMessage {
    status: u16,
    message: String,
}

#[derive(Serialize)]
struct V1Internal {
    error: V1InternalBody,
}

#[derive(Serialize)]
struct V1InternalBody {
    message: &'static str,
    status: u16,
}

impl IntoResponse for AuthRejection {
    fn into_response(self) -> Response {
        match self {
            // Nightscout's `res.status(401).json` sends `application/json; charset=utf-8` (auth-v1-005).
            Self::UnauthorizedV1 => (
                StatusCode::UNAUTHORIZED,
                [(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static(JSON_CONTENT_TYPE),
                )],
                Json(V1Unauthorized {
                    status: 401,
                    message: "Unauthorized",
                    description: "Invalid/Missing",
                }),
            )
                .into_response(),
            Self::V3Missing => (
                StatusCode::UNAUTHORIZED,
                Json(StatusMessage {
                    status: 401,
                    message: "Missing or bad access token or JWT".to_owned(),
                }),
            )
                .into_response(),
            Self::V3Bad => (
                StatusCode::UNAUTHORIZED,
                Json(StatusMessage {
                    status: 401,
                    message: "Bad access token or JWT".to_owned(),
                }),
            )
                .into_response(),
            Self::V3Forbidden { nightscout } => (
                StatusCode::FORBIDDEN,
                Json(StatusMessage {
                    status: 403,
                    message: format!("Missing permission {nightscout}"),
                }),
            )
                .into_response(),
            Self::Internal { surface } => match surface {
                ApiSurface::V1 => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(V1Internal {
                        error: V1InternalBody {
                            message: "Internal Server Error",
                            status: 500,
                        },
                    }),
                )
                    .into_response(),
                ApiSurface::V3 => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(StatusMessage {
                        status: 500,
                        message: "Internal Server Error".to_owned(),
                    }),
                )
                    .into_response(),
            },
        }
    }
}
