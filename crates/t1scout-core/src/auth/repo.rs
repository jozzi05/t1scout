//! SQL for roles, tokens, role permissions and token-role assignments.
//!
//! Bound parameters only. Permission rows are written with one `json_each` insert of `as_str()`
//! values. [`PERMISSIONS_OF_TOKEN_SQL`] is the production statement; EXPLAIN tests plan this text.

use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqliteConnection};

use super::{
    AccessModelError, Assignment, Origin, Permission, PermissionSet, Role, RoleName, Token,
    TokenName,
};
use crate::id::CoreId;
use crate::text::BoundedText;
use crate::time::EpochMillis;

/// Production `permissions_of_token` statement. Bound `?1` is the token id.
pub(super) const PERMISSIONS_OF_TOKEN_SQL: &str = "SELECT rp.permission
FROM tokens t
LEFT JOIN token_role_assignments ra ON ra.token_id = t.id
LEFT JOIN role_permissions rp ON rp.role_id = ra.role_id
WHERE t.id = ?1";

/// Production `permissions_of_role` statement. Bound `?1` is the role id.
pub(super) const PERMISSIONS_OF_ROLE_SQL: &str = "SELECT rp.permission
FROM roles r
LEFT JOIN role_permissions rp ON rp.role_id = r.id
WHERE r.id = ?1";

const INSERT_PERMISSIONS_SQL: &str = "INSERT INTO role_permissions (role_id, permission)
SELECT ?1, value FROM json_each(?2)";

fn id_blob(id: CoreId) -> Vec<u8> {
    id.as_bytes().to_vec()
}

fn permissions_json(permissions: PermissionSet) -> String {
    let mut out = String::from("[");
    for (i, p) in permissions.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('"');
        out.push_str(p.as_str());
        out.push('"');
    }
    out.push(']');
    out
}

fn unique_failed_on(err: &sqlx::Error, constraint: &str) -> bool {
    err.as_database_error().is_some_and(|db| {
        db.kind() == sqlx::error::ErrorKind::UniqueViolation && db.message() == constraint
    })
}

pub(super) fn map_write_error(err: sqlx::Error) -> AccessModelError {
    if unique_failed_on(&err, "UNIQUE constraint failed: roles.name") {
        AccessModelError::DuplicateRoleName
    } else if unique_failed_on(
        &err,
        "UNIQUE constraint failed: token_role_assignments.token_id, token_role_assignments.role_id",
    ) {
        AccessModelError::AlreadyAssigned
    } else {
        AccessModelError::Db(err)
    }
}

fn corrupt(column: &'static str) -> AccessModelError {
    AccessModelError::Corrupt { column }
}

fn origin_from_row(row: &SqliteRow, col: &'static str) -> Result<Origin, AccessModelError> {
    let stored: String = row.try_get(col).map_err(AccessModelError::Db)?;
    Origin::from_stored(&stored).ok_or_else(|| corrupt(col))
}

fn role_name_from_row(row: &SqliteRow) -> Result<RoleName, AccessModelError> {
    let stored: String = row.try_get("name").map_err(AccessModelError::Db)?;
    RoleName::new(stored).map_err(|_| corrupt("name"))
}

fn token_name_from_row(row: &SqliteRow) -> Result<TokenName, AccessModelError> {
    let stored: String = row.try_get("name").map_err(AccessModelError::Db)?;
    TokenName::new(stored).map_err(|_| corrupt("name"))
}

fn notes_from_row(row: &SqliteRow) -> Result<Option<BoundedText<16384>>, AccessModelError> {
    row.try_get::<Option<String>, _>("notes")
        .map_err(AccessModelError::Db)?
        .map(|s| BoundedText::new(s).map_err(|_| corrupt("notes")))
        .transpose()
}

fn optional_id(row: &SqliteRow, col: &'static str) -> Result<Option<CoreId>, AccessModelError> {
    match row
        .try_get::<Option<Vec<u8>>, _>(col)
        .map_err(AccessModelError::Db)?
    {
        None => Ok(None),
        Some(bytes) => {
            let id = <[u8; 16]>::try_from(bytes).map_err(|_| corrupt(col))?;
            Ok(Some(CoreId::from_bytes(id)))
        }
    }
}

fn permission_from_stored(stored: &str) -> Result<Permission, AccessModelError> {
    Permission::from_stored(stored).ok_or_else(|| corrupt("permission"))
}

async fn load_permissions(
    conn: &mut SqliteConnection,
    role_id: CoreId,
) -> Result<PermissionSet, AccessModelError> {
    let rows = sqlx::query("SELECT permission FROM role_permissions WHERE role_id = ?1")
        .bind(id_blob(role_id))
        .fetch_all(&mut *conn)
        .await
        .map_err(AccessModelError::Db)?;
    let mut set = PermissionSet::empty();
    for row in rows {
        let stored: String = row.try_get("permission").map_err(AccessModelError::Db)?;
        set = set.with(permission_from_stored(&stored)?);
    }
    Ok(set)
}

pub(super) async fn token_exists(
    conn: &mut SqliteConnection,
    id: CoreId,
) -> Result<bool, AccessModelError> {
    let found: Option<i64> = sqlx::query_scalar("SELECT 1 FROM tokens WHERE id = ?1")
        .bind(id_blob(id))
        .fetch_optional(&mut *conn)
        .await
        .map_err(AccessModelError::Db)?;
    Ok(found.is_some())
}

pub(super) async fn role_exists(
    conn: &mut SqliteConnection,
    id: CoreId,
) -> Result<bool, AccessModelError> {
    let found: Option<i64> = sqlx::query_scalar("SELECT 1 FROM roles WHERE id = ?1")
        .bind(id_blob(id))
        .fetch_optional(&mut *conn)
        .await
        .map_err(AccessModelError::Db)?;
    Ok(found.is_some())
}

pub(super) async fn insert_role(
    conn: &mut SqliteConnection,
    role: &Role,
) -> Result<(), AccessModelError> {
    sqlx::query(
        "INSERT INTO roles (id, name, origin, created_by_token_id, notes, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )
    .bind(id_blob(role.id))
    .bind(role.name.as_str())
    .bind(role.origin.as_str())
    .bind(role.created_by_token_id.map(id_blob))
    .bind(role.notes.as_ref().map(BoundedText::as_str))
    .bind(role.created_at.map(EpochMillis::get))
    .execute(&mut *conn)
    .await
    .map_err(map_write_error)?;
    insert_permissions(conn, role.id, role.permissions).await
}

pub(super) async fn insert_permissions(
    conn: &mut SqliteConnection,
    role_id: CoreId,
    permissions: PermissionSet,
) -> Result<(), AccessModelError> {
    if permissions.is_empty() {
        return Ok(());
    }
    sqlx::query(INSERT_PERMISSIONS_SQL)
        .bind(id_blob(role_id))
        .bind(permissions_json(permissions))
        .execute(&mut *conn)
        .await
        .map_err(AccessModelError::Db)?;
    Ok(())
}

pub(super) async fn get_role(
    conn: &mut SqliteConnection,
    id: CoreId,
) -> Result<Option<Role>, AccessModelError> {
    let row = sqlx::query(
        "SELECT id, name, origin, created_by_token_id, notes, created_at FROM roles WHERE id = ?1",
    )
    .bind(id_blob(id))
    .fetch_optional(&mut *conn)
    .await
    .map_err(AccessModelError::Db)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let role_id = row
        .try_get::<CoreId, _>("id")
        .map_err(AccessModelError::Db)?;
    let permissions = load_permissions(conn, role_id).await?;
    Ok(Some(Role {
        id: role_id,
        name: role_name_from_row(&row)?,
        origin: origin_from_row(&row, "origin")?,
        created_by_token_id: optional_id(&row, "created_by_token_id")?,
        notes: notes_from_row(&row)?,
        created_at: row
            .try_get::<Option<EpochMillis>, _>("created_at")
            .map_err(AccessModelError::Db)?,
        permissions,
    }))
}

pub(super) async fn delete_permissions(
    conn: &mut SqliteConnection,
    role_id: CoreId,
) -> Result<(), AccessModelError> {
    sqlx::query("DELETE FROM role_permissions WHERE role_id = ?1")
        .bind(id_blob(role_id))
        .execute(&mut *conn)
        .await
        .map_err(AccessModelError::Db)?;
    Ok(())
}

pub(super) async fn delete_role(
    conn: &mut SqliteConnection,
    id: CoreId,
) -> Result<u64, AccessModelError> {
    let result = sqlx::query("DELETE FROM roles WHERE id = ?1")
        .bind(id_blob(id))
        .execute(&mut *conn)
        .await
        .map_err(AccessModelError::Db)?;
    Ok(result.rows_affected())
}

pub(super) async fn insert_token(
    conn: &mut SqliteConnection,
    token: &Token,
) -> Result<(), AccessModelError> {
    sqlx::query("INSERT INTO tokens (id, name, notes, created_at) VALUES (?1, ?2, ?3, ?4)")
        .bind(id_blob(token.id))
        .bind(token.name.as_str())
        .bind(token.notes.as_ref().map(BoundedText::as_str))
        .bind(token.created_at.map(EpochMillis::get))
        .execute(&mut *conn)
        .await
        .map_err(AccessModelError::Db)?;
    Ok(())
}

pub(super) async fn get_token(
    conn: &mut SqliteConnection,
    id: CoreId,
) -> Result<Option<Token>, AccessModelError> {
    let row = sqlx::query("SELECT id, name, notes, created_at FROM tokens WHERE id = ?1")
        .bind(id_blob(id))
        .fetch_optional(&mut *conn)
        .await
        .map_err(AccessModelError::Db)?;
    let Some(row) = row else {
        return Ok(None);
    };
    Ok(Some(Token {
        id: row
            .try_get::<CoreId, _>("id")
            .map_err(AccessModelError::Db)?,
        name: token_name_from_row(&row)?,
        notes: notes_from_row(&row)?,
        created_at: row
            .try_get::<Option<EpochMillis>, _>("created_at")
            .map_err(AccessModelError::Db)?,
    }))
}

pub(super) async fn assignment_exists(
    conn: &mut SqliteConnection,
    token_id: CoreId,
    role_id: CoreId,
) -> Result<bool, AccessModelError> {
    let found: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM token_role_assignments WHERE token_id = ?1 AND role_id = ?2",
    )
    .bind(id_blob(token_id))
    .bind(id_blob(role_id))
    .fetch_optional(&mut *conn)
    .await
    .map_err(AccessModelError::Db)?;
    Ok(found.is_some())
}

pub(super) async fn max_assignment_position(
    conn: &mut SqliteConnection,
    token_id: CoreId,
) -> Result<Option<i64>, AccessModelError> {
    sqlx::query_scalar("SELECT max(position) FROM token_role_assignments WHERE token_id = ?1")
        .bind(id_blob(token_id))
        .fetch_one(&mut *conn)
        .await
        .map_err(AccessModelError::Db)
}

pub(super) async fn insert_assignment(
    conn: &mut SqliteConnection,
    assignment: &Assignment,
) -> Result<(), AccessModelError> {
    sqlx::query(
        "INSERT INTO token_role_assignments (token_id, role_id, origin, position)
         VALUES (?1, ?2, ?3, ?4)",
    )
    .bind(id_blob(assignment.token_id))
    .bind(id_blob(assignment.role_id))
    .bind(assignment.origin.as_str())
    .bind(assignment.position)
    .execute(&mut *conn)
    .await
    .map_err(map_write_error)?;
    Ok(())
}

pub(super) async fn permissions_of_token(
    conn: &mut SqliteConnection,
    token_id: CoreId,
) -> Result<PermissionSet, AccessModelError> {
    let rows = sqlx::query(PERMISSIONS_OF_TOKEN_SQL)
        .bind(id_blob(token_id))
        .fetch_all(&mut *conn)
        .await
        .map_err(AccessModelError::Db)?;
    if rows.is_empty() {
        return Err(AccessModelError::TokenNotFound);
    }
    let mut set = PermissionSet::empty();
    for row in rows {
        let stored: Option<String> = row.try_get("permission").map_err(AccessModelError::Db)?;
        // NULL: the token has no assignment, or the assigned role grants nothing.
        let Some(stored) = stored else {
            continue;
        };
        set = set.with(permission_from_stored(&stored)?);
    }
    Ok(set)
}

pub(super) async fn permissions_of_role(
    conn: &mut SqliteConnection,
    role_id: CoreId,
) -> Result<Option<PermissionSet>, AccessModelError> {
    let rows = sqlx::query(PERMISSIONS_OF_ROLE_SQL)
        .bind(id_blob(role_id))
        .fetch_all(&mut *conn)
        .await
        .map_err(AccessModelError::Db)?;
    if rows.is_empty() {
        return Ok(None);
    }
    let mut set = PermissionSet::empty();
    for row in rows {
        let stored: Option<String> = row.try_get("permission").map_err(AccessModelError::Db)?;
        // NULL: the role grants nothing.
        let Some(stored) = stored else {
            continue;
        };
        set = set.with(permission_from_stored(&stored)?);
    }
    Ok(Some(set))
}
