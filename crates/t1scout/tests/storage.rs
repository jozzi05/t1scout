//! Integration tests for SQLite storage, migrations, permissions, and `/healthz` degradation.
#![allow(
    clippy::expect_used,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

use std::fs;
use std::path::Path;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use sqlx::Connection;
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use tempfile::TempDir;
use tower::ServiceExt;

use t1scout::AppState;
use t1scout::config::DATABASE_FILE_NAME;
use t1scout::store::{Store, StoreError};
use t1scout_core::time::EpochMillis;

async fn raw_connection(path: &Path) -> SqliteConnection {
    let options = SqliteConnectOptions::new().filename(path);
    SqliteConnection::connect_with(&options)
        .await
        .expect("direct sqlite connection should open")
}

fn disk_migration_versions() -> Vec<i64> {
    let migrations_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    let mut versions = Vec::new();
    for entry in fs::read_dir(&migrations_dir).expect("migrations dir should be readable") {
        let entry = entry.expect("dir entry should be readable");
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("sql") {
            continue;
        }
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .expect("migration filename should be valid UTF-8");
        let (prefix, _) = stem
            .split_once('_')
            .expect("migration filename should have <version>_<name>.sql format");
        let version: i64 = prefix
            .parse()
            .expect("migration version prefix should be an integer");
        versions.push(version);
    }
    versions.sort_unstable();
    versions
}

#[tokio::test]
async fn fresh_start_creates_db_applies_all_migrations_and_sets_wal() {
    let dir = TempDir::new().expect("temp dir should be created");
    let path = dir
        .path()
        .join("nested")
        .join("sub")
        .join(DATABASE_FILE_NAME);

    let store = Store::open(&path).await.expect("fresh store should open");
    assert!(path.is_file(), "database file should exist");

    let expected_versions = disk_migration_versions();
    assert!(
        !expected_versions.is_empty(),
        "expected at least one migration file on disk"
    );

    let mut conn = raw_connection(&path).await;
    let rows: Vec<(i64, bool)> =
        sqlx::query_as("SELECT version, success FROM _sqlx_migrations ORDER BY version")
            .fetch_all(&mut conn)
            .await
            .expect("_sqlx_migrations should be queryable");

    assert!(
        rows.iter().all(|(_, success)| *success),
        "all migrations should succeed: {rows:?}"
    );
    let applied_versions: Vec<i64> = rows.into_iter().map(|(v, _)| v).collect();
    assert_eq!(applied_versions, expected_versions);

    let journal_mode: String = sqlx::query_scalar("PRAGMA journal_mode")
        .fetch_one(&mut conn)
        .await
        .expect("PRAGMA journal_mode should succeed");
    assert_eq!(journal_mode.to_ascii_lowercase(), "wal");

    conn.close().await.expect("connection should close");
    store.close().await;
}

#[cfg(unix)]
#[tokio::test]
async fn created_paths_are_owner_only_and_existing_modes_are_preserved() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new().expect("temp dir should be created");

    // 1. Newly created nested directories and database file are owner-only (0700 / 0600).
    let fresh_parent = dir.path().join("fresh");
    let fresh_sub = fresh_parent.join("sub");
    let fresh_db = fresh_sub.join(DATABASE_FILE_NAME);

    let store = Store::open(&fresh_db)
        .await
        .expect("fresh store should open");

    for created_dir in [&fresh_parent, &fresh_sub] {
        let mode = fs::metadata(created_dir)
            .expect("created dir metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            mode,
            0o700,
            "created dir {} should be 0700, got {:o}",
            created_dir.display(),
            mode
        );
    }
    let file_mode = fs::metadata(&fresh_db)
        .expect("created db metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(
        file_mode, 0o600,
        "created db file should be 0600, got {file_mode:o}"
    );
    store.close().await;

    // 2. Existing directory and file keep their permissions (never chmodded).
    let existing_dir = dir.path().join("existing");
    fs::create_dir(&existing_dir).expect("existing dir should be created");
    fs::set_permissions(&existing_dir, fs::Permissions::from_mode(0o750))
        .expect("should set dir permissions");

    let existing_db = existing_dir.join(DATABASE_FILE_NAME);
    fs::File::create(&existing_db).expect("existing db file should be created");
    fs::set_permissions(&existing_db, fs::Permissions::from_mode(0o640))
        .expect("should set file permissions");

    let store = Store::open(&existing_db)
        .await
        .expect("existing store should open");

    let preserved_dir_mode = fs::metadata(&existing_dir)
        .expect("existing dir metadata")
        .permissions()
        .mode()
        & 0o777;
    let preserved_file_mode = fs::metadata(&existing_db)
        .expect("existing db metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(preserved_dir_mode, 0o750);
    assert_eq!(preserved_file_mode, 0o640);

    store.close().await;
}

#[tokio::test]
async fn restart_with_up_to_date_db_applies_nothing() {
    let dir = TempDir::new().expect("temp dir should be created");
    let path = dir.path().join(DATABASE_FILE_NAME);

    let store = Store::open(&path).await.expect("first open should succeed");
    store.close().await;

    let mut conn = raw_connection(&path).await;
    let migrations_before: Vec<(i64, Vec<u8>, String)> = sqlx::query_as(
        "SELECT version, checksum, CAST(installed_on AS TEXT) FROM _sqlx_migrations ORDER BY version",
    )
    .fetch_all(&mut conn)
    .await
    .expect("should read _sqlx_migrations before restart");
    let meta_before: Vec<(String, String)> =
        sqlx::query_as("SELECT key, value FROM meta ORDER BY key")
            .fetch_all(&mut conn)
            .await
            .expect("should read meta before restart");
    conn.close().await.expect("connection should close");

    let store = Store::open(&path).await.expect("reopen should succeed");
    store.close().await;

    let mut conn = raw_connection(&path).await;
    let migrations_after: Vec<(i64, Vec<u8>, String)> = sqlx::query_as(
        "SELECT version, checksum, CAST(installed_on AS TEXT) FROM _sqlx_migrations ORDER BY version",
    )
    .fetch_all(&mut conn)
    .await
    .expect("should read _sqlx_migrations after restart");
    let meta_after: Vec<(String, String)> =
        sqlx::query_as("SELECT key, value FROM meta ORDER BY key")
            .fetch_all(&mut conn)
            .await
            .expect("should read meta after restart");
    conn.close().await.expect("connection should close");

    assert_eq!(migrations_after, migrations_before);
    assert_eq!(meta_after, meta_before);
}

#[tokio::test]
async fn tampered_migration_checksum_fails_with_migrate_error() {
    let dir = TempDir::new().expect("temp dir should be created");
    let path = dir.path().join(DATABASE_FILE_NAME);

    let store = Store::open(&path)
        .await
        .expect("initial open should succeed");
    store.close().await;

    let mut conn = raw_connection(&path).await;
    sqlx::query("UPDATE _sqlx_migrations SET checksum = X'00' WHERE version = 1")
        .execute(&mut conn)
        .await
        .expect("should tamper checksum");
    conn.close().await.expect("connection should close");

    let err = Store::open(&path)
        .await
        .expect_err("tampered checksum should fail migration");
    assert!(
        matches!(err, StoreError::Migrate { .. }),
        "expected StoreError::Migrate, got: {err:?}"
    );
}

#[tokio::test]
async fn unknown_applied_migration_version_fails_with_migrate_error() {
    let dir = TempDir::new().expect("temp dir should be created");
    let path = dir.path().join(DATABASE_FILE_NAME);

    let store = Store::open(&path)
        .await
        .expect("initial open should succeed");
    store.close().await;

    let mut conn = raw_connection(&path).await;
    sqlx::query(
        "INSERT INTO _sqlx_migrations (version, description, installed_on, success, checksum, execution_time) \
         VALUES (9999, 'future_migration', CURRENT_TIMESTAMP, 1, X'deadbeef', 1)",
    )
    .execute(&mut conn)
    .await
    .expect("should insert unknown migration version");
    conn.close().await.expect("connection should close");

    let err = Store::open(&path)
        .await
        .expect_err("unknown applied migration version should fail migration");
    assert!(
        matches!(err, StoreError::Migrate { .. }),
        "expected StoreError::Migrate, got: {err:?}"
    );
}

#[tokio::test]
async fn parent_path_is_regular_file_fails_with_create_dir_error() {
    let dir = TempDir::new().expect("temp dir should be created");
    let blocker = dir.path().join("not_a_dir");
    fs::write(&blocker, b"file").expect("should create blocker file");

    let path = blocker.join(DATABASE_FILE_NAME);
    let err = Store::open(&path)
        .await
        .expect_err("opening under a regular file should fail");
    assert!(
        matches!(err, StoreError::CreateDir { .. }),
        "expected StoreError::CreateDir, got: {err:?}"
    );
}

#[tokio::test]
async fn overlong_database_filename_fails_with_create_file_error() {
    let dir = TempDir::new().expect("temp dir should be created");
    let too_long_name = format!("{}.sqlite", "a".repeat(260));
    let path = dir.path().join(too_long_name);

    let err = Store::open(&path)
        .await
        .expect_err("opening a filename longer than 255 bytes should fail");
    assert!(
        matches!(err, StoreError::CreateFile { .. }),
        "expected StoreError::CreateFile, got: {err:?}"
    );
}

#[tokio::test]
async fn healthz_returns_200_when_healthy_and_503_after_close() {
    let dir = TempDir::new().expect("temp dir should be created");
    let path = dir.path().join(DATABASE_FILE_NAME);
    let store = Store::open(&path).await.expect("store should open");
    let state = AppState::load(store.clone())
        .await
        .expect("legacy flags should load");

    let ok_response = t1scout::try_router(state.clone(), t1scout::ClientIpSource::ConnectInfo)
        .expect("router should build")
        .oneshot(
            Request::builder()
                .uri("/healthz")
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("router should respond");

    assert_eq!(ok_response.status(), StatusCode::OK);
    assert_eq!(
        ok_response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/json")
    );
    assert_eq!(
        ok_response
            .headers()
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    let ok_body = ok_response
        .into_body()
        .collect()
        .await
        .expect("body should read")
        .to_bytes();
    let ok_json: serde_json::Value =
        serde_json::from_slice(&ok_body).expect("body should be valid JSON");
    assert_eq!(ok_json, serde_json::json!({ "status": "ok" }));

    // Close the pool to simulate an unavailable database.
    store.close().await;

    let fail_response = t1scout::try_router(state, t1scout::ClientIpSource::ConnectInfo)
        .expect("router should build")
        .oneshot(
            Request::builder()
                .uri("/healthz")
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("router should respond");

    assert_eq!(fail_response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        fail_response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/json")
    );
    assert_eq!(
        fail_response
            .headers()
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    let fail_body = fail_response
        .into_body()
        .collect()
        .await
        .expect("body should read")
        .to_bytes();
    let fail_json: serde_json::Value =
        serde_json::from_slice(&fail_body).expect("body should be valid JSON");
    assert_eq!(fail_json, serde_json::json!({ "status": "unavailable" }));
}

#[tokio::test]
async fn store_reports_change_clock_health_for_a_given_now() {
    const NOW: i64 = 1_768_464_000_000;
    let dir = TempDir::new().expect("temp dir should be created");
    let path = dir.path().join(DATABASE_FILE_NAME);
    let store = Store::open(&path).await.expect("store should open");

    let mut conn = raw_connection(&path).await;
    sqlx::query("UPDATE change_clock SET last = ?1 WHERE id = 1")
        .bind(NOW + 90_000)
        .execute(&mut conn)
        .await
        .expect("cursor should be set");
    conn.close().await.expect("connection should close");

    let health = store
        .clock_health(EpochMillis::new(NOW))
        .await
        .expect("change clock should read");
    assert_eq!(health.drift_ms, 90_000);
    assert_eq!(
        health.headroom_ms,
        EpochMillis::HTTP_DATE_LIMIT.get() - (NOW + 90_000)
    );
    store.close().await;
}
