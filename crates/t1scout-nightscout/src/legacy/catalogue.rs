//! Fixed catalogue of legacy groups and endpoint flags. Ids are the stable contract with the
//! database, the admin API, the settings UI and the docs. They are never renamed.

use axum::http::Method;

/// Pending maintainer decision: whether a fresh install serves the v2 token exchange. Drives the
/// default of both [`Group::V2`] and [`Flag::V2AuthorizationRequest`]. Off until decided.
pub const TOKEN_EXCHANGE_DEFAULT: bool = false;

/// A group switch. Ids: `"v1"`, `"v2"`, `"api-secret"`, `"watch"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    V1,
    V2,
    ApiSecret,
    Watch,
}

/// An endpoint (or credential-source) flag. The id starts with `<group id>.`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Flag {
    V1EntriesRead,
    V1EntriesWrite,
    V1ProfileRead,
    V1ProfileWrite,
    V1DevicestatusRead,
    V1DevicestatusWrite,
    V1TreatmentsRead,
    V1TreatmentsWrite,
    V1Verifyauth,
    V1ExperimentsTest,
    V1Status,
    V2AuthorizationRequest,
    V2Properties,
    ApiSecretHeader,
    ApiSecretQuery,
    WatchPebble,
}

/// One id space: the table key is either a group or a flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Switch {
    Group(Group),
    Flag(Flag),
}

/// Data a served flag can expose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Data {
    Entries,
    Treatments,
    DeviceStatus,
    Profile,
    SiteSettings,
    Credentials,
}

/// What to use instead of the legacy surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Replacement {
    /// A v3 path.
    Path(&'static str),
    /// Use a device token.
    DeviceToken,
    /// No replacement named yet.
    NotYet,
}

/// One HTTP route gated by a flag. Paths use axum syntax.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyRoute {
    pub flag: Flag,
    pub method: Method,
    pub path: &'static str,
}

/// Catalogue row for one flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlagInfo {
    pub id: &'static str,
    pub group: Group,
    pub default: bool,
    pub routes: &'static [LegacyRoute],
    pub clients: &'static [&'static str],
    pub replacement: Replacement,
    pub data: &'static [Data],
}

/// Catalogue route constants. Endpoint tickets bind handlers to these.
///
/// Paths are unsuffixed: the v1 suffix rewrite strips a recognised suffix (`.json`, `.csv`, …) and sets
/// `Accept` before routing, so `/api/v1/entries.json` reaches the `/api/v1/entries` route.
/// One exception: [`route::V1_STATUS_JS_GET`]. Nightscout accepts `.js` only on its status router
/// (`lib/api/status.js:10-12`), so the shared rewrite does not know `.js` and that path is bound as is.
pub mod route {
    use super::{Flag, LegacyRoute};
    use axum::http::Method;

    pub const V1_ENTRIES_GET: LegacyRoute = LegacyRoute {
        flag: Flag::V1EntriesRead,
        method: Method::GET,
        path: "/api/v1/entries",
    };
    pub const V1_ENTRIES_SPEC_GET: LegacyRoute = LegacyRoute {
        flag: Flag::V1EntriesRead,
        method: Method::GET,
        path: "/api/v1/entries/{spec}",
    };
    pub const V1_ENTRIES_POST: LegacyRoute = LegacyRoute {
        flag: Flag::V1EntriesWrite,
        method: Method::POST,
        path: "/api/v1/entries",
    };
    pub const V1_ENTRIES_DELETE: LegacyRoute = LegacyRoute {
        flag: Flag::V1EntriesWrite,
        method: Method::DELETE,
        path: "/api/v1/entries",
    };
    pub const V1_PROFILE_GET: LegacyRoute = LegacyRoute {
        flag: Flag::V1ProfileRead,
        method: Method::GET,
        path: "/api/v1/profile",
    };
    pub const V1_PROFILE_CURRENT_GET: LegacyRoute = LegacyRoute {
        flag: Flag::V1ProfileRead,
        method: Method::GET,
        path: "/api/v1/profile/current",
    };
    pub const V1_PROFILES_GET: LegacyRoute = LegacyRoute {
        flag: Flag::V1ProfileRead,
        method: Method::GET,
        path: "/api/v1/profiles",
    };
    pub const V1_PROFILE_POST: LegacyRoute = LegacyRoute {
        flag: Flag::V1ProfileWrite,
        method: Method::POST,
        path: "/api/v1/profile",
    };
    pub const V1_PROFILE_PUT: LegacyRoute = LegacyRoute {
        flag: Flag::V1ProfileWrite,
        method: Method::PUT,
        path: "/api/v1/profile",
    };
    pub const V1_PROFILE_DELETE: LegacyRoute = LegacyRoute {
        flag: Flag::V1ProfileWrite,
        method: Method::DELETE,
        path: "/api/v1/profile",
    };
    pub const V1_PROFILE_ID_DELETE: LegacyRoute = LegacyRoute {
        flag: Flag::V1ProfileWrite,
        method: Method::DELETE,
        path: "/api/v1/profile/{id}",
    };
    pub const V1_DEVICESTATUS_GET: LegacyRoute = LegacyRoute {
        flag: Flag::V1DevicestatusRead,
        method: Method::GET,
        path: "/api/v1/devicestatus",
    };
    pub const V1_DEVICESTATUS_DELETE: LegacyRoute = LegacyRoute {
        flag: Flag::V1DevicestatusWrite,
        method: Method::DELETE,
        path: "/api/v1/devicestatus",
    };
    pub const V1_DEVICESTATUS_ID_DELETE: LegacyRoute = LegacyRoute {
        flag: Flag::V1DevicestatusWrite,
        method: Method::DELETE,
        path: "/api/v1/devicestatus/{id}",
    };
    pub const V1_TREATMENTS_GET: LegacyRoute = LegacyRoute {
        flag: Flag::V1TreatmentsRead,
        method: Method::GET,
        path: "/api/v1/treatments",
    };
    pub const V1_TREATMENTS_POST: LegacyRoute = LegacyRoute {
        flag: Flag::V1TreatmentsWrite,
        method: Method::POST,
        path: "/api/v1/treatments",
    };
    pub const V1_TREATMENTS_PUT: LegacyRoute = LegacyRoute {
        flag: Flag::V1TreatmentsWrite,
        method: Method::PUT,
        path: "/api/v1/treatments",
    };
    pub const V1_TREATMENTS_DELETE: LegacyRoute = LegacyRoute {
        flag: Flag::V1TreatmentsWrite,
        method: Method::DELETE,
        path: "/api/v1/treatments",
    };
    pub const V1_TREATMENTS_ID_DELETE: LegacyRoute = LegacyRoute {
        flag: Flag::V1TreatmentsWrite,
        method: Method::DELETE,
        path: "/api/v1/treatments/{id}",
    };
    pub const V1_VERIFYAUTH_GET: LegacyRoute = LegacyRoute {
        flag: Flag::V1Verifyauth,
        method: Method::GET,
        path: "/api/v1/verifyauth",
    };
    pub const V1_EXPERIMENTS_TEST_GET: LegacyRoute = LegacyRoute {
        flag: Flag::V1ExperimentsTest,
        method: Method::GET,
        path: "/api/v1/experiments/test",
    };
    pub const V1_STATUS_GET: LegacyRoute = LegacyRoute {
        flag: Flag::V1Status,
        method: Method::GET,
        path: "/api/v1/status",
    };
    /// Suffixed on purpose: see the module doc.
    pub const V1_STATUS_JS_GET: LegacyRoute = LegacyRoute {
        flag: Flag::V1Status,
        method: Method::GET,
        path: "/api/v1/status.js",
    };
    pub const V2_AUTHORIZATION_REQUEST_GET: LegacyRoute = LegacyRoute {
        flag: Flag::V2AuthorizationRequest,
        method: Method::GET,
        path: "/api/v2/authorization/request/{token}",
    };
    pub const V2_PROPERTIES_GET: LegacyRoute = LegacyRoute {
        flag: Flag::V2Properties,
        method: Method::GET,
        path: "/api/v2/properties",
    };
    pub const WATCH_PEBBLE_GET: LegacyRoute = LegacyRoute {
        flag: Flag::WatchPebble,
        method: Method::GET,
        path: "/pebble",
    };
}

const V1_ENTRIES_READ_ROUTES: &[LegacyRoute] = &[route::V1_ENTRIES_GET, route::V1_ENTRIES_SPEC_GET];
const V1_ENTRIES_WRITE_ROUTES: &[LegacyRoute] = &[route::V1_ENTRIES_POST, route::V1_ENTRIES_DELETE];
const V1_PROFILE_READ_ROUTES: &[LegacyRoute] = &[
    route::V1_PROFILE_GET,
    route::V1_PROFILE_CURRENT_GET,
    route::V1_PROFILES_GET,
];
const V1_PROFILE_WRITE_ROUTES: &[LegacyRoute] = &[
    route::V1_PROFILE_POST,
    route::V1_PROFILE_PUT,
    route::V1_PROFILE_DELETE,
    route::V1_PROFILE_ID_DELETE,
];
const V1_DEVICESTATUS_READ_ROUTES: &[LegacyRoute] = &[route::V1_DEVICESTATUS_GET];
const V1_DEVICESTATUS_WRITE_ROUTES: &[LegacyRoute] = &[
    route::V1_DEVICESTATUS_DELETE,
    route::V1_DEVICESTATUS_ID_DELETE,
];
const V1_TREATMENTS_READ_ROUTES: &[LegacyRoute] = &[route::V1_TREATMENTS_GET];
const V1_TREATMENTS_WRITE_ROUTES: &[LegacyRoute] = &[
    route::V1_TREATMENTS_POST,
    route::V1_TREATMENTS_PUT,
    route::V1_TREATMENTS_DELETE,
    route::V1_TREATMENTS_ID_DELETE,
];
const V1_VERIFYAUTH_ROUTES: &[LegacyRoute] = &[route::V1_VERIFYAUTH_GET];
const V1_EXPERIMENTS_TEST_ROUTES: &[LegacyRoute] = &[route::V1_EXPERIMENTS_TEST_GET];
const V1_STATUS_ROUTES: &[LegacyRoute] = &[route::V1_STATUS_GET, route::V1_STATUS_JS_GET];
const V2_AUTHORIZATION_REQUEST_ROUTES: &[LegacyRoute] = &[route::V2_AUTHORIZATION_REQUEST_GET];
const V2_PROPERTIES_ROUTES: &[LegacyRoute] = &[route::V2_PROPERTIES_GET];
const WATCH_PEBBLE_ROUTES: &[LegacyRoute] = &[route::WATCH_PEBBLE_GET];

const V1_ENTRIES_READ: FlagInfo = FlagInfo {
    id: "v1.entries.read",
    group: Group::V1,
    default: false,
    routes: V1_ENTRIES_READ_ROUTES,
    clients: &[
        "xdrip",
        "nightguard",
        "trio",
        "xdrip4ios",
        "glucodatahandler",
        "nightscout-reporter",
        "nightscout-librelink-up",
        "home-assistant",
        "nsfitbit",
        "pebble-watchfaces",
        "nightwear",
        "garmin-xdrip-watchface",
        "zightscout",
    ],
    replacement: Replacement::Path("/api/v3/entries"),
    data: &[Data::Entries],
};

const V1_ENTRIES_WRITE: FlagInfo = FlagInfo {
    id: "v1.entries.write",
    group: Group::V1,
    default: false,
    routes: V1_ENTRIES_WRITE_ROUTES,
    clients: &[
        "xdrip",
        "juggluco",
        "loop",
        "trio",
        "xdrip4ios",
        "glucodatahandler",
        "nightscout-reporter",
        "nightscout-librelink-up",
    ],
    replacement: Replacement::Path("/api/v3/entries"),
    data: &[Data::Entries],
};

const V1_PROFILE_READ: FlagInfo = FlagInfo {
    id: "v1.profile.read",
    group: Group::V1,
    default: false,
    routes: V1_PROFILE_READ_ROUTES,
    clients: &[
        "loop",
        "trio",
        "nightguard",
        "xdrip4ios",
        "nsfitbit",
        "pebble-watchfaces",
    ],
    replacement: Replacement::Path("/api/v3/profile"),
    data: &[Data::Profile],
};

const V1_PROFILE_WRITE: FlagInfo = FlagInfo {
    id: "v1.profile.write",
    group: Group::V1,
    default: false,
    routes: V1_PROFILE_WRITE_ROUTES,
    clients: &["loop", "trio"],
    replacement: Replacement::Path("/api/v3/profile"),
    data: &[Data::Profile],
};

const V1_DEVICESTATUS_READ: FlagInfo = FlagInfo {
    id: "v1.devicestatus.read",
    group: Group::V1,
    default: false,
    routes: V1_DEVICESTATUS_READ_ROUTES,
    clients: &[
        "xdrip",
        "nightguard",
        "xdrip4ios",
        "nightscout-reporter",
        "pebble-watchfaces",
    ],
    replacement: Replacement::Path("/api/v3/devicestatus"),
    data: &[Data::DeviceStatus],
};

const V1_DEVICESTATUS_WRITE: FlagInfo = FlagInfo {
    id: "v1.devicestatus.write",
    group: Group::V1,
    default: false,
    routes: V1_DEVICESTATUS_WRITE_ROUTES,
    clients: &["xdrip", "loop", "trio", "xdrip4ios"],
    replacement: Replacement::Path("/api/v3/devicestatus"),
    data: &[Data::DeviceStatus],
};

const V1_TREATMENTS_READ: FlagInfo = FlagInfo {
    id: "v1.treatments.read",
    group: Group::V1,
    default: false,
    routes: V1_TREATMENTS_READ_ROUTES,
    clients: &[
        "xdrip",
        "nightguard",
        "trio",
        "xdrip4ios",
        "nsfitbit",
        "pebble-watchfaces",
        "nightscout-reporter",
    ],
    replacement: Replacement::Path("/api/v3/treatments"),
    data: &[Data::Treatments],
};

const V1_TREATMENTS_WRITE: FlagInfo = FlagInfo {
    id: "v1.treatments.write",
    group: Group::V1,
    default: false,
    routes: V1_TREATMENTS_WRITE_ROUTES,
    clients: &[
        "xdrip",
        "juggluco",
        "loop",
        "trio",
        "xdrip4ios",
        "nightguard",
        "zightscout",
    ],
    replacement: Replacement::Path("/api/v3/treatments"),
    data: &[Data::Treatments],
};

const V1_VERIFYAUTH: FlagInfo = FlagInfo {
    id: "v1.verifyauth",
    group: Group::V1,
    default: false,
    routes: V1_VERIFYAUTH_ROUTES,
    clients: &["gluroo"],
    replacement: Replacement::NotYet,
    data: &[Data::Credentials],
};

const V1_EXPERIMENTS_TEST: FlagInfo = FlagInfo {
    id: "v1.experiments.test",
    group: Group::V1,
    default: false,
    routes: V1_EXPERIMENTS_TEST_ROUTES,
    clients: &["loop", "xdrip4ios", "gluroo"],
    replacement: Replacement::NotYet,
    data: &[Data::Credentials],
};

const V1_STATUS: FlagInfo = FlagInfo {
    id: "v1.status",
    group: Group::V1,
    default: false,
    routes: V1_STATUS_ROUTES,
    clients: &[
        "xdrip",
        "nightguard",
        "home-assistant",
        "nightscout-reporter",
        "nightwear",
        "zightscout",
        "gluroo",
    ],
    replacement: Replacement::NotYet,
    data: &[Data::SiteSettings],
};

const V2_AUTHORIZATION_REQUEST: FlagInfo = FlagInfo {
    id: "v2.authorization.request",
    group: Group::V2,
    default: TOKEN_EXCHANGE_DEFAULT,
    routes: V2_AUTHORIZATION_REQUEST_ROUTES,
    clients: &["aaps", "juggluco", "nightguard", "nightscout-librelink-up"],
    replacement: Replacement::NotYet,
    data: &[Data::Credentials],
};

const V2_PROPERTIES: FlagInfo = FlagInfo {
    id: "v2.properties",
    group: Group::V2,
    default: false,
    routes: V2_PROPERTIES_ROUTES,
    clients: &["nightguard", "glance", "nsfitbit"],
    replacement: Replacement::NotYet,
    data: &[Data::Entries, Data::Treatments, Data::DeviceStatus],
};

const API_SECRET_HEADER: FlagInfo = FlagInfo {
    id: "api-secret.header",
    group: Group::ApiSecret,
    default: false,
    routes: &[],
    clients: &[
        "xdrip",
        "loop",
        "trio",
        "juggluco",
        "xdrip4ios",
        "glucodatahandler",
        "nightscout-librelink-up",
        "home-assistant",
        "nightwear",
        "nsfitbit",
        "zightscout",
    ],
    replacement: Replacement::DeviceToken,
    data: &[Data::Credentials],
};

const API_SECRET_QUERY: FlagInfo = FlagInfo {
    id: "api-secret.query",
    group: Group::ApiSecret,
    default: false,
    routes: &[],
    clients: &["gluroo"],
    replacement: Replacement::DeviceToken,
    data: &[Data::Credentials],
};

const WATCH_PEBBLE: FlagInfo = FlagInfo {
    id: "watch.pebble",
    group: Group::Watch,
    default: false,
    routes: WATCH_PEBBLE_ROUTES,
    clients: &["glucodatahandler", "glance", "pebble-watchfaces"],
    replacement: Replacement::NotYet,
    data: &[Data::Entries, Data::Treatments, Data::DeviceStatus],
};

impl Group {
    pub const ALL: [Group; 4] = [Self::V1, Self::V2, Self::ApiSecret, Self::Watch];

    pub const fn id(self) -> &'static str {
        match self {
            Self::V1 => "v1",
            Self::V2 => "v2",
            Self::ApiSecret => "api-secret",
            Self::Watch => "watch",
        }
    }

    pub const fn default(self) -> bool {
        match self {
            Self::V1 | Self::ApiSecret | Self::Watch => false,
            Self::V2 => TOKEN_EXCHANGE_DEFAULT,
        }
    }

    pub fn flags(self) -> impl Iterator<Item = Flag> {
        Flag::ALL
            .into_iter()
            .filter(move |flag| flag.group() == self)
    }
}

impl Flag {
    pub const ALL: [Flag; 16] = [
        Self::V1EntriesRead,
        Self::V1EntriesWrite,
        Self::V1ProfileRead,
        Self::V1ProfileWrite,
        Self::V1DevicestatusRead,
        Self::V1DevicestatusWrite,
        Self::V1TreatmentsRead,
        Self::V1TreatmentsWrite,
        Self::V1Verifyauth,
        Self::V1ExperimentsTest,
        Self::V1Status,
        Self::V2AuthorizationRequest,
        Self::V2Properties,
        Self::ApiSecretHeader,
        Self::ApiSecretQuery,
        Self::WatchPebble,
    ];

    pub const fn info(self) -> &'static FlagInfo {
        match self {
            Self::V1EntriesRead => &V1_ENTRIES_READ,
            Self::V1EntriesWrite => &V1_ENTRIES_WRITE,
            Self::V1ProfileRead => &V1_PROFILE_READ,
            Self::V1ProfileWrite => &V1_PROFILE_WRITE,
            Self::V1DevicestatusRead => &V1_DEVICESTATUS_READ,
            Self::V1DevicestatusWrite => &V1_DEVICESTATUS_WRITE,
            Self::V1TreatmentsRead => &V1_TREATMENTS_READ,
            Self::V1TreatmentsWrite => &V1_TREATMENTS_WRITE,
            Self::V1Verifyauth => &V1_VERIFYAUTH,
            Self::V1ExperimentsTest => &V1_EXPERIMENTS_TEST,
            Self::V1Status => &V1_STATUS,
            Self::V2AuthorizationRequest => &V2_AUTHORIZATION_REQUEST,
            Self::V2Properties => &V2_PROPERTIES,
            Self::ApiSecretHeader => &API_SECRET_HEADER,
            Self::ApiSecretQuery => &API_SECRET_QUERY,
            Self::WatchPebble => &WATCH_PEBBLE,
        }
    }

    pub const fn group(self) -> Group {
        self.info().group
    }
}

impl Switch {
    pub fn all() -> impl Iterator<Item = Switch> {
        Group::ALL
            .into_iter()
            .map(Switch::Group)
            .chain(Flag::ALL.into_iter().map(Switch::Flag))
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Group(group) => group.id(),
            Self::Flag(flag) => flag.info().id,
        }
    }

    pub fn from_id(id: &str) -> Option<Switch> {
        Self::all().find(|switch| switch.id() == id)
    }

    pub fn default(self) -> bool {
        match self {
            Self::Group(group) => group.default(),
            Self::Flag(flag) => flag.info().default,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::fs;
    use std::path::Path;

    use super::*;

    fn id_well_formed(id: &str) -> bool {
        if id.is_empty() || id.len() > 64 {
            return false;
        }
        id.split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'))
        })
    }

    #[test]
    fn ids_are_unique_and_well_formed() {
        let mut seen = HashSet::new();
        for group in Group::ALL {
            let id = group.id();
            assert!(id_well_formed(id), "group id {id:?} is not well formed");
            assert!(seen.insert(id), "duplicate id {id:?}");
        }
        for flag in Flag::ALL {
            let id = flag.info().id;
            assert!(id_well_formed(id), "flag id {id:?} is not well formed");
            let prefix = format!("{}.", flag.group().id());
            assert!(
                id.starts_with(&prefix),
                "flag id {id:?} is not prefixed by {prefix:?}"
            );
            assert!(seen.insert(id), "duplicate id {id:?}");
        }
    }

    #[test]
    fn every_switch_id_is_1_to_256_characters() {
        for switch in Switch::all() {
            let n = switch.id().chars().count();
            assert!(
                (1..=256).contains(&n),
                "{} id length {n} is outside 1..=256",
                switch.id()
            );
        }
    }

    #[test]
    fn switch_id_round_trips() {
        for switch in Switch::all() {
            assert_eq!(Switch::from_id(switch.id()), Some(switch));
        }
        assert_eq!(Switch::from_id(""), None);
        assert_eq!(Switch::from_id("V1"), None);
        assert_eq!(Switch::from_id("v9.unknown"), None);
        assert_eq!(Switch::from_id(&"a".repeat(65)), None);
    }

    #[test]
    fn defaults_match_decision() {
        const {
            assert!(!TOKEN_EXCHANGE_DEFAULT);
        }
        assert!(!Group::V1.default());
        assert!(!Group::V2.default());
        assert!(!Group::ApiSecret.default());
        assert!(!Group::Watch.default());
        assert!(!Flag::V1EntriesRead.info().default);
        assert!(!Flag::V1EntriesWrite.info().default);
        assert!(!Flag::V1ProfileRead.info().default);
        assert!(!Flag::V1ProfileWrite.info().default);
        assert!(!Flag::V1DevicestatusRead.info().default);
        assert!(!Flag::V1DevicestatusWrite.info().default);
        assert!(!Flag::V1Verifyauth.info().default);
        assert!(!Flag::V1ExperimentsTest.info().default);
        assert!(!Flag::V1Status.info().default);
        assert!(!Flag::V2AuthorizationRequest.info().default);
        assert!(!Flag::V2Properties.info().default);
        assert!(!Flag::ApiSecretHeader.info().default);
        assert!(!Flag::ApiSecretQuery.info().default);
        assert!(!Flag::WatchPebble.info().default);
        for switch in Switch::all() {
            assert!(!switch.default(), "{} should be off", switch.id());
        }
    }

    #[test]
    fn routes_are_unique_and_belong_to_their_flag() {
        let mut seen = HashSet::new();
        for flag in Flag::ALL {
            let info = flag.info();
            if flag != Flag::ApiSecretHeader && flag != Flag::ApiSecretQuery {
                assert!(
                    !info.routes.is_empty(),
                    "{} should declare at least one route",
                    info.id
                );
            }
            for route in info.routes {
                assert_eq!(route.flag, flag, "route listed under {}", info.id);
                assert!(
                    route.path.starts_with('/'),
                    "path {} should start with /",
                    route.path
                );
                assert!(
                    seen.insert((route.method.clone(), route.path)),
                    "duplicate route {} {}",
                    route.method,
                    route.path
                );
            }
        }
        assert_eq!(route::V1_ENTRIES_GET.path, route::V1_ENTRIES_POST.path);
        assert_ne!(route::V1_ENTRIES_GET.method, route::V1_ENTRIES_POST.method);
        assert_eq!(route::V1_ENTRIES_GET.path, route::V1_ENTRIES_DELETE.path);
        assert!(
            Flag::ALL
                .iter()
                .flat_map(|flag| flag.info().routes)
                .all(|route| !route.path.ends_with(".json")),
            "the v1 suffix rewrite strips .json before routing: bind unsuffixed paths"
        );
    }

    #[test]
    fn credential_check_flags_are_v1_get_routes() {
        for (flag, id, route) in [
            (
                Flag::V1Verifyauth,
                "v1.verifyauth",
                route::V1_VERIFYAUTH_GET,
            ),
            (
                Flag::V1ExperimentsTest,
                "v1.experiments.test",
                route::V1_EXPERIMENTS_TEST_GET,
            ),
        ] {
            let info = flag.info();
            assert_eq!(info.id, id);
            assert_eq!(info.group, Group::V1);
            assert_eq!(info.routes, std::slice::from_ref(&route));
            assert_eq!(route.method, Method::GET);
            assert_eq!(info.data, &[Data::Credentials]);
            assert!(Group::V1.flags().any(|f| f == flag), "{id} in group v1");
        }
        assert_eq!(route::V1_VERIFYAUTH_GET.path, "/api/v1/verifyauth");
        assert_eq!(
            route::V1_EXPERIMENTS_TEST_GET.path,
            "/api/v1/experiments/test"
        );
    }

    #[test]
    fn v1_status_routes() {
        let info = Flag::V1Status.info();
        assert_eq!(info.id, "v1.status");
        assert_eq!(info.group, Group::V1);
        assert_eq!(
            info.routes,
            &[route::V1_STATUS_GET, route::V1_STATUS_JS_GET]
        );
        assert_eq!(route::V1_STATUS_GET.method, Method::GET);
        assert_eq!(route::V1_STATUS_GET.path, "/api/v1/status");
        assert_eq!(route::V1_STATUS_JS_GET.method, Method::GET);
        assert_eq!(route::V1_STATUS_JS_GET.path, "/api/v1/status.js");
        assert_eq!(info.data, &[Data::SiteSettings]);
        assert_eq!(info.replacement, Replacement::NotYet);
    }

    #[test]
    fn every_catalogue_method_has_a_method_filter() {
        for flag in Flag::ALL {
            for route in flag.info().routes {
                assert!(
                    axum::routing::MethodFilter::try_from(route.method.clone()).is_ok(),
                    "{} {} should convert to a MethodFilter",
                    route.method,
                    route.path
                );
            }
        }
    }

    /// File-reading test: every client slug has `docs/api/clients/<slug>.md`.
    #[test]
    fn clients_match_the_survey() {
        let clients_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/api/clients");
        for flag in Flag::ALL {
            for slug in flag.info().clients {
                let path = clients_dir.join(format!("{slug}.md"));
                assert!(
                    path.is_file(),
                    "client slug {slug:?} of {} has no {}",
                    flag.info().id,
                    path.display()
                );
            }
        }
    }

    /// File-reading test: `docs/api/legacy-flags.md` has a row per switch id with its default.
    #[test]
    fn docs_list_every_switch_with_its_default() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/api/legacy-flags.md");
        let text = fs::read_to_string(&path).unwrap_or_else(|err| {
            panic!("should read {}: {err}", path.display());
        });
        for switch in Switch::all() {
            let id = switch.id();
            let default = if switch.default() { "on" } else { "off" };
            let marker = format!("`{id}`");
            let found = text.lines().any(|line| {
                line.contains(&marker) && line.split('|').any(|cell| cell.trim() == default)
            });
            assert!(
                found,
                "docs should list {id} with default {default} in a table row"
            );
        }
    }
}
