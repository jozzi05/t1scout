//! v1 entries (#143): GET `/api/v1/entries` and `/api/v1/entries/{spec}` behind the `v1.entries.read` flag, POST
//! `/api/v1/entries` and DELETE `/api/v1/entries?find…` behind `v1.entries.write`. The suffix rewrite has already
//! turned `/api/v1/entries.json` into `/api/v1/entries` and set `Accept`.
//! Each handler checks the caller before reading the body or the query, so a missing
//! credential answers 401 before any 400 (v1-entries-050). POST takes the raw request last and
//! reads the body only after the check, so an unauthorised caller's body is never buffered.

use axum::Extension;
use axum::extract::rejection::PathRejection;
use axum::extract::{FromRequest, Path, RawQuery, Request, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use t1scout_core::auth::Permission;
use t1scout_nightscout::legacy::{LegacyRouteError, LegacyRoutes, route};
use t1scout_nightscout::v1::V1Body;
use t1scout_nightscout::v1::entries::ListSpec;

use crate::AppState;
use crate::auth::{V1Caller, audit_context_from_caller};
use crate::client_ip::ResolvedClientIp;

pub(crate) fn bind(
    routes: LegacyRoutes<AppState>,
) -> Result<LegacyRoutes<AppState>, LegacyRouteError> {
    routes
        .handle(route::V1_ENTRIES_GET, list)?
        .handle(route::V1_ENTRIES_SPEC_GET, list_spec)?
        .handle(route::V1_ENTRIES_POST, post)?
        .handle(route::V1_ENTRIES_DELETE, delete)
}

/// GET `/api/v1/entries` (HEAD too: axum answers it from the GET route without the body).
async fn list(
    caller: V1Caller,
    State(state): State<AppState>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    if let Err(denied) = caller.require(Permission::EntriesRead) {
        return denied.into_response();
    }
    state
        .v1_entries
        .list(ListSpec::All, query.as_deref().unwrap_or(""), &headers)
        .await
        .into_response()
}

/// GET `/api/v1/entries/{spec}`: `current`, a 24-hex id, or a type. The path is checked after the caller, so 401 comes
/// before a malformed-path 400.
async fn list_spec(
    caller: V1Caller,
    State(state): State<AppState>,
    spec: Result<Path<String>, PathRejection>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    if let Err(denied) = caller.require(Permission::EntriesRead) {
        return denied.into_response();
    }
    let Path(spec) = match spec {
        Ok(spec) => spec,
        Err(rejection) => return rejection.into_response(),
    };
    state
        .v1_entries
        .list(
            ListSpec::from_path(&spec),
            query.as_deref().unwrap_or(""),
            &headers,
        )
        .await
        .into_response()
}

async fn post(
    caller: V1Caller,
    State(state): State<AppState>,
    ip: Option<Extension<ResolvedClientIp>>,
    req: Request,
) -> Response {
    if let Err(denied) = caller.require_v1_write(Permission::EntriesCreate) {
        return denied.into_response();
    }
    let V1Body(body) = match V1Body::from_request(req, &state).await {
        Ok(body) => body,
        Err(err) => return err.into_response(),
    };
    let ctx = audit_context_from_caller(caller.0, ip.map(|Extension(ip)| ip));
    state.v1_entries.post(ctx, body).await.into_response()
}

async fn delete(
    caller: V1Caller,
    State(state): State<AppState>,
    ip: Option<Extension<ResolvedClientIp>>,
    RawQuery(query): RawQuery,
) -> Response {
    if let Err(denied) = caller.require_v1_write(Permission::EntriesDelete) {
        return denied.into_response();
    }
    let ctx = audit_context_from_caller(caller.0, ip.map(|Extension(ip)| ip));
    state
        .v1_entries
        .delete(ctx, query.as_deref().unwrap_or(""))
        .await
        .into_response()
}

#[cfg(test)]
#[path = "v1_entries_tests.rs"]
pub(crate) mod tests;
