pub mod auth;
pub mod client_ip;
pub mod config;
pub mod keys;
pub mod openapi;
pub(crate) mod realtime;
mod serve;
pub mod store;
pub mod trace;
pub mod ui;
mod v1_devicestatus;
mod v1_entries;
mod v1_profile;
mod v1_status;
mod v1_treatments;

#[cfg(test)]
mod jobs_trial;

use std::future::Future;
use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::{from_fn, map_response_with_state};
use axum::routing::{any, get};
use axum::{Json, Router};
use serde::Serialize;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::id::CoreId;
use t1scout_nightscout::legacy::{
    Flag, LegacyFlags, LegacyFlagsError, LegacyRouteError, LegacyRoutes, route,
};
use t1scout_nightscout::v1::devicestatus::V1Devicestatus;
use t1scout_nightscout::v1::entries::V1Entries;
use t1scout_nightscout::v1::profile::V1Profile;
use t1scout_nightscout::v1::treatments::V1Treatments;
use t1scout_nightscout::v1::{MAX_BODY_BYTES, strip_suffix};
use tokio::net::TcpListener;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::decompression::RequestDecompressionLayer;
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::normalize_path::NormalizePathLayer;
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;
use utoipa::ToSchema;

use crate::auth::{ApiSecretState, CredentialMac, CredentialResolver, FailedAuthRecorder};
use crate::store::Store;

pub use crate::serve::{HEADER_READ_TIMEOUT, SHUTDOWN_GRACE, serve_with};
pub use axum_client_ip::ClientIpSource;
pub use t1scout_nightscout::legacy;

/// Shared application state passed to HTTP handlers via axum `State`.
#[derive(Debug, Clone)]
pub struct AppState {
    store: Store,
    legacy_flags: LegacyFlags,
    resolver: CredentialResolver,
    public_read_role: Option<CoreId>,
    v1_entries: V1Entries,
    v1_profile: V1Profile,
    v1_devicestatus: V1Devicestatus,
    v1_treatments: V1Treatments,
    /// Failed authentication attempts since the last flush; written by [`auth::spawn_failure_flush`]'s task.
    auth_failures: FailedAuthRecorder,
}

impl AppState {
    /// Load Nightscout-layer state that the HTTP stack needs: the legacy flags, the credential resolver built from
    /// the pepper's MAC and the API secret bootstrapped at startup, and the v1 entries, profile, devicestatus and
    /// treatments facades on `store`, sharing the process's clock drift warner.
    pub async fn load(
        store: Store,
        mac: CredentialMac,
        api_secret: ApiSecretState,
        drift: Arc<DriftWarner>,
    ) -> Result<Self, LegacyFlagsError> {
        let legacy_flags = LegacyFlags::load(store.pool().clone()).await?;
        // The flags are not turned on automatically: serving the secret is the operator's choice.
        if api_secret.is_set()
            && !legacy_flags.is_served(Flag::ApiSecretHeader)
            && !legacy_flags.is_served(Flag::ApiSecretQuery)
        {
            tracing::info!(
                "an API secret is set, but no request can present it: turn on the api-secret.header \
                 (or api-secret.query) legacy flag to accept it"
            );
        }
        let v1_entries = V1Entries::new(
            store.pool().clone(),
            store.change_feed(),
            Arc::clone(&drift),
        );
        let v1_profile = V1Profile::new(
            store.pool().clone(),
            store.change_feed(),
            Arc::clone(&drift),
        );
        let v1_devicestatus = V1Devicestatus::new(
            store.pool().clone(),
            store.change_feed(),
            Arc::clone(&drift),
        );
        let v1_treatments = V1Treatments::new(store.pool().clone(), store.change_feed(), drift);
        Ok(Self {
            store,
            legacy_flags,
            resolver: CredentialResolver::new(mac, api_secret),
            public_read_role: None,
            v1_entries,
            v1_profile,
            v1_devicestatus,
            v1_treatments,
            auth_failures: FailedAuthRecorder::new(Clock::System),
        })
    }

    pub fn legacy_flags(&self) -> &LegacyFlags {
        &self.legacy_flags
    }

    /// Test helper: stubs, optional public-read role, flags already loaded on `self`.
    #[cfg(test)]
    pub(crate) fn with_auth(
        mut self,
        resolver: CredentialResolver,
        public_read_role: Option<CoreId>,
    ) -> Self {
        self.resolver = resolver;
        self.public_read_role = public_read_role;
        self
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
///
/// Sets `content-length` here so it is placed before the outer layers. Axum adds `content-length`
/// only in the top-level route future; a disabled request forwarded into the unmatched router would
/// otherwise get it before CORS and `nosniff`, unlike an unknown `/api` path.
async fn api_not_found() -> (StatusCode, [(HeaderName, HeaderValue); 1]) {
    (
        StatusCode::NOT_FOUND,
        [(header::CONTENT_LENGTH, HeaderValue::from_static("0"))],
    )
}

/// Build the HTTP router. With the `embed-ui` feature, paths no route matches are served by the embedded UI;
/// without it they are 404 (in development the UI comes from the Vite dev server).
pub fn try_router(
    state: AppState,
    client_ip_source: ClientIpSource,
) -> Result<Router, LegacyRouteError> {
    #[cfg(feature = "embed-ui")]
    let ui = ui::router::<ui::WebDist>();
    #[cfg(not(feature = "embed-ui"))]
    // A handler fallback is a top-level `MethodRouter`, so unmatched paths get the same
    // `content-length` axum sets on a registered route. `Router::new()` as a fallback service
    // is not top-level and would omit that header, which would make a disabled `/pebble`
    // distinguishable from an unknown path.
    let ui = Router::new().fallback(api_not_found);
    try_router_with_ui(state, ui, client_ip_source)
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

/// Trims trailing slashes before anything else sees the path (v1-query-003: `/api/v1/entries/` is `/api/v1/entries`),
/// so the suffix rewrite and routing see the trimmed path. Every path is trimmed (`/socket.io/` too, which Socket.IO
/// still serves; UI files such as `/favicon.svg/` answer the file), `/` stays `/`, and leading `//` collapse. Wrapped
/// like [`with_v1_suffix`] because a router layer runs after routing. Trimming `/api` paths only would need `tower`'s
/// `Service` in this crate (a dependency change) or a hand-written trim.
pub(crate) fn with_trailing_slash_trim(inner: Router) -> Router {
    Router::new()
        .fallback_service(inner)
        .layer(NormalizePathLayer::trim_trailing_slash())
}

/// `/api`, `/api/` and `/api/{*rest}` answer with [`api_not_found`]. Shared by [`unrouted`] and
/// [`try_router_with`] so the unknown-route reference and production stay the same.
fn with_api_catch_alls<S>(router: Router<S>) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    router
        .route("/api", any(api_not_found))
        .route("/api/", any(api_not_found))
        .route("/api/{*rest}", any(api_not_found))
}

/// `/api` catch-alls plus `ui` as fallback. No outer layers. Always `Router<()>`.
///
/// Public for router composition and the unknown-route reference in tests. Never mount this as a
/// second app.
pub fn unrouted(ui: Router) -> Router {
    with_api_catch_alls(Router::new()).fallback_service(ui)
}

/// CORS, wire cap, gzip inflate, inflated body limit, trace, client IP, request id, `nosniff`.
/// Last `.layer` is outermost. Outermost first: `X-Content-Type-Options: nosniff`, request id (set if
/// missing, echoed), client-IP source and resolution, tracing, then [`http_layers`] (CORS, wire body
/// cap, gzip inflate, inflated body limit). CORS, limits and timeouts stay inside `nosniff` so their
/// own 413/408/415/429 responses also get it. Only `nosniff` goes router-wide: CSP and frame options
/// stay UI-only.
///
/// Public for router composition and the unknown-route reference in tests. Never mount this as a
/// second app.
pub fn with_outer_layers(inner: Router, client_ip_source: ClientIpSource) -> Router {
    http_layers(inner)
        .layer(TraceLayer::new_for_http().make_span_with(trace::make_span))
        .layer(from_fn(client_ip::resolve_client_ip))
        .layer(client_ip_source.into_extension())
        .layer(PropagateRequestIdLayer::x_request_id())
        .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
}

/// Production bindings: each `handle(route::…, handler)?` binds one catalogue route behind its flag.
fn legacy_routes(r: LegacyRoutes<AppState>) -> Result<LegacyRoutes<AppState>, LegacyRouteError> {
    v1_entries::bind(r)
        .and_then(v1_profile::bind)
        .and_then(v1_devicestatus::bind)
        .and_then(v1_status::bind)
        .and_then(v1_treatments::bind)?
        .handle(route::V1_VERIFYAUTH_GET, get(auth::verifyauth))?
        .handle(route::V1_EXPERIMENTS_TEST_GET, get(auth::experiments_test))
}

/// The HTTP router with `ui` as the fallback for every path no route matches. Routes are registered
/// here, before the fallback; layers go on with `Router::layer` after them, so the trace span sees
/// `MatchedPath`. [`with_trailing_slash_trim`] wraps everything, then [`with_v1_suffix`]: trailing
/// slashes are trimmed first (on every path, UI files included), then `/api/v1/….<suffix>` is
/// rewritten, both before routing and before the outer layers.
pub fn try_router_with_ui(
    state: AppState,
    ui: Router,
    client_ip_source: ClientIpSource,
) -> Result<Router, LegacyRouteError> {
    try_router_with(state, ui, client_ip_source, legacy_routes)
}

/// Test seam: `register` binds stub handlers. Production callers pass `legacy_routes`.
///
/// A path that is both a native route and a legacy route panics in [`Router::merge`] at build.
/// That collision is caught by `try_router_builds_with_production_routes` and
/// `native_routes_have_no_legacy_paths`.
pub fn try_router_with(
    state: AppState,
    ui: Router,
    client_ip_source: ClientIpSource,
    register: impl FnOnce(LegacyRoutes<AppState>) -> Result<LegacyRoutes<AppState>, LegacyRouteError>,
) -> Result<Router, LegacyRouteError> {
    build_router(
        state,
        ui,
        client_ip_source,
        register,
        realtime::register_namespaces,
    )
}

/// Production and in-crate tests share this builder. `namespaces` registers Socket.IO namespaces
/// on the engine before the clones are routed.
pub(crate) fn build_router(
    state: AppState,
    ui: Router,
    client_ip_source: ClientIpSource,
    register: impl FnOnce(LegacyRoutes<AppState>) -> Result<LegacyRoutes<AppState>, LegacyRouteError>,
    namespaces: impl FnOnce(&socketioxide::SocketIo, &AppState),
) -> Result<Router, LegacyRouteError> {
    let unmatched = unrouted(ui.clone());
    let legacy =
        register(LegacyRoutes::new(state.legacy_flags().clone(), unmatched))?.into_router();
    let inner = realtime::attach(
        with_api_catch_alls(openapi::native_routes().split_for_parts().0.merge(legacy)),
        &state,
        namespaces,
    )
    // Inside the outer layers, so the hook sees `ResolvedClientIp`.
    .layer(map_response_with_state(state.clone(), auth::count_denied))
    .with_state(state)
    .fallback_service(ui);
    Ok(with_trailing_slash_trim(with_v1_suffix(with_outer_layers(
        inner,
        client_ip_source,
    ))))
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

#[cfg(test)]
mod legacy_composition {
    use super::*;
    use crate::config::DATABASE_FILE_NAME;
    use t1scout_nightscout::legacy::Flag;

    #[tokio::test]
    async fn production_routes_are_catalogue_members() {
        let dir = tempfile::TempDir::new().expect("temp dir");
        let store = Store::open(&dir.path().join(DATABASE_FILE_NAME))
            .await
            .expect("store");
        let state = AppState::load(
            store,
            crate::auth::test_mac(1),
            crate::auth::ApiSecretState::none(),
            std::sync::Arc::new(t1scout_core::clock::DriftWarner::new()),
        )
        .await
        .expect("legacy flags");
        let built = legacy_routes(LegacyRoutes::new(
            state.legacy_flags().clone(),
            unrouted(Router::new()),
        ))
        .expect("production binds should succeed");
        for (path, method) in built.bound_routes() {
            let found = Flag::ALL.into_iter().any(|flag| {
                flag.info()
                    .routes
                    .iter()
                    .any(|route| route.path == path && route.method == *method)
            });
            assert!(
                found,
                "production bind {method} {path} is not in the catalogue"
            );
        }
    }
}

/// Trial only (#523, never merged): `serve` plus one no-op saved-job worker and one no-op hourly schedule on the
/// store's pool, stopped by the same signal within [`SHUTDOWN_GRACE`]. Exists to measure the binary size.
#[cfg(feature = "jobs-trial")]
pub async fn serve_with_trial_jobs(
    listener: TcpListener,
    app: Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
    store: &store::Store,
) -> std::io::Result<()> {
    use apalis::prelude::*;
    use apalis_cron::CronScheduler;
    use jiff_cron::jiff::tz::TimeZone;
    type Tick = apalis_cron::Tick<TimeZone>;
    use apalis_sqlite::{Config, SqliteStorage};

    async fn noop(_: u64) -> Result<(), BoxDynError> {
        Ok(())
    }
    async fn hourly(_: Tick) -> Result<(), BoxDynError> {
        Ok(())
    }

    let (tx, rx) = tokio::sync::watch::channel(false);
    let stopped = move |mut rx: tokio::sync::watch::Receiver<bool>| async move {
        rx.wait_for(|stop| *stop).await.map(|_| ()).map_err(std::io::Error::other)
    };
    let mut stop = rx.clone();
    let pool = store.pool().clone();
    let jobs = WorkerBuilder::new("t1scout-jobs")
        .backend(
            SqliteStorage::<u64>::new(&pool)
                .with_config(Config::default().queue("jobs"))
                .poll_with_strategy(Strategy::new().interval(std::time::Duration::from_secs(1))),
        )
        .build(noop)
        .run_until(stopped(rx.clone()));
    let schedule = std::str::FromStr::from_str("0 0 * * * *").map_err(std::io::Error::other)?;
    let cron = WorkerBuilder::new("t1scout-hourly")
        .backend(CronScheduler::<jiff_cron::Schedule>::new(schedule).with_timezone(TimeZone::UTC).pipe_to(
            SqliteStorage::<Tick>::new(&pool).with_config(Config::default().queue("hourly")),
        ))
        .build(hourly)
        .run_until(stopped(rx));
    let mut workers = tokio::spawn(async move { tokio::join!(jobs, cron) });
    let server = async move {
        serve(listener, app, async move {
            shutdown.await;
            let _ = tx.send(true);
        })
        .await
    };
    let stop_workers = async move {
        // The grace period counts from the signal (or from the server's end, which drops tx).
        let _ = stop.wait_for(|stop| *stop).await;
        match tokio::time::timeout(SHUTDOWN_GRACE, &mut workers).await {
            Ok(Ok((a, b))) => {
                for result in [a, b] {
                    if let Err(err) = result {
                        tracing::error!(error = %err, "job worker stopped with an error");
                    }
                }
            }
            Ok(Err(err)) => tracing::error!(error = %err, "job worker task failed"),
            Err(_) => {
                workers.abort();
                tracing::warn!("job workers did not stop within the grace period");
            }
        }
    };
    let (result, ()) = tokio::join!(server, stop_workers);
    result
}
