//! Integration tests for stored legacy flags: real SQLite in a temp dir.
#![allow(
    clippy::expect_used,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

use std::path::Path;

use sqlx::Connection;
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};

use t1scout::AppState;
use t1scout::config::DATABASE_FILE_NAME;
use t1scout::legacy::{Flag, Group, Switch};
use t1scout::store::Store;
use t1scout_core::audit::{Actor, AuditContext, test_audit_context};
use t1scout_core::id::CoreId;
use t1scout_core::time::EpochMillis;

use crate::common::TestEnv;

mod common;

const AT: EpochMillis = EpochMillis::new(1_768_464_000_000);

fn db_path(env: &TestEnv) -> std::path::PathBuf {
    env.dir.path().join(DATABASE_FILE_NAME)
}

async fn raw_connection(path: &Path) -> SqliteConnection {
    let options = SqliteConnectOptions::new().filename(path);
    SqliteConnection::connect_with(&options)
        .await
        .expect("direct sqlite connection should open")
}

async fn row_count(path: &Path) -> i64 {
    let mut conn = raw_connection(path).await;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ns_legacy_flags")
        .fetch_one(&mut conn)
        .await
        .expect("count should succeed");
    conn.close().await.expect("connection should close");
    count
}

fn actor() -> AuditContext {
    test_audit_context()
}

#[tokio::test]
async fn fresh_database_has_empty_table_and_default_state() {
    let env = TestEnv::new().await;
    assert_eq!(row_count(&db_path(&env)).await, 0);
    let flags = env.state();
    let flags = flags.legacy_flags();
    for switch in Switch::all() {
        assert_eq!(flags.is_enabled(switch), switch.default());
    }
    for flag in Flag::ALL {
        assert!(!flags.is_served(flag));
    }
}

#[tokio::test]
async fn set_writes_one_row_and_survives_restart() {
    let env = TestEnv::new().await;
    let change = env
        .state()
        .legacy_flags()
        .set(Switch::Flag(Flag::V1EntriesRead), true, actor(), AT)
        .await
        .expect("set should succeed");
    assert!(!change.old);
    assert!(change.new);

    let path = db_path(&env);
    let mut conn = raw_connection(&path).await;
    let row: (String, i64, i64, String) =
        sqlx::query_as("SELECT id, enabled, changed_at, changed_by FROM ns_legacy_flags")
            .fetch_one(&mut conn)
            .await
            .expect("one row should exist");
    conn.close().await.expect("connection should close");
    assert_eq!(row.0, "v1.entries.read");
    assert_eq!(row.1, 1);
    assert_eq!(row.2, AT.get());
    assert_eq!(row.3, "system");

    env.store.close().await;
    let store = Store::open(&path).await.expect("store should reopen");
    let state = AppState::load(store.clone())
        .await
        .expect("legacy flags should load");
    assert!(
        state
            .legacy_flags()
            .is_enabled(Switch::Flag(Flag::V1EntriesRead))
    );
    store.close().await;
}

#[tokio::test]
async fn group_toggle_does_not_touch_endpoint_rows() {
    let env = TestEnv::new().await;
    let flags = env.state();
    let flags = flags.legacy_flags();
    flags
        .set(Switch::Flag(Flag::V1EntriesRead), true, actor(), AT)
        .await
        .expect("flag set should succeed");
    flags
        .set(Switch::Group(Group::V1), true, actor(), AT)
        .await
        .expect("group on should succeed");
    flags
        .set(Switch::Group(Group::V1), false, actor(), AT)
        .await
        .expect("group off should succeed");

    let path = db_path(&env);
    let mut conn = raw_connection(&path).await;
    let enabled: i64 =
        sqlx::query_scalar("SELECT enabled FROM ns_legacy_flags WHERE id = 'v1.entries.read'")
            .fetch_one(&mut conn)
            .await
            .expect("endpoint row should remain");
    conn.close().await.expect("connection should close");
    assert_eq!(enabled, 1);
    assert!(flags.is_enabled(Switch::Flag(Flag::V1EntriesRead)));
    assert!(!flags.is_served(Flag::V1EntriesRead));
}

#[tokio::test]
async fn restore_after_group_toggle_survives_restart() {
    let env = TestEnv::new().await;
    let flags = env.state();
    let flags = flags.legacy_flags();
    flags
        .set(Switch::Flag(Flag::V1EntriesRead), true, actor(), AT)
        .await
        .expect("flag set should succeed");
    flags
        .set(Switch::Group(Group::V1), true, actor(), AT)
        .await
        .expect("group on should succeed");
    flags
        .set(Switch::Group(Group::V1), false, actor(), AT)
        .await
        .expect("group off should succeed");
    flags
        .set(Switch::Group(Group::V1), true, actor(), AT)
        .await
        .expect("group restore should succeed");
    assert!(flags.is_served(Flag::V1EntriesRead));

    let path = db_path(&env);
    env.store.close().await;
    let store = Store::open(&path).await.expect("store should reopen");
    let state = AppState::load(store.clone())
        .await
        .expect("legacy flags should load");
    assert!(state.legacy_flags().is_served(Flag::V1EntriesRead));
    store.close().await;
}

#[tokio::test]
async fn setting_the_current_value_writes_nothing() {
    let env = TestEnv::new().await;
    let change = env
        .state()
        .legacy_flags()
        .set(Switch::Flag(Flag::V1EntriesRead), false, actor(), AT)
        .await
        .expect("no-op set should succeed");
    assert_eq!(change.old, change.new);
    assert_eq!(row_count(&db_path(&env)).await, 0);
}

#[tokio::test]
async fn legacy_flag_change_inserts_one_audit_row() {
    let env = TestEnv::new().await;
    env.state()
        .legacy_flags()
        .set(Switch::Flag(Flag::V1EntriesRead), true, actor(), AT)
        .await
        .expect("set should succeed");
    let path = db_path(&env);
    let mut conn = raw_connection(&path).await;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit_log")
        .fetch_one(&mut conn)
        .await
        .expect("audit count");
    assert_eq!(count, 1);
    let row: (String, Option<String>, i64, Option<String>) =
        sqlx::query_as("SELECT action, subject, count, target FROM audit_log")
            .fetch_one(&mut conn)
            .await
            .expect("audit row");
    conn.close().await.expect("connection should close");
    assert_eq!(row.0, "legacy_flag");
    assert_eq!(row.1.as_deref(), Some("legacy_flags"));
    assert_eq!(row.2, 1);
    assert_eq!(row.3.as_deref(), Some("v1.entries.read"));
}

#[tokio::test]
async fn legacy_flag_noop_inserts_no_audit_row() {
    let env = TestEnv::new().await;
    env.state()
        .legacy_flags()
        .set(Switch::Flag(Flag::V1EntriesRead), false, actor(), AT)
        .await
        .expect("no-op set should succeed");
    let path = db_path(&env);
    let mut conn = raw_connection(&path).await;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit_log")
        .fetch_one(&mut conn)
        .await
        .expect("audit count");
    conn.close().await.expect("connection should close");
    assert_eq!(count, 0);
}

#[tokio::test]
async fn legacy_flag_changed_by_is_actor_kind_or_token_hex() {
    let env = TestEnv::new().await;
    env.state()
        .legacy_flags()
        .set(Switch::Flag(Flag::V1EntriesRead), true, actor(), AT)
        .await
        .expect("system set");
    let token_id = CoreId::from_bytes([0x11; 16]);
    env.state()
        .legacy_flags()
        .set(
            Switch::Group(Group::V1),
            true,
            AuditContext {
                actor: Actor::Token(token_id),
                client_ip: None,
            },
            AT,
        )
        .await
        .expect("token set");
    let path = db_path(&env);
    let mut conn = raw_connection(&path).await;
    let flag_by: String =
        sqlx::query_scalar("SELECT changed_by FROM ns_legacy_flags WHERE id = 'v1.entries.read'")
            .fetch_one(&mut conn)
            .await
            .expect("flag changed_by");
    let group_by: String =
        sqlx::query_scalar("SELECT changed_by FROM ns_legacy_flags WHERE id = 'v1'")
            .fetch_one(&mut conn)
            .await
            .expect("group changed_by");
    conn.close().await.expect("connection should close");
    assert_eq!(flag_by, "system");
    assert_eq!(group_by, format!("token:{}", token_id.as_uuid().simple()));
}

#[tokio::test]
async fn legacy_flag_token_actor_audit_row_has_actor_ip_and_at() {
    let env = TestEnv::new().await;
    let token_id = CoreId::from_bytes([0x22; 16]);
    let ip = "192.0.2.10".parse().expect("ip");
    env.state()
        .legacy_flags()
        .set(
            Switch::Flag(Flag::V1EntriesRead),
            true,
            AuditContext {
                actor: Actor::Token(token_id),
                client_ip: Some(ip),
            },
            AT,
        )
        .await
        .expect("token set");
    let path = db_path(&env);
    let mut conn = raw_connection(&path).await;
    let row: (i64, String, Vec<u8>, String, Option<Vec<u8>>) =
        sqlx::query_as("SELECT at, actor_kind, actor_id, client_ip, document_ids FROM audit_log")
            .fetch_one(&mut conn)
            .await
            .expect("audit row");
    conn.close().await.expect("connection should close");
    assert_eq!(row.0, AT.get());
    assert_eq!(row.1, "token");
    assert_eq!(row.2, token_id.as_bytes());
    assert_eq!(row.3, "192.0.2.10");
    assert!(row.4.is_none());
}

#[tokio::test]
async fn noop_set_resyncs_cache_with_database() {
    let env = TestEnv::new().await;
    let flags = env.state();
    let flags = flags.legacy_flags();
    assert!(!flags.is_enabled(Switch::Flag(Flag::V1EntriesRead)));

    let path = db_path(&env);
    let mut conn = raw_connection(&path).await;
    sqlx::query(
        "INSERT INTO ns_legacy_flags (id, enabled, changed_at, changed_by) VALUES ('v1.entries.read', 1, 42, 'seed')",
    )
    .execute(&mut conn)
    .await
    .expect("raw write should succeed");
    conn.close().await.expect("connection should close");

    let change = flags
        .set(Switch::Flag(Flag::V1EntriesRead), true, actor(), AT)
        .await
        .expect("no-op set should succeed");
    assert!(change.old);
    assert!(change.new);
    assert_eq!(row_count(&path).await, 1);
    assert!(flags.is_enabled(Switch::Flag(Flag::V1EntriesRead)));
}

#[tokio::test]
async fn set_leaves_unknown_rows_untouched() {
    let env = TestEnv::new().await;
    let path = db_path(&env);
    let mut conn = raw_connection(&path).await;
    sqlx::query(
        "INSERT INTO ns_legacy_flags (id, enabled, changed_at, changed_by) VALUES ('v9.future', 1, 42, 'seed')",
    )
    .execute(&mut conn)
    .await
    .expect("unknown row should insert");
    conn.close().await.expect("connection should close");

    env.state()
        .legacy_flags()
        .set(Switch::Flag(Flag::V1EntriesRead), true, actor(), AT)
        .await
        .expect("set should succeed");

    let mut conn = raw_connection(&path).await;
    let row: (i64, i64, String) = sqlx::query_as(
        "SELECT enabled, changed_at, changed_by FROM ns_legacy_flags WHERE id = 'v9.future'",
    )
    .fetch_one(&mut conn)
    .await
    .expect("unknown row should remain");
    conn.close().await.expect("connection should close");
    assert_eq!(row, (1, 42, "seed".to_string()));
    assert_eq!(Switch::from_id("v9.future"), None);
    assert!(!env.state().legacy_flags().is_served(Flag::V1EntriesRead));
}

#[tokio::test]
async fn concurrent_sets_leave_cache_equal_to_database() {
    let env = TestEnv::new().await;
    let flags = env.state().legacy_flags().clone();
    let a = flags.clone();
    let b = flags.clone();
    let actor_a = actor();
    let actor_b = actor();
    let left = tokio::spawn(async move {
        a.set(Switch::Flag(Flag::V1EntriesRead), true, actor_a, AT)
            .await
    });
    let right = tokio::spawn(async move {
        b.set(Switch::Flag(Flag::V1EntriesRead), false, actor_b, AT)
            .await
    });
    left.await
        .expect("task should join")
        .expect("first set should succeed");
    right
        .await
        .expect("task should join")
        .expect("second set should succeed");

    let path = db_path(&env);
    env.store.close().await;
    let store = Store::open(&path).await.expect("store should reopen");
    let reloaded = AppState::load(store.clone())
        .await
        .expect("legacy flags should load");
    for switch in Switch::all() {
        assert_eq!(
            flags.is_enabled(switch),
            reloaded.legacy_flags().is_enabled(switch),
            "{}",
            switch.id()
        );
    }
    store.close().await;
}

#[tokio::test]
async fn table_constraints() {
    let env = TestEnv::new().await;
    let path = db_path(&env);
    let mut conn = raw_connection(&path).await;

    let enabled_two = sqlx::query(
        "INSERT INTO ns_legacy_flags (id, enabled, changed_at, changed_by) VALUES ('v1', 2, 0, 'tester')",
    )
    .execute(&mut conn)
    .await;
    assert!(enabled_two.is_err(), "enabled = 2 should be rejected");

    let long_id = "a".repeat(65);
    let too_long = sqlx::query(
        "INSERT INTO ns_legacy_flags (id, enabled, changed_at, changed_by) VALUES (?1, 1, 0, 'tester')",
    )
    .bind(&long_id)
    .execute(&mut conn)
    .await;
    assert!(too_long.is_err(), "a 65-char id should be rejected");

    let text_enabled = sqlx::query(
        "INSERT INTO ns_legacy_flags (id, enabled, changed_at, changed_by) VALUES ('v1', 'yes', 0, 'tester')",
    )
    .execute(&mut conn)
    .await;
    assert!(text_enabled.is_err(), "text in enabled should be rejected");

    let negative_at = sqlx::query(
        "INSERT INTO ns_legacy_flags (id, enabled, changed_at, changed_by) VALUES ('v1', 1, -1, 'tester')",
    )
    .execute(&mut conn)
    .await;
    assert!(
        negative_at.is_err(),
        "negative changed_at should be rejected"
    );

    let empty_actor = sqlx::query(
        "INSERT INTO ns_legacy_flags (id, enabled, changed_at, changed_by) VALUES ('v1', 1, 0, '')",
    )
    .execute(&mut conn)
    .await;
    assert!(empty_actor.is_err(), "empty changed_by should be rejected");

    conn.close().await.expect("connection should close");
}
