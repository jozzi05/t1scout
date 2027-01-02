//! "Old version" = the embedded migrations; "new version" = the same plus test-only migrations.
#![allow(
    clippy::expect_used,
    clippy::panic,
    reason = "helpers outside #[test] fns; a failed expectation fails the test"
)]

use std::sync::Arc;

use sqlx::SqlSafeStr;
use sqlx::migrate::{Migration, MigrationType};
use t1scout_core::audit::test_audit_context;
use t1scout_core::clock::DriftWarner;
use t1scout_core::db;
use t1scout_core::test_db::capture_logs;
use t1scout_nightscout::v1::entries::V1Entries;
use tempfile::TempDir;

use super::*;
use crate::config::DATABASE_FILE_NAME;
use crate::store::{MIGRATOR, Store};

/// 2027-01-02T10:15:00.123Z
const NOW: i64 = 1_798_884_900_123;
const NOW_TEXT: &str = "20270102T101500.123Z";
const MARKER: i64 = 99_990_101_000_000;
const BROKEN: i64 = 99_990_102_000_000;
const MARKER_SQL: &str = "CREATE TABLE test_marker(x INTEGER) STRICT;";
const BROKEN_SQL: &str = "INSERT INTO no_such_table VALUES (1);";
const FIXED_SQL: &str = "CREATE TABLE fixed_marker(x INTEGER) STRICT;";
const NEXT: i64 = 99_990_103_000_000;
const DOCUMENTS: usize = 3;

struct Db {
    dir: TempDir,
    path: PathBuf,
}

impl Db {
    /// A database of the old version with documents written through the v1 API facade, then closed.
    async fn seeded() -> Self {
        let dir = TempDir::new().expect("temp dir");
        let path = dir.path().join(DATABASE_FILE_NAME);
        let store = Store::open(&path).await.expect("old version");
        let entries = V1Entries::new(
            store.pool().clone(),
            store.change_feed(),
            Arc::new(DriftWarner::new()),
        );
        let body = serde_json::json!([
            {"type": "sgv", "sgv": 120, "date": NOW - 600_000, "device": "test", "custom": {"kept": true}},
            {"type": "sgv", "sgv": 125, "date": NOW - 300_000, "device": "test"},
            {"type": "mbg", "mbg": 118, "date": NOW - 200_000, "device": "test"},
        ]);
        entries
            .post(test_audit_context(), body.to_string().into())
            .await
            .expect("documents");
        store.close().await;
        Self { dir, path }
    }

    async fn open_at(&self, migrator: &Migrator, now: i64) -> Result<Store, StoreError> {
        Store::open_with(
            &self.path,
            db::sqlite_pool_options(),
            migrator,
            EpochMillis::new(now),
        )
        .await
    }

    async fn upgrade(&self, migrator: &Migrator, now: i64) {
        self.open_at(migrator, now)
            .await
            .expect("upgrade")
            .close()
            .await;
    }

    async fn fail(&self, migrator: &Migrator, now: i64) -> StoreError {
        self.open_at(migrator, now)
            .await
            .expect_err("the start should fail")
    }

    /// Every file that belongs to a copy, leftovers included, sorted by name.
    fn copy_files(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.dir.path())
            .expect("data dir")
            .map(|entry| entry.expect("entry").file_name())
            .map(|name| name.into_string().expect("utf-8 name"))
            .filter(|name| name.contains(COPY_MARK))
            .collect();
        names.sort();
        names
    }

    fn file(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// A real copy: the file `from` under another name, with another marker.
    async fn copy_with_marker(&self, from: &str, name: &str, marker: i32) {
        std::fs::copy(self.file(from), self.file(name)).expect("copy file");
        set_marker(&self.file(name), marker).await;
    }

    /// A file that only has the name of a copy.
    fn write(&self, name: &str) {
        std::fs::write(self.file(name), b"x").expect("write file");
    }
}

fn old_schema() -> i64 {
    MIGRATOR.iter().map(|m| m.version).max().expect("version")
}

fn name_at(schema: i64, time: &str) -> String {
    format!("{DATABASE_FILE_NAME}{COPY_MARK}{schema}-{time}")
}

fn new_version(extra: &[(i64, &'static str)]) -> Migrator {
    let mut migrations: Vec<Migration> = MIGRATOR.iter().cloned().collect();
    migrations.extend(extra.iter().map(|(version, sql)| {
        Migration::new(
            *version,
            "test".into(),
            MigrationType::Simple,
            sql.into_sql_str(),
            false,
        )
    }));
    Migrator::with_migrations(migrations)
}

fn fixed_version() -> Migrator {
    new_version(&[(MARKER, MARKER_SQL), (BROKEN, FIXED_SQL)])
}

/// Whether the new version's first migration reached the database; read without the store.
async fn has_marker(path: &Path) -> bool {
    let options = SqliteConnectOptions::new().filename(path);
    let mut conn = SqliteConnection::connect_with(&options)
        .await
        .expect("connect");
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM sqlite_schema WHERE name = 'test_marker'")
            .fetch_one(&mut conn)
            .await
            .expect("schema");
    conn.close().await.expect("close");
    count == 1
}

type EntryRow = (Vec<u8>, i64, Option<String>, Option<f64>, Option<f64>);

/// Opens `path` the way the old version does and returns its entries.
async fn entries_in_old_version(path: &Path) -> Vec<EntryRow> {
    let store = Store::open(path).await.expect("the old version opens it");
    let rows =
        sqlx::query_as("SELECT id, measured_at, kind, sgv_mgdl, mbg_mgdl FROM entries ORDER BY id")
            .fetch_all(store.pool())
            .await
            .expect("entries");
    store.close().await;
    rows
}

/// The marker counts applied migrations, so each must commit together with its bookkeeping row.
#[test]
fn every_migration_runs_in_a_transaction() {
    let outside: Vec<i64> = MIGRATOR
        .iter()
        .filter(|m| m.no_tx)
        .map(|m| m.version)
        .collect();
    assert!(outside.is_empty(), "{outside:?}");
}

#[tokio::test]
async fn pending_migrations_copy_first() {
    let db = Db::seeded().await;
    db.upgrade(&new_version(&[(MARKER, MARKER_SQL)]), NOW).await;

    let copy = name_at(old_schema(), NOW_TEXT);
    assert_eq!(db.copy_files(), std::slice::from_ref(&copy));
    assert!(has_marker(&db.path).await);
    assert!(
        !has_marker(&db.file(&copy)).await,
        "copied before migrating"
    );
}

#[tokio::test]
async fn new_database_and_normal_start_make_no_copy() {
    let db = Db::seeded().await;
    assert!(
        db.copy_files().is_empty(),
        "first start of an empty database"
    );

    db.upgrade(&MIGRATOR, NOW).await;
    assert!(db.copy_files().is_empty(), "start at the same version");
}

#[tokio::test]
async fn newer_database_makes_no_copy() {
    let db = Db::seeded().await;
    let newer = new_version(&[(MARKER, MARKER_SQL)]);
    db.upgrade(&newer, NOW).await;
    let before = db.copy_files();
    let marker = copy_marker(&db.path).await.expect("marker");

    // Knows neither MARKER (applied) nor has BROKEN applied: pending and unknown at once.
    let err = db
        .fail(&new_version(&[(BROKEN, BROKEN_SQL)]), NOW + 1)
        .await;
    assert!(matches!(err, StoreError::Migrate { before: None, .. }));
    assert_eq!(db.copy_files(), before);
    assert_eq!(copy_marker(&db.path).await.expect("marker"), marker);
}

#[tokio::test]
async fn failing_migration_leaves_a_usable_copy_and_names_it() {
    let db = Db::seeded().await;
    let (logs, guard) = capture_logs();
    let err = db.fail(&new_version(&[(BROKEN, BROKEN_SQL)]), NOW).await;
    drop(guard);

    let copy = db.file(&name_at(old_schema(), NOW_TEXT));
    let quoted = copy.display().to_string();
    assert!(matches!(err, StoreError::Migrate { .. }));
    assert!(err.to_string().contains(&quoted), "{err}");
    let logs = logs.text();
    assert!(
        logs.lines().any(|line| {
            line.contains("copied the database before upgrading") && line.contains(&quoted)
        }),
        "{logs}"
    );
    assert_eq!(entries_in_old_version(&copy).await.len(), DOCUMENTS);
}

/// Fails twice after the first new migration was applied, with a copy from an earlier upgrade present. Returns the
/// database, that older copy, the copy from before this upgrade and the last error.
async fn failed_twice() -> (Db, String, String, StoreError) {
    let db = Db::seeded().await;
    let older = name_at(1, "20260101T000000.000Z");
    db.write(&older);
    let broken = new_version(&[(MARKER, MARKER_SQL), (BROKEN, BROKEN_SQL)]);
    db.fail(&broken, NOW).await;
    assert!(has_marker(&db.path).await, "half-upgraded");
    let err = db.fail(&broken, NOW + 1000).await;
    (db, older, name_at(old_schema(), NOW_TEXT), err)
}

fn names_as_before(err: &StoreError, copy: &Path) -> bool {
    let named = format!("the database before it is in '{}'", copy.display());
    err.to_string().contains(&named)
}

#[tokio::test]
async fn failed_retry_names_the_copy_from_before_the_upgrade() {
    let (db, older, before, err) = failed_twice().await;
    assert!(names_as_before(&err, &db.file(&before)), "{err}");
    assert_eq!(db.copy_files(), [older, before]);
}

/// Another copy has a higher schema (the owner went back to an older version) and a later time (this start's clock
/// was wrong); its marker shows that it is not from before this upgrade.
#[tokio::test]
async fn continued_upgrade_names_the_copy_with_the_same_marker() {
    let (db, _, before, _) = failed_twice().await;
    let other = name_at(MARKER, "20280101T000000.000Z");
    db.copy_with_marker(&before, &other, 1).await;

    let broken = new_version(&[(MARKER, MARKER_SQL), (BROKEN, BROKEN_SQL)]);
    let err = db.fail(&broken, NOW + 2000).await;

    assert!(names_as_before(&err, &db.file(&before)), "{err}");
    assert!(!err.to_string().contains(&other), "{err}");
}

#[tokio::test]
async fn continued_upgrade_without_its_copy_says_so_and_removes_nothing() {
    let (db, older, before, _) = failed_twice().await;
    let others = [older, name_at(2, NOW_TEXT), name_at(3, NOW_TEXT)];
    for other in &others[1..] {
        db.copy_with_marker(&before, other, 1).await;
    }
    std::fs::remove_file(db.file(&before)).expect("remove");

    let broken = new_version(&[(MARKER, MARKER_SQL), (BROKEN, BROKEN_SQL)]);
    let message = db.fail(&broken, NOW + 2000).await.to_string();
    assert!(
        message.contains("no copy from before it was found"),
        "{message}"
    );
    assert!(!message.contains(COPY_MARK), "{message}");

    db.upgrade(&fixed_version(), NOW + 3000).await;
    assert_eq!(db.copy_files(), others);
}

#[tokio::test]
async fn successful_retry_keeps_the_copy_from_before_the_upgrade() {
    let (db, older, before, _) = failed_twice().await;

    db.upgrade(&fixed_version(), NOW + 2000).await;

    assert_eq!(db.copy_files(), [older, before.clone()]);
    let rows = entries_in_old_version(&db.file(&before)).await;
    assert_eq!(rows.len(), DOCUMENTS);
}

#[tokio::test]
async fn continued_upgrade_prunes_but_keeps_the_copy_from_before() {
    let (db, _, before, _) = failed_twice().await;
    let newest_other = name_at(MARKER, "20280101T000000.000Z");
    db.copy_with_marker(&before, &newest_other, 1).await;
    db.write(&name_at(2, NOW_TEXT));
    db.write(&name_at(3, NOW_TEXT));
    assert_eq!(db.copy_files().len(), MAX_COPIES);

    db.upgrade(&fixed_version(), NOW + 2000).await;

    assert_eq!(db.copy_files(), [before, newest_other]);
}

#[tokio::test]
async fn marker_is_repaired_on_a_start_with_nothing_pending() {
    let db = Db::seeded().await;
    set_marker(&db.path, 1).await;
    db.upgrade(&MIGRATOR, NOW).await;
    db.upgrade(&new_version(&[(MARKER, MARKER_SQL)]), NOW).await;
    assert_eq!(db.copy_files(), [name_at(old_schema(), NOW_TEXT)]);
}

#[tokio::test]
async fn restored_copy_is_copied_again_on_the_next_upgrade() {
    let (db, older, before, _) = failed_twice().await;
    std::fs::copy(db.file(&before), &db.path).expect("restore");
    db.fail(&new_version(&[(BROKEN, BROKEN_SQL)]), NOW + 2000)
        .await;
    let again = name_at(old_schema(), "20270102T101502.123Z");
    assert_eq!(db.copy_files(), [older, before, again]);
}

#[tokio::test]
async fn next_upgrade_after_a_retry_copies_again() {
    let (db, _, before, _) = failed_twice().await;
    db.upgrade(&fixed_version(), NOW + 2000).await;

    let next = new_version(&[
        (MARKER, MARKER_SQL),
        (BROKEN, FIXED_SQL),
        (NEXT, "CREATE TABLE next_marker(x INTEGER) STRICT;"),
    ]);
    db.upgrade(&next, NOW + 3000).await;

    assert_eq!(
        db.copy_files(),
        [before, name_at(BROKEN, "20270102T101503.123Z")]
    );
}

/// A database last opened by a version from before the marker existed.
#[tokio::test]
async fn database_without_a_marker_is_copied_once() {
    let db = Db::seeded().await;
    set_marker(&db.path, 0).await;

    let broken = new_version(&[(MARKER, MARKER_SQL), (BROKEN, BROKEN_SQL)]);
    db.fail(&broken, NOW).await;
    db.fail(&broken, NOW + 1000).await;
    assert_eq!(db.copy_files(), [name_at(old_schema(), NOW_TEXT)]);
}

#[tokio::test]
async fn copy_failure_runs_no_migration() {
    let db = Db::seeded().await;
    let copy = name_at(old_schema(), NOW_TEXT);
    let blocker = format!("{copy}{PARTIAL}");
    std::fs::create_dir(db.file(&blocker)).expect("blocker");

    let err = db.fail(&new_version(&[(MARKER, MARKER_SQL)]), NOW).await;

    assert!(matches!(err, StoreError::Copy { .. }), "{err:?}");
    let message = err.to_string();
    assert!(
        message.contains("the database was not changed"),
        "{message}"
    );
    assert!(message.contains("free disk space"), "{message}");
    assert!(!has_marker(&db.path).await);
    assert_eq!(db.copy_files(), [blocker]);
}

async fn set_marker(path: &Path, marker: i32) {
    let mut conn = SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(path))
        .await
        .expect("connect");
    write_marker(&mut conn, marker).await.expect("marker");
    conn.close().await.expect("close");
}

/// Runs `copy_database` on the closed database and expects it to fail without leaving a file.
async fn failed_copy(db: &Db, in_transaction: bool, expected: &[AppliedMigration]) -> CopyError {
    let mut conn = SqliteConnection::connect_with(&db::sqlite_connect_options(&db.path))
        .await
        .expect("connect");
    if in_transaction {
        sqlx::query("BEGIN")
            .execute(&mut conn)
            .await
            .expect("begin");
    }
    let permissions = std::fs::metadata(&db.path).expect("metadata").permissions();
    let dest = db.file(&name_at(1, NOW_TEXT));
    let err = copy_database(&mut conn, &dest, permissions, expected)
        .await
        .expect_err("the copy should fail");
    conn.close().await.expect("close");
    assert!(db.copy_files().is_empty(), "{:?}", db.copy_files());
    err
}

/// Stands in for a full disk: SQLite fails after the partial file exists (VACUUM is refused in a transaction).
#[tokio::test]
async fn vacuum_failure_removes_the_partial() {
    let db = Db::seeded().await;
    let err = failed_copy(&db, true, &[]).await;
    assert!(matches!(err, CopyError::Vacuum(_)), "{err:?}");
}

#[tokio::test]
async fn check_failure_removes_the_partial() {
    let db = Db::seeded().await;
    let err = failed_copy(&db, false, &[]).await;
    assert!(matches!(err, CopyError::Check { .. }), "{err:?}");
}

#[tokio::test]
async fn copy_opens_with_the_old_version_and_has_all_documents() {
    let db = Db::seeded().await;
    let before = entries_in_old_version(&db.path).await;
    db.upgrade(&new_version(&[(MARKER, MARKER_SQL)]), NOW).await;

    let copies = db.copy_files();
    let after = entries_in_old_version(&db.file(&copies[0])).await;
    assert_eq!(before.len(), DOCUMENTS);
    assert_eq!(after, before);
    assert_eq!(db.copy_files(), copies, "opening the copy copies nothing");
}

#[cfg(unix)]
#[tokio::test]
async fn copy_has_the_database_file_mode() {
    use std::os::unix::fs::PermissionsExt;

    for mode in [0o600, 0o640] {
        let db = Db::seeded().await;
        std::fs::set_permissions(&db.path, Permissions::from_mode(mode)).expect("chmod");
        db.upgrade(&new_version(&[(MARKER, MARKER_SQL)]), NOW).await;
        let copy = std::fs::metadata(db.file(&name_at(old_schema(), NOW_TEXT))).expect("copy");
        assert_eq!(copy.permissions().mode() & 0o777, mode);
    }
}

#[tokio::test]
async fn successful_upgrade_keeps_the_newest_copies() {
    let db = Db::seeded().await;
    let newest_old = name_at(3, "20260103T000000.000Z");
    db.write(&name_at(1, "20260101T000000.000Z"));
    db.write(&name_at(2, "20260102T000000.000Z"));
    db.write(&newest_old);
    let unrelated = format!("{DATABASE_FILE_NAME}.bak");
    db.write(&unrelated);

    db.upgrade(&new_version(&[(MARKER, MARKER_SQL)]), NOW).await;

    assert_eq!(
        db.copy_files(),
        [name_at(old_schema(), NOW_TEXT), newest_old]
    );
    assert!(db.file(&unrelated).exists());
}

/// After going back more than one version, copies from the later versions still have a higher schema number.
#[tokio::test]
async fn pruning_never_removes_the_copy_just_made() {
    let db = Db::seeded().await;
    db.write(&name_at(MARKER, "20270101T000000.000Z"));
    db.write(&name_at(MARKER, "20270101T000001.000Z"));

    db.upgrade(&new_version(&[(MARKER, MARKER_SQL)]), NOW).await;

    assert_eq!(
        db.copy_files(),
        [
            name_at(old_schema(), NOW_TEXT),
            name_at(MARKER, "20270101T000001.000Z")
        ]
    );
}

#[tokio::test]
async fn failed_upgrade_removes_no_copy() {
    let db = Db::seeded().await;
    for day in 1..=3 {
        db.write(&name_at(day, "20260101T000000.000Z"));
    }
    db.fail(&new_version(&[(BROKEN, BROKEN_SQL)]), NOW).await;
    assert_eq!(db.copy_files().len(), 4);
}

#[tokio::test]
async fn leftovers_from_a_killed_copy_are_removed_before_copying() {
    let db = Db::seeded().await;
    for schema in 1..=MAX_COPIES {
        let name = format!("{DATABASE_FILE_NAME}{COPY_MARK}{schema}-{NOW_TEXT}");
        db.write(&format!("{name}{PARTIAL}"));
        db.write(&format!("{name}{PARTIAL_JOURNAL}"));
    }
    db.upgrade(&new_version(&[(MARKER, MARKER_SQL)]), NOW).await;
    assert_eq!(db.copy_files(), [name_at(old_schema(), NOW_TEXT)]);
}

#[tokio::test]
async fn too_many_copies_stop_before_copying() {
    let db = Db::seeded().await;
    let copies = [
        name_at(1, "20260101T000000.000Z"),
        name_at(2, "20260201T000000.000Z"),
        name_at(old_schema(), "20270102T090000.000Z"),
        name_at(old_schema(), "20270102T090001.000Z"),
        name_at(old_schema(), "20270102T090002.000Z"),
    ];
    for copy in &copies {
        db.write(copy);
    }

    let err = db.fail(&new_version(&[(MARKER, MARKER_SQL)]), NOW).await;

    assert!(matches!(err, StoreError::TooManyCopies { .. }), "{err:?}");
    let message = err.to_string();
    let all = list(&copies.each_ref().map(|name| db.file(name)));
    assert!(message.contains(&all), "{message}");
    assert!(
        message.contains("the database was not changed"),
        "{message}"
    );
    assert_eq!(db.copy_files().len(), MAX_COPIES);
    assert!(!has_marker(&db.path).await);
}

#[test]
fn copy_name_round_trips_and_other_files_are_not_copies() {
    let file = DATABASE_FILE_NAME;
    let name = copy_name(file, EpochMillis::new(NOW), 30).expect("name");
    assert_eq!(name, name_at(30, NOW_TEXT));
    assert_eq!(parse_copy(file, &name), Some((30, NOW_TEXT)));
    for other in [
        file.to_owned(),
        format!("{file}-wal"),
        format!("{name}{PARTIAL}"),
        format!("{name}{PARTIAL_JOURNAL}"),
        format!("{file}{COPY_MARK}30-yesterday"),
        format!("{file}{COPY_MARK}x-{NOW_TEXT}"),
    ] {
        assert_eq!(parse_copy(file, &other), None, "{other}");
    }
    assert!(matches!(
        copy_name(file, EpochMillis::new(i64::MAX), 30),
        Err(CopyError::Time { .. })
    ));
}

#[tokio::test]
async fn copies_are_ordered_by_schema_then_time() {
    let dir = TempDir::new().expect("temp dir");
    // The clock went back to 1970 for schema 30; 4 sorts after 30 as text.
    let ordered = [
        name_at(4, "20270101T000000.000Z"),
        name_at(30, "19700101T000000.000Z"),
        name_at(30, "19700101T000001.000Z"),
    ];
    for name in &ordered {
        std::fs::write(dir.path().join(name), b"x").expect("write");
    }
    let listed = list_copies(dir.path(), DATABASE_FILE_NAME)
        .await
        .expect("list");
    assert_eq!(listed, ordered.map(|name| dir.path().join(name)));
}
