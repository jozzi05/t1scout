use sqlx::{Row, SqlitePool};

use super::*;
use crate::audit::AuditError;
use crate::change_feed::{ChangeEvent, ChangeFeed, Collection, Op};
use crate::clock::Clock;
use crate::db::{CommitError, WriteTx};
use crate::id::IdSource;
use crate::test_db;
use crate::time::EpochMillis;

const T: i64 = 1_768_464_000_000;

fn ids() -> IdSource {
    IdSource::sequence(T as u64, 1)
}

fn now() -> EpochMillis {
    Clock::fixed(EpochMillis::new(T)).now()
}

fn role_name(s: &str) -> RoleName {
    RoleName::new(s.to_owned()).expect("role name")
}

fn token_name(s: &str) -> TokenName {
    TokenName::new(s.to_owned()).expect("token name")
}

fn perms(list: &[Permission]) -> PermissionSet {
    list.iter()
        .copied()
        .fold(PermissionSet::empty(), PermissionSet::with)
}

async fn begin(pool: &SqlitePool) -> WriteTx {
    WriteTx::begin_for_tests(pool, ChangeFeed::new())
        .await
        .expect("begin")
}

async fn commit_begin(tx: WriteTx, pool: &SqlitePool) -> WriteTx {
    tx.commit().await.expect("commit");
    begin(pool).await
}

async fn count(pool: &SqlitePool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(pool)
        .await
        .expect("count")
}

async fn insert_phone(tx: &mut WriteTx, ids: &IdSource) -> Token {
    insert_token(tx, ids, token_name("phone"), None)
        .await
        .expect("insert_token")
}

async fn create_named_role(
    tx: &mut WriteTx,
    ids: &IdSource,
    name: &str,
    origin: Origin,
    created_by: Option<CoreId>,
    permissions: PermissionSet,
) -> Role {
    create_role(
        tx,
        ids,
        role_name(name),
        origin,
        created_by,
        None,
        permissions,
    )
    .await
    .expect("create_role")
}

#[tokio::test]
async fn no_rows_after_migration() {
    let db = test_db::open().await;
    assert_eq!(count(&db.pool, "SELECT count(*) FROM roles").await, 0);
    assert_eq!(count(&db.pool, "SELECT count(*) FROM tokens").await, 0);
    assert_eq!(
        count(&db.pool, "SELECT count(*) FROM token_role_assignments").await,
        0
    );
    assert_eq!(
        count(&db.pool, "SELECT count(*) FROM role_permissions").await,
        0
    );
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )
    .fetch_all(&db.pool)
    .await
    .expect("sqlite_master");
    let auth: Vec<&str> = tables
        .iter()
        .map(String::as_str)
        .filter(|name| {
            name.contains("role")
                || name.contains("token")
                || name.contains("permission")
                || name.contains("auth")
        })
        .collect();
    assert_eq!(
        auth,
        [
            "role_permissions",
            "roles",
            "token_role_assignments",
            "token_secrets",
            "tokens"
        ]
    );
    db.close().await;
}

#[tokio::test]
async fn token_with_no_roles_has_empty_permissions() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let token = insert_phone(&mut tx, &ids).await;
    tx.commit().await.expect("commit");

    let mut conn = db.pool.acquire().await.expect("acquire");
    let set = permissions_of_token(&mut conn, token.id)
        .await
        .expect("permissions");
    assert!(set.is_empty());
    for p in Permission::ALL {
        assert!(!set.contains(p));
    }
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn permissions_of_missing_token_is_not_found() {
    let db = test_db::open().await;
    let missing = ids().next_id();
    let mut conn = db.pool.acquire().await.expect("acquire");
    let err = permissions_of_token(&mut conn, missing)
        .await
        .expect_err("missing token");
    assert!(matches!(err, AccessModelError::TokenNotFound));
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn union_of_two_roles_with_different_origins() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let token = insert_phone(&mut tx, &ids).await;
    let mut tx = commit_begin(tx, &db.pool).await;
    let role_a = create_named_role(
        &mut tx,
        &ids,
        "reader-entries",
        Origin::T1scout,
        None,
        perms(&[Permission::EntriesRead]),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    let role_b = create_named_role(
        &mut tx,
        &ids,
        "reader-treatments",
        Origin::Client,
        None,
        perms(&[Permission::TreatmentsRead]),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    assign_role(&mut tx, token.id, role_a.id, Origin::T1scout)
        .await
        .expect("assign A");
    let mut tx = commit_begin(tx, &db.pool).await;
    assign_role(&mut tx, token.id, role_b.id, Origin::Client)
        .await
        .expect("assign B");
    tx.commit().await.expect("commit");

    let mut conn = db.pool.acquire().await.expect("acquire");
    let set = permissions_of_token(&mut conn, token.id)
        .await
        .expect("permissions");
    let got: Vec<Permission> = set.iter().collect();
    assert_eq!(got, [Permission::EntriesRead, Permission::TreatmentsRead]);
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn owner_role_stores_all_47_permissions() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let role = create_named_role(
        &mut tx,
        &ids,
        "owner",
        Origin::T1scout,
        None,
        Template::Owner.permissions(),
    )
    .await;
    tx.commit().await.expect("commit");

    let mut conn = db.pool.acquire().await.expect("acquire");
    let loaded = get_role(&mut conn, role.id)
        .await
        .expect("get_role")
        .expect("role exists");
    assert_eq!(loaded.permissions.len(), 47);
    assert_eq!(loaded.permissions, Template::Owner.permissions());
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn assign_each_origin_gets_positions_0_1_2() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let token = insert_phone(&mut tx, &ids).await;
    let mut tx = commit_begin(tx, &db.pool).await;
    let role_t = create_named_role(
        &mut tx,
        &ids,
        "origin-t1scout",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    let role_c = create_named_role(
        &mut tx,
        &ids,
        "origin-client",
        Origin::Client,
        None,
        PermissionSet::empty(),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    let role_m = create_named_role(
        &mut tx,
        &ids,
        "origin-migration",
        Origin::Migration,
        None,
        PermissionSet::empty(),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    assign_role(&mut tx, token.id, role_t.id, Origin::T1scout)
        .await
        .expect("assign t1scout");
    let mut tx = commit_begin(tx, &db.pool).await;
    assign_role(&mut tx, token.id, role_c.id, Origin::Client)
        .await
        .expect("assign client");
    let mut tx = commit_begin(tx, &db.pool).await;
    assign_role(&mut tx, token.id, role_m.id, Origin::Migration)
        .await
        .expect("assign migration");
    tx.commit().await.expect("commit");

    let rows = sqlx::query(
        "SELECT origin, position FROM token_role_assignments WHERE token_id = ?1 ORDER BY position",
    )
    .bind(token.id.as_bytes().to_vec())
    .fetch_all(&db.pool)
    .await
    .expect("assignments");
    let got: Vec<(String, i64)> = rows
        .iter()
        .map(|row| {
            (
                row.get::<String, _>("origin"),
                row.get::<i64, _>("position"),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("t1scout".to_owned(), 0),
            ("client".to_owned(), 1),
            ("migration".to_owned(), 2),
        ]
    );
    db.close().await;
}

#[tokio::test]
async fn raw_sql_check_failures() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let token = insert_phone(&mut tx, &ids).await;
    let mut tx = commit_begin(tx, &db.pool).await;
    let role = create_named_role(
        &mut tx,
        &ids,
        "check-role",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    tx.commit().await.expect("commit");

    let fly = sqlx::query("INSERT INTO role_permissions (role_id, permission) VALUES (?1, ?2)")
        .bind(role.id.as_bytes().to_vec())
        .bind("entries:fly")
        .execute(&db.pool)
        .await
        .expect_err("entries:fly");
    assert!(fly.to_string().contains("CHECK constraint failed"), "{fly}");

    let imported = sqlx::query(
        "INSERT INTO roles (id, name, origin) VALUES (randomblob(16), 'imported-role', 'imported')",
    )
    .execute(&db.pool)
    .await
    .expect_err("origin imported");
    assert!(
        imported.to_string().contains("CHECK constraint failed"),
        "{imported}"
    );

    let mismatch = sqlx::query(
        "INSERT INTO roles (id, name, origin, created_by_token_id) VALUES (randomblob(16), 't1scout-with-token', 't1scout', ?1)",
    )
    .bind(token.id.as_bytes().to_vec())
    .execute(&db.pool)
    .await
    .expect_err("t1scout with created_by_token_id");
    assert!(
        mismatch.to_string().contains("CHECK constraint failed"),
        "{mismatch}"
    );
    db.close().await;
}

#[tokio::test]
async fn corrupt_stored_permission_and_origin() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let role = create_named_role(
        &mut tx,
        &ids,
        "corrupt-role",
        Origin::T1scout,
        None,
        perms(&[Permission::EntriesRead]),
    )
    .await;
    tx.commit().await.expect("commit");

    let mut conn = db.pool.acquire().await.expect("acquire");
    sqlx::query("PRAGMA ignore_check_constraints = ON")
        .execute(&mut *conn)
        .await
        .expect("ignore checks");
    sqlx::query("UPDATE role_permissions SET permission = 'entries:fly' WHERE role_id = ?1")
        .bind(role.id.as_bytes().to_vec())
        .execute(&mut *conn)
        .await
        .expect("corrupt permission");
    let err = get_role(&mut conn, role.id)
        .await
        .expect_err("corrupt permission");
    assert!(matches!(
        err,
        AccessModelError::Corrupt {
            column: "permission"
        }
    ));
    assert!(!err.to_string().contains("entries:fly"));

    sqlx::query("UPDATE roles SET origin = 'imported' WHERE id = ?1")
        .bind(role.id.as_bytes().to_vec())
        .execute(&mut *conn)
        .await
        .expect("corrupt origin");
    sqlx::query("UPDATE role_permissions SET permission = 'entries:read' WHERE role_id = ?1")
        .bind(role.id.as_bytes().to_vec())
        .execute(&mut *conn)
        .await
        .expect("restore permission");
    let err = get_role(&mut conn, role.id)
        .await
        .expect_err("corrupt origin");
    assert!(matches!(
        err,
        AccessModelError::Corrupt { column: "origin" }
    ));
    assert!(!err.to_string().contains("imported"));
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn corrupt_assigned_permission_fails_closed() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let token = insert_phone(&mut tx, &ids).await;
    let mut tx = commit_begin(tx, &db.pool).await;
    let role = create_named_role(
        &mut tx,
        &ids,
        "assigned-corrupt",
        Origin::T1scout,
        None,
        perms(&[Permission::EntriesRead]),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    assign_role(&mut tx, token.id, role.id, Origin::T1scout)
        .await
        .expect("assign");
    tx.commit().await.expect("commit");

    let mut conn = db.pool.acquire().await.expect("acquire");
    sqlx::query("PRAGMA ignore_check_constraints = ON")
        .execute(&mut *conn)
        .await
        .expect("ignore checks");
    sqlx::query("UPDATE role_permissions SET permission = 'entries:fly' WHERE role_id = ?1")
        .bind(role.id.as_bytes().to_vec())
        .execute(&mut *conn)
        .await
        .expect("corrupt permission");
    let err = permissions_of_token(&mut conn, token.id)
        .await
        .expect_err("fail closed");
    assert!(matches!(
        err,
        AccessModelError::Corrupt {
            column: "permission"
        }
    ));
    assert!(!err.to_string().contains("entries:fly"));
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn role_names() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    create_named_role(
        &mut tx,
        &ids,
        "Watch",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    let dup = create_role(
        &mut tx,
        &ids,
        role_name("Watch"),
        Origin::T1scout,
        None,
        None,
        PermissionSet::empty(),
    )
    .await
    .expect_err("duplicate");
    assert!(matches!(dup, AccessModelError::DuplicateRoleName));
    let mut tx = commit_begin(tx, &db.pool).await;

    create_named_role(
        &mut tx,
        &ids,
        "watch",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;

    assert!(matches!(
        RoleName::new(String::new()),
        Err(AccessModelError::InvalidName)
    ));
    assert!(matches!(
        RoleName::new("   ".to_owned()),
        Err(AccessModelError::InvalidName)
    ));
    assert!(matches!(
        RoleName::new("a\nb".to_owned()),
        Err(AccessModelError::InvalidName)
    ));
    assert!(matches!(
        RoleName::new("a\0b".to_owned()),
        Err(AccessModelError::InvalidName)
    ));
    assert!(matches!(
        RoleName::new("a".repeat(257)),
        Err(AccessModelError::InvalidName)
    ));

    let spaced = create_named_role(
        &mut tx,
        &ids,
        " aaps-client",
        Origin::Client,
        None,
        PermissionSet::empty(),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    create_named_role(
        &mut tx,
        &ids,
        "aaps-client",
        Origin::Client,
        None,
        PermissionSet::empty(),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    create_named_role(
        &mut tx,
        &ids,
        "legacy-readable",
        Origin::Migration,
        None,
        PermissionSet::empty(),
    )
    .await;
    tx.commit().await.expect("commit");

    let mut conn = db.pool.acquire().await.expect("acquire");
    let loaded = get_role(&mut conn, spaced.id)
        .await
        .expect("get_role")
        .expect("spaced role");
    assert_eq!(loaded.name.as_str(), " aaps-client");
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn id_clash_is_not_duplicate_role_name() {
    let db = test_db::open().await;
    let first_ids = IdSource::sequence(T as u64, 1);
    let second_ids = IdSource::sequence(T as u64, 1);
    let mut tx = begin(&db.pool).await;
    create_named_role(
        &mut tx,
        &first_ids,
        "first-name",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    let err = create_role(
        &mut tx,
        &second_ids,
        role_name("second-name"),
        Origin::T1scout,
        None,
        None,
        PermissionSet::empty(),
    )
    .await
    .expect_err("id clash");
    assert!(!matches!(err, AccessModelError::DuplicateRoleName));
    assert!(matches!(err, AccessModelError::Db(_)));
    tx.rollback().await.expect("rollback");
    db.close().await;
}

#[tokio::test]
async fn origin_and_creating_token() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let token = insert_phone(&mut tx, &ids).await;
    let mut tx = commit_begin(tx, &db.pool).await;
    let with_creator = create_named_role(
        &mut tx,
        &ids,
        "client-with-token",
        Origin::Client,
        Some(token.id),
        PermissionSet::empty(),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    let without_creator = create_named_role(
        &mut tx,
        &ids,
        "client-without-token",
        Origin::Client,
        None,
        PermissionSet::empty(),
    )
    .await;
    let mismatch = create_role(
        &mut tx,
        &ids,
        role_name("t1scout-with-token"),
        Origin::T1scout,
        Some(token.id),
        None,
        PermissionSet::empty(),
    )
    .await
    .expect_err("origin mismatch");
    assert!(matches!(mismatch, AccessModelError::OriginTokenMismatch));
    let unknown = ids.next_id();
    let missing = create_role(
        &mut tx,
        &ids,
        role_name("client-unknown-token"),
        Origin::Client,
        Some(unknown),
        None,
        PermissionSet::empty(),
    )
    .await
    .expect_err("unknown token");
    assert!(matches!(missing, AccessModelError::TokenNotFound));
    tx.commit().await.expect("commit");

    let mut conn = db.pool.acquire().await.expect("acquire");
    let loaded = get_role(&mut conn, with_creator.id)
        .await
        .expect("get_role")
        .expect("role");
    assert_eq!(loaded.origin, Origin::Client);
    assert_eq!(loaded.created_by_token_id, Some(token.id));
    let loaded = get_role(&mut conn, without_creator.id)
        .await
        .expect("get_role")
        .expect("role");
    assert_eq!(loaded.origin, Origin::Client);
    assert_eq!(loaded.created_by_token_id, None);
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn create_role_client_unknown_token_is_not_found() {
    let db = test_db::open().await;
    let ids = ids();
    let unknown = ids.next_id();
    let mut tx = begin(&db.pool).await;
    let err = create_role(
        &mut tx,
        &ids,
        role_name("client-unknown-token"),
        Origin::Client,
        Some(unknown),
        None,
        PermissionSet::empty(),
    )
    .await
    .expect_err("unknown token");
    assert!(matches!(err, AccessModelError::TokenNotFound));
    tx.commit().await.expect("commit");
    assert_eq!(count(&db.pool, "SELECT count(*) FROM roles").await, 0);
    db.close().await;
}

#[tokio::test]
async fn set_role_permissions_replaces_the_set() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let role = create_named_role(
        &mut tx,
        &ids,
        "mutable",
        Origin::T1scout,
        None,
        perms(&[Permission::EntriesRead]),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    set_role_permissions(&mut tx, role.id, perms(&[Permission::TreatmentsRead]))
        .await
        .expect("set");
    let missing = ids.next_id();
    let err = set_role_permissions(&mut tx, missing, perms(&[Permission::TreatmentsRead]))
        .await
        .expect_err("missing role");
    assert!(matches!(err, AccessModelError::RoleNotFound));
    tx.commit().await.expect("commit");

    let mut conn = db.pool.acquire().await.expect("acquire");
    let loaded = get_role(&mut conn, role.id)
        .await
        .expect("get_role")
        .expect("role");
    let got: Vec<Permission> = loaded.permissions.iter().collect();
    assert_eq!(got, [Permission::TreatmentsRead]);
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn set_role_permissions_empty_on_missing_role_is_not_found() {
    let db = test_db::open().await;
    let missing = ids().next_id();
    let mut tx = begin(&db.pool).await;
    let err = set_role_permissions(&mut tx, missing, PermissionSet::empty())
        .await
        .expect_err("missing role");
    assert!(matches!(err, AccessModelError::RoleNotFound));
    tx.rollback().await.expect("rollback");
    db.close().await;
}

#[tokio::test]
async fn delete_role_cascades() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let token = insert_phone(&mut tx, &ids).await;
    let mut tx = commit_begin(tx, &db.pool).await;
    let role = create_named_role(
        &mut tx,
        &ids,
        "to-delete",
        Origin::T1scout,
        None,
        perms(&[Permission::EntriesRead]),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    assign_role(&mut tx, token.id, role.id, Origin::T1scout)
        .await
        .expect("assign");
    let mut tx = commit_begin(tx, &db.pool).await;
    delete_role(&mut tx, role.id).await.expect("delete");
    let missing = ids.next_id();
    let err = delete_role(&mut tx, missing)
        .await
        .expect_err("missing role");
    assert!(matches!(err, AccessModelError::RoleNotFound));
    tx.commit().await.expect("commit");

    assert_eq!(
        count(&db.pool, "SELECT count(*) FROM role_permissions").await,
        0
    );
    assert_eq!(
        count(&db.pool, "SELECT count(*) FROM token_role_assignments").await,
        0
    );
    assert_eq!(count(&db.pool, "SELECT count(*) FROM tokens").await, 1);

    let mut conn = db.pool.acquire().await.expect("acquire");
    let set = permissions_of_token(&mut conn, token.id)
        .await
        .expect("permissions");
    assert!(set.is_empty());
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn token_delete_cascades_assignments_and_clears_creator() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let token = insert_phone(&mut tx, &ids).await;
    let mut tx = commit_begin(tx, &db.pool).await;
    let role = create_named_role(
        &mut tx,
        &ids,
        "client-created",
        Origin::Client,
        Some(token.id),
        perms(&[Permission::StatusRead]),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    assign_role(&mut tx, token.id, role.id, Origin::Client)
        .await
        .expect("assign");
    tx.commit().await.expect("commit");

    sqlx::query("DELETE FROM tokens WHERE id = ?1")
        .bind(token.id.as_bytes().to_vec())
        .execute(&db.pool)
        .await
        .expect("delete token");

    assert_eq!(
        count(&db.pool, "SELECT count(*) FROM token_role_assignments").await,
        0
    );
    assert_eq!(count(&db.pool, "SELECT count(*) FROM roles").await, 1);

    let mut conn = db.pool.acquire().await.expect("acquire");
    let loaded = get_role(&mut conn, role.id)
        .await
        .expect("get_role")
        .expect("role remains");
    assert_eq!(loaded.created_by_token_id, None);
    assert_eq!(loaded.origin, Origin::Client);
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn assign_unknown_or_duplicate() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let token = insert_phone(&mut tx, &ids).await;
    let mut tx = commit_begin(tx, &db.pool).await;
    let role = create_named_role(
        &mut tx,
        &ids,
        "assignable",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    let unknown_token = ids.next_id();
    let unknown_role = ids.next_id();
    let err = assign_role(&mut tx, unknown_token, role.id, Origin::T1scout)
        .await
        .expect_err("unknown token");
    assert!(matches!(err, AccessModelError::TokenNotFound));
    let err = assign_role(&mut tx, token.id, unknown_role, Origin::T1scout)
        .await
        .expect_err("unknown role");
    assert!(matches!(err, AccessModelError::RoleNotFound));
    assign_role(&mut tx, token.id, role.id, Origin::T1scout)
        .await
        .expect("first assign");
    let err = assign_role(&mut tx, token.id, role.id, Origin::Client)
        .await
        .expect_err("duplicate");
    assert!(matches!(err, AccessModelError::AlreadyAssigned));
    tx.commit().await.expect("commit");
    db.close().await;
}

#[tokio::test]
async fn insert_assignment_maps_unique_violations() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let token = insert_phone(&mut tx, &ids).await;
    let role_a = create_named_role(
        &mut tx,
        &ids,
        "map-a",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    let role_b = create_named_role(
        &mut tx,
        &ids,
        "map-b",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    repo::insert_assignment(
        &mut tx,
        &Assignment {
            token_id: token.id,
            role_id: role_a.id,
            origin: Origin::T1scout,
            position: 0,
        },
    )
    .await
    .expect("first assignment");

    let duplicate_pair = repo::insert_assignment(
        &mut tx,
        &Assignment {
            token_id: token.id,
            role_id: role_a.id,
            origin: Origin::Client,
            position: 1,
        },
    )
    .await
    .expect_err("duplicate pair");
    assert!(matches!(duplicate_pair, AccessModelError::AlreadyAssigned));

    let duplicate_position = repo::insert_assignment(
        &mut tx,
        &Assignment {
            token_id: token.id,
            role_id: role_b.id,
            origin: Origin::T1scout,
            position: 0,
        },
    )
    .await
    .expect_err("duplicate position");
    assert!(matches!(duplicate_position, AccessModelError::Db(_)));
    tx.rollback().await.expect("rollback");
    db.close().await;
}

#[tokio::test]
async fn assign_after_delete_appends_past_gap() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let token = insert_phone(&mut tx, &ids).await;
    let mut tx = commit_begin(tx, &db.pool).await;
    let role_a = create_named_role(
        &mut tx,
        &ids,
        "pos-a",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    let role_b = create_named_role(
        &mut tx,
        &ids,
        "pos-b",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    let role_c = create_named_role(
        &mut tx,
        &ids,
        "pos-c",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    let role_d = create_named_role(
        &mut tx,
        &ids,
        "pos-d",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    assign_role(&mut tx, token.id, role_a.id, Origin::T1scout)
        .await
        .expect("assign A");
    let mut tx = commit_begin(tx, &db.pool).await;
    assign_role(&mut tx, token.id, role_b.id, Origin::T1scout)
        .await
        .expect("assign B");
    let mut tx = commit_begin(tx, &db.pool).await;
    assign_role(&mut tx, token.id, role_c.id, Origin::T1scout)
        .await
        .expect("assign C");
    let mut tx = commit_begin(tx, &db.pool).await;
    delete_role(&mut tx, role_a.id).await.expect("delete A");
    let mut tx = commit_begin(tx, &db.pool).await;
    let assigned = assign_role(&mut tx, token.id, role_d.id, Origin::T1scout)
        .await
        .expect("assign D after gap");
    assert_eq!(assigned.position, 3);
    tx.commit().await.expect("commit");

    let rows = sqlx::query(
        "SELECT role_id, position FROM token_role_assignments WHERE token_id = ?1 ORDER BY position",
    )
    .bind(token.id.as_bytes().to_vec())
    .fetch_all(&db.pool)
    .await
    .expect("assignments");
    let positions: Vec<i64> = rows.iter().map(|row| row.get("position")).collect();
    assert_eq!(positions, [1, 2, 3]);
    db.close().await;
}

#[tokio::test]
async fn created_at_null_accepted() {
    let db = test_db::open().await;
    let ids = ids();
    let imported_role = ids.next_id();
    let imported_token = ids.next_id();
    sqlx::query("INSERT INTO roles (id, name, origin, created_at) VALUES (?1, 'imported-role', 'migration', NULL)")
        .bind(imported_role.as_bytes().to_vec())
        .execute(&db.pool)
        .await
        .expect("imported role");
    sqlx::query("INSERT INTO tokens (id, name, created_at) VALUES (?1, 'imported-token', NULL)")
        .bind(imported_token.as_bytes().to_vec())
        .execute(&db.pool)
        .await
        .expect("imported token");

    let mut tx = begin(&db.pool).await;
    let created = create_named_role(
        &mut tx,
        &ids,
        "fresh-role",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    let inserted = insert_phone(&mut tx, &ids).await;
    tx.commit().await.expect("commit");

    let mut conn = db.pool.acquire().await.expect("acquire");
    let role = get_role(&mut conn, imported_role)
        .await
        .expect("get_role")
        .expect("imported role");
    assert_eq!(role.created_at, None);
    let token = get_token(&mut conn, imported_token)
        .await
        .expect("get_token")
        .expect("imported token");
    assert_eq!(token.created_at, None);
    let role = get_role(&mut conn, created.id)
        .await
        .expect("get_role")
        .expect("fresh role");
    assert_eq!(role.created_at, Some(now()));
    let token = get_token(&mut conn, inserted.id)
        .await
        .expect("get_token")
        .expect("fresh token");
    assert_eq!(token.created_at, Some(now()));
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn auth_tables_are_strict_and_without_rowid() {
    let db = test_db::open().await;
    for table in [
        "roles",
        "tokens",
        "role_permissions",
        "token_role_assignments",
        "token_secrets",
    ] {
        let strict: i64 =
            sqlx::query_scalar("SELECT strict FROM pragma_table_list WHERE name = ?1")
                .bind(table)
                .fetch_one(&db.pool)
                .await
                .expect("table exists");
        assert_eq!(strict, 1, "{table} strict");
    }
    for table in [
        "role_permissions",
        "token_role_assignments",
        "token_secrets",
    ] {
        let wr: i64 = sqlx::query_scalar("SELECT wr FROM pragma_table_list WHERE name = ?1")
            .bind(table)
            .fetch_one(&db.pool)
            .await
            .expect("table exists");
        assert_eq!(wr, 1, "{table} WITHOUT ROWID");
    }
    db.close().await;
}

async fn query_plan(pool: &SqlitePool, token_id: CoreId) -> String {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "EXPLAIN QUERY PLAN {}",
        repo::PERMISSIONS_OF_TOKEN_SQL
    )))
    .bind(token_id.as_bytes().to_vec())
    .fetch_all(pool)
    .await
    .expect("EXPLAIN QUERY PLAN");
    rows.iter()
        .map(|row| row.get::<String, _>("detail"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn assert_permissions_plan(plan: &str) {
    assert!(
        plan.lines()
            .any(|line| { line.contains("SEARCH ra USING ") && line.contains("(token_id=?)") }),
        "{plan}"
    );
    assert!(
        plan.lines()
            .any(|line| { line.contains("SEARCH rp USING ") && line.contains("(role_id=?)") }),
        "{plan}"
    );
    assert!(
        plan.lines().all(|line| {
            !line.starts_with("SCAN ra")
                && !line.starts_with("SCAN rp")
                && !line.starts_with("SCAN token_role_assignments")
                && !line.starts_with("SCAN role_permissions")
        }),
        "{plan}"
    );
}

#[tokio::test]
async fn permissions_of_token_query_plan() {
    let db = test_db::open().await;
    let ids = ids();
    let mut first_token = None;
    for i in 0..40 {
        let mut tx = begin(&db.pool).await;
        let token = insert_token(&mut tx, &ids, token_name(&format!("plan-token-{i}")), None)
            .await
            .expect("token");
        tx.commit().await.expect("commit");
        if first_token.is_none() {
            first_token = Some(token.id);
        }
        let mut tx = begin(&db.pool).await;
        let role = create_named_role(
            &mut tx,
            &ids,
            &format!("plan-role-{i}"),
            Origin::T1scout,
            None,
            perms(&[Permission::EntriesRead, Permission::StatusRead]),
        )
        .await;
        tx.commit().await.expect("commit");
        let mut tx = begin(&db.pool).await;
        assign_role(&mut tx, token.id, role.id, Origin::T1scout)
            .await
            .expect("assign");
        tx.commit().await.expect("commit");
    }
    let token_id = first_token.expect("seeded token");

    let plan = query_plan(&db.pool, token_id).await;
    assert_permissions_plan(&plan);
    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    let plan = query_plan(&db.pool, token_id).await;
    assert_permissions_plan(&plan);
    db.close().await;
}

#[tokio::test]
async fn template_copy_is_rows_not_a_reference() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let role = create_named_role(
        &mut tx,
        &ids,
        "watch-copy",
        Origin::T1scout,
        None,
        Template::Watch.permissions(),
    )
    .await;
    tx.commit().await.expect("commit");

    let stored: Vec<String> = sqlx::query_scalar(
        "SELECT permission FROM role_permissions WHERE role_id = ?1 ORDER BY permission",
    )
    .bind(role.id.as_bytes().to_vec())
    .fetch_all(&db.pool)
    .await
    .expect("permissions");
    assert_eq!(stored, ["entries:read", "status:read"]);

    let columns: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info('roles')")
        .fetch_all(&db.pool)
        .await
        .expect("roles columns");
    assert!(
        columns.iter().all(|name| !name.contains("template")),
        "{columns:?}"
    );

    let tables: Vec<String> =
        sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'table'")
            .fetch_all(&db.pool)
            .await
            .expect("tables");
    assert!(
        tables.iter().all(|name| !name.contains("template")),
        "{tables:?}"
    );
    db.close().await;
}

#[test]
fn origin_storage_round_trip() {
    assert_eq!(Origin::T1scout.as_str(), "t1scout");
    assert_eq!(Origin::from_stored("t1scout"), Some(Origin::T1scout));
    assert_eq!(Origin::Client.as_str(), "client");
    assert_eq!(Origin::from_stored("client"), Some(Origin::Client));
    assert_eq!(Origin::Migration.as_str(), "migration");
    assert_eq!(Origin::from_stored("migration"), Some(Origin::Migration));
    assert_eq!(Origin::from_stored("created in t1scout"), None);
    assert_eq!(Origin::from_stored("added during migration"), None);
    assert_eq!(Origin::from_stored(""), None);
}

#[tokio::test]
async fn empty_role_permissions() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let token = insert_phone(&mut tx, &ids).await;
    let mut tx = commit_begin(tx, &db.pool).await;
    let role = create_named_role(
        &mut tx,
        &ids,
        "empty",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    assign_role(&mut tx, token.id, role.id, Origin::T1scout)
        .await
        .expect("assign");
    tx.commit().await.expect("commit");

    let mut conn = db.pool.acquire().await.expect("acquire");
    let set = permissions_of_token(&mut conn, token.id)
        .await
        .expect("permissions");
    assert!(set.is_empty());
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn permissions_of_role_missing_is_none() {
    let db = test_db::open().await;
    let missing = ids().next_id();
    let mut conn = db.pool.acquire().await.expect("acquire");
    let set = permissions_of_role(&mut conn, missing)
        .await
        .expect("permissions");
    assert_eq!(set, None);
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn permissions_of_role_without_permissions_is_empty() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let role = create_named_role(
        &mut tx,
        &ids,
        "empty-role",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    tx.commit().await.expect("commit");

    let mut conn = db.pool.acquire().await.expect("acquire");
    let set = permissions_of_role(&mut conn, role.id)
        .await
        .expect("permissions")
        .expect("role exists");
    assert!(set.is_empty());
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn permissions_of_role_returns_only_that_roles_permissions() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let role = create_named_role(
        &mut tx,
        &ids,
        "reader-role",
        Origin::T1scout,
        None,
        perms(&[Permission::EntriesRead, Permission::StatusRead]),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    create_named_role(
        &mut tx,
        &ids,
        "other-role",
        Origin::T1scout,
        None,
        perms(&[Permission::TreatmentsCreate]),
    )
    .await;
    tx.commit().await.expect("commit");

    let mut conn = db.pool.acquire().await.expect("acquire");
    let set = permissions_of_role(&mut conn, role.id)
        .await
        .expect("permissions")
        .expect("role exists");
    assert_eq!(
        set,
        perms(&[Permission::EntriesRead, Permission::StatusRead])
    );
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn permissions_of_role_corrupt_permission_fails_closed() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let role = create_named_role(
        &mut tx,
        &ids,
        "role-corrupt",
        Origin::T1scout,
        None,
        perms(&[Permission::EntriesRead]),
    )
    .await;
    tx.commit().await.expect("commit");

    let mut conn = db.pool.acquire().await.expect("acquire");
    sqlx::query("PRAGMA ignore_check_constraints = ON")
        .execute(&mut *conn)
        .await
        .expect("ignore checks");
    sqlx::query("UPDATE role_permissions SET permission = 'entries:fly' WHERE role_id = ?1")
        .bind(role.id.as_bytes().to_vec())
        .execute(&mut *conn)
        .await
        .expect("corrupt permission");
    let err = permissions_of_role(&mut conn, role.id)
        .await
        .expect_err("fail closed");
    assert!(matches!(
        err,
        AccessModelError::Corrupt {
            column: "permission"
        }
    ));
    assert!(!err.to_string().contains("entries:fly"));
    drop(conn);
    db.close().await;
}

async fn role_query_plan(pool: &SqlitePool, role_id: CoreId) -> String {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "EXPLAIN QUERY PLAN {}",
        repo::PERMISSIONS_OF_ROLE_SQL
    )))
    .bind(role_id.as_bytes().to_vec())
    .fetch_all(pool)
    .await
    .expect("EXPLAIN QUERY PLAN");
    rows.iter()
        .map(|row| row.get::<String, _>("detail"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn assert_role_permissions_plan(plan: &str) {
    assert!(
        plan.lines()
            .any(|line| line.contains("SEARCH r USING ") && line.contains("(id=?)")),
        "{plan}"
    );
    assert!(
        plan.lines()
            .any(|line| line.contains("SEARCH rp USING ") && line.contains("(role_id=?)")),
        "{plan}"
    );
    assert!(
        plan.lines().all(|line| {
            !line.starts_with("SCAN r")
                && !line.starts_with("SCAN rp")
                && !line.starts_with("SCAN roles")
                && !line.starts_with("SCAN role_permissions")
        }),
        "{plan}"
    );
}

#[tokio::test]
async fn permissions_of_role_query_plan() {
    let db = test_db::open().await;
    let ids = ids();
    let mut first_role = None;
    for i in 0..40 {
        let mut tx = begin(&db.pool).await;
        let role = create_named_role(
            &mut tx,
            &ids,
            &format!("role-plan-{i}"),
            Origin::T1scout,
            None,
            perms(&[Permission::EntriesRead, Permission::StatusRead]),
        )
        .await;
        tx.commit().await.expect("commit");
        if first_role.is_none() {
            first_role = Some(role.id);
        }
    }
    let role_id = first_role.expect("seeded role");

    let plan = role_query_plan(&db.pool, role_id).await;
    assert_role_permissions_plan(&plan);
    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    let plan = role_query_plan(&db.pool, role_id).await;
    assert_role_permissions_plan(&plan);
    db.close().await;
}

async fn audit_count(pool: &SqlitePool) -> i64 {
    count(pool, "SELECT count(*) FROM audit_log").await
}

async fn last_audit(
    pool: &SqlitePool,
) -> (String, Option<String>, Option<Vec<u8>>, i64, Option<String>) {
    let row = sqlx::query(
        "SELECT action, subject, document_ids, count, target FROM audit_log ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(pool)
    .await
    .expect("audit row");
    (
        row.get("action"),
        row.get("subject"),
        row.get("document_ids"),
        row.get("count"),
        row.get("target"),
    )
}

#[tokio::test]
async fn create_role_inserts_one_audit_row() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let role = create_named_role(
        &mut tx,
        &ids,
        "audited-role",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    tx.commit().await.expect("commit");
    assert_eq!(audit_count(&db.pool).await, 1);
    let (action, subject, document_ids, n, target) = last_audit(&db.pool).await;
    assert_eq!(action, "create_role");
    assert_eq!(subject.as_deref(), Some("roles"));
    assert_eq!(document_ids.as_deref(), Some(role.id.as_bytes().as_slice()));
    assert_eq!(n, 1);
    assert_eq!(target, None);
    db.close().await;
}

#[tokio::test]
async fn set_role_permissions_inserts_one_audit_row() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let role = create_named_role(
        &mut tx,
        &ids,
        "perm-role",
        Origin::T1scout,
        None,
        perms(&[Permission::EntriesRead]),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    set_role_permissions(&mut tx, role.id, perms(&[Permission::TreatmentsRead]))
        .await
        .expect("set");
    tx.commit().await.expect("commit");
    assert_eq!(audit_count(&db.pool).await, 2);
    let (action, subject, document_ids, n, target) = last_audit(&db.pool).await;
    assert_eq!(action, "set_role_permissions");
    assert_eq!(subject.as_deref(), Some("roles"));
    assert_eq!(document_ids.as_deref(), Some(role.id.as_bytes().as_slice()));
    assert_eq!(n, 1);
    assert_eq!(target, None);
    db.close().await;
}

#[tokio::test]
async fn delete_role_inserts_one_audit_row() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let role = create_named_role(
        &mut tx,
        &ids,
        "gone-role",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    delete_role(&mut tx, role.id).await.expect("delete");
    tx.commit().await.expect("commit");
    assert_eq!(audit_count(&db.pool).await, 2);
    let (action, subject, document_ids, n, target) = last_audit(&db.pool).await;
    assert_eq!(action, "delete_role");
    assert_eq!(subject.as_deref(), Some("roles"));
    assert_eq!(document_ids.as_deref(), Some(role.id.as_bytes().as_slice()));
    assert_eq!(n, 1);
    assert_eq!(target, None);
    db.close().await;
}

#[tokio::test]
async fn insert_token_inserts_one_audit_row() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let token = insert_phone(&mut tx, &ids).await;
    tx.commit().await.expect("commit");
    assert_eq!(audit_count(&db.pool).await, 1);
    let (action, subject, document_ids, n, target) = last_audit(&db.pool).await;
    assert_eq!(action, "insert_token");
    assert_eq!(subject.as_deref(), Some("tokens"));
    assert_eq!(
        document_ids.as_deref(),
        Some(token.id.as_bytes().as_slice())
    );
    assert_eq!(n, 1);
    assert_eq!(target, None);
    db.close().await;
}

#[tokio::test]
async fn assign_role_inserts_one_audit_row() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    let token = insert_phone(&mut tx, &ids).await;
    let mut tx = commit_begin(tx, &db.pool).await;
    let role = create_named_role(
        &mut tx,
        &ids,
        "assign-audit",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    assign_role(&mut tx, token.id, role.id, Origin::T1scout)
        .await
        .expect("assign");
    tx.commit().await.expect("commit");
    assert_eq!(audit_count(&db.pool).await, 3);
    let (action, subject, document_ids, n, target) = last_audit(&db.pool).await;
    assert_eq!(action, "assign_role");
    assert_eq!(subject.as_deref(), Some("token_role_assignments"));
    assert_eq!(
        document_ids.as_deref(),
        Some(token.id.as_bytes().as_slice())
    );
    assert_eq!(n, 1);
    let role_hex = role.id.as_uuid().simple().to_string();
    assert_eq!(target.as_deref(), Some(role_hex.as_str()));
    db.close().await;
}

#[tokio::test]
async fn create_role_duplicate_name_inserts_no_audit_row() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    create_named_role(
        &mut tx,
        &ids,
        "dup-audit",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    let mut tx = commit_begin(tx, &db.pool).await;
    assert_eq!(audit_count(&db.pool).await, 1);
    let err = create_role(
        &mut tx,
        &ids,
        role_name("dup-audit"),
        Origin::T1scout,
        None,
        None,
        PermissionSet::empty(),
    )
    .await
    .expect_err("duplicate");
    assert!(matches!(err, AccessModelError::DuplicateRoleName));
    tx.commit().await.expect("commit");
    assert_eq!(audit_count(&db.pool).await, 1);
    db.close().await;
}

#[tokio::test]
async fn set_role_permissions_missing_role_inserts_no_audit_row() {
    let db = test_db::open().await;
    let missing = ids().next_id();
    let mut tx = begin(&db.pool).await;
    let err = set_role_permissions(&mut tx, missing, PermissionSet::empty())
        .await
        .expect_err("missing role");
    assert!(matches!(err, AccessModelError::RoleNotFound));
    tx.commit().await.expect("commit");
    assert_eq!(audit_count(&db.pool).await, 0);
    db.close().await;
}

#[tokio::test]
async fn role_write_rollback_leaves_no_audit_row() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    create_named_role(
        &mut tx,
        &ids,
        "rolled-back",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    tx.rollback().await.expect("rollback");
    assert_eq!(audit_count(&db.pool).await, 0);
    assert_eq!(count(&db.pool, "SELECT count(*) FROM roles").await, 0);
    db.close().await;
}

#[tokio::test]
async fn two_explicit_audit_entries_fail_commit_and_roll_back() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    create_named_role(
        &mut tx,
        &ids,
        "first-audit",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    create_named_role(
        &mut tx,
        &ids,
        "second-audit",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    let err = tx.commit().await.expect_err("two explicit entries");
    assert!(matches!(err, CommitError::Audit(AuditError::Invalid)));
    assert_eq!(count(&db.pool, "SELECT count(*) FROM roles").await, 0);
    assert_eq!(count(&db.pool, "SELECT count(*) FROM tokens").await, 0);
    assert_eq!(audit_count(&db.pool).await, 0);
    db.close().await;
}

#[tokio::test]
async fn explicit_audit_entry_plus_change_event_fails_commit_and_rolls_back() {
    let db = test_db::open().await;
    let ids = ids();
    let mut tx = begin(&db.pool).await;
    create_named_role(
        &mut tx,
        &ids,
        "mixed-audit",
        Origin::T1scout,
        None,
        PermissionSet::empty(),
    )
    .await;
    tx.record(ChangeEvent {
        collection: Collection::Entries,
        op: Op::Create,
        id: ids.next_id(),
        srv_modified: Some(now()),
    });
    let err = tx.commit().await.expect_err("explicit entry plus event");
    assert!(matches!(err, CommitError::Audit(AuditError::Invalid)));
    assert_eq!(count(&db.pool, "SELECT count(*) FROM roles").await, 0);
    assert_eq!(audit_count(&db.pool).await, 0);
    db.close().await;
}
