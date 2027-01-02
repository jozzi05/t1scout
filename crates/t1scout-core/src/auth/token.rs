//! Access tokens (#146): create a token with its secret tags and roles, find it by a tag, list and revoke.
//!
//! The core stores and looks up opaque HMAC tags; generating tokens and computing tags is the Nightscout
//! layer's job (`t1scout::auth`), so the core never sees a token. [`create_token`] is the only public creator:
//! a token always has a secret row and at least one role (ADR 0005, no default roles).

use std::collections::{HashMap, HashSet};

use sqlx::{Row, SqliteConnection};

use super::repo::{self, map_write_error};
use super::{
    AccessModelError, Origin, Permission, PermissionSet, RoleName, TAG_LEN, Token, TokenName,
};
use crate::audit::{AuditAction, AuditEntry, AuditSubject, AuditTarget};
use crate::db::WriteTx;
use crate::id::{CoreId, IdSource};
use crate::text::BoundedText;
use crate::time::EpochMillis;

/// Lookup by the secret tag, with the union of the token's role permissions. Bound `?1` is the tag.
pub(super) const FIND_BY_SECRET_TAG_SQL: &str = "SELECT s.token_id, rp.permission
FROM token_secrets s
LEFT JOIN token_role_assignments ra ON ra.token_id = s.token_id
LEFT JOIN role_permissions rp ON rp.role_id = ra.role_id
WHERE s.secret_tag = ?1";

/// Same as [`FIND_BY_SECRET_TAG_SQL`] by the SHA-1 tag.
pub(super) const FIND_BY_SHA1_TAG_SQL: &str = "SELECT s.token_id, rp.permission
FROM token_secrets s
LEFT JOIN token_role_assignments ra ON ra.token_id = s.token_id
LEFT JOIN role_permissions rp ON rp.role_id = ra.role_id
WHERE s.sha1_tag = ?1";

const INSERT_SECRET_SQL: &str =
    "INSERT INTO token_secrets (token_id, secret_tag, sha1_tag) VALUES (?1, ?2, ?3)";

const LIST_SQL: &str = "SELECT t.id, t.name, t.created_at, s.token_id IS NOT NULL AS has_secret,
       r.name AS role_name
FROM tokens t
LEFT JOIN token_secrets s ON s.token_id = t.id
LEFT JOIN token_role_assignments ra ON ra.token_id = t.id
LEFT JOIN roles r ON r.id = ra.role_id
ORDER BY t.created_at, t.id, ra.position";

/// HMAC-SHA256 tags of a token's secret part and of its SHA-1. Opaque to the core. `Debug` prints no bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct TokenSecretTags {
    pub secret: [u8; TAG_LEN],
    pub sha1: [u8; TAG_LEN],
}

impl std::fmt::Debug for TokenSecretTags {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenSecretTags").finish_non_exhaustive()
    }
}

/// Which stored tag a presented value is looked up by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenTagForm {
    /// The part after the token's last `-`.
    Secret,
    /// SHA-1 of the whole token.
    Sha1,
}

/// A token found by its tag, with the union of its roles' permissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenGrant {
    pub id: CoreId,
    pub permissions: PermissionSet,
}

/// One row of [`list_tokens`]. Never holds a tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenSummary {
    pub id: CoreId,
    pub name: TokenName,
    /// Role names in the token's assignment order.
    pub roles: Vec<RoleName>,
    pub created_at: Option<EpochMillis>,
    /// `false` for an imported token without a secret row: it never resolves.
    pub has_secret: bool,
}

/// Creates a token with its secret tags and its roles, by role name, in the caller's [`WriteTx`]. Never commits.
///
/// No role → [`AccessModelError::NoRoles`]; a name given twice → [`AccessModelError::DuplicateRoleInList`];
/// unknown names → [`AccessModelError::RolesNotFound`] listing every one. Those checks run before any write.
/// Roles are looked up with one SELECT, assignments (origin `t1scout`, positions in the given order) written with
/// one INSERT. The audit is one `insert_token` entry plus one `assign_role` entry per role (target = role id),
/// written by one multi-row INSERT at commit (ADR 0003 amendment 2026-12-31).
pub async fn create_token(
    tx: &mut WriteTx,
    ids: &IdSource,
    name: TokenName,
    notes: Option<BoundedText<16384>>,
    tags: &TokenSecretTags,
    roles: &[RoleName],
) -> Result<Token, AccessModelError> {
    if roles.is_empty() {
        return Err(AccessModelError::NoRoles);
    }
    let mut seen = HashSet::with_capacity(roles.len());
    if let Some(dup) = roles.iter().find(|role| !seen.insert(role.as_str())) {
        return Err(AccessModelError::DuplicateRoleInList {
            name: dup.as_str().to_owned(),
        });
    }
    let found = role_ids_by_name(tx, roles).await?;
    let missing: Vec<String> = roles
        .iter()
        .filter(|role| !found.contains_key(role.as_str()))
        .map(|role| role.as_str().to_owned())
        .collect();
    if !missing.is_empty() {
        return Err(AccessModelError::RolesNotFound { names: missing });
    }
    let role_ids: Vec<CoreId> = roles
        .iter()
        .filter_map(|role| found.get(role.as_str()).copied())
        .collect();

    let token = Token {
        id: ids.next_id(),
        name,
        notes,
        created_at: Some(tx.at()),
    };
    repo::insert_token(tx, &token).await?;
    sqlx::query(INSERT_SECRET_SQL)
        .bind(token.id.as_bytes().as_slice())
        .bind(tags.secret.as_slice())
        .bind(tags.sha1.as_slice())
        .execute(&mut **tx)
        .await
        .map_err(AccessModelError::Db)?;
    insert_assignments(tx, token.id, &role_ids).await?;

    let mut entries = Vec::with_capacity(1 + role_ids.len());
    entries.push(AuditEntry {
        action: AuditAction::InsertToken,
        subject: Some(AuditSubject::Tokens),
        document_ids: vec![token.id],
        count: 1,
        target: None,
    });
    entries.extend(role_ids.iter().map(|role_id| AuditEntry {
        action: AuditAction::AssignRole,
        subject: Some(AuditSubject::TokenRoleAssignments),
        document_ids: vec![token.id],
        count: 1,
        target: Some(AuditTarget::Role(*role_id)),
    }));
    tx.set_audit_entries(entries);
    Ok(token)
}

async fn role_ids_by_name(
    conn: &mut SqliteConnection,
    roles: &[RoleName],
) -> Result<HashMap<String, CoreId>, AccessModelError> {
    let mut builder =
        sqlx::QueryBuilder::<sqlx::Sqlite>::new("SELECT id, name FROM roles WHERE name IN (");
    let mut list = builder.separated(", ");
    for role in roles {
        list.push_bind(role.as_str());
    }
    builder.push(")");
    let rows: Vec<(CoreId, String)> = builder
        .build_query_as()
        .persistent(false)
        .fetch_all(&mut *conn)
        .await
        .map_err(AccessModelError::Db)?;
    Ok(rows.into_iter().map(|(id, name)| (name, id)).collect())
}

async fn insert_assignments(
    conn: &mut SqliteConnection,
    token_id: CoreId,
    role_ids: &[CoreId],
) -> Result<(), AccessModelError> {
    let mut builder = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
        "INSERT INTO token_role_assignments (token_id, role_id, origin, position) ",
    );
    let mut rows = Vec::with_capacity(role_ids.len());
    for (position, role_id) in role_ids.iter().enumerate() {
        let position = i64::try_from(position)
            .map_err(|_| AccessModelError::Corrupt { column: "position" })?;
        rows.push((*role_id, position));
    }
    builder.push_values(rows, |mut row, (role_id, position)| {
        row.push_bind(token_id.as_bytes().to_vec())
            .push_bind(role_id.as_bytes().to_vec())
            .push_bind(Origin::T1scout.as_str())
            .push_bind(position);
    });
    builder
        .build()
        .persistent(false)
        .execute(&mut *conn)
        .await
        .map_err(map_write_error)?;
    Ok(())
}

/// Revokes a token: deletes its row, so its secret row and assignments cascade and roles it created keep
/// `created_by_token_id` NULL. Needs the caller's [`WriteTx`]. Never commits. Records one `revoke_token` entry
/// (subject `tokens`, the token id). Unknown id → [`AccessModelError::TokenNotFound`] and no entry.
pub async fn revoke_token(tx: &mut WriteTx, id: CoreId) -> Result<(), AccessModelError> {
    let result = sqlx::query("DELETE FROM tokens WHERE id = ?1")
        .bind(id.as_bytes().as_slice())
        .execute(&mut **tx)
        .await
        .map_err(AccessModelError::Db)?;
    if result.rows_affected() == 0 {
        return Err(AccessModelError::TokenNotFound);
    }
    tx.set_audit_entry(AuditEntry {
        action: AuditAction::RevokeToken,
        subject: Some(AuditSubject::Tokens),
        document_ids: vec![id],
        count: 1,
        target: None,
    });
    Ok(())
}

/// The token whose stored `form` tag equals `tag`, with its permissions, in one statement.
///
/// An indexed equality lookup (UNIQUE b-tree), not a per-row `Mac::verify_slice` loop: the tag is an HMAC under
/// a key held outside the database, so a caller cannot choose tag bytes and the b-tree comparison timing tells
/// them nothing usable (auth spec, #146). Unknown tag → `None`; an unknown stored permission →
/// [`AccessModelError::Corrupt`].
pub async fn find_token_by_tag(
    conn: &mut SqliteConnection,
    form: TokenTagForm,
    tag: &[u8; TAG_LEN],
) -> Result<Option<TokenGrant>, AccessModelError> {
    let sql = match form {
        TokenTagForm::Secret => FIND_BY_SECRET_TAG_SQL,
        TokenTagForm::Sha1 => FIND_BY_SHA1_TAG_SQL,
    };
    let rows = sqlx::query(sql)
        .bind(tag.as_slice())
        .fetch_all(&mut *conn)
        .await
        .map_err(AccessModelError::Db)?;
    let Some(first) = rows.first() else {
        return Ok(None);
    };
    let id: CoreId = first.try_get("token_id").map_err(AccessModelError::Db)?;
    let mut permissions = PermissionSet::empty();
    for row in &rows {
        let stored: Option<String> = row.try_get("permission").map_err(AccessModelError::Db)?;
        // NULL: no assignment, or the role grants nothing.
        if let Some(stored) = stored {
            let permission = Permission::from_stored(&stored).ok_or(AccessModelError::Corrupt {
                column: "permission",
            })?;
            permissions = permissions.with(permission);
        }
    }
    Ok(Some(TokenGrant { id, permissions }))
}

/// Every token, ordered by `created_at, id`, with its role names in order and whether it has a secret.
/// One statement; never reads a tag.
pub async fn list_tokens(
    conn: &mut SqliteConnection,
) -> Result<Vec<TokenSummary>, AccessModelError> {
    let rows = sqlx::query(LIST_SQL)
        .fetch_all(&mut *conn)
        .await
        .map_err(AccessModelError::Db)?;
    let mut out: Vec<TokenSummary> = Vec::new();
    for row in rows {
        let id: CoreId = row.try_get("id").map_err(AccessModelError::Db)?;
        let role: Option<String> = row.try_get("role_name").map_err(AccessModelError::Db)?;
        let role = role
            .map(|name| {
                RoleName::new(name).map_err(|_| AccessModelError::Corrupt {
                    column: "roles.name",
                })
            })
            .transpose()?;
        if let Some(last) = out.last_mut().filter(|last| last.id == id) {
            last.roles.extend(role);
            continue;
        }
        let name: String = row.try_get("name").map_err(AccessModelError::Db)?;
        out.push(TokenSummary {
            id,
            name: TokenName::new(name).map_err(|_| AccessModelError::Corrupt { column: "name" })?,
            roles: role.into_iter().collect(),
            created_at: row.try_get("created_at").map_err(AccessModelError::Db)?,
            has_secret: row.try_get("has_secret").map_err(AccessModelError::Db)?,
        });
    }
    Ok(out)
}
