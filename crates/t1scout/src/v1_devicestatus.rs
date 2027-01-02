//! v1 device status (#145): GET `/api/v1/devicestatus` behind the `v1.devicestatus.read` flag. The suffix rewrite has
//! already turned `/api/v1/devicestatus.json` (and every other suffix) into `/api/v1/devicestatus`; the answer is JSON
//! whatever the suffix. The handler checks the caller first, so a missing credential answers 401 before any 400.

use axum::extract::{RawQuery, State};
use axum::response::{IntoResponse, Response};
use t1scout_core::auth::Permission;
use t1scout_nightscout::legacy::{LegacyRouteError, LegacyRoutes, route};

use crate::AppState;
use crate::auth::V1Caller;

pub(crate) fn bind(
    routes: LegacyRoutes<AppState>,
) -> Result<LegacyRoutes<AppState>, LegacyRouteError> {
    routes.handle(route::V1_DEVICESTATUS_GET, list)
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

#[cfg(test)]
#[path = "v1_devicestatus_tests.rs"]
mod tests;
