//! v1 profile (#153): GET `/api/v1/profile` and `/api/v1/profile/current` behind the `v1.profile.read` flag and POST
//! `/api/v1/profile` behind `v1.profile.write`. The suffix rewrite has already turned `/api/v1/profile.json` into
//! `/api/v1/profile`. Each handler checks the caller first, so a missing credential answers 401 before any 400. POST
//! takes the raw request last and reads the body only after the check, so an unauthorised caller's body is never
//! buffered.

use axum::Extension;
use axum::extract::{FromRequest, RawQuery, Request, State};
use axum::response::{IntoResponse, Response};
use t1scout_core::auth::Permission;
use t1scout_nightscout::legacy::{LegacyRouteError, LegacyRoutes, route};
use t1scout_nightscout::v1::V1Body;

use crate::AppState;
use crate::auth::{V1Caller, audit_context_from_caller};
use crate::client_ip::ResolvedClientIp;

pub(crate) fn bind(
    routes: LegacyRoutes<AppState>,
) -> Result<LegacyRoutes<AppState>, LegacyRouteError> {
    routes
        .handle(route::V1_PROFILE_GET, list)?
        .handle(route::V1_PROFILE_CURRENT_GET, current)?
        .handle(route::V1_PROFILE_POST, post)
}

/// GET `/api/v1/profile` (HEAD too). Only `count` is read.
async fn list(
    caller: V1Caller,
    State(state): State<AppState>,
    RawQuery(query): RawQuery,
) -> Response {
    if let Err(denied) = caller.require(Permission::ProfileRead) {
        return denied.into_response();
    }
    state
        .v1_profile
        .list(query.as_deref().unwrap_or(""))
        .await
        .into_response()
}

/// GET `/api/v1/profile/current` (HEAD too). The query string is ignored, as Nightscout does.
async fn current(caller: V1Caller, State(state): State<AppState>) -> Response {
    if let Err(denied) = caller.require(Permission::ProfileRead) {
        return denied.into_response();
    }
    state.v1_profile.current().await.into_response()
}

async fn post(
    caller: V1Caller,
    State(state): State<AppState>,
    ip: Option<Extension<ResolvedClientIp>>,
    req: Request,
) -> Response {
    if let Err(denied) = caller.require_v1_write(Permission::ProfileCreate) {
        return denied.into_response();
    }
    let V1Body(body) = match V1Body::from_request(req, &state).await {
        Ok(body) => body,
        Err(err) => return err.into_response(),
    };
    let ctx = audit_context_from_caller(caller.0, ip.map(|Extension(ip)| ip));
    state.v1_profile.post(ctx, body).await.into_response()
}

#[cfg(test)]
#[path = "v1_profile_tests.rs"]
mod tests;
