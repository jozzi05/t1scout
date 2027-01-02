//! Permission model (ADR 0005): explicit `resource:action` permissions, role templates, and
//! storage for roles, tokens and their secret tags, token-role assignments and the legacy API
//! secret's keyed tags.
//!
//! [`Permission`] is the closed permission list, [`PermissionSet`] is a set of those permissions,
//! and [`Template`] is a named preset used when creating a role. The service works on the caller's
//! [`WriteTx`] and never commits (ADR 0006 §1). A successful role or token write records one
//! explicit audit entry ([`create_token`]: one for the token and one per role);
//! [`WriteTx::commit`] inserts them. A write that changes nothing (duplicate name, missing role)
//! sets no entry.

mod api_secret;
mod name;
mod origin;
mod permission;
mod repo;
mod template;
mod token;

use sqlx::SqliteConnection;

use crate::audit::{AuditAction, AuditEntry, AuditSubject, AuditTarget};
use crate::db::WriteTx;
use crate::id::{CoreId, IdSource};
use crate::text::BoundedText;
use crate::time::EpochMillis;

pub use api_secret::{
    ApiSecretTags, TAG_LEN, insert_api_secret, load_api_secret, replace_api_secret,
};
pub use name::{RoleName, TokenName, parse_notes};
pub use origin::Origin;
pub use permission::{Permission, PermissionSet};
pub use template::Template;
pub use token::{
    TokenGrant, TokenSecretTags, TokenSummary, TokenTagForm, create_token, find_token_by_tag,
    list_tokens, revoke_token,
};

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

/// Token identity. Its secret tags live in child table `token_secrets` ([`create_token`]).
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
    #[error("a token needs at least one role")]
    NoRoles,
    #[error("role '{name}' is given more than once")]
    DuplicateRoleInList { name: String },
    #[error("roles not found: {}", names.join(", "))]
    RolesNotFound { names: Vec<String> },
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

/// Inserts a role and its permission rows. Needs the caller's [`WriteTx`]. Never commits.
///
/// `Origin::Client` may leave `created_by_token_id` NULL. If the id is `Some`, that token must
/// exist. `Origin::T1scout` and `Origin::Migration` require `created_by_token_id` NULL.
/// `created_at` is the transaction's [`WriteTx::at`]; the column stays nullable for import.
///
/// Duplicate `roles.name` → [`AccessModelError::DuplicateRoleName`]. Any other unique violation
/// (including a repeated role id) stays [`AccessModelError::Db`]. Failed writes set no audit entry.
pub async fn create_role(
    tx: &mut WriteTx,
    ids: &IdSource,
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
        && !repo::token_exists(tx, token_id).await?
    {
        return Err(AccessModelError::TokenNotFound);
    }
    let role = Role {
        id: ids.next_id(),
        name,
        origin,
        created_by_token_id,
        notes,
        created_at: Some(tx.at()),
        permissions,
    };
    repo::insert_role(tx, &role).await?;
    tx.set_audit_entry(AuditEntry {
        action: AuditAction::CreateRole,
        subject: Some(AuditSubject::Roles),
        document_ids: vec![role.id],
        count: 1,
        target: None,
    });
    Ok(role)
}

/// One role by id, with its permission rows. Unknown stored origin or permission → `Corrupt`.
pub async fn get_role(
    conn: &mut SqliteConnection,
    id: CoreId,
) -> Result<Option<Role>, AccessModelError> {
    repo::get_role(conn, id).await
}

/// Replaces a role's permission rows. Needs the caller's [`WriteTx`]. Never commits.
///
/// Looks the role up first, so an empty set on a missing role is [`AccessModelError::RoleNotFound`].
/// A missing role sets no audit entry.
pub async fn set_role_permissions(
    tx: &mut WriteTx,
    id: CoreId,
    permissions: PermissionSet,
) -> Result<(), AccessModelError> {
    if !repo::role_exists(tx, id).await? {
        return Err(AccessModelError::RoleNotFound);
    }
    repo::delete_permissions(tx, id).await?;
    repo::insert_permissions(tx, id, permissions).await?;
    tx.set_audit_entry(AuditEntry {
        action: AuditAction::SetRolePermissions,
        subject: Some(AuditSubject::Roles),
        document_ids: vec![id],
        count: 1,
        target: None,
    });
    Ok(())
}

/// Deletes a role. Permissions and assignments cascade. Needs the caller's [`WriteTx`].
/// Never commits. A missing role sets no audit entry.
pub async fn delete_role(tx: &mut WriteTx, id: CoreId) -> Result<(), AccessModelError> {
    let affected = repo::delete_role(tx, id).await?;
    if affected == 0 {
        Err(AccessModelError::RoleNotFound)
    } else {
        tx.set_audit_entry(AuditEntry {
            action: AuditAction::DeleteRole,
            subject: Some(AuditSubject::Roles),
            document_ids: vec![id],
            count: 1,
            target: None,
        });
        Ok(())
    }
}

/// Inserts a token identity row without a secret (such a token never resolves). Tests only: production
/// creates tokens with [`create_token`]; the migration issue adds its own import service.
/// Needs the caller's [`WriteTx`]. Never commits. `created_at` is the transaction's [`WriteTx::at`].
#[cfg(any(test, feature = "test-support"))]
pub async fn insert_token(
    tx: &mut WriteTx,
    ids: &IdSource,
    name: TokenName,
    notes: Option<BoundedText<16384>>,
) -> Result<Token, AccessModelError> {
    let token = Token {
        id: ids.next_id(),
        name,
        notes,
        created_at: Some(tx.at()),
    };
    repo::insert_token(tx, &token).await?;
    tx.set_audit_entry(AuditEntry {
        action: AuditAction::InsertToken,
        subject: Some(AuditSubject::Tokens),
        document_ids: vec![token.id],
        count: 1,
        target: None,
    });
    Ok(token)
}

/// One token identity row by id.
pub async fn get_token(
    conn: &mut SqliteConnection,
    id: CoreId,
) -> Result<Option<Token>, AccessModelError> {
    repo::get_token(conn, id).await
}

/// Assigns `role_id` to `token_id` at the next position. Needs the caller's [`WriteTx`].
/// Never commits. Failed writes set no audit entry.
///
/// Pre-checks inside the caller's transaction: missing token → `TokenNotFound`; missing role →
/// `RoleNotFound`; duplicate pair → `AlreadyAssigned`. A later unique violation of
/// `(token_id, role_id)` maps to `AlreadyAssigned`; any other unique violation stays `Db`.
pub async fn assign_role(
    tx: &mut WriteTx,
    token_id: CoreId,
    role_id: CoreId,
    origin: Origin,
) -> Result<Assignment, AccessModelError> {
    if !repo::token_exists(tx, token_id).await? {
        return Err(AccessModelError::TokenNotFound);
    }
    if !repo::role_exists(tx, role_id).await? {
        return Err(AccessModelError::RoleNotFound);
    }
    if repo::assignment_exists(tx, token_id, role_id).await? {
        return Err(AccessModelError::AlreadyAssigned);
    }
    let next = match repo::max_assignment_position(tx, token_id).await? {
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
    repo::insert_assignment(tx, &assignment).await?;
    tx.set_audit_entry(AuditEntry {
        action: AuditAction::AssignRole,
        subject: Some(AuditSubject::TokenRoleAssignments),
        document_ids: vec![token_id],
        count: 1,
        target: Some(AuditTarget::Role(role_id)),
    });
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
#[cfg(test)]
mod token_tests;
