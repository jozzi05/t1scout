//! Bind legacy handlers behind the two-level flag gate. A disabled or unbound method is forwarded
//! to the unmatched-request service so the HTTP answer matches a path that was never registered.

use std::collections::{BTreeMap, BTreeSet};

use axum::Router;
use axum::extract::{MatchedPath, Request, State};
use axum::handler::Handler;
use axum::http::Method;
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{MethodFilter, any_service, on};
use tower::ServiceExt;

use super::catalogue::{Flag, LegacyRoute};
use super::flags::LegacyFlags;

/// Builds the gated legacy router. `S` is the handler state (`AppState` in the binary).
pub struct LegacyRoutes<S> {
    flags: LegacyFlags,
    /// Always `Router<()>`; the unmatched-request service, cloned per path and into the gate.
    unrouted: Router,
    paths: BTreeMap<&'static str, axum::routing::MethodRouter<S>>,
    bound: BTreeSet<(&'static str, Method)>,
}

/// Startup failure while binding a legacy route. Display names method and path from code, never
/// from client input.
#[derive(Debug, thiserror::Error)]
pub enum LegacyRouteError {
    #[error("legacy route {method} {path} is bound twice")]
    Duplicate { method: Method, path: &'static str },
    #[error("legacy route {method} {path} is not in the catalogue for {flag}")]
    NotInCatalogue {
        method: Method,
        path: &'static str,
        flag: &'static str,
    },
    #[error("legacy route {method} {path} uses a method axum cannot route")]
    UnsupportedMethod { method: Method, path: &'static str },
}

#[derive(Clone)]
struct Gate {
    flags: LegacyFlags,
    unrouted: Router,
    flag: Flag,
}

impl<S: Clone + Send + Sync + 'static> LegacyRoutes<S> {
    pub fn new(flags: LegacyFlags, unrouted: Router) -> Self {
        Self {
            flags,
            unrouted,
            paths: BTreeMap::new(),
            bound: BTreeSet::new(),
        }
    }

    /// Bind `handler` to a catalogue route. The method is wrapped with the flag gate.
    pub fn handle<H, T>(mut self, route: LegacyRoute, handler: H) -> Result<Self, LegacyRouteError>
    where
        H: Handler<T, S>,
        T: 'static,
    {
        if !route.flag.info().routes.contains(&route) {
            return Err(LegacyRouteError::NotInCatalogue {
                method: route.method,
                path: route.path,
                flag: route.flag.info().id,
            });
        }
        if !self.bound.insert((route.path, route.method.clone())) {
            return Err(LegacyRouteError::Duplicate {
                method: route.method,
                path: route.path,
            });
        }
        let Ok(filter) = MethodFilter::try_from(route.method.clone()) else {
            return Err(LegacyRouteError::UnsupportedMethod {
                method: route.method,
                path: route.path,
            });
        };

        let gated = on(filter, handler).route_layer(middleware::from_fn_with_state(
            Gate {
                flags: self.flags.clone(),
                unrouted: self.unrouted.clone(),
                flag: route.flag,
            },
            gate,
        ));

        let base = match self.paths.remove(route.path) {
            Some(existing) => existing,
            None => {
                // `any_service` skips `Allow` (`method_routing.rs`:
                // `fallback_service(svc).skip_allow_header()`). Unbound methods therefore answer
                // like an unmatched path, with no `Allow` header.
                any_service(self.unrouted.clone())
            }
        };
        // `MethodRouter::merge` panics on overlapping methods; the `bound` set already rejected a
        // duplicate bind, so that panic is unreachable.
        self.paths.insert(route.path, base.merge(gated));
        Ok(self)
    }

    /// Registers every bound path. Each path's `MethodRouter` is the `any_service(unrouted)`
    /// base with the gated method routers merged in.
    pub fn into_router(self) -> Router<S> {
        let mut router = Router::new();
        for (path, methods) in self.paths {
            router = router.route(path, methods);
        }
        router
    }

    /// Bound `(path, method)` pairs, for the production membership test.
    pub fn bound_routes(&self) -> impl Iterator<Item = (&'static str, &Method)> {
        self.bound.iter().map(|(path, method)| (*path, method))
    }
}

/// If the flag is served, run the handler. Otherwise forward to the unmatched-request service.
///
/// `MatchedPath` is removed first so that service sees the same request an unknown path would.
/// The trace span is already created and still records the catalogue path (for example
/// `/api/v1/entries.json`). That is operator-side only, useful for seeing which disabled route a
/// client hit, and raw URIs stay unlogged.
async fn gate(State(gate): State<Gate>, mut request: Request, next: Next) -> Response {
    if gate.flags.is_served(gate.flag) {
        return next.run(request).await;
    }
    request.extensions_mut().remove::<MatchedPath>();
    match gate.unrouted.clone().oneshot(request).await {
        Ok(response) => response,
        Err(err) => match err {},
    }
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;

    use super::*;
    use crate::legacy::catalogue::route;

    async fn stub() -> StatusCode {
        StatusCode::OK
    }

    async fn flags() -> (t1scout_core::test_db::TestDb, LegacyFlags) {
        let db = t1scout_core::test_db::open().await;
        let flags = LegacyFlags::load(db.pool.clone())
            .await
            .expect("flags should load");
        (db, flags)
    }

    #[tokio::test]
    async fn route_bound_twice_is_an_error() {
        let (db, flags) = flags().await;
        let routes = LegacyRoutes::<()>::new(flags, Router::new())
            .handle(route::V1_ENTRIES_GET, stub)
            .expect("first bind should succeed");
        match routes.handle(route::V1_ENTRIES_GET, stub) {
            Ok(_) => panic!("second bind of the same route should fail"),
            Err(err) => assert!(
                matches!(
                    err,
                    LegacyRouteError::Duplicate {
                        method: Method::GET,
                        path: "/api/v1/entries",
                    }
                ),
                "expected Duplicate, got {err:?}"
            ),
        }
        db.close().await;
    }

    #[tokio::test]
    async fn route_not_in_catalogue_is_an_error() {
        let (db, flags) = flags().await;
        let route = LegacyRoute {
            flag: Flag::V1EntriesRead,
            method: Method::POST,
            path: "/api/v1/entries",
        };
        match LegacyRoutes::<()>::new(flags, Router::new()).handle(route, stub) {
            Ok(_) => panic!("a route that is not in the flag's catalogue should fail"),
            Err(err) => assert!(
                matches!(
                    err,
                    LegacyRouteError::NotInCatalogue {
                        method: Method::POST,
                        path: "/api/v1/entries",
                        flag: "v1.entries.read",
                    }
                ),
                "expected NotInCatalogue, got {err:?}"
            ),
        }
        db.close().await;
    }
}
