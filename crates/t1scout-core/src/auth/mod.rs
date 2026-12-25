//! Permission model (ADR 0005): explicit `resource:action` permissions, role templates, and
//! storage for roles, tokens and token-role assignments.
//!
//! [`Permission`] is the closed permission list, [`PermissionSet`] is a set of those permissions,
//! and [`Template`] is a named preset used when creating a role. The service works on the caller's
//! connection and never commits (ADR 0006 §1). Multi-statement writes need the caller's
//! `BEGIN IMMEDIATE`. Writes record no audit entry yet and must not be wired to a route before
//! #161 adds the actor and the in-transaction audit insert.

mod name;
mod origin;
mod permission;
mod repo;
mod template;

use sqlx::SqliteConnection;

use crate::id::{CoreId, IdSource};
use crate::text::BoundedText;
use crate::time::EpochMillis;

pub use name::{RoleName, TokenName, parse_notes};
pub use origin::Origin;
pub use permission::{Permission, PermissionSet};
pub use template::Template;

/// A stored role and its permission rows. Templates are copied in; there is no template reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Role {
    pub id: CoreId,
    pub name: RoleName,
    pub origin: Origin,
    pub created_by_token_id: Option<CoreId>,
    pub notes: Option<BoundedText<16384>>,
    /// `None` = imported without a creation time.
    pub created_at: Option<EpochMillis>,
    pub permissions: PermissionSet,
}

/// Token identity. Secrets live in a later child table (#146).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub id: CoreId,
    pub name: TokenName,
    pub notes: Option<BoundedText<16384>>,
    /// `None` = imported without a creation time.
    pub created_at: Option<EpochMillis>,
}

/// One role assigned to one token, in that token's stored order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Assignment {
    pub token_id: CoreId,
    pub role_id: CoreId,
    pub origin: Origin,
    /// 0-based order on that token.
    pub position: i64,
}

/// Why a role, token or assignment write or read failed.
///
/// `Corrupt` is a CHECK/Rust bug (500 later) and never carries the stored value.
/// CHECK failures after Rust validation are [`Self::Db`], never a 400 path.
#[derive(Debug, thiserror::Error)]
pub enum AccessModelError {
    #[error(
        "name must be 1 to 256 characters, not blank, and contain no control, zero-width or bidi characters"
    )]
    InvalidName,
    #[error("notes are longer than 16384 characters")]
    NotesTooLong,
    #[error("a role with this name already exists")]
    DuplicateRoleName,
    #[error("role was not found")]
    RoleNotFound,
    #[error("token was not found")]
    TokenNotFound,
    #[error("this role is already assigned to the token")]
    AlreadyAssigned,
    #[error("created_by_token_id is only allowed when origin is client")]
    OriginTokenMismatch,
    #[error("stored auth data in column {column} is not a known value")]
    Corrupt { column: &'static str },
    #[error("auth storage failed")]
    Db(#[source] sqlx::Error),
}

fn origin_allows_creator(origin: Origin, created_by_token_id: Option<CoreId>) -> bool {
    match origin {
        Origin::Client => true,
        Origin::T1scout | Origin::Migration => created_by_token_id.is_none(),
    }
}

/// Inserts a role and its permission rows. Needs the caller's `BEGIN IMMEDIATE`. Never commits.
/// Writes no audit entry yet; must not be wired to a route before #161.
///
/// `Origin::Client` may leave `created_by_token_id` NULL. If the id is `Some`, that token must
/// exist. `Origin::T1scout` and `Origin::Migration` require `created_by_token_id` NULL.
/// `created_at` is always `now`; the column stays nullable for import.
///
/// Duplicate `roles.name` → [`AccessModelError::DuplicateRoleName`]. Any other unique violation
/// (including a repeated role id) stays [`AccessModelError::Db`].
#[expect(
    clippy::too_many_arguments,
    reason = "the stored role columns plus the id source and clock; a builder would hide them"
)]
pub async fn create_role(
    conn: &mut SqliteConnection,
    ids: &IdSource,
    now: EpochMillis,
    name: RoleName,
    origin: Origin,
    created_by_token_id: Option<CoreId>,
    notes: Option<BoundedText<16384>>,
    permissions: PermissionSet,
) -> Result<Role, AccessModelError> {
    if !origin_allows_creator(origin, created_by_token_id) {
        return Err(AccessModelError::OriginTokenMismatch);
    }
    if let Some(token_id) = created_by_token_id
        && !repo::token_exists(conn, token_id).await?
    {
        return Err(AccessModelError::TokenNotFound);
    }
    let role = Role {
        id: ids.next_id(),
        name,
        origin,
        created_by_token_id,
        notes,
        created_at: Some(now),
        permissions,
    };
    repo::insert_role(conn, &role).await?;
    Ok(role)
}

/// One role by id, with its permission rows. Unknown stored origin or permission → `Corrupt`.
pub async fn get_role(
    conn: &mut SqliteConnection,
    id: CoreId,
) -> Result<Option<Role>, AccessModelError> {
    repo::get_role(conn, id).await
}

/// Replaces a role's permission rows. Needs the caller's `BEGIN IMMEDIATE`. Never commits.
/// Writes no audit entry yet; must not be wired to a route before #161.
///
/// Looks the role up first, so an empty set on a missing role is [`AccessModelError::RoleNotFound`].
pub async fn set_role_permissions(
    conn: &mut SqliteConnection,
    id: CoreId,
    permissions: PermissionSet,
) -> Result<(), AccessModelError> {
    if !repo::role_exists(conn, id).await? {
        return Err(AccessModelError::RoleNotFound);
    }
    repo::delete_permissions(conn, id).await?;
    repo::insert_permissions(conn, id, permissions).await
}

/// Deletes a role. Permissions and assignments cascade. Needs the caller's `BEGIN IMMEDIATE`.
/// Never commits. Writes no audit entry yet; must not be wired to a route before #161.
pub async fn delete_role(conn: &mut SqliteConnection, id: CoreId) -> Result<(), AccessModelError> {
    let affected = repo::delete_role(conn, id).await?;
    if affected == 0 {
        Err(AccessModelError::RoleNotFound)
    } else {
        Ok(())
    }
}

/// Inserts a token identity row. #146 adds `token_secrets` and refuses a token without a secret.
/// Needs the caller's `BEGIN IMMEDIATE`. Never commits. Writes no audit entry yet; must not be
/// wired to a route before #161. `created_at` is always `now`.
pub async fn insert_token(
    conn: &mut SqliteConnection,
    ids: &IdSource,
    now: EpochMillis,
    name: TokenName,
    notes: Option<BoundedText<16384>>,
) -> Result<Token, AccessModelError> {
    let token = Token {
        id: ids.next_id(),
        name,
        notes,
        created_at: Some(now),
    };
    repo::insert_token(conn, &token).await?;
    Ok(token)
}

/// One token identity row by id.
pub async fn get_token(
    conn: &mut SqliteConnection,
    id: CoreId,
) -> Result<Option<Token>, AccessModelError> {
    repo::get_token(conn, id).await
}

/// Assigns `role_id` to `token_id` at the next position. Needs the caller's `BEGIN IMMEDIATE`.
/// Never commits. Writes no audit entry yet; must not be wired to a route before #161.
///
/// Pre-checks inside the caller's transaction: missing token → `TokenNotFound`; missing role →
/// `RoleNotFound`; duplicate pair → `AlreadyAssigned`. A later unique violation of
/// `(token_id, role_id)` maps to `AlreadyAssigned`; any other unique violation stays `Db`.
pub async fn assign_role(
    conn: &mut SqliteConnection,
    token_id: CoreId,
    role_id: CoreId,
    origin: Origin,
) -> Result<Assignment, AccessModelError> {
    if !repo::token_exists(conn, token_id).await? {
        return Err(AccessModelError::TokenNotFound);
    }
    if !repo::role_exists(conn, role_id).await? {
        return Err(AccessModelError::RoleNotFound);
    }
    if repo::assignment_exists(conn, token_id, role_id).await? {
        return Err(AccessModelError::AlreadyAssigned);
    }
    let next = match repo::max_assignment_position(conn, token_id).await? {
        None => 0,
        Some(max) => max
            .checked_add(1)
            .ok_or(AccessModelError::Corrupt { column: "position" })?,
    };
    let assignment = Assignment {
        token_id,
        role_id,
        origin,
        position: next,
    };
    repo::insert_assignment(conn, &assignment).await?;
    Ok(assignment)
}

/// Union of the assigned roles' permissions. Missing token → `TokenNotFound`. A token with no
/// assignments, or only empty roles, yields [`PermissionSet::empty`]. An unknown stored
/// permission is [`AccessModelError::Corrupt`] `{ column: "permission" }`: never skipped, never a
/// partial set.
pub async fn permissions_of_token(
    conn: &mut SqliteConnection,
    token_id: CoreId,
) -> Result<PermissionSet, AccessModelError> {
    repo::permissions_of_token(conn, token_id).await
}

/// Permissions of one role, in a single statement. Missing role → `None`. A role with no
/// permission rows yields [`PermissionSet::empty`]. An unknown stored permission is
/// [`AccessModelError::Corrupt`] `{ column: "permission" }`.
pub async fn permissions_of_role(
    conn: &mut SqliteConnection,
    role_id: CoreId,
) -> Result<Option<PermissionSet>, AccessModelError> {
    repo::permissions_of_role(conn, role_id).await
}

#[cfg(test)]
mod storage_tests;
#[cfg(test)]
mod tests;
