//! OpenAPI document for the t1scout-native HTTP API, generated from the handlers.
//!
//! Native routes are registered on [`native_routes`] with `routes!()`, so a handler cannot be added
//! without its `#[utoipa::path]` documentation. The `/api` 404 catch-alls, the UI fallback, and the
//! legacy Nightscout v1/v2 routes stay out of the document.

use utoipa::OpenApi;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::AppState;

/// Base document metadata. Paths and schemas come from [`native_routes`].
#[derive(OpenApi)]
#[openapi(
    info(
        title = "t1scout",
        description = "t1scout-native HTTP API. Legacy Nightscout v1 and v2 routes are not included.",
        license(name = "AGPL-3.0-or-later", identifier = "AGPL-3.0-or-later")
    ),
    tags((
        name = "health",
        description = "Process and database availability."
    ))
)]
struct ApiDoc;

/// Native routes and the OpenAPI paths collected from their handlers.
pub(crate) fn native_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::with_openapi(ApiDoc::openapi()).routes(routes!(crate::healthz))
}

/// OpenAPI document for the t1scout-native HTTP API.
pub fn document() -> utoipa::openapi::OpenApi {
    native_routes().split_for_parts().1
}
