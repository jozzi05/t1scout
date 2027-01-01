//! Legacy Nightscout APIs (v1, v2, `/pebble`, `api-secret`) sit behind two-level switches: a group and
//! an endpoint flag. A flag is served only when both its group and the flag itself are on.
//!
//! A disabled endpoint is answered like an unknown route (empty 404 under `/api`, the UI fallback
//! elsewhere). That equality holds while no outer `Router::layer` bases status, headers, body, timing
//! or limits on `MatchedPath` or on which route matched. Rate-limit by client, not by route. CORS is
//! router-wide. Logging the matched path in spans is fine.
//!
//! The in-memory cache is authoritative for writes through this process. Edits made outside the
//! server take effect at the next restart or the next change of that switch. At startup the operator
//! list (`T1SCOUT_LEGACY_FLAGS`) is applied through [`LegacyFlags::set`], one audited change per switch.

mod catalogue;
mod flags;
mod routes;

pub use catalogue::{
    Data, Flag, FlagInfo, Group, LegacyRoute, Replacement, Switch, TOKEN_EXCHANGE_DEFAULT, route,
};
pub use flags::{Change, LegacyFlags, LegacyFlagsError};
pub use routes::{LegacyRouteError, LegacyRoutes};
