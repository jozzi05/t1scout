//! v1 treatments (#144): GET `/api/v1/treatments` behind the `v1.treatments.read` flag; POST, PUT and DELETE
//! `/api/v1/treatments` and DELETE `/api/v1/treatments/{id}` behind `v1.treatments.write`. The suffix rewrite has
//! already turned `/api/v1/treatments.json` into `/api/v1/treatments`; every suffix answers JSON (v1-query-011). Each
//! handler checks the caller before reading the body, the path or the query, so a missing credential answers 401
//! before any 400 or 413.

use axum::Extension;
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, RawQuery, Request, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use t1scout_core::auth::Permission;
use t1scout_nightscout::legacy::{LegacyRouteError, LegacyRoutes, route};

use crate::AppState;
use crate::auth::{V1Caller, audit_context_from_caller};
use crate::client_ip::ResolvedClientIp;
use crate::v1_write::checked_body;

pub(crate) fn bind(
    routes: LegacyRoutes<AppState>,
) -> Result<LegacyRoutes<AppState>, LegacyRouteError> {
    routes
        .handle(route::V1_TREATMENTS_GET, list)?
        .handle(route::V1_TREATMENTS_POST, post)?
        .handle(route::V1_TREATMENTS_PUT, put)?
        .handle(route::V1_TREATMENTS_DELETE, delete)?
        .handle(route::V1_TREATMENTS_ID_DELETE, delete_id)
}

/// GET `/api/v1/treatments` (HEAD too: axum answers it from the GET route without the body).
async fn list(
    caller: V1Caller,
    State(state): State<AppState>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    if let Err(denied) = caller.require(Permission::TreatmentsRead) {
        return denied.into_response();
    }
    state
        .v1_treatments
        .list(query.as_deref().unwrap_or(""), &headers)
        .await
        .into_response()
}

/// POST `/api/v1/treatments`: `treatments:create` and `treatments:read`, checked before the body is read.
async fn post(
    caller: V1Caller,
    State(state): State<AppState>,
    ip: Option<Extension<ResolvedClientIp>>,
    req: Request,
) -> Response {
    match checked_body(caller, &state, ip, req, Permission::TreatmentsCreate).await {
        Ok((ctx, body)) => state.v1_treatments.post(ctx, body).await.into_response(),
        Err(refused) => refused,
    }
}

/// PUT `/api/v1/treatments`: `treatments:update` and `treatments:read`, checked before the body is read.
async fn put(
    caller: V1Caller,
    State(state): State<AppState>,
    ip: Option<Extension<ResolvedClientIp>>,
    req: Request,
) -> Response {
    match checked_body(caller, &state, ip, req, Permission::TreatmentsUpdate).await {
        Ok((ctx, body)) => state.v1_treatments.put(ctx, body).await.into_response(),
        Err(refused) => refused,
    }
}

/// DELETE `/api/v1/treatments?find…`: `treatments:delete` and `treatments:read`.
async fn delete(
    caller: V1Caller,
    State(state): State<AppState>,
    ip: Option<Extension<ResolvedClientIp>>,
    RawQuery(query): RawQuery,
) -> Response {
    if let Err(denied) = caller.require_v1_write(Permission::TreatmentsDelete) {
        return denied.into_response();
    }
    let ctx = audit_context_from_caller(caller.0, ip.map(|Extension(ip)| ip));
    state
        .v1_treatments
        .delete(ctx, query.as_deref().unwrap_or(""))
        .await
        .into_response()
}

/// DELETE `/api/v1/treatments/{id}` (or `/*`). The path is checked after the caller, so 401 comes before a
/// malformed-path 400.
async fn delete_id(
    caller: V1Caller,
    State(state): State<AppState>,
    ip: Option<Extension<ResolvedClientIp>>,
    id: Result<Path<String>, PathRejection>,
    RawQuery(query): RawQuery,
) -> Response {
    if let Err(denied) = caller.require_v1_write(Permission::TreatmentsDelete) {
        return denied.into_response();
    }
    let Path(id) = match id {
        Ok(id) => id,
        Err(rejection) => return rejection.into_response(),
    };
    let ctx = audit_context_from_caller(caller.0, ip.map(|Extension(ip)| ip));
    state
        .v1_treatments
        .delete_id(ctx, &id, query.as_deref().unwrap_or(""))
        .await
        .into_response()
}

#[cfg(test)]
#[path = "v1_treatments_tests.rs"]
mod tests;
