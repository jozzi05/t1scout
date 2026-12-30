//! v1 entries writes (#143): POST `/api/v1/entries` and DELETE `/api/v1/entries?find…`, behind the
//! `v1.entries.write` flag. The suffix rewrite has already turned `/api/v1/entries.json` into `/api/v1/entries`.
//! Each handler checks the caller before reading the body or the query, so a missing
//! credential answers 401 before any 400 (v1-entries-050).

use axum::Extension;
use axum::extract::{RawQuery, State};
use axum::response::{IntoResponse, Response};
use t1scout_core::auth::Permission;
use t1scout_nightscout::legacy::{LegacyRouteError, LegacyRoutes, route};
use t1scout_nightscout::v1::{V1Body, V1Error};

use crate::AppState;
use crate::auth::{V1Caller, audit_context_from_caller};
use crate::client_ip::ResolvedClientIp;

pub(crate) fn bind(
    routes: LegacyRoutes<AppState>,
) -> Result<LegacyRoutes<AppState>, LegacyRouteError> {
    routes
        .handle(route::V1_ENTRIES_POST, post)?
        .handle(route::V1_ENTRIES_DELETE, delete)
}

async fn post(
    caller: V1Caller,
    State(state): State<AppState>,
    ip: Option<Extension<ResolvedClientIp>>,
    body: Result<V1Body, V1Error>,
) -> Response {
    if let Err(denied) = caller.require_v1_write(Permission::EntriesCreate) {
        return denied.into_response();
    }
    let V1Body(body) = match body {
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
mod tests;
