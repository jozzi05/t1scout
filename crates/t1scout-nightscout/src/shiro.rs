//! Nightscout Shiro permission strings ↔ explicit permissions (ADR 0005 §4–5).
//!
//! Strings exist only at the Nightscout edge and are never stored. Matching follows npm
//! `shiro-trie@0.4.10` `index.js` (the package Nightscout 15.0.9 installs).

use t1scout_core::auth::{Permission, PermissionSet};

/// Most grant strings accepted on one role list.
pub(crate) const MAX_GRANT_STRINGS: usize = 64;
/// Longest grant string, in bytes (`str::len`).
pub(crate) const MAX_GRANT_BYTES: usize = 128;
/// Longest check string, in bytes (`str::len`).
pub(crate) const MAX_CHECK_BYTES: usize = 128;
/// Most comma expansions of one check string.
pub(crate) const MAX_CHECK_EXPANSIONS: usize = 32;

const G2_READS: [Permission; 8] = [
    Permission::EntriesRead,
    Permission::TreatmentsRead,
    Permission::DevicestatusRead,
    Permission::ProfileRead,
    Permission::FoodRead,
    Permission::ActivityRead,
    Permission::AppSettingsRead,
    Permission::StatusRead,
];

/// Nightscout string for `p`, or `None` for a t1scout-only permission.
///
/// Exhaustive `match` on every [`Permission`] variant; no `_` arm.
pub const fn nightscout_string(p: Permission) -> Option<&'static str> {
    Some(match p {
        Permission::EntriesRead => "api:entries:read",
        Permission::EntriesCreate => "api:entries:create",
        Permission::EntriesUpdate => "api:entries:update",
        Permission::EntriesDelete => "api:entries:delete",
        Permission::TreatmentsRead => "api:treatments:read",
        Permission::TreatmentsCreate => "api:treatments:create",
        Permission::TreatmentsUpdate => "api:treatments:update",
        Permission::TreatmentsDelete => "api:treatments:delete",
        Permission::DevicestatusRead => "api:devicestatus:read",
        Permission::DevicestatusCreate => "api:devicestatus:create",
        Permission::DevicestatusUpdate => "api:devicestatus:update",
        Permission::DevicestatusDelete => "api:devicestatus:delete",
        Permission::ProfileRead => "api:profile:read",
        Permission::ProfileCreate => "api:profile:create",
        Permission::ProfileUpdate => "api:profile:update",
        Permission::ProfileDelete => "api:profile:delete",
        Permission::FoodRead => "api:food:read",
        Permission::FoodCreate => "api:food:create",
        Permission::FoodUpdate => "api:food:update",
        Permission::FoodDelete => "api:food:delete",
        Permission::ActivityRead => "api:activity:read",
        Permission::ActivityCreate => "api:activity:create",
        Permission::ActivityUpdate => "api:activity:update",
        Permission::ActivityDelete => "api:activity:delete",
        Permission::AppSettingsRead => "api:settings:read",
        Permission::AppSettingsList => "api:settings:admin",
        Permission::AppSettingsCreate => "api:settings:create",
        Permission::AppSettingsUpdate => "api:settings:update",
        Permission::AppSettingsDelete => "api:settings:delete",
        Permission::StatusRead => "api:status:read",
        Permission::AlarmsAck => "notifications:*:ack",
        Permission::TokensRead => "admin:api:subjects:read",
        Permission::TokensCreate => "admin:api:subjects:create",
        Permission::TokensUpdate => "admin:api:subjects:update",
        Permission::TokensDelete => "admin:api:subjects:delete",
        Permission::RolesRead => "admin:api:roles:list",
        Permission::RolesCreate => "admin:api:roles:create",
        Permission::RolesUpdate => "admin:api:roles:update",
        Permission::RolesDelete => "admin:api:roles:delete",
        Permission::SiteSettingsRead
        | Permission::SiteSettingsUpdate
        | Permission::UsersRead
        | Permission::UsersCreate
        | Permission::UsersUpdate
        | Permission::UsersDelete
        | Permission::AuditLogRead
        | Permission::ImportRun => return None,
    })
}

/// Result of translating a Nightscout grant list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Translation {
    pub permissions: PermissionSet,
    /// Indices into the input grant list, original order.
    pub dropped: Vec<usize>,
}

/// Why a grant list or check string was refused. Messages never include the input.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum TranslateError {
    #[error("more than {MAX_GRANT_STRINGS} grant strings")]
    TooManyStrings,
    #[error("grant string at index {index} is longer than {MAX_GRANT_BYTES} bytes")]
    StringTooLong { index: usize },
    #[error("check string is longer than {MAX_CHECK_BYTES} bytes")]
    CheckTooLong,
    #[error("check string expands to more than {MAX_CHECK_EXPANSIONS} alternatives")]
    CheckTooManyExpansions,
}

/// Translate Nightscout grant strings into explicit permissions (ADR 0005 §4).
///
/// A granted string gives permission `P` iff `P` has a Nightscout string `S` and that grant
/// permits `S`. Strings that grant nothing are reported in [`Translation::dropped`].
pub(crate) fn from_nightscout<S: AsRef<str>>(grants: &[S]) -> Result<Translation, TranslateError> {
    if grants.len() > MAX_GRANT_STRINGS {
        return Err(TranslateError::TooManyStrings);
    }
    for (index, grant) in grants.iter().enumerate() {
        if grant.as_ref().len() > MAX_GRANT_BYTES {
            return Err(TranslateError::StringTooLong { index });
        }
    }

    let mut permissions = PermissionSet::empty();
    let mut used = vec![false; grants.len()];
    for p in Permission::ALL {
        let Some(check) = nightscout_string(p) else {
            continue;
        };
        for (index, grant) in grants.iter().enumerate() {
            if grant_permits(grant.as_ref(), check) {
                permissions = permissions.with(p);
                if let Some(flag) = used.get_mut(index) {
                    *flag = true;
                }
            }
        }
    }
    let dropped = used
        .iter()
        .enumerate()
        .filter_map(|(index, granted)| (!granted).then_some(index))
        .collect();
    Ok(Translation {
        permissions,
        dropped,
    })
}

/// Write `permissions` as Nightscout strings (ADR 0005 §5).
pub(crate) fn present(permissions: PermissionSet) -> Vec<&'static str> {
    if holds_g1(permissions) {
        return vec!["*"];
    }
    let collapse_reads = holds_g2(permissions);
    let mut out = Vec::new();
    if collapse_reads {
        out.push("*:*:read");
    }
    for p in permissions.iter() {
        if collapse_reads && G2_READS.contains(&p) {
            continue;
        }
        if let Some(s) = nightscout_string(p) {
            out.push(s);
        }
    }
    out
}

/// Whether one role's grant list permits `check` (shiro-trie `check`).
///
/// Every comma expansion of `check` must be permitted by some grant. Errors name only the
/// check-string limits. Grant caps are not re-applied here: pass one role's list that already went
/// through [`from_nightscout`], or the output of [`present`].
pub(crate) fn permits<S: AsRef<str>>(grants: &[S], check: &str) -> Result<bool, TranslateError> {
    if check.len() > MAX_CHECK_BYTES {
        return Err(TranslateError::CheckTooLong);
    }
    if expansion_count(check) > MAX_CHECK_EXPANSIONS {
        return Err(TranslateError::CheckTooManyExpansions);
    }
    let expansions = expand_check(check);
    Ok(expansions
        .iter()
        .all(|expansion| grants.iter().any(|g| grant_permits(g.as_ref(), expansion))))
}

fn holds_g1(permissions: PermissionSet) -> bool {
    Permission::ALL
        .into_iter()
        .filter(|p| nightscout_string(*p).is_some())
        .all(|p| permissions.contains(p))
}

fn holds_g2(permissions: PermissionSet) -> bool {
    G2_READS.into_iter().all(|p| permissions.contains(p))
}

/// Pairwise: one grant vs one comma-free check (shiro-trie 0.4.10 `_add` / `_check`).
fn grant_permits(grant: &str, check: &str) -> bool {
    let mut grant_parts: Vec<&str> = grant.split(':').collect();
    if grant_parts.last().copied() == Some("*") {
        grant_parts.pop();
    }
    let mut check_parts: Vec<&str> = check.split(':').collect();
    if check_parts.last().copied() != Some("*") {
        check_parts.push("*");
    }
    for (i, check_part) in check_parts.iter().enumerate() {
        let Some(grant_part) = grant_parts.get(i) else {
            return true;
        };
        if !part_matches(grant_part, check_part) {
            return false;
        }
    }
    true
}

fn part_matches(grant_part: &str, check_part: &str) -> bool {
    grant_part
        .split(',')
        .any(|alt| alt == "*" || (check_part != "*" && alt == check_part))
}

fn expansion_count(check: &str) -> usize {
    expansion_count_from_parts(check.split(':').map(|part| part.split(',').count()))
}

fn expansion_count_from_parts(counts: impl IntoIterator<Item = usize>) -> usize {
    counts.into_iter().fold(1, |acc, n| acc.saturating_mul(n))
}

fn expand_check(check: &str) -> Vec<String> {
    let mut acc: Vec<String> = Vec::new();
    for part in check.split(':') {
        let alts: Vec<&str> = part.split(',').collect();
        if acc.is_empty() {
            acc = alts.into_iter().map(str::to_owned).collect();
        } else {
            let mut next = Vec::with_capacity(acc.len().saturating_mul(alts.len()));
            for alt in alts {
                for prefix in &acc {
                    next.push(format!("{prefix}:{alt}"));
                }
            }
            acc = next;
        }
    }
    acc
}

#[cfg(test)]
mod tests {
    use super::*;

    const G1_PERMS: &[&str] = &[
        "entries:read",
        "entries:create",
        "entries:update",
        "entries:delete",
        "treatments:read",
        "treatments:create",
        "treatments:update",
        "treatments:delete",
        "devicestatus:read",
        "devicestatus:create",
        "devicestatus:update",
        "devicestatus:delete",
        "profile:read",
        "profile:create",
        "profile:update",
        "profile:delete",
        "food:read",
        "food:create",
        "food:update",
        "food:delete",
        "activity:read",
        "activity:create",
        "activity:update",
        "activity:delete",
        "app-settings:read",
        "app-settings:list",
        "app-settings:create",
        "app-settings:update",
        "app-settings:delete",
        "status:read",
        "alarms:ack",
        "tokens:read",
        "tokens:create",
        "tokens:update",
        "tokens:delete",
        "roles:read",
        "roles:create",
        "roles:update",
        "roles:delete",
    ];

    const G2_PERMS: &[&str] = &[
        "entries:read",
        "treatments:read",
        "devicestatus:read",
        "profile:read",
        "food:read",
        "activity:read",
        "app-settings:read",
        "status:read",
    ];

    const AAPS_GRANTS: &[&str] = &[
        "*:*:read",
        "api:settings:admin",
        "api:settings:create",
        "api:settings:update",
        "notifications:*:ack",
    ];

    const AAPS_PERMS: &[&str] = &[
        "entries:read",
        "treatments:read",
        "devicestatus:read",
        "profile:read",
        "food:read",
        "activity:read",
        "app-settings:read",
        "app-settings:list",
        "app-settings:create",
        "app-settings:update",
        "status:read",
        "alarms:ack",
    ];

    const API_PERMS: &[&str] = &[
        "entries:read",
        "entries:create",
        "entries:update",
        "entries:delete",
        "treatments:read",
        "treatments:create",
        "treatments:update",
        "treatments:delete",
        "devicestatus:read",
        "devicestatus:create",
        "devicestatus:update",
        "devicestatus:delete",
        "profile:read",
        "profile:create",
        "profile:update",
        "profile:delete",
        "food:read",
        "food:create",
        "food:update",
        "food:delete",
        "activity:read",
        "activity:create",
        "activity:update",
        "activity:delete",
        "app-settings:read",
        "app-settings:list",
        "app-settings:create",
        "app-settings:update",
        "app-settings:delete",
        "status:read",
    ];

    const ADMIN_PERMS: &[&str] = &[
        "tokens:read",
        "tokens:create",
        "tokens:update",
        "tokens:delete",
        "roles:read",
        "roles:create",
        "roles:update",
        "roles:delete",
    ];

    struct Row {
        id: &'static str,
        grants: &'static [&'static str],
        perms: &'static [&'static str],
        present: &'static [&'static str],
        dropped: &'static [usize],
    }

    fn set_of(names: &[&str]) -> PermissionSet {
        names.iter().fold(PermissionSet::empty(), |set, name| {
            set.with(Permission::from_stored(name).expect(name))
        })
    }

    fn g1() -> PermissionSet {
        set_of(G1_PERMS)
    }

    fn g2() -> PermissionSet {
        set_of(G2_PERMS)
    }

    fn aaps() -> PermissionSet {
        set_of(AAPS_PERMS)
    }

    fn all_permissions() -> PermissionSet {
        Permission::ALL
            .into_iter()
            .fold(PermissionSet::empty(), |set, p| set.with(p))
    }

    fn without_t1scout_only(set: PermissionSet) -> PermissionSet {
        set.iter()
            .filter(|p| nightscout_string(*p).is_some())
            .fold(PermissionSet::empty(), |acc, p| acc.with(p))
    }

    fn assert_row(row: &Row) {
        let translated = from_nightscout(row.grants).unwrap();
        assert_eq!(
            translated.permissions,
            set_of(row.perms),
            "{} permissions",
            row.id
        );
        assert_eq!(
            present(translated.permissions),
            row.present,
            "{} present",
            row.id
        );
        assert_eq!(translated.dropped, row.dropped, "{} dropped", row.id);
    }

    fn assert_round_trip(set: PermissionSet, label: &str) {
        let presented = present(set);
        let back = from_nightscout(&presented).unwrap();
        assert_eq!(
            back.permissions,
            without_t1scout_only(set),
            "{label} round-trip permissions"
        );
        assert!(back.dropped.is_empty(), "{label} round-trip dropped");
    }

    #[test]
    fn grant_table() {
        const G13_CREATE: &[&str] = &[
            "entries:create",
            "treatments:create",
            "devicestatus:create",
            "profile:create",
            "food:create",
            "activity:create",
            "app-settings:create",
        ];
        const G13_PRESENT: &[&str] = &[
            "api:entries:create",
            "api:treatments:create",
            "api:devicestatus:create",
            "api:profile:create",
            "api:food:create",
            "api:activity:create",
            "api:settings:create",
        ];
        let rows = [
            Row {
                id: "G1",
                grants: &["*"],
                perms: G1_PERMS,
                present: &["*"],
                dropped: &[],
            },
            Row {
                id: "G2",
                grants: &["*:*:read"],
                perms: G2_PERMS,
                present: &["*:*:read"],
                dropped: &[],
            },
            Row {
                id: "G3",
                grants: &["api:settings:admin"],
                perms: &["app-settings:list"],
                present: &["api:settings:admin"],
                dropped: &[],
            },
            Row {
                id: "G4",
                grants: &["api:settings:create"],
                perms: &["app-settings:create"],
                present: &["api:settings:create"],
                dropped: &[],
            },
            Row {
                id: "G5",
                grants: &["api:settings:update"],
                perms: &["app-settings:update"],
                present: &["api:settings:update"],
                dropped: &[],
            },
            Row {
                id: "G6",
                grants: &["notifications:*:ack"],
                perms: &["alarms:ack"],
                present: &["notifications:*:ack"],
                dropped: &[],
            },
            Row {
                id: "G7",
                grants: &["api:status:read"],
                perms: &["status:read"],
                present: &["api:status:read"],
                dropped: &[],
            },
            Row {
                id: "G8",
                grants: &["api:treatments:create"],
                perms: &["treatments:create"],
                present: &["api:treatments:create"],
                dropped: &[],
            },
            Row {
                id: "G9",
                grants: &["api:devicestatus:create"],
                perms: &["devicestatus:create"],
                present: &["api:devicestatus:create"],
                dropped: &[],
            },
            Row {
                id: "G10",
                grants: &["api:activity:create"],
                perms: &["activity:create"],
                present: &["api:activity:create"],
                dropped: &[],
            },
            Row {
                id: "G11",
                grants: &[],
                perms: &[],
                present: &[],
                dropped: &[],
            },
            Row {
                id: "G12",
                grants: &["api:entries"],
                perms: &[
                    "entries:read",
                    "entries:create",
                    "entries:update",
                    "entries:delete",
                ],
                present: &[
                    "api:entries:read",
                    "api:entries:create",
                    "api:entries:update",
                    "api:entries:delete",
                ],
                dropped: &[],
            },
            Row {
                id: "G13",
                grants: &["api:*:create"],
                perms: G13_CREATE,
                present: G13_PRESENT,
                dropped: &[],
            },
        ];
        for row in &rows {
            assert_row(row);
        }
    }

    #[test]
    fn check_table() {
        let rows = [
            Row {
                id: "C1",
                grants: &["api:entries:read"],
                perms: &["entries:read"],
                present: &["api:entries:read"],
                dropped: &[],
            },
            Row {
                id: "C2",
                grants: &["api:entries:read", "api:entries:create"],
                perms: &["entries:read", "entries:create"],
                present: &["api:entries:read", "api:entries:create"],
                dropped: &[],
            },
            Row {
                id: "C3",
                grants: &["api:entries:update"],
                perms: &["entries:update"],
                present: &["api:entries:update"],
                dropped: &[],
            },
            Row {
                id: "C4",
                grants: &["api:entries:read", "api:entries:delete"],
                perms: &["entries:read", "entries:delete"],
                present: &["api:entries:read", "api:entries:delete"],
                dropped: &[],
            },
            Row {
                id: "C5",
                grants: &["api:treatments:read"],
                perms: &["treatments:read"],
                present: &["api:treatments:read"],
                dropped: &[],
            },
            Row {
                id: "C6",
                grants: &["api:treatments:read", "api:treatments:create"],
                perms: &["treatments:read", "treatments:create"],
                present: &["api:treatments:read", "api:treatments:create"],
                dropped: &[],
            },
            Row {
                id: "C7",
                grants: &["api:treatments:read", "api:treatments:update"],
                perms: &["treatments:read", "treatments:update"],
                present: &["api:treatments:read", "api:treatments:update"],
                dropped: &[],
            },
            Row {
                id: "C8",
                grants: &["api:treatments:read", "api:treatments:delete"],
                perms: &["treatments:read", "treatments:delete"],
                present: &["api:treatments:read", "api:treatments:delete"],
                dropped: &[],
            },
            Row {
                id: "C9",
                grants: &["api:devicestatus:read"],
                perms: &["devicestatus:read"],
                present: &["api:devicestatus:read"],
                dropped: &[],
            },
            Row {
                id: "C10",
                grants: &["api:devicestatus:read", "api:devicestatus:create"],
                perms: &["devicestatus:read", "devicestatus:create"],
                present: &["api:devicestatus:read", "api:devicestatus:create"],
                dropped: &[],
            },
            Row {
                id: "C11",
                grants: &["api:profile:read"],
                perms: &["profile:read"],
                present: &["api:profile:read"],
                dropped: &[],
            },
            Row {
                id: "C12",
                grants: &["api:profile:read", "api:profile:create"],
                perms: &["profile:read", "profile:create"],
                present: &["api:profile:read", "api:profile:create"],
                dropped: &[],
            },
            Row {
                id: "C13",
                grants: &["api:food:read", "api:food:create"],
                perms: &["food:read", "food:create"],
                present: &["api:food:read", "api:food:create"],
                dropped: &[],
            },
            Row {
                id: "C14-read",
                grants: &["api:settings:read"],
                perms: &["app-settings:read"],
                present: &["api:settings:read"],
                dropped: &[],
            },
            Row {
                id: "C14-create",
                grants: &["api:settings:create"],
                perms: &["app-settings:create"],
                present: &["api:settings:create"],
                dropped: &[],
            },
            Row {
                id: "C14-update",
                grants: &["api:settings:update"],
                perms: &["app-settings:update"],
                present: &["api:settings:update"],
                dropped: &[],
            },
            Row {
                id: "C14-delete",
                grants: &["api:settings:delete"],
                perms: &["app-settings:delete"],
                present: &["api:settings:delete"],
                dropped: &[],
            },
            Row {
                id: "C15",
                grants: &["api:settings:admin"],
                perms: &["app-settings:list"],
                present: &["api:settings:admin"],
                dropped: &[],
            },
            Row {
                id: "C16",
                grants: &["api:activity:read", "api:activity:create"],
                perms: &["activity:read", "activity:create"],
                present: &["api:activity:read", "api:activity:create"],
                dropped: &[],
            },
            Row {
                id: "C17",
                grants: &["api:status:read"],
                perms: &["status:read"],
                present: &["api:status:read"],
                dropped: &[],
            },
            Row {
                id: "C18",
                grants: &["api:pebble,entries:read"],
                perms: &["entries:read"],
                present: &["api:entries:read"],
                dropped: &[],
            },
            Row {
                id: "C19",
                grants: &["api:entries:read", "api:treatments:read"],
                perms: &["entries:read", "treatments:read"],
                present: &["api:entries:read", "api:treatments:read"],
                dropped: &[],
            },
            Row {
                id: "C20",
                grants: &["api:*:read"],
                perms: G2_PERMS,
                present: &["*:*:read"],
                dropped: &[],
            },
            Row {
                id: "C21",
                grants: &["notifications:*:ack"],
                perms: &["alarms:ack"],
                present: &["notifications:*:ack"],
                dropped: &[],
            },
            Row {
                id: "C22",
                grants: &["authorization:debug:test"],
                perms: &[],
                present: &[],
                dropped: &[0],
            },
            Row {
                id: "C23-read",
                grants: &["admin:api:subjects:read"],
                perms: &["tokens:read"],
                present: &["admin:api:subjects:read"],
                dropped: &[],
            },
            Row {
                id: "C23-create",
                grants: &["admin:api:subjects:create"],
                perms: &["tokens:create"],
                present: &["admin:api:subjects:create"],
                dropped: &[],
            },
            Row {
                id: "C23-delete",
                grants: &["admin:api:subjects:delete"],
                perms: &["tokens:delete"],
                present: &["admin:api:subjects:delete"],
                dropped: &[],
            },
            Row {
                id: "C24-list",
                grants: &["admin:api:roles:list"],
                perms: &["roles:read"],
                present: &["admin:api:roles:list"],
                dropped: &[],
            },
            Row {
                id: "C24-create",
                grants: &["admin:api:roles:create"],
                perms: &["roles:create"],
                present: &["admin:api:roles:create"],
                dropped: &[],
            },
            Row {
                id: "C24-update",
                grants: &["admin:api:roles:update"],
                perms: &["roles:update"],
                present: &["admin:api:roles:update"],
                dropped: &[],
            },
        ];
        for row in &rows {
            assert_row(row);
        }
    }

    #[test]
    fn c25_aaps_permits() {
        let presented = present(aaps());
        assert!(
            permits(&presented, "api:settings:create").unwrap(),
            "C25 api:settings:create"
        );
        assert!(
            !permits(&presented, "api:settings:delete").unwrap(),
            "C25 api:settings:delete"
        );
        assert!(permits(&presented, "api:*:read").unwrap(), "C25 api:*:read");
    }

    #[test]
    fn aaps_client_round_trip() {
        let translated = from_nightscout(AAPS_GRANTS).unwrap();
        assert_eq!(translated.permissions, aaps());
        assert!(translated.dropped.is_empty());
        assert_eq!(present(translated.permissions), AAPS_GRANTS);
    }

    #[test]
    fn presentation_star_and_reads() {
        let g1_plus = g1().with(Permission::UsersRead).with(Permission::ImportRun);
        assert_eq!(present(g1_plus), ["*"]);
        assert_eq!(present(PermissionSet::empty()), Vec::<&str>::new());
        assert_eq!(
            present(g2().with(Permission::TreatmentsCreate)),
            ["*:*:read", "api:treatments:create"]
        );
        let g2_minus_status = G2_READS
            .into_iter()
            .filter(|p| *p != Permission::StatusRead)
            .fold(PermissionSet::empty(), |set, p| set.with(p));
        assert_eq!(
            present(g2_minus_status),
            [
                "api:entries:read",
                "api:treatments:read",
                "api:devicestatus:read",
                "api:profile:read",
                "api:food:read",
                "api:activity:read",
                "api:settings:read",
            ]
        );
        let g1_minus_roles_delete = Permission::ALL
            .into_iter()
            .filter(|p| nightscout_string(*p).is_some() && *p != Permission::RolesDelete)
            .fold(PermissionSet::empty(), |set, p| set.with(p));
        let presented = present(g1_minus_roles_delete);
        assert_eq!(presented.len(), 31);
        assert_eq!(presented.first().copied(), Some("*:*:read"));
        assert_eq!(presented.get(1).copied(), Some("api:entries:create"));
        assert_eq!(presented.last().copied(), Some("admin:api:roles:update"));
        assert!(presented.contains(&"admin:api:roles:list"));
    }

    #[test]
    fn exactness_mappable_and_t1scout_only() {
        let mut seen = Vec::new();
        let mut mappable = 0;
        let mut t1scout_only = 0;
        for p in Permission::ALL {
            match nightscout_string(p) {
                Some(s) => {
                    mappable += 1;
                    assert!(!seen.contains(&s), "{} duplicate {s}", p.as_str());
                    seen.push(s);
                    let translated = from_nightscout(&[s]).unwrap();
                    assert_eq!(
                        translated.permissions,
                        PermissionSet::empty().with(p),
                        "{} singleton",
                        p.as_str()
                    );
                    assert_eq!(
                        present(PermissionSet::empty().with(p)),
                        [s],
                        "{} present",
                        p.as_str()
                    );
                }
                None => {
                    t1scout_only += 1;
                    assert_eq!(
                        present(PermissionSet::empty().with(p)),
                        Vec::<&str>::new(),
                        "{} t1scout-only present",
                        p.as_str()
                    );
                }
            }
        }
        assert_eq!(mappable, 39);
        assert_eq!(t1scout_only, 8);
        assert_eq!(seen.len(), 39);
    }

    #[test]
    fn matcher_quirks() {
        let rows = [
            Row {
                id: "quirk-*:*",
                grants: &["*:*"],
                perms: G1_PERMS,
                present: &["*"],
                dropped: &[],
            },
            Row {
                id: "quirk-*:*:*",
                grants: &["*:*:*"],
                perms: G1_PERMS,
                present: &["*"],
                dropped: &[],
            },
            Row {
                id: "quirk-api:*",
                grants: &["api:*"],
                perms: API_PERMS,
                present: &[
                    "*:*:read",
                    "api:entries:create",
                    "api:entries:update",
                    "api:entries:delete",
                    "api:treatments:create",
                    "api:treatments:update",
                    "api:treatments:delete",
                    "api:devicestatus:create",
                    "api:devicestatus:update",
                    "api:devicestatus:delete",
                    "api:profile:create",
                    "api:profile:update",
                    "api:profile:delete",
                    "api:food:create",
                    "api:food:update",
                    "api:food:delete",
                    "api:activity:create",
                    "api:activity:update",
                    "api:activity:delete",
                    "api:settings:admin",
                    "api:settings:create",
                    "api:settings:update",
                    "api:settings:delete",
                ],
                dropped: &[],
            },
            Row {
                id: "quirk-admin:*",
                grants: &["admin:*"],
                perms: ADMIN_PERMS,
                present: &[
                    "admin:api:subjects:read",
                    "admin:api:subjects:create",
                    "admin:api:subjects:update",
                    "admin:api:subjects:delete",
                    "admin:api:roles:list",
                    "admin:api:roles:create",
                    "admin:api:roles:update",
                    "admin:api:roles:delete",
                ],
                dropped: &[],
            },
            Row {
                id: "quirk-notifications",
                grants: &["notifications"],
                perms: &["alarms:ack"],
                present: &["notifications:*:ack"],
                dropped: &[],
            },
            Row {
                id: "quirk-*:*:ack",
                grants: &["*:*:ack"],
                perms: &["alarms:ack"],
                present: &["notifications:*:ack"],
                dropped: &[],
            },
            Row {
                id: "quirk-api:entries:*:*",
                grants: &["api:entries:*:*"],
                perms: &[
                    "entries:read",
                    "entries:create",
                    "entries:update",
                    "entries:delete",
                ],
                present: &[
                    "api:entries:read",
                    "api:entries:create",
                    "api:entries:update",
                    "api:entries:delete",
                ],
                dropped: &[],
            },
            Row {
                id: "quirk-api:entries:read:*:x",
                grants: &["api:entries:read:*:x"],
                perms: &["entries:read"],
                present: &["api:entries:read"],
                dropped: &[],
            },
            Row {
                id: "quirk-api:entries:read:x",
                grants: &["api:entries:read:x"],
                perms: &[],
                present: &[],
                dropped: &[0],
            },
            Row {
                id: "quirk-comma-actions",
                grants: &["api:entries:read,create"],
                perms: &["entries:read", "entries:create"],
                present: &["api:entries:read", "api:entries:create"],
                dropped: &[],
            },
            Row {
                id: "quirk-comma-collections",
                grants: &["api:entries,treatments:read"],
                perms: &["entries:read", "treatments:read"],
                present: &["api:entries:read", "api:treatments:read"],
                dropped: &[],
            },
        ];
        for row in &rows {
            assert_row(row);
        }
    }

    #[test]
    fn dropped_strings() {
        for grant in [
            "api:pebble:read",
            "notifications:loop:push",
            "notifications:loop:ack",
            "admin:api:permissions:read",
            "*:*:write",
            "api:entries:reed",
        ] {
            let translated = from_nightscout(&[grant]).unwrap();
            assert!(translated.permissions.is_empty(), "{grant} empty");
            assert_eq!(translated.dropped, [0], "{grant} dropped");
        }
        let mixed = from_nightscout(&["api:status:read", "nope"]).unwrap();
        assert_eq!(mixed.permissions, set_of(&["status:read"]));
        assert_eq!(mixed.dropped, [1]);
    }

    #[test]
    fn malformed_grants_are_dropped() {
        for grant in [
            "",
            "api:",
            "api::read",
            "API:entries:read",
            " api:entries:read",
            "api:entries:read ",
            "api:entries:read:",
            "a\0b",
        ] {
            let translated = from_nightscout(&[grant]).unwrap();
            assert!(translated.permissions.is_empty(), "{grant:?} empty");
            assert_eq!(translated.dropped, [0], "{grant:?} dropped");
        }
    }

    #[test]
    fn permits_table() {
        let three_reads = [
            "api:entries:read",
            "api:treatments:read",
            "api:devicestatus:read",
        ];
        let g2_presented = present(g2());
        let cases: &[(&[&str], &str, bool)] = &[
            (&["api:entries:read"], "*:*:read", false),
            (&["*:*:read"], "*:*:read", true),
            (&["*"], "*:*:read", true),
            (&["api:entries:read"], "api:*:read", false),
            (&three_reads, "api:*:read", false),
            (&["*:*:read"], "api:*:read", true),
            (&["api:entries"], "api:entries:read", true),
            (&["api:entries:read"], "api:entries", false),
            (&["notifications:loop:ack"], "notifications:*:ack", false),
            (&["notifications:*:ack"], "notifications:*:ack", true),
            (&["api:entries:read"], "api:pebble,entries:read", false),
            (
                &["api:pebble:read", "api:entries:read"],
                "api:pebble,entries:read",
                true,
            ),
            (
                &["api:pebble,entries:read"],
                "api:pebble,entries:read",
                true,
            ),
            (
                &["api:entries:read", "api:entries:create"],
                "api:entries:read,create",
                true,
            ),
            (g2_presented.as_slice(), "*:*:write", false),
            (&["*"], "*:*:admin", true),
        ];
        for (i, (grants, check, expected)) in cases.iter().enumerate() {
            assert_eq!(
                permits(grants, check).unwrap(),
                *expected,
                "permits row {i} {check}"
            );
        }
    }

    #[test]
    fn limits() {
        let sixty_four = vec!["api:status:read"; 64];
        let translated = from_nightscout(&sixty_four).unwrap();
        assert_eq!(translated.permissions, set_of(&["status:read"]));

        let sixty_five = vec!["api:status:read"; 65];
        assert_eq!(
            from_nightscout(&sixty_five).unwrap_err(),
            TranslateError::TooManyStrings
        );

        let grant_128 = "x".repeat(128);
        let translated = from_nightscout(&[grant_128.as_str()]).unwrap();
        assert!(translated.permissions.is_empty());
        assert_eq!(translated.dropped, [0]);

        let grant_129 = "x".repeat(129);
        let err = from_nightscout(&["api:status:read", grant_129.as_str()]).unwrap_err();
        assert_eq!(err, TranslateError::StringTooLong { index: 1 });
        assert_eq!(
            err.to_string(),
            "grant string at index 1 is longer than 128 bytes"
        );

        let multibyte = "ą".repeat(65);
        assert_eq!(multibyte.len(), 130);
        assert_eq!(
            from_nightscout(&[multibyte.as_str()]).unwrap_err(),
            TranslateError::StringTooLong { index: 0 }
        );

        let check_128 = "x".repeat(128);
        assert!(permits(&["*"], &check_128).unwrap());
        let check_129 = "x".repeat(129);
        assert_eq!(
            permits(&["*"], &check_129).unwrap_err(),
            TranslateError::CheckTooLong
        );

        assert!(permits(&["*"], "a,b,c,d:a,b,c,d,e,f,g,h").unwrap());
        assert_eq!(
            permits(&["*"], "a,b,c:a,b,c,d,e,f,g,h,i,j,k").unwrap_err(),
            TranslateError::CheckTooManyExpansions
        );

        let worst = ["a,b,c"; 21].join(":");
        assert_eq!(worst.len(), 125);
        assert_eq!(
            permits(&["*"], &worst).unwrap_err(),
            TranslateError::CheckTooManyExpansions
        );
    }

    #[test]
    fn expansion_count_overflow_saturates() {
        let count = expansion_count_from_parts([usize::MAX, 2]);
        assert_eq!(count, usize::MAX);
        assert!(count > MAX_CHECK_EXPANSIONS);
    }

    #[test]
    fn round_trip_property() {
        assert_round_trip(PermissionSet::empty(), "empty");
        assert_round_trip(all_permissions(), "all-47");
        assert_round_trip(g1(), "G1");
        assert_round_trip(g2(), "G2");
        assert_round_trip(aaps(), "aaps-client");

        for mask in 0..256u32 {
            let mut set = PermissionSet::empty();
            for (i, p) in G2_READS.into_iter().enumerate() {
                if mask & (1 << i) != 0 {
                    set = set.with(p);
                }
            }
            assert_round_trip(set, &format!("g2-subset-{mask}"));
        }

        let creates = [
            Permission::EntriesCreate,
            Permission::TreatmentsCreate,
            Permission::DevicestatusCreate,
            Permission::ProfileCreate,
            Permission::FoodCreate,
            Permission::ActivityCreate,
            Permission::AppSettingsCreate,
        ];
        for mask in 0..128u32 {
            let mut set = PermissionSet::empty();
            for (i, p) in creates.into_iter().enumerate() {
                if mask & (1 << i) != 0 {
                    set = set.with(p);
                }
            }
            assert_round_trip(set, &format!("create-subset-{mask}"));
        }

        for k in 0..10_000u64 {
            let mask = k.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (k << 17);
            let mut set = PermissionSet::empty();
            for (i, permission) in Permission::ALL.into_iter().enumerate().take(64) {
                if (mask >> i) & 1 == 1 {
                    set = set.with(permission);
                }
            }
            assert_round_trip(set, &format!("mask-{k}"));
        }
    }

    #[test]
    fn structural_round_trip_and_union() {
        assert_eq!(from_nightscout(&["*"]).unwrap().permissions, g1());
        assert_eq!(from_nightscout(&["*:*:read"]).unwrap().permissions, g2());
        let left = from_nightscout(&["api:status:read"]).unwrap().permissions;
        let right = from_nightscout(&["api:treatments:create"])
            .unwrap()
            .permissions;
        let both = from_nightscout(&["api:status:read", "api:treatments:create"])
            .unwrap()
            .permissions;
        assert_eq!(both, left.union(right));
        for p in Permission::ALL {
            if nightscout_string(p).is_some() {
                assert_round_trip(PermissionSet::empty().with(p), p.as_str());
            }
        }
        let star = from_nightscout(&["*"]).unwrap();
        assert!(star.dropped.is_empty());
        for p in Permission::ALL {
            if nightscout_string(p).is_none() {
                assert!(!star.permissions.contains(p), "{}", p.as_str());
            }
        }
    }

    #[test]
    fn t1scout_only_matches_nightscout_string() {
        for p in Permission::ALL {
            assert_eq!(
                p.is_t1scout_only(),
                nightscout_string(p).is_none(),
                "{}",
                p.as_str()
            );
        }
    }
}
