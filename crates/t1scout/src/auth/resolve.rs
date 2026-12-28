//! Domain credential resolution. HTTP mapping is only in [`super::AuthRejection`].

#[cfg(test)]
use secrecy::ExposeSecret;
use secrecy::SecretString;
use sqlx::SqlitePool;
use t1scout_core::auth::{self, AccessModelError, PermissionSet};
use t1scout_core::id::CoreId;

use super::sources::{BearerSlot, Presented, Slot, V3Header};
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

/// Looks up presented secrets, access tokens and JWTs. Production returns unresolved until
/// later issues fill in each method. Test stubs exist only under `cfg(test)`.
#[derive(Clone)]
pub(crate) struct CredentialResolver {
    #[cfg(test)]
    stubs: Option<StubTable>,
}

impl std::fmt::Debug for CredentialResolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CredentialResolver").finish_non_exhaustive()
    }
}

impl CredentialResolver {
    /// Production resolver: every presented value is unresolved.
    pub fn pending() -> Self {
        Self {
            #[cfg(test)]
            stubs: None,
        }
    }

    /// Test-only accepting double.
    #[cfg(test)]
    pub fn with_stubs(stubs: StubTable) -> Self {
        Self { stubs: Some(stubs) }
    }

    /// Secret slot equals the API secret.
    ///
    /// #142 compares fixed-length digests with `subtle::ConstantTimeEq`, never `==` on raw strings.
    pub async fn check_api_secret(&self, presented: &SecretString) -> Result<bool, ResolveError> {
        #[cfg(test)]
        if let Some(stubs) = &self.stubs {
            stubs.record_call();
            return Ok(stubs.api_secret.expose_secret() == presented.expose_secret());
        }
        let _ = presented;
        Ok(false)
    }

    /// Exact access token or exact SHA-1 hex.
    ///
    /// #142 compares fixed-length digests with `subtle::ConstantTimeEq`, never `==` on raw strings.
    pub async fn find_access_token(
        &self,
        presented: &SecretString,
    ) -> Result<Option<CoreId>, ResolveError> {
        #[cfg(test)]
        if let Some(stubs) = &self.stubs {
            stubs.record_call();
            return Ok(stubs.access_tokens.get(presented.expose_secret()).copied());
        }
        let _ = presented;
        Ok(None)
    }

    /// HS256 JWT → token id. Filled in by a later issue.
    pub async fn verify_jwt(
        &self,
        presented: &SecretString,
    ) -> Result<Option<CoreId>, ResolveError> {
        #[cfg(test)]
        if let Some(stubs) = &self.stubs {
            stubs.record_call();
            return Ok(stubs.jwts.get(presented.expose_secret()).copied());
        }
        let _ = presented;
        Ok(None)
    }

    #[cfg(test)]
    pub fn stub_calls(&self) -> usize {
        self.stubs.as_ref().map(StubTable::calls).unwrap_or(0)
    }
}

/// Accepting double for in-crate tests. Not constructible outside `cfg(test)`.
#[cfg(test)]
#[derive(Clone)]
pub struct StubTable {
    pub api_secret: SecretString,
    pub access_tokens: std::collections::HashMap<String, CoreId>,
    pub jwts: std::collections::HashMap<String, CoreId>,
    calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

#[cfg(test)]
impl StubTable {
    pub fn new(
        api_secret: &str,
        access_tokens: std::collections::HashMap<String, CoreId>,
        jwts: std::collections::HashMap<String, CoreId>,
    ) -> Self {
        Self {
            api_secret: SecretString::from(api_secret.to_owned()),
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

/// Resolve `presented` into a [`Caller`]. Unresolved credentials are [`Identity::Unresolved`],
/// not an error. Storage failures are [`ResolveError::Storage`].
pub(crate) async fn resolve(
    surface: ApiSurface,
    presented: Presented,
    resolver: &CredentialResolver,
    pool: &SqlitePool,
    public_read: Option<CoreId>,
) -> Result<Caller, ResolveError> {
    match surface {
        ApiSurface::V3 => resolve_v3(presented, resolver, pool).await,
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

async fn resolve_v1(
    presented: Presented,
    resolver: &CredentialResolver,
    pool: &SqlitePool,
    public_read: Option<CoreId>,
) -> Result<Caller, ResolveError> {
    let mut presented_any = false;

    if let Slot::Value(secret) = &presented.secret {
        presented_any = true;
        if resolver.check_api_secret(secret).await? {
            return Ok(Caller {
                permissions: PermissionSet::nightscout_admin(),
                identity: Identity::ApiSecret,
            });
        }
    } else if matches!(presented.secret, Slot::Unresolved) {
        presented_any = true;
    }

    let bearer_blocks_query = matches!(
        presented.bearer,
        BearerSlot::Value(_) | BearerSlot::Unresolved
    );
    if let BearerSlot::Value(jwt) = &presented.bearer {
        presented_any = true;
        if let Some(id) = resolver.verify_jwt(jwt).await? {
            match token_caller(pool, id).await? {
                caller if matches!(caller.identity, Identity::Token(_)) => return Ok(caller),
                _ => {}
            }
        }
    } else if matches!(presented.bearer, BearerSlot::Unresolved) {
        presented_any = true;
    }

    if let Slot::Value(secret) = &presented.secret
        && let Some(id) = resolver.find_access_token(secret).await?
    {
        match token_caller(pool, id).await? {
            caller if matches!(caller.identity, Identity::Token(_)) => return Ok(caller),
            _ => {}
        }
    }

    if !bearer_blocks_query {
        match &presented.query_token {
            Slot::Value(token) => {
                presented_any = true;
                if let Some(id) = resolver.verify_jwt(token).await? {
                    match token_caller(pool, id).await? {
                        caller if matches!(caller.identity, Identity::Token(_)) => {
                            return Ok(caller);
                        }
                        _ => {}
                    }
                }
                if let Some(id) = resolver.find_access_token(token).await? {
                    match token_caller(pool, id).await? {
                        caller if matches!(caller.identity, Identity::Token(_)) => {
                            return Ok(caller);
                        }
                        _ => {}
                    }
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
        return Ok(unresolved());
    }

    public_read_caller(pool, public_read).await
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
