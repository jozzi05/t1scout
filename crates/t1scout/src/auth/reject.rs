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
    /// v1 401 for a caller whose credential did not resolve (already counted as a failed credential).
    UnauthorizedV1,
    /// v1 401 for a caller without a bad credential: none at all, or a valid one without the permission.
    /// The same response as [`Self::UnauthorizedV1`], marked so the denial is counted once.
    DeniedV1,
    V3Missing,
    V3Bad,
    V3Forbidden {
        nightscout: &'static str,
    },
    Internal {
        surface: ApiSurface,
    },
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

/// Response extension on a [`AuthRejection::DeniedV1`] response, read by `count_denied`. Extensions are
/// never sent to the client.
#[derive(Debug, Clone, Copy)]
pub(super) struct DeniedMarker;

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

/// Nightscout's `res.status(401).json` sends `application/json; charset=utf-8` (auth-v1-005).
fn unauthorized_v1() -> Response {
    (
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
        .into_response()
}

impl IntoResponse for AuthRejection {
    fn into_response(self) -> Response {
        match self {
            Self::UnauthorizedV1 => unauthorized_v1(),
            Self::DeniedV1 => {
                let mut response = unauthorized_v1();
                response.extensions_mut().insert(DeniedMarker);
                response
            }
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
