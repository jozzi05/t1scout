//! v1 profile (#153): GET `/api/v1/profile`, `/api/v1/profile/current` and `/api/v1/profiles` behind the
//! `v1.profile.read` flag, POST and PUT `/api/v1/profile` behind `v1.profile.write`. The suffix rewrite has already
//! turned `/api/v1/profile.json` into `/api/v1/profile`. Each handler checks the caller first, so a missing credential
//! answers 401 before any 400. POST and PUT take the raw request last and read the body only after the check, so an
//! unauthorised caller's body is never buffered.

use axum::Extension;
use axum::body::Bytes;
use axum::extract::{FromRequest, RawQuery, Request, State};
use axum::response::{IntoResponse, Response};
use t1scout_core::audit::AuditContext;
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
        .handle(route::V1_PROFILES_GET, list_query)?
        .handle(route::V1_PROFILE_POST, post)?
        .handle(route::V1_PROFILE_PUT, put)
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

/// GET `/api/v1/profiles` (HEAD too): `count`, `sort[startDate]` and `find`.
async fn list_query(
    caller: V1Caller,
    State(state): State<AppState>,
    RawQuery(query): RawQuery,
) -> Response {
    if let Err(denied) = caller.require(Permission::ProfileRead) {
        return denied.into_response();
    }
    state
        .v1_profile
        .list_query(query.as_deref().unwrap_or(""))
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
    match checked_body(caller, &state, ip, req, Permission::ProfileCreate).await {
        Ok((ctx, body)) => state.v1_profile.post(ctx, body).await.into_response(),
        Err(refused) => refused,
    }
}

async fn put(
    caller: V1Caller,
    State(state): State<AppState>,
    ip: Option<Extension<ResolvedClientIp>>,
    req: Request,
) -> Response {
    match checked_body(caller, &state, ip, req, Permission::ProfileUpdate).await {
        Ok((ctx, body)) => state.v1_profile.put(ctx, body).await.into_response(),
        Err(refused) => refused,
    }
}

/// The v1 write check (`permission` and `profile:read`), then the buffered body and the audit context.
async fn checked_body(
    caller: V1Caller,
    state: &AppState,
    ip: Option<Extension<ResolvedClientIp>>,
    req: Request,
    permission: Permission,
) -> Result<(AuditContext, Bytes), Response> {
    if let Err(denied) = caller.require_v1_write(permission) {
        return Err(denied.into_response());
    }
    let V1Body(body) = V1Body::from_request(req, state)
        .await
        .map_err(IntoResponse::into_response)?;
    Ok((
        audit_context_from_caller(caller.0, ip.map(|Extension(ip)| ip)),
        body,
    ))
}

#[cfg(test)]
#[path = "v1_profile_tests.rs"]
mod tests;
