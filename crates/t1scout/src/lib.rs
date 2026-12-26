pub mod client_ip;
pub mod config;
pub mod keys;
pub mod openapi;
mod serve;
pub mod store;
pub mod trace;
pub mod ui;

use std::future::Future;

use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::from_fn;
use axum::routing::any;
use axum::{Json, Router};
use serde::Serialize;
use t1scout_nightscout::legacy::{LegacyFlags, LegacyFlagsError};
use t1scout_nightscout::v1::{MAX_BODY_BYTES, strip_suffix};
use tokio::net::TcpListener;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::decompression::RequestDecompressionLayer;
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;
use utoipa::ToSchema;

use crate::store::Store;

pub use crate::serve::{HEADER_READ_TIMEOUT, SHUTDOWN_GRACE, serve_with};
pub use axum_client_ip::ClientIpSource;
pub use t1scout_nightscout::legacy;

/// Shared application state passed to HTTP handlers via axum `State`.
#[derive(Debug, Clone)]
pub struct AppState {
    store: Store,
    legacy_flags: LegacyFlags,
}

impl AppState {
    /// Load Nightscout-layer state that the HTTP stack needs, including the legacy flags.
    pub async fn load(store: Store) -> Result<Self, LegacyFlagsError> {
        let legacy_flags = LegacyFlags::load(store.pool().clone()).await?;
        Ok(Self {
            store,
            legacy_flags,
        })
    }

    pub fn legacy_flags(&self) -> &LegacyFlags {
        &self.legacy_flags
    }
}

/// Availability of the server process and its database.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
enum HealthStatus {
    Ok,
    Unavailable,
}

#[derive(Debug, Serialize, ToSchema)]
struct HealthResponse {
    status: HealthStatus,
}

/// Reports whether the server and its database are available.
#[utoipa::path(
    get,
    path = "/healthz",
    tag = "health",
    responses(
        (status = 200, description = "Server and database are available", body = HealthResponse),
        (status = 503, description = "Database is unavailable", body = HealthResponse)
    )
)]
async fn healthz(State(state): State<AppState>) -> (StatusCode, Json<HealthResponse>) {
    match state.store.ping().await {
        Ok(()) => (
            StatusCode::OK,
            Json(HealthResponse {
                status: HealthStatus::Ok,
            }),
        ),
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(HealthResponse {
                status: HealthStatus::Unavailable,
            }),
        ),
    }
}

/// Unknown paths under `/api`: a plain 404, so the UI fallback can never answer them with HTML. API routes
/// added later are more specific and win over the `/api/{*rest}` catch-all.
async fn api_not_found() -> StatusCode {
    StatusCode::NOT_FOUND
}

/// Build the HTTP router. With the `embed-ui` feature, paths no route matches are served by the embedded UI;
/// without it they are 404 (in development the UI comes from the Vite dev server).
pub fn router(state: AppState, client_ip_source: ClientIpSource) -> Router {
    #[cfg(feature = "embed-ui")]
    let ui = ui::router::<ui::WebDist>();
    #[cfg(not(feature = "embed-ui"))]
    let ui = Router::new();
    router_with_ui(state, ui, client_ip_source)
}

/// CORS, gzip request inflate, the 16 MiB wire cap and the inflated [`DefaultBodyLimit`].
/// Last `.layer()` is outermost. Inbound: CORS, wire cap, gzip, then the body limit extractors see.
pub(crate) fn http_layers(inner: Router) -> Router {
    inner
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(RequestDecompressionLayer::new())
        .layer(RequestBodyLimitLayer::new(MAX_BODY_BYTES))
        .layer(
            CorsLayer::new()
                .allow_origin(AllowOrigin::any())
                .allow_methods([
                    Method::GET,
                    Method::PUT,
                    Method::POST,
                    Method::DELETE,
                    Method::OPTIONS,
                ])
                .allow_headers([
                    header::CONTENT_TYPE,
                    header::AUTHORIZATION,
                    header::CONTENT_LENGTH,
                    HeaderName::from_static("x-requested-with"),
                ]),
        )
}

/// Rewrites `/api/v1/….<suffix>` before the inner router matches. `Router::layer` cannot rewrite
/// the URI, so this wraps `inner` as the only fallback. Probe tests apply the same wrap.
pub(crate) fn with_v1_suffix(inner: Router) -> Router {
    Router::new()
        .fallback_service(inner)
        .layer(from_fn(strip_suffix))
}

/// The HTTP router with `ui` as the fallback for every path no route matches. Routes are registered here,
/// before the fallback; layers go on with `Router::layer` after them, so the trace span sees `MatchedPath`.
/// Outermost first: v1 suffix rewrite, `X-Content-Type-Options: nosniff`, request id (set if missing,
/// echoed), client-IP source and resolution, tracing, then [`http_layers`] (CORS, wire body cap, gzip
/// inflate, inflated body limit). The rewrite wraps the rest so it runs before routing and so the
/// trace span still sees `MatchedPath` from the inner router.
/// CORS, limits and timeouts stay inside `nosniff` so their own 413/408/415/429 responses also get it.
/// Only `nosniff` goes router-wide: CSP and frame options stay UI-only.
pub fn router_with_ui(state: AppState, ui: Router, client_ip_source: ClientIpSource) -> Router {
    with_v1_suffix(
        http_layers(
            openapi::native_routes()
                .split_for_parts()
                .0
                .route("/api", any(api_not_found))
                .route("/api/", any(api_not_found))
                .route("/api/{*rest}", any(api_not_found))
                .with_state(state)
                .fallback_service(ui),
        )
        .layer(TraceLayer::new_for_http().make_span_with(trace::make_span))
        .layer(from_fn(client_ip::resolve_client_ip))
        .layer(client_ip_source.into_extension())
        .layer(PropagateRequestIdLayer::x_request_id())
        .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        )),
    )
}

/// Run the HTTP server on `listener` until `shutdown` resolves, with [`HEADER_READ_TIMEOUT`] and
/// [`SHUTDOWN_GRACE`].
pub async fn serve(
    listener: TcpListener,
    app: Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    serve_with(listener, app, shutdown, HEADER_READ_TIMEOUT, SHUTDOWN_GRACE).await
}

#[cfg(test)]
mod v1_http;

/// Resolves when SIGINT (Ctrl+C) or SIGTERM is received.
///
/// The handlers are installed when this function is called, not when the returned future is first
/// polled. Call it after the server is ready to shut down (after the TCP bind) and before logging
/// that the server is listening.
///
/// # Panics
///
/// Panics if called outside a Tokio runtime with the signal driver enabled.
pub fn shutdown_signal() -> impl Future<Output = ()> + Send + 'static {
    #[cfg(unix)]
    {
        let interrupt = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt());
        if let Err(err) = &interrupt {
            tracing::error!(error = %err, "failed to install Ctrl+C signal handler");
        }
        let terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate());
        if let Err(err) = &terminate {
            tracing::error!(error = %err, "failed to install SIGTERM signal handler");
        }

        async move {
            let ctrl_c = async {
                match interrupt {
                    Ok(mut stream) => {
                        stream.recv().await;
                    }
                    Err(_) => std::future::pending::<()>().await,
                }
            };
            let terminate = async {
                match terminate {
                    Ok(mut stream) => {
                        stream.recv().await;
                    }
                    Err(_) => std::future::pending::<()>().await,
                }
            };

            tokio::select! {
                () = ctrl_c => {
                    tracing::info!("received SIGINT, starting graceful shutdown");
                }
                () = terminate => {
                    tracing::info!("received SIGTERM, starting graceful shutdown");
                }
            }
        }
    }

    #[cfg(windows)]
    {
        let ctrl_c = tokio::signal::windows::ctrl_c();
        if let Err(err) = &ctrl_c {
            tracing::error!(error = %err, "failed to install Ctrl+C signal handler");
        }

        async move {
            match ctrl_c {
                Ok(mut stream) => {
                    stream.recv().await;
                }
                Err(_) => std::future::pending::<()>().await,
            }
            tracing::info!("received SIGINT, starting graceful shutdown");
        }
    }
}
