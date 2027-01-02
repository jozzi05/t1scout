//! Storage tests for access tokens (#146) and the composite audit entries they need.

use sqlx::{Row, SqlitePool};

use super::*;
use crate::audit::{AuditError, test_audit_context};
use crate::change_feed::{ChangeEvent, ChangeFeed, Collection, Op};
use crate::db::{self, CommitError, WriteTx};
use crate::id::IdSource;
use crate::test_db;

const T: i64 = 1_768_464_000_000;

fn ids() -> IdSource {
    IdSource::sequence(T as u64, 1)
}

fn tags(n: u8) -> TokenSecretTags {
    TokenSecretTags {
        secret: [n; TAG_LEN],
        sha1: [n.wrapping_add(100); TAG_LEN],
    }
}

fn role_names(names: &[&str]) -> Vec<RoleName> {
    names
        .iter()
        .map(|n| RoleName::new((*n).to_owned()).expect("role name"))
        .collect()
}

async fn begin(pool: &SqlitePool) -> WriteTx {
    WriteTx::begin_for_tests(pool, ChangeFeed::new())
        .await
        .expect("begin")
}

async fn count(pool: &SqlitePool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(pool)
        .await
        .expect("count")
}

async fn role(pool: &SqlitePool, ids: &IdSource, name: &str, permissions: &[Permission]) -> Role {
    let mut tx = begin(pool).await;
    let set = permissions
        .iter()
        .copied()
        .fold(PermissionSet::empty(), PermissionSet::with);
    let role = create_role(
        &mut tx,
        ids,
        RoleName::new(name.to_owned()).expect("name"),
        Origin::T1scout,
        None,
        None,
        set,
    )
    .await
    .expect("role");
    tx.commit().await.expect("commit");
    role
}

async fn token(pool: &SqlitePool, ids: &IdSource, name: &str, n: u8, roles: &[&str]) -> Token {
    let mut tx = begin(pool).await;
    let token = create_token(
        &mut tx,
        ids,
        TokenName::new(name.to_owned()).expect("name"),
        None,
        &tags(n),
        &role_names(roles),
    )
    .await
    .expect("create_token");
    tx.commit().await.expect("commit");
    token
}

/// A one-connection pool on the test database, so `changes()` after a commit reports the audit INSERT.
async fn single_connection_pool(pool: &SqlitePool) -> SqlitePool {
    let path: String =
        sqlx::query_scalar("SELECT file FROM pragma_database_list WHERE name = 'main'")
            .fetch_one(pool)
            .await
            .expect("database path");
    db::sqlite_pool_options()
        .max_connections(1)
        .connect_with(db::sqlite_connect_options(std::path::Path::new(&path)))
        .await
        .expect("second pool")
}

#[tokio::test]
async fn create_token_writes_token_secret_and_ordered_assignments() {
    let db = test_db::open().await;
    let ids = ids();
    let b = role(&db.pool, &ids, "b", &[]).await;
    let a = role(&db.pool, &ids, "a", &[]).await;
    let token = token(&db.pool, &ids, "phone", 1, &["b", "a"]).await;

    assert_eq!(
        get_token(&mut db.pool.acquire().await.expect("conn"), token.id)
            .await
            .expect("get"),
        Some(token.clone())
    );
    let (secret, sha1): (Vec<u8>, Vec<u8>) =
        sqlx::query_as("SELECT secret_tag, sha1_tag FROM token_secrets WHERE token_id = ?1")
            .bind(token.id.as_bytes().as_slice())
            .fetch_one(&db.pool)
            .await
            .expect("secret row");
    assert_eq!((secret, sha1), (vec![1; TAG_LEN], vec![101; TAG_LEN]));
    let rows: Vec<(CoreId, String, i64)> = sqlx::query_as(
        "SELECT role_id, origin, position FROM token_role_assignments WHERE token_id = ?1 ORDER BY position",
    )
    .bind(token.id.as_bytes().as_slice())
    .fetch_all(&db.pool)
    .await
    .expect("assignments");
    assert_eq!(
        rows,
        [
            (b.id, "t1scout".to_owned(), 0),
            (a.id, "t1scout".to_owned(), 1)
        ]
    );
    db.close().await;
}

#[tokio::test]
async fn create_token_audits_token_and_each_role_with_one_insert() {
    let db = test_db::open().await;
    let ids = ids();
    let b = role(&db.pool, &ids, "b", &[]).await;
    let a = role(&db.pool, &ids, "a", &[]).await;
    let single = single_connection_pool(&db.pool).await;
    let mut tx = begin(&single).await;
    let at = tx.at();
    let token = create_token(
        &mut tx,
        &ids,
        TokenName::new("phone".to_owned()).expect("name"),
        None,
        &tags(1),
        &role_names(&["b", "a"]),
    )
    .await
    .expect("create_token");
    tx.commit().await.expect("commit");
    let changed: i64 = sqlx::query_scalar("SELECT changes()")
        .fetch_one(&single)
        .await
        .expect("changes");
    assert_eq!(changed, 3, "the three audit rows come from one INSERT");
    single.close().await;

    let rows = sqlx::query(
        "SELECT at, actor_kind, actor_id, client_ip, action, subject, document_ids, count, target
         FROM audit_log WHERE action IN ('insert_token', 'assign_role') ORDER BY id",
    )
    .fetch_all(&db.pool)
    .await
    .expect("audit");
    let hex = |id: CoreId| id.as_uuid().simple().to_string();
    let expected = [
        ("insert_token", "tokens", None),
        ("assign_role", "token_role_assignments", Some(hex(b.id))),
        ("assign_role", "token_role_assignments", Some(hex(a.id))),
    ];
    assert_eq!(rows.len(), expected.len());
    for (row, (action, subject, target)) in rows.iter().zip(expected) {
        assert_eq!(row.get::<i64, _>("at"), at.get());
        assert_eq!(row.get::<String, _>("actor_kind"), "system");
        assert_eq!(row.get::<Option<Vec<u8>>, _>("actor_id"), None);
        assert_eq!(row.get::<Option<String>, _>("client_ip"), None);
        assert_eq!(row.get::<String, _>("action"), action);
        assert_eq!(row.get::<String, _>("subject"), subject);
        assert_eq!(
            row.get::<Vec<u8>, _>("document_ids"),
            token.id.as_bytes().to_vec()
        );
        assert_eq!(row.get::<i64, _>("count"), 1);
        assert_eq!(row.get::<Option<String>, _>("target"), target);
    }
    db.close().await;
}

#[tokio::test]
async fn create_token_refuses_bad_role_lists_before_writing() {
    let db = test_db::open().await;
    let ids = ids();
    role(&db.pool, &ids, "reader", &[]).await;
    let audit_before = count(&db.pool, "SELECT count(*) FROM audit_log").await;
    let cases: [(&[&str], &str); 3] = [
        (&[], "a token needs at least one role"),
        (
            &["reader", "reader"],
            "role 'reader' is given more than once",
        ),
        (&["nope", "reader", "gone"], "roles not found: nope, gone"),
    ];
    for (roles, message) in cases {
        let mut tx = begin(&db.pool).await;
        let err = create_token(
            &mut tx,
            &ids,
            TokenName::new("phone".to_owned()).expect("name"),
            None,
            &tags(1),
            &role_names(roles),
        )
        .await
        .expect_err("refused");
        assert_eq!(err.to_string(), message);
        tx.commit().await.expect("commit");
    }
    assert_eq!(count(&db.pool, "SELECT count(*) FROM tokens").await, 0);
    assert_eq!(
        count(&db.pool, "SELECT count(*) FROM token_secrets").await,
        0
    );
    assert_eq!(
        count(&db.pool, "SELECT count(*) FROM audit_log").await,
        audit_before
    );
    db.close().await;
}

#[tokio::test]
async fn find_token_by_either_tag_returns_the_union_of_its_roles() {
    let db = test_db::open().await;
    let ids = ids();
    role(&db.pool, &ids, "read", &[Permission::EntriesRead]).await;
    role(
        &db.pool,
        &ids,
        "write",
        &[Permission::EntriesCreate, Permission::EntriesRead],
    )
    .await;
    let other = token(&db.pool, &ids, "other", 2, &["read"]).await;
    let phone = token(&db.pool, &ids, "phone", 1, &["read", "write"]).await;
    let expected = Some(TokenGrant {
        id: phone.id,
        permissions: PermissionSet::empty()
            .with(Permission::EntriesRead)
            .with(Permission::EntriesCreate),
    });
    let mut conn = db.pool.acquire().await.expect("conn");
    let tags = tags(1);
    assert_eq!(
        find_token_by_tag(&mut conn, TokenTagForm::Secret, &tags.secret)
            .await
            .expect("find"),
        expected
    );
    assert_eq!(
        find_token_by_tag(&mut conn, TokenTagForm::Sha1, &tags.sha1)
            .await
            .expect("find"),
        expected
    );
    // A secret tag is never looked up as a SHA-1 tag.
    assert_eq!(
        find_token_by_tag(&mut conn, TokenTagForm::Sha1, &tags.secret)
            .await
            .expect("find"),
        None
    );
    assert_eq!(
        find_token_by_tag(&mut conn, TokenTagForm::Secret, &[9; TAG_LEN])
            .await
            .expect("find"),
        None
    );
    assert_eq!(
        find_token_by_tag(&mut conn, TokenTagForm::Secret, &[2; TAG_LEN])
            .await
            .expect("find")
            .map(|g| g.id),
        Some(other.id)
    );
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn token_whose_roles_were_deleted_has_no_permissions() {
    let db = test_db::open().await;
    let ids = ids();
    let read = role(&db.pool, &ids, "read", &[Permission::EntriesRead]).await;
    let phone = token(&db.pool, &ids, "phone", 1, &["read"]).await;
    let mut tx = begin(&db.pool).await;
    delete_role(&mut tx, read.id).await.expect("delete");
    tx.commit().await.expect("commit");
    let mut conn = db.pool.acquire().await.expect("conn");
    let found = find_token_by_tag(&mut conn, TokenTagForm::Secret, &[1; TAG_LEN])
        .await
        .expect("find");
    assert_eq!(
        found,
        Some(TokenGrant {
            id: phone.id,
            permissions: PermissionSet::empty()
        })
    );
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn revoke_deletes_the_token_cascades_and_audits_once() {
    let db = test_db::open().await;
    let ids = ids();
    role(&db.pool, &ids, "read", &[]).await;
    let phone = token(&db.pool, &ids, "phone", 1, &["read"]).await;
    let mut tx = begin(&db.pool).await;
    let created = create_role(
        &mut tx,
        &ids,
        RoleName::new("client-made".to_owned()).expect("name"),
        Origin::Client,
        Some(phone.id),
        None,
        PermissionSet::empty(),
    )
    .await
    .expect("client role");
    tx.commit().await.expect("commit");

    let mut tx = begin(&db.pool).await;
    revoke_token(&mut tx, phone.id).await.expect("revoke");
    tx.commit().await.expect("commit");

    assert_eq!(count(&db.pool, "SELECT count(*) FROM tokens").await, 0);
    assert_eq!(
        count(&db.pool, "SELECT count(*) FROM token_secrets").await,
        0
    );
    assert_eq!(
        count(&db.pool, "SELECT count(*) FROM token_role_assignments").await,
        0
    );
    let mut conn = db.pool.acquire().await.expect("conn");
    let kept = get_role(&mut conn, created.id)
        .await
        .expect("get")
        .expect("role kept");
    assert_eq!(kept.created_by_token_id, None);
    assert_eq!(
        find_token_by_tag(&mut conn, TokenTagForm::Secret, &[1; TAG_LEN])
            .await
            .expect("find"),
        None
    );
    drop(conn);
    let row = sqlx::query(
        "SELECT actor_kind, subject, document_ids, count, target FROM audit_log
         WHERE action = 'revoke_token'",
    )
    .fetch_all(&db.pool)
    .await
    .expect("audit");
    assert_eq!(row.len(), 1);
    assert_eq!(row[0].get::<String, _>("actor_kind"), "system");
    assert_eq!(row[0].get::<String, _>("subject"), "tokens");
    assert_eq!(
        row[0].get::<Vec<u8>, _>("document_ids"),
        phone.id.as_bytes().to_vec()
    );
    assert_eq!(row[0].get::<i64, _>("count"), 1);
    assert_eq!(row[0].get::<Option<String>, _>("target"), None);
    db.close().await;
}

#[tokio::test]
async fn revoke_unknown_token_is_not_found_and_not_audited() {
    let db = test_db::open().await;
    let mut tx = begin(&db.pool).await;
    let err = revoke_token(&mut tx, ids().next_id())
        .await
        .expect_err("unknown");
    assert!(matches!(err, AccessModelError::TokenNotFound));
    tx.commit().await.expect("commit");
    assert_eq!(count(&db.pool, "SELECT count(*) FROM audit_log").await, 0);
    db.close().await;
}

#[tokio::test]
async fn list_tokens_orders_tokens_and_roles_and_flags_missing_secrets() {
    let db = test_db::open().await;
    let ids = ids();
    role(&db.pool, &ids, "b", &[]).await;
    role(&db.pool, &ids, "a", &[]).await;
    let first = token(&db.pool, &ids, "first", 1, &["b", "a"]).await;
    let mut tx = begin(&db.pool).await;
    let imported = insert_token(
        &mut tx,
        &ids,
        TokenName::new("imported".to_owned()).expect("name"),
        None,
    )
    .await
    .expect("insert");
    tx.commit().await.expect("commit");
    let mut conn = db.pool.acquire().await.expect("conn");
    let list = list_tokens(&mut conn).await.expect("list");
    drop(conn);
    assert_eq!(
        list,
        [
            TokenSummary {
                id: first.id,
                name: first.name,
                roles: role_names(&["b", "a"]),
                created_at: first.created_at,
                has_secret: true,
            },
            TokenSummary {
                id: imported.id,
                name: imported.name,
                roles: Vec::new(),
                created_at: imported.created_at,
                has_secret: false,
            },
        ]
    );
    db.close().await;
}

async fn lookup_plan(pool: &SqlitePool, sql: &str) -> String {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {sql}")))
        .bind([7_u8; TAG_LEN].as_slice())
        .fetch_all(pool)
        .await
        .expect("EXPLAIN QUERY PLAN");
    rows.iter()
        .map(|row| row.get::<String, _>("detail"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn assert_lookup_plan(plan: &str, column: &str) {
    assert!(
        plan.lines()
            .any(|line| line.starts_with("SEARCH s USING ")
                && line.contains(&format!("({column}=?)"))),
        "{plan}"
    );
    assert!(
        plan.lines().all(|line| !line.starts_with("SCAN ")),
        "{plan}"
    );
}

#[tokio::test]
async fn token_lookups_search_the_unique_tag_indexes() {
    let db = test_db::open().await;
    let ids = ids();
    role(
        &db.pool,
        &ids,
        "read",
        &[Permission::EntriesRead, Permission::StatusRead],
    )
    .await;
    for n in 0..40 {
        token(&db.pool, &ids, &format!("plan-{n}"), n, &["read"]).await;
    }
    for analyzed in [false, true] {
        if analyzed {
            sqlx::query("ANALYZE")
                .execute(&db.pool)
                .await
                .expect("ANALYZE");
        }
        assert_lookup_plan(
            &lookup_plan(&db.pool, token::FIND_BY_SECRET_TAG_SQL).await,
            "secret_tag",
        );
        assert_lookup_plan(
            &lookup_plan(&db.pool, token::FIND_BY_SHA1_TAG_SQL).await,
            "sha1_tag",
        );
    }
    db.close().await;
}

#[tokio::test]
async fn token_secrets_schema_refuses_short_tags_and_orphans() {
    let db = test_db::open().await;
    let ids = ids();
    role(&db.pool, &ids, "read", &[]).await;
    let phone = token(&db.pool, &ids, "phone", 1, &["read"]).await;
    let cases: [(Vec<u8>, Vec<u8>, &str); 3] = [
        (
            ids.next_id().as_bytes().to_vec(),
            vec![3; TAG_LEN],
            "FOREIGN KEY constraint failed",
        ),
        (
            phone.id.as_bytes().to_vec(),
            vec![3; TAG_LEN - 1],
            "CHECK constraint failed",
        ),
        (
            phone.id.as_bytes()[..15].to_vec(),
            vec![3; TAG_LEN],
            "CHECK constraint failed",
        ),
    ];
    for (token_id, tag, expected) in cases {
        let err = sqlx::query(
            "INSERT INTO token_secrets (token_id, secret_tag, sha1_tag) VALUES (?1, ?2, ?2)",
        )
        .bind(token_id)
        .bind(tag)
        .execute(&db.pool)
        .await
        .expect_err("refused");
        let message = err
            .as_database_error()
            .expect("database error")
            .message()
            .to_owned();
        assert!(message.contains(expected), "{message}");
    }
    db.close().await;
}

fn entry() -> crate::audit::AuditEntry {
    crate::audit::AuditEntry {
        action: crate::audit::AuditAction::InsertToken,
        subject: Some(crate::audit::AuditSubject::Tokens),
        document_ids: Vec::new(),
        count: 1,
        target: None,
    }
}

#[tokio::test]
async fn composite_audit_entries_are_refused_when_misused() {
    let db = test_db::open().await;
    let cases: [fn(&mut WriteTx); 5] = [
        |tx| tx.set_audit_entries(Vec::new()),
        |tx| {
            tx.set_audit_entry(entry());
            tx.set_audit_entries(vec![entry()]);
        },
        |tx| {
            tx.set_audit_entries(vec![entry()]);
            tx.set_audit_entry(entry());
        },
        |tx| {
            tx.set_audit_entries(vec![entry(), entry()]);
            tx.record(ChangeEvent {
                collection: Collection::Entries,
                op: Op::Create,
                id: ids().next_id(),
                srv_modified: None,
            });
        },
        |tx| {
            tx.set_audit_entries(vec![entry()]);
            tx.set_audit_action(crate::audit::AuditAction::Delete);
        },
    ];
    for misuse in cases {
        let mut tx = WriteTx::begin(
            &db.pool,
            ChangeFeed::new(),
            test_audit_context(),
            crate::audit::TEST_AUDIT_AT,
        )
        .await
        .expect("begin");
        misuse(&mut tx);
        let err = tx.commit().await.expect_err("refused");
        assert!(matches!(err, CommitError::Audit(AuditError::Invalid)));
    }
    assert_eq!(count(&db.pool, "SELECT count(*) FROM audit_log").await, 0);
    db.close().await;
}
