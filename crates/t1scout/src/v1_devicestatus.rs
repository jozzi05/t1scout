//! v1 device status (#145): GET `/api/v1/devicestatus` behind the `v1.devicestatus.read` flag; DELETE
//! `/api/v1/devicestatus` (by `find`) and `/api/v1/devicestatus/{id}` behind `v1.devicestatus.write`. The suffix
//! rewrite has already turned `/api/v1/devicestatus.json` (and every other suffix) into `/api/v1/devicestatus`; the
//! answer is JSON whatever the suffix. Each handler checks the caller first, so a missing credential answers 401
//! before any 400.

use axum::Extension;
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use t1scout_core::auth::Permission;
use t1scout_nightscout::legacy::{LegacyRouteError, LegacyRoutes, route};

use crate::AppState;
use crate::auth::{V1Caller, audit_context_from_caller};
use crate::client_ip::ResolvedClientIp;

pub(crate) fn bind(
    routes: LegacyRoutes<AppState>,
) -> Result<LegacyRoutes<AppState>, LegacyRouteError> {
    routes
        .handle(route::V1_DEVICESTATUS_GET, list)?
        .handle(route::V1_DEVICESTATUS_DELETE, delete)?
        .handle(route::V1_DEVICESTATUS_ID_DELETE, delete_id)
}

/// GET `/api/v1/devicestatus` (HEAD too): `count`, `sort[created_at]` and `find`.
async fn list(
    caller: V1Caller,
    State(state): State<AppState>,
    RawQuery(query): RawQuery,
) -> Response {
    if let Err(denied) = caller.require(Permission::DevicestatusRead) {
        return denied.into_response();
    }
    state
        .v1_devicestatus
        .list(query.as_deref().unwrap_or(""))
        .await
        .into_response()
}

/// DELETE `/api/v1/devicestatus?find…`: everything `find` matches.
async fn delete(
    caller: V1Caller,
    State(state): State<AppState>,
    ip: Option<Extension<ResolvedClientIp>>,
    RawQuery(query): RawQuery,
) -> Response {
    if let Err(denied) = caller.require_v1_write(Permission::DevicestatusDelete) {
        return denied.into_response();
    }
    let ctx = audit_context_from_caller(caller.0, ip.map(|Extension(ip)| ip));
    state
        .v1_devicestatus
        .delete(ctx, query.as_deref().unwrap_or(""))
        .await
        .into_response()
}

/// DELETE `/api/v1/devicestatus/{id}` (`*` or a 24-hex id, ANDed with `find`). The path is checked after the caller,
/// so 401 comes before a malformed-path 400.
async fn delete_id(
    caller: V1Caller,
    State(state): State<AppState>,
    ip: Option<Extension<ResolvedClientIp>>,
    id: Result<Path<String>, PathRejection>,
    RawQuery(query): RawQuery,
) -> Response {
    if let Err(denied) = caller.require_v1_write(Permission::DevicestatusDelete) {
        return denied.into_response();
    }
    let Path(id) = match id {
        Ok(id) => id,
        Err(rejection) => return rejection.into_response(),
    };
    let ctx = audit_context_from_caller(caller.0, ip.map(|Extension(ip)| ip));
    state
        .v1_devicestatus
        .delete_id(ctx, &id, query.as_deref().unwrap_or(""))
        .await
        .into_response()
}

#[cfg(test)]
#[path = "v1_devicestatus_tests.rs"]
mod tests;
