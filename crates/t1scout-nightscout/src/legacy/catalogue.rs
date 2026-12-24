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
pub mod route {
    use super::{Flag, LegacyRoute};
    use axum::http::Method;

    pub const V1_ENTRIES_GET: LegacyRoute = LegacyRoute {
        flag: Flag::V1EntriesRead,
        method: Method::GET,
        path: "/api/v1/entries",
    };
    pub const V1_ENTRIES_JSON_GET: LegacyRoute = LegacyRoute {
        flag: Flag::V1EntriesRead,
        method: Method::GET,
        path: "/api/v1/entries.json",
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
    pub const V1_ENTRIES_JSON_POST: LegacyRoute = LegacyRoute {
        flag: Flag::V1EntriesWrite,
        method: Method::POST,
        path: "/api/v1/entries.json",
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

const V1_ENTRIES_READ_ROUTES: &[LegacyRoute] = &[
    route::V1_ENTRIES_GET,
    route::V1_ENTRIES_JSON_GET,
    route::V1_ENTRIES_SPEC_GET,
];
const V1_ENTRIES_WRITE_ROUTES: &[LegacyRoute] =
    &[route::V1_ENTRIES_POST, route::V1_ENTRIES_JSON_POST];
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

    pub(crate) const fn index(self) -> usize {
        match self {
            Self::V1 => 0,
            Self::V2 => 1,
            Self::ApiSecret => 2,
            Self::Watch => 3,
        }
    }
}

impl Flag {
    pub const ALL: [Flag; 7] = [
        Self::V1EntriesRead,
        Self::V1EntriesWrite,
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

    pub(crate) const fn index(self) -> usize {
        match self {
            Self::V1EntriesRead => 0,
            Self::V1EntriesWrite => 1,
            Self::V2AuthorizationRequest => 2,
            Self::V2Properties => 3,
            Self::ApiSecretHeader => 4,
            Self::ApiSecretQuery => 5,
            Self::WatchPebble => 6,
        }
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
        assert_eq!(
            route::V1_ENTRIES_JSON_GET.path,
            route::V1_ENTRIES_JSON_POST.path
        );
        assert_ne!(
            route::V1_ENTRIES_JSON_GET.method,
            route::V1_ENTRIES_JSON_POST.method
        );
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

    fn listed_group(group: Group) -> bool {
        match group {
            Group::V1 => true,
            Group::V2 => true,
            Group::ApiSecret => true,
            Group::Watch => true,
        }
    }

    fn listed_flag(flag: Flag) -> bool {
        match flag {
            Flag::V1EntriesRead => true,
            Flag::V1EntriesWrite => true,
            Flag::V2AuthorizationRequest => true,
            Flag::V2Properties => true,
            Flag::ApiSecretHeader => true,
            Flag::ApiSecretQuery => true,
            Flag::WatchPebble => true,
        }
    }

    #[test]
    fn index_matches_all_order() {
        for (i, group) in Group::ALL.into_iter().enumerate() {
            assert!(
                listed_group(group),
                "{group:?} is missing from the listed helper"
            );
            assert_eq!(group.index(), i, "{group:?} index");
        }
        for (i, flag) in Flag::ALL.into_iter().enumerate() {
            assert!(
                listed_flag(flag),
                "{flag:?} is missing from the listed helper"
            );
            assert_eq!(flag.index(), i, "{flag:?} index");
        }
    }
}
