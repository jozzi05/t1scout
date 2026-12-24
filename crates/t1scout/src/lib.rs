pub mod client_ip;
pub mod config;
pub mod keys;
pub mod middleware;
pub mod openapi;
mod serve;
pub mod store;
pub mod ui;

use std::future::Future;

use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{from_fn, from_fn_with_state};
use axum::routing::any;
use axum::{Json, Router};
use serde::Serialize;
use t1scout_nightscout::legacy::{LegacyFlags, LegacyFlagsError};
use tokio::net::TcpListener;
use tower_http::set_header::SetResponseHeaderLayer;
use utoipa::ToSchema;

use crate::store::Store;

pub use crate::client_ip::{ClientIp, ClientKey, TrustedProxies};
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
pub fn router(state: AppState) -> Router {
    router_with_proxies(state, TrustedProxies::default())
}

/// The HTTP router with `ui` as the fallback for every path no route matches. Tracing is applied with
/// `Router::layer` after every route and the fallback so `MatchedPath` is present. Client-IP resolution
/// sits outside tracing. The outermost layer adds `X-Content-Type-Options: nosniff`.
pub fn router_with_ui(state: AppState, ui: Router, trusted_proxies: TrustedProxies) -> Router {
    openapi::native_routes()
        .split_for_parts()
        .0
        .route("/api", any(api_not_found))
        .route("/api/", any(api_not_found))
        .route("/api/{*rest}", any(api_not_found))
        .with_state(state)
        .fallback_service(ui)
        .layer(from_fn(middleware::trace_request))
        .layer(from_fn_with_state(
            trusted_proxies,
            middleware::resolve_client_ip,
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
}

/// Build the router used by [`serve`] with the configured trusted-proxy list.
pub fn router_with_proxies(state: AppState, trusted_proxies: TrustedProxies) -> Router {
    #[cfg(feature = "embed-ui")]
    let ui = ui::router::<ui::WebDist>();
    #[cfg(not(feature = "embed-ui"))]
    let ui = Router::new();
    router_with_ui(state, ui, trusted_proxies)
}

/// Run the HTTP server on `listener` until `shutdown` resolves.
pub async fn serve(
    listener: TcpListener,
    app: Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    serve::serve(listener, app, shutdown).await
}

/// Run the HTTP server with an explicit header-read timeout. Integration tests only.
#[doc(hidden)]
pub async fn serve_with(
    listener: TcpListener,
    app: Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
    header_read_timeout: std::time::Duration,
) -> std::io::Result<()> {
    serve::serve_with(listener, app, shutdown, header_read_timeout).await
}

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
