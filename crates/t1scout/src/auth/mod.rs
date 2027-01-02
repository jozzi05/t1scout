//! Request authentication: resolve the caller's credential and check permissions.
//!
//! HTTP mapping lives in [`AuthRejection`]. Domain resolution is [`resolve`], reused later by
//! socket.io. The legacy API secret is verified in `secret`, access tokens are generated, tagged and looked up
//! through `token`; JWTs are filled in by a later issue and stay unresolved until then.

mod failures;
mod random;
mod reject;
mod resolve;
mod secret;
mod sources;
#[cfg(test)]
mod tests;
mod token;
#[cfg(test)]
mod token_tests;
mod verify;

use std::net::IpAddr;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use t1scout_core::audit::{Actor, AuditContext, AuthFailureKind};
use t1scout_core::auth::{Permission, PermissionSet};
use t1scout_core::id::CoreId;
use t1scout_nightscout::nightscout_string;

use crate::AppState;
use crate::client_ip::ResolvedClientIp;

pub use failures::{FLUSH_ON_SHUTDOWN_TIMEOUT, FailureFlush, spawn_failure_flush};
pub(crate) use failures::{FailedAuthRecorder, count_denied};
pub use reject::AuthRejection;
#[cfg(test)]
pub(crate) use resolve::StubTable;
pub(crate) use resolve::{CredentialResolver, Resolved, resolve};
pub use secret::{
    ApiSecretError, ApiSecretInput, ApiSecretSources, ApiSecretState, CredentialMac,
    ENV_API_SECRET, ENV_API_SECRET_FILE, ResetSecretError, bootstrap_api_secret, reset_api_secret,
};
#[cfg(test)]
pub(crate) use secret::{matches, test_mac, test_values};
#[cfg(test)]
pub(crate) use tests::env_input;
#[cfg(test)]
pub(crate) use token::lookup_tag;
pub use token::{TokenGenerateError, generate_token, token_tags};
pub(crate) use verify::{experiments_test, verifyauth};

/// Who the request is, after credential resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Identity {
    Anonymous,
    Unresolved,
    ApiSecret,
    Token(CoreId),
}

/// Resolved caller: identity plus the permission set that identity holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caller {
    pub permissions: PermissionSet,
    pub identity: Identity,
}

/// Map the HTTP caller and the resolved client IP onto the audit context stored on a write.
/// `Unresolved` is treated as anonymous: writes never run for that identity.
pub fn audit_context_from_caller(caller: Caller, ip: Option<ResolvedClientIp>) -> AuditContext {
    let actor = match caller.identity {
        Identity::Token(id) => Actor::Token(id),
        Identity::ApiSecret => Actor::ApiSecret,
        Identity::Anonymous | Identity::Unresolved => Actor::Anonymous,
    };
    AuditContext {
        actor,
        client_ip: ip.map(|ResolvedClientIp(addr)| addr),
    }
}

/// Which Nightscout API surface the request is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiSurface {
    V1,
    V3,
}

/// A permission that has a Nightscout string, so it can be named on a v3 handler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataPermission {
    permission: Permission,
    nightscout: &'static str,
}

impl DataPermission {
    /// # Panics
    ///
    /// Panics in const evaluation when `p` is t1scout-only (`nightscout_string` is `None`).
    #[expect(
        clippy::panic,
        reason = "const construction must fail for t1scout-only permissions"
    )]
    pub const fn new(p: Permission) -> Self {
        match nightscout_string(p) {
            Some(nightscout) => Self {
                permission: p,
                nightscout,
            },
            None => panic!("t1scout-only permission cannot be named on a v3 handler"),
        }
    }

    pub const fn permission(self) -> Permission {
        self.permission
    }

    pub const fn nightscout(self) -> &'static str {
        self.nightscout
    }
}

/// v1/v2 caller. Extraction fails only on storage (`500`). Authentication denial is in `require*`.
///
/// Handlers take this extractor first. Where v1 puts 401 before a query or path 400, take `Query`/`Path`
/// as `Result<_, _Rejection>` and call `require*` first.
#[derive(Debug, Clone, Copy)]
pub struct V1Caller(
    pub Caller,
    /// The extractor already counted a failed credential for this request (an unresolved credential, or a
    /// failed API secret next to a valid token). A refusal is then not counted again as a denial.
    pub(crate) bool,
);

/// v3 caller. Missing or unresolved `Authorization` is rejected in the extractor.
///
/// Handlers take this extractor first. Where v3 puts 403 before a query or path 400, take `Query`/`Path`
/// as `Result<_, _Rejection>` and call `require*` first.
#[derive(Debug, Clone, Copy)]
pub struct V3Caller(pub Caller);

impl V1Caller {
    /// The v1 401. A request whose failed credential the extractor already counted is not counted again;
    /// every other refusal is a denial, counted from the response.
    fn refusal(&self) -> AuthRejection {
        if self.1 {
            AuthRejection::UnauthorizedV1
        } else {
            AuthRejection::DeniedV1
        }
    }

    pub fn require(&self, permission: Permission) -> Result<(), AuthRejection> {
        if self.0.permissions.contains(permission) {
            Ok(())
        } else {
            tracing::debug!(
                surface = "v1",
                outcome = "denied",
                "permission check failed"
            );
            Err(self.refusal())
        }
    }

    /// v1 write: `write` and the resource's `read`.
    pub fn require_v1_write(&self, write: Permission) -> Result<(), AuthRejection> {
        self.require(write)?;
        if let Some(read) = v1_read_for_write(write) {
            self.require(read)?;
        }
        Ok(())
    }

    pub fn require_authenticated(&self) -> Result<(), AuthRejection> {
        match self.0.identity {
            Identity::ApiSecret | Identity::Token(_) => Ok(()),
            Identity::Anonymous | Identity::Unresolved => {
                tracing::debug!(
                    surface = "v1",
                    outcome = "unauthenticated",
                    "credential required"
                );
                Err(self.refusal())
            }
        }
    }
}

impl V3Caller {
    pub fn require(&self, permission: DataPermission) -> Result<(), AuthRejection> {
        if self.0.permissions.contains(permission.permission()) {
            Ok(())
        } else {
            tracing::debug!(
                surface = "v3",
                outcome = "forbidden",
                "permission check failed"
            );
            Err(AuthRejection::V3Forbidden {
                nightscout: permission.nightscout(),
            })
        }
    }

    pub fn require_any(
        &self,
        any_of: &[DataPermission],
        reported: DataPermission,
    ) -> Result<(), AuthRejection> {
        if any_of
            .iter()
            .any(|p| self.0.permissions.contains(p.permission()))
        {
            Ok(())
        } else {
            tracing::debug!(
                surface = "v3",
                outcome = "forbidden",
                "permission check failed"
            );
            Err(AuthRejection::V3Forbidden {
                nightscout: reported.nightscout(),
            })
        }
    }
}

fn v1_read_for_write(write: Permission) -> Option<Permission> {
    match write {
        Permission::EntriesCreate | Permission::EntriesUpdate | Permission::EntriesDelete => {
            Some(Permission::EntriesRead)
        }
        Permission::TreatmentsCreate
        | Permission::TreatmentsUpdate
        | Permission::TreatmentsDelete => Some(Permission::TreatmentsRead),
        Permission::DevicestatusCreate
        | Permission::DevicestatusUpdate
        | Permission::DevicestatusDelete => Some(Permission::DevicestatusRead),
        Permission::ProfileCreate | Permission::ProfileUpdate | Permission::ProfileDelete => {
            Some(Permission::ProfileRead)
        }
        Permission::FoodCreate | Permission::FoodUpdate | Permission::FoodDelete => {
            Some(Permission::FoodRead)
        }
        Permission::ActivityCreate | Permission::ActivityUpdate | Permission::ActivityDelete => {
            Some(Permission::ActivityRead)
        }
        Permission::AppSettingsCreate
        | Permission::AppSettingsUpdate
        | Permission::AppSettingsDelete => Some(Permission::AppSettingsRead),
        Permission::EntriesRead
        | Permission::TreatmentsRead
        | Permission::DevicestatusRead
        | Permission::ProfileRead
        | Permission::FoodRead
        | Permission::ActivityRead
        | Permission::AppSettingsRead
        | Permission::AppSettingsList
        | Permission::StatusRead
        | Permission::AlarmsAck
        | Permission::SiteSettingsRead
        | Permission::SiteSettingsUpdate
        | Permission::TokensRead
        | Permission::TokensCreate
        | Permission::TokensUpdate
        | Permission::TokensDelete
        | Permission::RolesRead
        | Permission::RolesCreate
        | Permission::RolesUpdate
        | Permission::RolesDelete
        | Permission::UsersRead
        | Permission::UsersCreate
        | Permission::UsersUpdate
        | Permission::UsersDelete
        | Permission::AuditLogRead
        | Permission::ImportRun => None,
    }
}

/// The address failed attempts are counted under: the resolved client IP, never a forwarding header.
fn client_ip(parts: &Parts) -> Option<IpAddr> {
    parts
        .extensions
        .get::<ResolvedClientIp>()
        .map(|ResolvedClientIp(ip)| *ip)
}

impl FromRequestParts<AppState> for V1Caller {
    type Rejection = AuthRejection;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let presented = sources::read_v1(parts, state);
        match resolve(
            ApiSurface::V1,
            presented,
            &state.resolver,
            state.store.pool(),
            state.public_read_role,
        )
        .await
        {
            Ok(Resolved {
                caller,
                secret_failed,
            }) => {
                // The secret is checked first, so a failed secret is the kind counted, also when a token
                // resolved the request (which is then served as without the secret).
                let failed = if secret_failed {
                    Some(AuthFailureKind::ApiSecret)
                } else if caller.identity == Identity::Unresolved {
                    Some(AuthFailureKind::Token)
                } else {
                    None
                };
                if let Some(kind) = failed {
                    state.auth_failures.record(client_ip(parts), kind);
                }
                Ok(Self(caller, failed.is_some()))
            }
            Err(err) => Err(AuthRejection::from_storage(ApiSurface::V1, err)),
        }
    }
}

impl FromRequestParts<AppState> for V3Caller {
    type Rejection = AuthRejection;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let presented = sources::read_v3(parts);
        match presented.v3_header {
            sources::V3Header::Missing => {
                tracing::debug!(surface = "v3", outcome = "missing", "authorization missing");
                Err(AuthRejection::V3Missing)
            }
            sources::V3Header::Bad => {
                tracing::debug!(surface = "v3", outcome = "bad", "authorization unresolved");
                state
                    .auth_failures
                    .record(client_ip(parts), AuthFailureKind::Token);
                Err(AuthRejection::V3Bad)
            }
            sources::V3Header::Value(_) => match resolve(
                ApiSurface::V3,
                presented,
                &state.resolver,
                state.store.pool(),
                None,
            )
            .await
            {
                Ok(Resolved { caller, .. }) if matches!(caller.identity, Identity::Token(_)) => {
                    Ok(Self(caller))
                }
                Ok(_) => {
                    tracing::debug!(surface = "v3", outcome = "bad", "authorization unresolved");
                    state
                        .auth_failures
                        .record(client_ip(parts), AuthFailureKind::Token);
                    Err(AuthRejection::V3Bad)
                }
                Err(err) => Err(AuthRejection::from_storage(ApiSurface::V3, err)),
            },
        }
    }
}
