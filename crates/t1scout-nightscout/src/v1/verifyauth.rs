//! `GET /api/v1/verifyauth` body (auth-v1-010…012).
//!
//! The wildcard checks run on the caller's permissions presented as Nightscout strings (ADR 0005 §5), so
//! a token holding only `entries:read` reports `canRead: false`, like Nightscout (auth-perm-003).

use serde_json::{Value, json};
use t1scout_core::auth::PermissionSet;

use crate::shiro;

/// How the request's credential resolved. Carries no token id: the body never names the token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialOutcome {
    /// No credential presented; the permissions are the public-read role's (empty when off).
    Anonymous,
    /// A credential was presented and did not resolve, including one from a disabled source.
    Unresolved,
    ApiSecret,
    Token,
}

/// `{"status":200,"message":{canRead, canWrite, isAdmin, message, rolefound, permissions}}`, keys in
/// Nightscout's order (`lib/api/verifyauth.js:20-27`; `preserve_order` keeps them).
pub fn verifyauth_body(permissions: PermissionSet, outcome: CredentialOutcome) -> Value {
    let presented = shiro::present(permissions);
    let can_read = check(&presented, "*:*:read");
    let can_write = check(&presented, "*:*:write");
    let is_admin = check(&presented, "*:*:admin");
    // Nightscout: `OK` when `canRead && !defaults`. `defaults` is the anonymous caller; an unresolved
    // credential holds no permissions, so `canRead` is already false there.
    let resolved = matches!(
        outcome,
        CredentialOutcome::ApiSecret | CredentialOutcome::Token
    );
    let rolefound = match outcome {
        CredentialOutcome::Token => "FOUND",
        CredentialOutcome::Anonymous
        | CredentialOutcome::Unresolved
        | CredentialOutcome::ApiSecret => "NOTFOUND",
    };
    let source = match outcome {
        CredentialOutcome::Anonymous => "DEFAULT",
        CredentialOutcome::Unresolved | CredentialOutcome::ApiSecret | CredentialOutcome::Token => {
            "ROLE"
        }
    };
    json!({
        "status": 200,
        "message": {
            "canRead": can_read,
            "canWrite": can_write,
            "isAdmin": is_admin,
            "message": if can_read && resolved { "OK" } else { "UNAUTHORIZED" },
            "rolefound": rolefound,
            "permissions": source,
        },
    })
}

/// `Err` is unreachable for the three constant check strings (below the check limits, no commas;
/// pinned by a test); `false` is the safe direction anyway.
fn check(presented: &[&str], check: &'static str) -> bool {
    matches!(shiro::permits(presented, check), Ok(true))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use t1scout_core::auth::{Permission, PermissionSet};

    use super::{CredentialOutcome, verifyauth_body};
    use crate::shiro;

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

    fn set(list: &[Permission]) -> PermissionSet {
        list.iter()
            .copied()
            .fold(PermissionSet::empty(), PermissionSet::with)
    }

    fn g2() -> PermissionSet {
        set(&G2_READS)
    }

    /// The `message` object for one caller. Key order is pinned by the first test.
    fn message(permissions: PermissionSet, outcome: CredentialOutcome) -> Value {
        verifyauth_body(permissions, outcome)["message"].clone()
    }

    fn expected(
        (read, write, admin): (bool, bool, bool),
        message: &str,
        rolefound: &str,
        source: &str,
    ) -> Value {
        json!({
            "canRead": read,
            "canWrite": write,
            "isAdmin": admin,
            "message": message,
            "rolefound": rolefound,
            "permissions": source,
        })
    }

    #[test]
    fn api_secret_is_all_true_with_exact_key_order() {
        assert_eq!(
            verifyauth_body(
                PermissionSet::nightscout_admin(),
                CredentialOutcome::ApiSecret
            )
            .to_string(),
            r#"{"status":200,"message":{"canRead":true,"canWrite":true,"isAdmin":true,"message":"OK","rolefound":"NOTFOUND","permissions":"ROLE"}}"#
        );
    }

    #[test]
    fn token_with_every_read_can_read_only() {
        assert_eq!(
            message(g2(), CredentialOutcome::Token),
            expected((true, false, false), "OK", "FOUND", "ROLE")
        );
    }

    #[test]
    fn auth_perm_003_token_with_entries_read_only_cannot_read() {
        assert_eq!(
            message(set(&[Permission::EntriesRead]), CredentialOutcome::Token),
            expected((false, false, false), "UNAUTHORIZED", "FOUND", "ROLE")
        );
    }

    #[test]
    fn anonymous_with_public_read_of_every_read_is_unauthorized_default() {
        assert_eq!(
            message(g2(), CredentialOutcome::Anonymous),
            expected((true, false, false), "UNAUTHORIZED", "NOTFOUND", "DEFAULT")
        );
    }

    #[test]
    fn anonymous_without_public_read_is_all_false_default() {
        assert_eq!(
            message(PermissionSet::empty(), CredentialOutcome::Anonymous),
            expected((false, false, false), "UNAUTHORIZED", "NOTFOUND", "DEFAULT")
        );
    }

    #[test]
    fn unresolved_is_all_false_role() {
        assert_eq!(
            message(PermissionSet::empty(), CredentialOutcome::Unresolved),
            expected((false, false, false), "UNAUTHORIZED", "NOTFOUND", "ROLE")
        );
    }

    #[test]
    fn t1scout_only_permissions_never_count_as_write_or_admin() {
        let t1scout_only = set(&Permission::ALL
            .into_iter()
            .filter(|p| p.is_t1scout_only())
            .collect::<Vec<_>>());
        assert!(!t1scout_only.is_empty());
        assert_eq!(
            message(g2().union(t1scout_only), CredentialOutcome::Token),
            expected((true, false, false), "OK", "FOUND", "ROLE")
        );
    }

    /// Nightscout ORs per-role checks (auth-perm-005); t1scout checks the caller's union as one list.
    #[test]
    fn union_of_two_roles_is_checked_as_one_list() {
        let (first, second) = G2_READS.split_at(4);
        assert_eq!(
            message(set(first).union(set(second)), CredentialOutcome::Token),
            expected((true, false, false), "OK", "FOUND", "ROLE")
        );
        let (reads, rest): (Vec<Permission>, Vec<Permission>) = PermissionSet::nightscout_admin()
            .iter()
            .partition(|p| G2_READS.contains(p));
        assert_eq!(
            message(set(&reads).union(set(&rest)), CredentialOutcome::Token),
            expected((true, true, true), "OK", "FOUND", "ROLE")
        );
    }

    #[test]
    fn the_three_checks_never_hit_a_limit() {
        for check in ["*:*:read", "*:*:write", "*:*:admin"] {
            assert!(shiro::permits(&["*"], check).is_ok(), "{check}");
        }
    }
}
