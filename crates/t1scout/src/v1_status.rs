//! v1 status (#154): GET `/api/v1/status` and `/api/v1/status.js` behind the `v1.status` flag. The suffix rewrite has
//! already turned `.json`, `.txt`, `.html`, `.png` and `.svg` into `Accept`; `.js` is bound as its own path because
//! Nightscout accepts it only on status. Each handler checks `status:read` first, so a missing credential answers 401
//! before any 406.
//!
//! The JSON and JS variants carry the site's units. The server has no site settings yet (#173), so they answer 503:
//! no unit is ever assumed.

use axum::extract::State;
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use t1scout_core::auth::Permission;
use t1scout_core::clock::Clock;
use t1scout_nightscout::legacy::{Flag, LegacyRouteError, LegacyRoutes, route};
use t1scout_nightscout::v1::status::{
    DocumentFormat, StatusFacts, StatusFormat, StatusSite, document_response, negotiate_status,
    site_settings_missing,
};

use crate::AppState;
use crate::auth::V1Caller;

/// Served flags that accept v1 writes: `apiEnabled` reports whether any is on.
const WRITE_FLAGS: [Flag; 4] = [
    Flag::V1EntriesWrite,
    Flag::V1ProfileWrite,
    Flag::V1DevicestatusWrite,
    Flag::V1TreatmentsWrite,
];

pub(crate) fn bind(
    routes: LegacyRoutes<AppState>,
) -> Result<LegacyRoutes<AppState>, LegacyRouteError> {
    routes
        .handle(route::V1_STATUS_GET, status)?
        .handle(route::V1_STATUS_JS_GET, status_js)
}

/// GET `/api/v1/status` (HEAD too), negotiated on `Accept`.
async fn status(caller: V1Caller, State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(denied) = caller.require(Permission::StatusRead) {
        return denied.into_response();
    }
    answer(&state, negotiate_status(headers.get(header::ACCEPT)))
}

/// GET `/api/v1/status.js` (HEAD too): always the script. A script any page can include with `<script src>`, so
/// this route must never accept cookie or session credentials (`V1Caller` reads only `api-secret`, `?token=` and
/// `?secret=`).
async fn status_js(caller: V1Caller, State(state): State<AppState>) -> Response {
    if let Err(denied) = caller.require(Permission::StatusRead) {
        return denied.into_response();
    }
    answer(&state, StatusFormat::Document(DocumentFormat::Js))
}

fn answer(state: &AppState, format: StatusFormat) -> Response {
    let document = match format {
        StatusFormat::Plain(plain) => return plain.into_response(),
        StatusFormat::Document(document) => document,
    };
    match site(state) {
        Some(site) => document_response(document, &site, facts(state), Clock::System.now()),
        None => {
            tracing::warn!("v1 status: the site's units are not set, answering 503");
            site_settings_missing()
        }
    }
}

/// The stored site settings. None exist before #173.
fn site(_state: &AppState) -> Option<StatusSite> {
    None
}

fn facts(state: &AppState) -> StatusFacts {
    let flags = state.legacy_flags();
    StatusFacts {
        api_enabled: WRITE_FLAGS.into_iter().any(|flag| flags.is_served(flag)),
        // The careportal enters treatments with POST `/api/v1/treatments`.
        careportal: flags.is_served(Flag::V1TreatmentsWrite),
        public_read: state.public_read_role.is_some(),
    }
}

#[cfg(test)]
#[path = "v1_status_tests.rs"]
mod tests;
