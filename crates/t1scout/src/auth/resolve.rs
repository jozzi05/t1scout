//! Domain credential resolution. HTTP mapping is only in [`super::AuthRejection`].

use std::sync::Arc;

#[cfg(test)]
use secrecy::ExposeSecret;
use secrecy::SecretString;
use sqlx::SqlitePool;
use t1scout_core::auth::{self, AccessModelError, ApiSecretTags, PermissionSet};
use t1scout_core::id::CoreId;

use super::secret::{self, ApiSecretState, CredentialMac};
use super::sources::{BearerSlot, Presented, Slot, V3Header};
use super::token;
use super::{ApiSurface, Caller, Identity};

/// Storage failure while loading permissions. Never carries SQL or credential text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResolveError {
    Storage {
        kind: StorageKind,
        column: Option<&'static str>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StorageKind {
    Corrupt,
    Db,
}

/// Looks up presented secrets, access tokens and JWTs. The API secret is checked against the tags loaded at
/// startup; access tokens are looked up in the database on every request (no cache, so a revoke applies to the
/// next request); JWTs stay unresolved until a later issue fills in their method. Test stubs for tokens and
/// JWTs exist only under `cfg(test)`. `Arc`: the state is cloned per request.
#[derive(Clone)]
pub(crate) struct CredentialResolver(Arc<Inner>);

struct Inner {
    /// Shared by every stored-credential check; API-secret and token tags use their own labels.
    mac: CredentialMac,
    /// Loaded once at startup. `t1scout admin reset-secret` replaces the row from another process and takes effect
    /// at the next start; #171 must swap this in commit order when it adds an in-process writer.
    api_secret: Option<ApiSecretTags>,
    #[cfg(test)]
    stubs: Option<StubTable>,
}

impl std::fmt::Debug for CredentialResolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CredentialResolver").finish_non_exhaustive()
    }
}

impl CredentialResolver {
    pub fn new(mac: CredentialMac, api_secret: ApiSecretState) -> Self {
        Self(Arc::new(Inner {
            mac,
            api_secret: api_secret.into_tags(),
            #[cfg(test)]
            stubs: None,
        }))
    }

    /// Test-only accepting double for tokens and JWTs. The API secret is always checked for real.
    #[cfg(test)]
    pub fn with_stubs(mac: CredentialMac, api_secret: ApiSecretState, stubs: StubTable) -> Self {
        Self(Arc::new(Inner {
            mac,
            api_secret: api_secret.into_tags(),
            stubs: Some(stubs),
        }))
    }

    /// Secret slot holds the API secret's SHA-1 or SHA-512 hex. Matched by HMAC-SHA256 tags compared with
    /// `Mac::verify_slice` (constant-time), never `==`. No database access.
    pub async fn check_api_secret(&self, presented: &SecretString) -> Result<bool, ResolveError> {
        Ok(self
            .0
            .api_secret
            .as_ref()
            .is_some_and(|stored| secret::matches(&self.0.mac, stored, presented)))
    }

    /// Access token (its secret part after the last `-`) or the exact lower-case SHA-1 hex of the whole token,
    /// with the token's permissions. `Ok(None)`: not a token.
    ///
    /// The presented value is tagged with the same `CredentialMac` and the token labels (`token.rs`), then found
    /// by one indexed equality lookup on the stored tag that also returns the permissions, on one connection.
    /// That lookup replaces `Mac::verify_slice` here: the tag is an HMAC under a key held outside the database,
    /// so a caller cannot choose its bytes and the b-tree comparison leaks nothing usable. A value that cannot
    /// be a token (wrong length) causes no query.
    pub async fn find_access_token(
        &self,
        pool: &SqlitePool,
        presented: &SecretString,
    ) -> Result<Option<Caller>, ResolveError> {
        #[cfg(test)]
        if let Some(stubs) = &self.0.stubs {
            stubs.record_call();
            return match stubs.access_tokens.get(presented.expose_secret()).copied() {
                Some(id) => Ok(Some(token_caller(pool, id).await?)),
                None => Ok(None),
            };
        }
        let Some((form, tag)) = token::lookup_tag(&self.0.mac, presented) else {
            return Ok(None);
        };
        let mut conn = acquire(pool).await?;
        let found = auth::find_token_by_tag(&mut conn, form, &tag).await;
        drop(conn);
        match found {
            Ok(grant) => Ok(grant.map(|grant| Caller {
                permissions: grant.permissions,
                identity: Identity::Token(grant.id),
            })),
            Err(err) => Err(storage_error(err)),
        }
    }

    /// HS256 JWT → token id. Filled in by a later issue.
    pub async fn verify_jwt(
        &self,
        presented: &SecretString,
    ) -> Result<Option<CoreId>, ResolveError> {
        #[cfg(test)]
        if let Some(stubs) = &self.0.stubs {
            stubs.record_call();
            return Ok(stubs.jwts.get(presented.expose_secret()).copied());
        }
        let _ = presented;
        Ok(None)
    }

    #[cfg(test)]
    pub fn stub_calls(&self) -> usize {
        self.0.stubs.as_ref().map(StubTable::calls).unwrap_or(0)
    }
}

/// Accepting double for tokens and JWTs in in-crate tests. Not constructible outside `cfg(test)`.
#[cfg(test)]
#[derive(Clone)]
pub struct StubTable {
    pub access_tokens: std::collections::HashMap<String, CoreId>,
    pub jwts: std::collections::HashMap<String, CoreId>,
    calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

#[cfg(test)]
impl StubTable {
    pub fn new(
        access_tokens: std::collections::HashMap<String, CoreId>,
        jwts: std::collections::HashMap<String, CoreId>,
    ) -> Self {
        Self {
            access_tokens,
            jwts,
            calls: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        }
    }

    fn record_call(&self) {
        self.calls
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    fn calls(&self) -> usize {
        self.calls.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// The resolved caller, and whether the API secret slot held a value that did not authenticate the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Resolved {
    pub caller: Caller,
    /// The secret slot was presented (a value, or one that is unusable or from a disabled source) and neither
    /// matched the API secret nor resolved as an access token. Also true when another credential resolved the
    /// request: the caller is the same, only the failed secret is counted (#547). Always false on v3.
    pub secret_failed: bool,
}

/// Resolve `presented` into a [`Caller`]. Unresolved credentials are [`Identity::Unresolved`],
/// not an error. Storage failures are [`ResolveError::Storage`].
pub(crate) async fn resolve(
    surface: ApiSurface,
    presented: Presented,
    resolver: &CredentialResolver,
    pool: &SqlitePool,
    public_read: Option<CoreId>,
) -> Result<Resolved, ResolveError> {
    match surface {
        ApiSurface::V3 => Ok(Resolved {
            caller: resolve_v3(presented, resolver, pool).await?,
            secret_failed: false,
        }),
        ApiSurface::V1 => resolve_v1(presented, resolver, pool, public_read).await,
    }
}

async fn resolve_v3(
    presented: Presented,
    resolver: &CredentialResolver,
    pool: &SqlitePool,
) -> Result<Caller, ResolveError> {
    let V3Header::Value(jwt) = presented.v3_header else {
        return Ok(unresolved());
    };
    match resolver.verify_jwt(&jwt).await? {
        Some(id) => token_caller(pool, id).await,
        None => Ok(unresolved()),
    }
}

/// Lookup order as Nightscout (auth-secret-009/010): the secret, a bearer JWT, the secret as an access token,
/// then `?token=`. Once a bearer JWT resolved, the secret slot is never tried as an access token, so a secret
/// next to it that is not the API secret counts as failed.
async fn resolve_v1(
    presented: Presented,
    resolver: &CredentialResolver,
    pool: &SqlitePool,
    public_read: Option<CoreId>,
) -> Result<Resolved, ResolveError> {
    let secret_presented = !matches!(presented.secret, Slot::Absent);
    // Every return except the two where the secret slot itself authenticated.
    let other = |caller| Resolved {
        caller,
        secret_failed: secret_presented,
    };
    let by_secret = |caller| Resolved {
        caller,
        secret_failed: false,
    };
    let mut presented_any = secret_presented;

    if let Slot::Value(secret) = &presented.secret
        && resolver.check_api_secret(secret).await?
    {
        return Ok(by_secret(Caller {
            permissions: PermissionSet::nightscout_admin(),
            identity: Identity::ApiSecret,
        }));
    }

    let bearer_blocks_query = matches!(
        presented.bearer,
        BearerSlot::Value(_) | BearerSlot::Unresolved
    );
    if let BearerSlot::Value(jwt) = &presented.bearer {
        presented_any = true;
        if let Some(id) = resolver.verify_jwt(jwt).await? {
            match token_caller(pool, id).await? {
                caller if matches!(caller.identity, Identity::Token(_)) => {
                    return Ok(other(caller));
                }
                _ => {}
            }
        }
    } else if matches!(presented.bearer, BearerSlot::Unresolved) {
        presented_any = true;
    }

    // The identity checks on `find_access_token` results only matter for the cfg(test) stub, which can
    // return an unresolved caller; the production lookup returns a token caller or `None`.
    if let Slot::Value(secret) = &presented.secret
        && let Some(caller) = resolver.find_access_token(pool, secret).await?
        && matches!(caller.identity, Identity::Token(_))
    {
        return Ok(by_secret(caller));
    }

    if !bearer_blocks_query {
        match &presented.query_token {
            Slot::Value(token) => {
                presented_any = true;
                if let Some(id) = resolver.verify_jwt(token).await? {
                    match token_caller(pool, id).await? {
                        caller if matches!(caller.identity, Identity::Token(_)) => {
                            return Ok(other(caller));
                        }
                        _ => {}
                    }
                }
                if let Some(caller) = resolver.find_access_token(pool, token).await?
                    && matches!(caller.identity, Identity::Token(_))
                {
                    return Ok(other(caller));
                }
            }
            Slot::Unresolved => presented_any = true,
            Slot::Absent => {}
        }
    }

    if presented_any {
        tracing::debug!(
            surface = "v1",
            outcome = "unresolved",
            "credential did not resolve"
        );
        return Ok(other(unresolved()));
    }

    public_read_caller(pool, public_read).await.map(other)
}

async fn acquire(
    pool: &SqlitePool,
) -> Result<sqlx::pool::PoolConnection<sqlx::Sqlite>, ResolveError> {
    pool.acquire().await.map_err(|err| {
        tracing::error!(error = %err, "auth pool acquire failed");
        ResolveError::Storage {
            kind: StorageKind::Db,
            column: None,
        }
    })
}

async fn token_caller(pool: &SqlitePool, id: CoreId) -> Result<Caller, ResolveError> {
    let mut conn = acquire(pool).await?;
    let result = match auth::permissions_of_token(&mut conn, id).await {
        Ok(permissions) => Ok(Caller {
            permissions,
            identity: Identity::Token(id),
        }),
        Err(AccessModelError::TokenNotFound) => Ok(unresolved()),
        Err(err) => Err(storage_error(err)),
    };
    drop(conn);
    result
}

async fn public_read_caller(
    pool: &SqlitePool,
    public_read: Option<CoreId>,
) -> Result<Caller, ResolveError> {
    let Some(role_id) = public_read else {
        return Ok(anonymous(PermissionSet::empty()));
    };
    let mut conn = acquire(pool).await?;
    let result = match auth::permissions_of_role(&mut conn, role_id).await {
        Ok(Some(permissions)) => Ok(anonymous(permissions)),
        Ok(None) => {
            tracing::error!("public-read role is missing");
            Ok(anonymous(PermissionSet::empty()))
        }
        Err(err) => Err(storage_error(err)),
    };
    drop(conn);
    result
}

fn storage_error(err: AccessModelError) -> ResolveError {
    match err {
        AccessModelError::Corrupt { column } => ResolveError::Storage {
            kind: StorageKind::Corrupt,
            column: Some(column),
        },
        AccessModelError::Db(e) => {
            tracing::error!(error = %e, "auth storage failed");
            ResolveError::Storage {
                kind: StorageKind::Db,
                column: None,
            }
        }
        AccessModelError::InvalidName
        | AccessModelError::NotesTooLong
        | AccessModelError::DuplicateRoleName
        | AccessModelError::RoleNotFound
        | AccessModelError::TokenNotFound
        | AccessModelError::AlreadyAssigned
        | AccessModelError::NoRoles
        | AccessModelError::DuplicateRoleInList { .. }
        | AccessModelError::RolesNotFound { .. }
        | AccessModelError::OriginTokenMismatch => {
            tracing::error!("auth storage failed");
            ResolveError::Storage {
                kind: StorageKind::Db,
                column: None,
            }
        }
    }
}

fn unresolved() -> Caller {
    Caller {
        permissions: PermissionSet::empty(),
        identity: Identity::Unresolved,
    }
}

fn anonymous(permissions: PermissionSet) -> Caller {
    Caller {
        permissions,
        identity: Identity::Anonymous,
    }
}
