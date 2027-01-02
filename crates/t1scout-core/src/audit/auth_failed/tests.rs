use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use sqlx::{Connection, Row, SqliteConnection};

use super::*;
use crate::audit::TEST_AUDIT_AT;
use crate::db;
use crate::test_db;

const T: i64 = 1_768_464_000_000;
const AT: EpochMillis = TEST_AUDIT_AT;

fn group(ip: Option<IpAddr>, kind: AuthFailureKind, count: u32) -> AuthFailureGroup {
    AuthFailureGroup {
        client_ip: ip,
        kind,
        count,
        first_at: EpochMillis::new(T),
        last_at: EpochMillis::new(T + 60_000),
    }
}

fn v4() -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7))
}

async fn audit_count(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM audit_log")
        .fetch_one(pool)
        .await
        .expect("audit count")
}

/// Every column of every row, in insert order, rendered by SQLite's `quote()`.
async fn rows(pool: &SqlitePool) -> Vec<Vec<String>> {
    sqlx::query(
        "SELECT quote(at), quote(actor_kind), quote(actor_id), quote(client_ip), quote(action), quote(subject),
                quote(document_ids), quote(count), quote(target), quote(first_at), quote(last_at)
         FROM audit_log ORDER BY id",
    )
    .fetch_all(pool)
    .await
    .expect("rows")
    .iter()
    .map(|row| (0..11).map(|i| row.get::<String, _>(i)).collect())
    .collect()
}

fn expected(ip: &str, count: &str, target: &str, first_at: i64, last_at: i64) -> Vec<String> {
    [
        AT.get().to_string(),
        "'anonymous'".to_owned(),
        "NULL".to_owned(),
        ip.to_owned(),
        "'auth_failed'".to_owned(),
        "NULL".to_owned(),
        "NULL".to_owned(),
        count.to_owned(),
        target.to_owned(),
        first_at.to_string(),
        last_at.to_string(),
    ]
    .to_vec()
}

#[tokio::test]
async fn one_row_per_group_with_exact_columns() {
    let db = test_db::open().await;
    let v6 = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 1, 2, 0, 0, 0, 0));
    let groups = [
        group(Some(v4()), AuthFailureKind::ApiSecret, 5),
        group(Some(v6), AuthFailureKind::Token, 2),
        group(None, AuthFailureKind::Denied, 9),
    ];
    insert_auth_failures(&db.pool, AT, &groups)
        .await
        .expect("insert");
    assert_eq!(
        rows(&db.pool).await,
        [
            expected("'203.0.113.7'", "5", "'api_secret'", T, T + 60_000),
            expected("'2001:db8:1:2::'", "2", "'token'", T, T + 60_000),
            expected("NULL", "9", "'denied'", T, T + 60_000),
        ]
    );
    db.close().await;
}

#[tokio::test]
async fn a_group_with_equal_or_ordered_times_is_accepted() {
    let db = test_db::open().await;
    let same = AuthFailureGroup {
        first_at: EpochMillis::new(T),
        last_at: EpochMillis::new(T),
        ..group(Some(v4()), AuthFailureKind::Token, 1)
    };
    // What the recorder produces when the clock steps back between two attempts.
    let stepped_back = AuthFailureGroup {
        first_at: EpochMillis::new(500),
        last_at: EpochMillis::new(1000),
        ..group(Some(v4()), AuthFailureKind::ApiSecret, 2)
    };
    insert_auth_failures(&db.pool, AT, &[same, stepped_back])
        .await
        .expect("insert");
    assert_eq!(
        rows(&db.pool).await,
        [
            expected("'203.0.113.7'", "1", "'token'", T, T),
            expected("'203.0.113.7'", "2", "'api_secret'", 500, 1000),
        ]
    );
    db.close().await;
}

#[tokio::test]
async fn empty_batch_opens_no_transaction() {
    let db = test_db::open().await;
    let path: String =
        sqlx::query_scalar("SELECT file FROM pragma_database_list WHERE name = 'main'")
            .fetch_one(&db.pool)
            .await
            .expect("database path");
    let mut writer = SqliteConnection::connect_with(&db::sqlite_connect_options(path.as_ref()))
        .await
        .expect("second connection");
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut writer)
        .await
        .expect("hold the write lock");

    // A transaction would wait for the write lock (busy timeout 5 s).
    tokio::time::timeout(
        Duration::from_secs(1),
        insert_auth_failures(&db.pool, AT, &[]),
    )
    .await
    .expect("returns without waiting for the write lock")
    .expect("ok");

    sqlx::query("ROLLBACK")
        .execute(&mut writer)
        .await
        .expect("release");
    writer.close().await.expect("close");
    assert_eq!(audit_count(&db.pool).await, 0);
    db.close().await;
}

#[tokio::test]
async fn invalid_group_rejects_the_whole_batch_before_sql() {
    let db = test_db::open().await;
    let reversed = AuthFailureGroup {
        first_at: EpochMillis::new(T + 1),
        last_at: EpochMillis::new(T),
        ..group(Some(v4()), AuthFailureKind::Token, 1)
    };
    let batch = [group(Some(v4()), AuthFailureKind::ApiSecret, 1), reversed];
    let err = insert_auth_failures(&db.pool, AT, &batch)
        .await
        .expect_err("invalid");
    assert!(matches!(err, AuditError::Invalid), "{err:?}");
    assert_eq!(audit_count(&db.pool).await, 0);
    db.close().await;
}

/// `None` is SQL NULL.
async fn raw_insert(
    pool: &SqlitePool,
    action: &str,
    count: i64,
    first_at: Option<i64>,
    last_at: Option<i64>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO audit_log (at, actor_kind, action, count, target, first_at, last_at)
         VALUES (?1, 'anonymous', ?2, ?3, 'token', ?4, ?5)",
    )
    .bind(T)
    .bind(action)
    .bind(count)
    .bind(first_at)
    .bind(last_at)
    .execute(pool)
    .await
    .map(|_| ())
}

async fn assert_check_rejects(
    pool: &SqlitePool,
    action: &str,
    count: i64,
    first_at: Option<i64>,
    last_at: Option<i64>,
) {
    let err = raw_insert(pool, action, count, first_at, last_at)
        .await
        .expect_err("CHECK should reject");
    assert!(
        err.to_string().contains("CHECK constraint failed"),
        "{action} {count} {first_at:?} {last_at:?}: {err}"
    );
}

#[tokio::test]
async fn auth_failed_rust_rejects_what_check_rejects() {
    const MAX: i64 = 253_402_300_799_999;
    let db = test_db::open().await;
    let pool = &db.pool;

    // The pair is present exactly on `auth_failed`. `AuthFailureGroup` always carries both times, so a
    // missing half cannot be built in Rust; only the CHECK side exists for these.
    assert_check_rejects(pool, "auth_failed", 1, Some(T), None).await;
    assert_check_rejects(pool, "auth_failed", 1, None, Some(T)).await;
    assert_check_rejects(pool, "auth_failed", 1, None, None).await;
    assert_check_rejects(pool, "write", 1, Some(T), None).await;
    assert_check_rejects(pool, "write", 1, None, Some(T)).await;
    assert_check_rejects(pool, "write", 1, Some(T), Some(T)).await;

    // What the types can express: the CHECK and `validate_group` reject the same values.
    let ok = group(None, AuthFailureKind::Token, 1);
    validate_group(AT, &ok).expect("valid");
    let cases = [
        (1, T + 1, T),
        (1, -1, T),
        (1, T, MAX + 1),
        (1, MAX + 1, MAX + 1),
        (0, T, T),
    ];
    for (count, first_at, last_at) in cases {
        assert_check_rejects(pool, "auth_failed", count, Some(first_at), Some(last_at)).await;
        let invalid = AuthFailureGroup {
            count: u32::try_from(count).expect("count"),
            first_at: EpochMillis::new(first_at),
            last_at: EpochMillis::new(last_at),
            ..ok
        };
        assert!(
            matches!(validate_group(AT, &invalid), Err(AuditError::Invalid)),
            "{invalid:?}"
        );
    }
    for at in [-1, MAX + 1] {
        assert!(matches!(
            validate_group(EpochMillis::new(at), &ok),
            Err(AuditError::Invalid)
        ));
    }

    // The bounds themselves are accepted by both sides.
    raw_insert(pool, "auth_failed", 1, Some(0), Some(MAX))
        .await
        .expect("bounds");
    let bounds = AuthFailureGroup {
        first_at: EpochMillis::new(0),
        last_at: EpochMillis::new(MAX),
        ..ok
    };
    validate_group(EpochMillis::new(MAX), &bounds).expect("bounds");
    assert_eq!(audit_count(pool).await, 1);
    db.close().await;
}
