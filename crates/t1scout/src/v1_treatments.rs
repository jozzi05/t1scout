//! v1 treatments (#144): GET `/api/v1/treatments` behind the `v1.treatments.read` flag. The suffix rewrite has already
//! turned `/api/v1/treatments.json` into `/api/v1/treatments`; every suffix answers JSON (v1-query-011). The handler
//! checks the caller before reading the query, so a missing credential answers 401 before any 400.

use axum::extract::{RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use t1scout_core::auth::Permission;
use t1scout_nightscout::legacy::{LegacyRouteError, LegacyRoutes, route};

use crate::AppState;
use crate::auth::V1Caller;

pub(crate) fn bind(
    routes: LegacyRoutes<AppState>,
) -> Result<LegacyRoutes<AppState>, LegacyRouteError> {
    routes.handle(route::V1_TREATMENTS_GET, list)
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

#[cfg(test)]
#[path = "v1_treatments_tests.rs"]
mod tests;
