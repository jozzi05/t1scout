pub mod config;
pub mod ui;

use std::future::Future;

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use axum::routing::{any, get};
use axum::{Json, Router};
use serde::Serialize;
use tokio::net::TcpListener;

#[derive(Debug, Serialize)]
struct HealthResponse {
    status: &'static str,
}

async fn healthz() -> Json<HealthResponse> {
    Json(HealthResponse { status: "ok" })
}

/// Unknown paths under `/api`: a plain 404, so the UI fallback can never answer them with HTML. API routes
/// added later are more specific and win over the `/api/{*rest}` catch-all.
async fn api_not_found() -> StatusCode {
    StatusCode::NOT_FOUND
}

/// `X-Content-Type-Options` value applied to every HTTP response.
const NOSNIFF: HeaderValue = HeaderValue::from_static("nosniff");

/// Inserts [`NOSNIFF`] on every response. Outermost layer of [`router_with_ui`], so it covers `/healthz`,
/// `/api` 404s, the UI fallback and axum's own 405/404. CSP and frame options stay UI-only (`ui.rs`).
async fn nosniff(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::X_CONTENT_TYPE_OPTIONS, NOSNIFF);
    response
}

/// Build the HTTP router. With the `embed-ui` feature, paths no route matches are served by the embedded UI;
/// without it they are 404 (in development the UI comes from the Vite dev server).
pub fn router() -> Router {
    #[cfg(feature = "embed-ui")]
    let ui = ui::router::<ui::WebDist>();
    #[cfg(not(feature = "embed-ui"))]
    let ui = Router::new();
    router_with_ui(ui)
}

/// The HTTP router with `ui` as the fallback for every path no route matches. Routes are registered here,
/// before the fallback. The outermost layer adds `X-Content-Type-Options: nosniff` to every response;
/// routes must be registered before it. Only nosniff goes router-wide: CSP and frame options stay UI-only.
pub fn router_with_ui(ui: Router) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api", any(api_not_found))
        .route("/api/", any(api_not_found))
        .route("/api/{*rest}", any(api_not_found))
        .fallback_service(ui)
        .layer(axum::middleware::map_response(nosniff))
}

/// Run the HTTP server on `listener` until `shutdown` resolves.
pub async fn serve(
    listener: TcpListener,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    axum::serve(listener, router())
        .with_graceful_shutdown(shutdown)
        .await
}

/// Resolves when SIGINT (Ctrl+C) or SIGTERM is received.
pub async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            tracing::error!(error = %err, "failed to install Ctrl+C signal handler");
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut stream) => {
                stream.recv().await;
            }
            Err(err) => {
                tracing::error!(error = %err, "failed to install SIGTERM signal handler");
                std::future::pending::<()>().await;
            }
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {
            tracing::info!("received SIGINT, starting graceful shutdown");
        }
        () = terminate => {
            tracing::info!("received SIGTERM, starting graceful shutdown");
        }
    }
}
