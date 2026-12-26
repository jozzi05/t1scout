use std::fs;
use std::path::{Path, PathBuf};

use sqlx::SqlitePool;

use super::repo::{
    build_delete_query, build_get_many_query, build_soft_delete_query, insert_binds_per_row,
    insert_rows_per_chunk, soft_delete_binds_per_row, soft_delete_rows_per_chunk,
};
use super::*;
use crate::clock::DriftWarner;
use crate::db::{self, WRITE_BINDS_PER_STATEMENT};
use crate::id::IdSource;
use crate::row::ids_json;
use crate::test_db;
use crate::time::EpochMillis;

const T: i64 = 1_768_464_000_000;
const LIMIT: i64 = EpochMillis::HTTP_DATE_LIMIT.get();

const CHILD_TABLES: [&str; 4] = [
    "devicestatus_uploader",
    "devicestatus_pump",
    "devicestatus_loop",
    "devicestatus_openaps",
];

fn ids() -> IdSource {
    IdSource::sequence(T as u64, 1)
}

fn instant(ms: i64) -> DocInstant {
    DocInstant::new(ms).expect("instant in range")
}

fn text1024(s: &str) -> BoundedText<1024> {
    BoundedText::new(s.to_owned()).expect("short text")
}

fn flags(uploader: bool, pump: bool, loop_status: bool, openaps: bool) -> Subtrees {
    Subtrees {
        uploader,
        pump,
        loop_status,
        openaps,
    }
}

fn none() -> Subtrees {
    flags(false, false, false, false)
}

fn vals(at: i64) -> DeviceStatusValues {
    DeviceStatusValues {
        recorded_at: instant(at),
        utc_offset: None,
        device: None,
        subtrees: none(),
    }
}

fn with_flags(at: i64, subtrees: Subtrees) -> DeviceStatusValues {
    DeviceStatusValues {
        recorded_at: instant(at),
        utc_offset: None,
        device: Some(text1024("synthetic-uploader")),
        subtrees,
    }
}

fn insert(id: CoreId, values: DeviceStatusValues) -> DeviceStatusWrite {
    DeviceStatusWrite::Insert {
        id,
        values,
        validity: Validity::Valid,
    }
}

async fn write_at(
    pool: &SqlitePool,
    now: i64,
    writes: &[DeviceStatusWrite],
) -> Result<Vec<EpochMillis>, DeviceStatusError> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.expect("begin");
    let result = write(&mut tx, EpochMillis::new(now), &DriftWarner::new(), writes).await;
    match result {
        Ok(written) => {
            tx.commit().await.expect("commit");
            Ok(written)
        }
        Err(err) => {
            tx.rollback().await.expect("rollback");
            Err(err)
        }
    }
}

async fn last(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT last FROM change_clock")
        .fetch_one(pool)
        .await
        .expect("clock row")
}

async fn count(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM devicestatus")
        .fetch_one(pool)
        .await
        .expect("count")
}

async fn child_count(pool: &SqlitePool, table: &str) -> i64 {
    let sql = format!("SELECT count(*) FROM {table}");
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .fetch_one(pool)
        .await
        .expect("child count")
}

async fn child_ids(pool: &SqlitePool, table: &str) -> Vec<CoreId> {
    let sql = format!("SELECT parent_id FROM {table} ORDER BY parent_id");
    let rows: Vec<Vec<u8>> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .fetch_all(pool)
        .await
        .expect("child ids");
    rows.into_iter()
        .map(|bytes| {
            let id = <[u8; 16]>::try_from(bytes).expect("16-byte id");
            CoreId::from_bytes(id)
        })
        .collect()
}

async fn get_ids(pool: &SqlitePool, ids: &[CoreId]) -> Vec<DeviceStatus> {
    let mut conn = pool.acquire().await.expect("acquire");
    get_many(&mut conn, ids).await.expect("get_many")
}

async fn query_plan_sql(pool: &SqlitePool, sql: &str) -> String {
    query_plan_bound(pool, sql, None).await
}

async fn query_plan_bound(pool: &SqlitePool, sql: &str, json: Option<&str>) -> String {
    let placeholders = sql.bytes().filter(|b| *b == b'?').count();
    let mut query = sqlx::query(sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {sql}")));
    if let Some(json) = json {
        query = query.bind(json.to_owned());
        for _ in 1..placeholders {
            query = query.bind(Option::<i64>::None);
        }
    } else {
        for _ in 0..placeholders {
            query = query.bind(Option::<i64>::None);
        }
    }
    let rows = query
        .fetch_all(pool)
        .await
        .expect("EXPLAIN QUERY PLAN should run");
    let details: Vec<String> = rows
        .iter()
        .map(|row| sqlx::Row::get(row, "detail"))
        .collect();
    details.join("\n")
}

fn plan_sql(builder: &sqlx::QueryBuilder<sqlx::Sqlite>) -> String {
    builder.sql().as_str().to_owned()
}

fn migrations_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations")
}

fn migration_files() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(migrations_dir())
        .expect("migrations dir")
        .map(|entry| entry.expect("dir entry").path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("sql"))
        .collect();
    files.sort();
    files
}

async fn apply_sql_file(pool: &SqlitePool, path: &Path) {
    let sql = fs::read_to_string(path).expect("read migration");
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(pool)
        .await
        .expect("apply migration");
}

struct UnmigratedDb {
    pool: SqlitePool,
    dir: tempfile::TempDir,
}

impl UnmigratedDb {
    async fn close(self) {
        self.pool.close().await;
        drop(self.dir);
    }
}

async fn open_unmigrated() -> UnmigratedDb {
    let dir = tempfile::TempDir::new().expect("temp dir");
    let path = dir.path().join("test.sqlite");
    let pool = db::sqlite_pool_options()
        .connect_with(db::sqlite_connect_options(&path))
        .await
        .expect("open");
    UnmigratedDb { pool, dir }
}

fn migration_version(path: &Path) -> u32 {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.split('_').next())
        .and_then(|version| version.parse().ok())
        .expect("migration version")
}

#[tokio::test]
async fn devicestatus_tables_are_strict_with_checks() {
    let db = test_db::open().await;
    let parent_strict: i64 =
        sqlx::query_scalar("SELECT strict FROM pragma_table_list WHERE name = 'devicestatus'")
            .fetch_one(&db.pool)
            .await
            .expect("devicestatus exists");
    assert_eq!(parent_strict, 1);

    for table in CHILD_TABLES {
        let row: (i64, i64) =
            sqlx::query_as("SELECT strict, wr FROM pragma_table_list WHERE name = ?1")
                .bind(table)
                .fetch_one(&db.pool)
                .await
                .expect("child table");
        assert_eq!(row, (1, 1), "{table} STRICT WITHOUT ROWID");
    }

    sqlx::query(
        "INSERT INTO devicestatus (id, recorded_at, device) VALUES (randomblob(16), 0, '')",
    )
    .execute(&db.pool)
    .await
    .expect("empty device");
    sqlx::query(
        "INSERT INTO devicestatus (id, recorded_at, device) VALUES (randomblob(16), 0, NULL)",
    )
    .execute(&db.pool)
    .await
    .expect("null device");

    let parent: Vec<u8> = sqlx::query_scalar("SELECT id FROM devicestatus LIMIT 1")
        .fetch_one(&db.pool)
        .await
        .expect("parent id");
    sqlx::query("INSERT INTO devicestatus_uploader (parent_id) VALUES (?1)")
        .bind(parent)
        .execute(&db.pool)
        .await
        .expect("child of known parent");

    for sql in [
        "INSERT INTO devicestatus (id, recorded_at) VALUES (randomblob(15), 0)",
        "INSERT INTO devicestatus (id, recorded_at) VALUES (randomblob(17), 0)",
        "INSERT INTO devicestatus (id, recorded_at) VALUES (randomblob(16), 253402207201000)",
        "INSERT INTO devicestatus (id, recorded_at) VALUES (randomblob(16), -377705023201001)",
        "INSERT INTO devicestatus (id, recorded_at, utc_offset_min) VALUES (randomblob(16), 0, 1441)",
        "INSERT INTO devicestatus (id, recorded_at, utc_offset_min) VALUES (randomblob(16), 0, -1441)",
        "INSERT INTO devicestatus (id, recorded_at, device) VALUES (randomblob(16), 0, printf('%.1025c', 'a'))",
        "INSERT INTO devicestatus (id, recorded_at, modified_at) VALUES (randomblob(16), 0, 253402300800000)",
        "INSERT INTO devicestatus (id, recorded_at, modified_at) VALUES (randomblob(16), 0, -1)",
        "INSERT INTO devicestatus (id, recorded_at, server_created_at) VALUES (randomblob(16), 0, 253402300800000)",
        "INSERT INTO devicestatus (id, recorded_at, server_created_at) VALUES (randomblob(16), 0, -1)",
        "INSERT INTO devicestatus (id, recorded_at, deleted_at) VALUES (randomblob(16), 0, 253402300800000)",
        "INSERT INTO devicestatus (id, recorded_at, deleted_at) VALUES (randomblob(16), 0, -1)",
    ] {
        let err = sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
            .execute(&db.pool)
            .await
            .expect_err(sql);
        assert!(
            err.to_string().contains("CHECK constraint failed"),
            "{sql}: {err}"
        );
    }

    let fk = sqlx::query("INSERT INTO devicestatus_uploader (parent_id) VALUES (randomblob(16))")
        .execute(&db.pool)
        .await
        .expect_err("unknown parent");
    assert!(
        fk.to_string().contains("FOREIGN KEY constraint failed"),
        "{fk}"
    );
    db.close().await;
}

#[tokio::test]
async fn write_stamps_follow_slice_order() {
    let db = test_db::open().await;
    let ids = ids();
    let rows: Vec<CoreId> = (0..3).map(|_| ids.next_id()).collect();
    let writes: Vec<DeviceStatusWrite> = rows.iter().map(|id| insert(*id, vals(T))).collect();
    let written = write_at(&db.pool, T, &writes).await.expect("write");
    assert_eq!(
        written.iter().map(|s| s.get()).collect::<Vec<_>>(),
        vec![T, T + 1, T + 2]
    );
    let stored = get_ids(&db.pool, &rows).await;
    for (i, row) in stored.iter().enumerate() {
        let stamp = EpochMillis::new(T + i as i64);
        assert_eq!(row.modified_at, Some(stamp));
        assert_eq!(row.server_created_at, Some(stamp));
    }
    let more = write_at(&db.pool, T, &[insert(ids.next_id(), vals(T))])
        .await
        .expect("second write");
    assert_eq!(more, vec![EpochMillis::new(T + 3)]);
    db.close().await;
}

#[tokio::test]
async fn write_deleted_validity_sets_deleted_at() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(
        &db.pool,
        T,
        &[DeviceStatusWrite::Insert {
            id,
            values: vals(T),
            validity: Validity::Deleted,
        }],
    )
    .await
    .expect("insert deleted");
    assert_eq!(
        get_ids(&db.pool, &[id]).await[0].deleted_at,
        Some(EpochMillis::new(T))
    );
    db.close().await;
}

#[tokio::test]
async fn empty_writes_run_no_sql_and_no_tick() {
    let db = test_db::open().await;
    assert_eq!(
        write_at(&db.pool, T, &[]).await.expect("empty write"),
        Vec::<EpochMillis>::new()
    );
    let mut tx = db.pool.begin_with("BEGIN IMMEDIATE").await.expect("begin");
    assert_eq!(
        soft_delete(&mut tx, EpochMillis::new(T), &DriftWarner::new(), &[])
            .await
            .expect("empty soft_delete"),
        Vec::<EpochMillis>::new()
    );
    tx.commit().await.expect("commit");
    let mut conn = db.pool.acquire().await.expect("acquire");
    assert_eq!(delete(&mut conn, &[]).await.expect("empty delete"), 0);
    assert_eq!(
        get_many(&mut conn, &[]).await.expect("empty get"),
        Vec::<DeviceStatus>::new()
    );
    drop(conn);
    assert_eq!(last(&db.pool).await, 0);
    assert_eq!(count(&db.pool).await, 0);
    db.close().await;
}

#[tokio::test]
async fn cap_is_checked_before_the_clock() {
    let db = test_db::open().await;
    let ids = ids();
    let over: Vec<DeviceStatusWrite> = (0..=MAX_WRITE_DEVICESTATUS)
        .map(|_| insert(ids.next_id(), vals(T)))
        .collect();
    let result = write_at(&db.pool, T, &over).await;
    assert!(
        matches!(result, Err(DeviceStatusError::TooMany)),
        "{result:?}"
    );
    assert_eq!(last(&db.pool).await, 0);
    assert_eq!(count(&db.pool).await, 0);

    let exact: Vec<DeviceStatusWrite> = (0..MAX_WRITE_DEVICESTATUS)
        .map(|_| insert(ids.next_id(), vals(T)))
        .collect();
    let written = write_at(&db.pool, T, &exact).await.expect("cap");
    assert_eq!(written.len(), MAX_WRITE_DEVICESTATUS);
    assert_eq!(written[0].get(), T);
    assert_eq!(
        written[MAX_WRITE_DEVICESTATUS - 1].get(),
        T + MAX_WRITE_DEVICESTATUS as i64 - 1
    );

    let over_ids: Vec<CoreId> = (0..=MAX_WRITE_DEVICESTATUS)
        .map(|_| ids.next_id())
        .collect();
    let clock = last(&db.pool).await;
    let mut tx = db.pool.begin_with("BEGIN IMMEDIATE").await.expect("begin");
    let soft = soft_delete(&mut tx, EpochMillis::new(T), &DriftWarner::new(), &over_ids).await;
    tx.rollback().await.expect("rollback");
    assert!(matches!(soft, Err(DeviceStatusError::TooMany)), "{soft:?}");
    assert_eq!(last(&db.pool).await, clock);
    db.close().await;
}

#[tokio::test]
async fn exhausted_clock_writes_nothing() {
    let db = test_db::open().await;
    sqlx::query("UPDATE change_clock SET last = ?1")
        .bind(LIMIT - 1)
        .execute(&db.pool)
        .await
        .expect("set last");
    let mut values = vals(T);
    values.subtrees = flags(true, true, true, true);
    let result = write_at(&db.pool, T, &[insert(ids().next_id(), values)]).await;
    assert!(
        matches!(result, Err(DeviceStatusError::ClockExhausted)),
        "{result:?}"
    );
    assert_eq!(count(&db.pool).await, 0);
    for table in CHILD_TABLES {
        assert_eq!(child_count(&db.pool, table).await, 0, "{table}");
    }
    db.close().await;
}

#[tokio::test]
async fn rolled_back_write_leaves_no_rows_and_no_tick() {
    let db = test_db::open().await;
    let mut values = vals(T);
    values.subtrees = flags(true, false, true, false);
    let mut tx = db.pool.begin_with("BEGIN IMMEDIATE").await.expect("begin");
    write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[insert(ids().next_id(), values)],
    )
    .await
    .expect("write in tx");
    tx.rollback().await.expect("rollback");
    assert_eq!(count(&db.pool).await, 0);
    for table in CHILD_TABLES {
        assert_eq!(child_count(&db.pool, table).await, 0, "{table}");
    }
    assert_eq!(last(&db.pool).await, 0);
    db.close().await;
}

#[tokio::test]
async fn get_many_dedups_keeps_first_order_and_includes_deleted() {
    let db = test_db::open().await;
    let ids = ids();
    let a = ids.next_id();
    let b = ids.next_id();
    let c = ids.next_id();
    write_at(
        &db.pool,
        T,
        &[
            insert(a, vals(T)),
            insert(b, vals(T)),
            DeviceStatusWrite::Insert {
                id: c,
                values: vals(T),
                validity: Validity::Deleted,
            },
        ],
    )
    .await
    .expect("insert");
    let unknown = ids.next_id();
    let got = get_ids(&db.pool, &[c, a, c, unknown, b]).await;
    assert_eq!(
        got.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![c, a, b]
    );
    assert_eq!(got.iter().filter(|row| row.id == c).count(), 1);
    assert!(got[0].deleted_at.is_some());
    db.close().await;
}

#[tokio::test]
async fn subtree_flags_round_trip_per_row() {
    let db = test_db::open().await;
    let ids = ids();
    let a = ids.next_id();
    let b = ids.next_id();
    let c = ids.next_id();
    write_at(
        &db.pool,
        T,
        &[
            insert(a, with_flags(T, flags(true, true, false, false))),
            insert(b, with_flags(T, flags(false, false, true, true))),
            insert(c, with_flags(T, none())),
        ],
    )
    .await
    .expect("insert");
    let got = get_ids(&db.pool, &[b, c, a]).await;
    assert_eq!(got[0].id, b);
    assert_eq!(got[0].values.subtrees, flags(false, false, true, true));
    assert_eq!(got[1].id, c);
    assert_eq!(got[1].values.subtrees, none());
    assert_eq!(got[2].id, a);
    assert_eq!(got[2].values.subtrees, flags(true, true, false, false));
    assert_eq!(child_ids(&db.pool, "devicestatus_uploader").await, vec![a]);
    assert_eq!(child_ids(&db.pool, "devicestatus_pump").await, vec![a]);
    assert_eq!(child_ids(&db.pool, "devicestatus_loop").await, vec![b]);
    assert_eq!(child_ids(&db.pool, "devicestatus_openaps").await, vec![b]);
    db.close().await;
}

#[tokio::test]
async fn delete_cascades_children_and_counts() {
    let db = test_db::open().await;
    let ids = ids();
    let a = ids.next_id();
    let b = ids.next_id();
    write_at(
        &db.pool,
        T,
        &[
            insert(a, with_flags(T, flags(true, true, true, true))),
            insert(b, with_flags(T, flags(true, false, false, false))),
        ],
    )
    .await
    .expect("insert");
    let clock = last(&db.pool).await;
    let unknown = ids.next_id();
    let mut conn = db.pool.acquire().await.expect("acquire");
    assert_eq!(delete(&mut conn, &[a, unknown]).await.expect("delete"), 1);
    drop(conn);
    assert_eq!(get_ids(&db.pool, &[a]).await.len(), 0);
    assert_eq!(get_ids(&db.pool, &[b]).await.len(), 1);
    for table in CHILD_TABLES {
        let remaining = child_ids(&db.pool, table).await;
        assert!(!remaining.contains(&a), "{table} still has A");
    }
    assert_eq!(child_ids(&db.pool, "devicestatus_uploader").await, vec![b]);
    assert_eq!(last(&db.pool).await, clock);
    db.close().await;
}

#[tokio::test]
async fn soft_delete_keeps_first_deletion() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(
        &db.pool,
        T,
        &[insert(id, with_flags(T, flags(true, false, false, false)))],
    )
    .await
    .expect("insert");
    let now = T - 3_600_000;
    let mut tx = db.pool.begin_with("BEGIN IMMEDIATE").await.expect("begin");
    let first = soft_delete(&mut tx, EpochMillis::new(now), &DriftWarner::new(), &[id])
        .await
        .expect("first soft_delete");
    tx.commit().await.expect("commit");
    assert_eq!(first, vec![EpochMillis::new(T + 1)]);
    let after_first = get_ids(&db.pool, &[id]).await;
    // First soft delete stores `deleted_at` from the stamp (v3-doc-061).
    assert_eq!(after_first[0].deleted_at, Some(EpochMillis::new(T + 1)));
    assert_eq!(after_first[0].modified_at, Some(EpochMillis::new(T + 1)));
    assert_eq!(after_first[0].server_created_at, Some(EpochMillis::new(T)));
    assert!(T + 1 > now);
    let mut tx = db.pool.begin_with("BEGIN IMMEDIATE").await.expect("begin");
    let second = soft_delete(
        &mut tx,
        EpochMillis::new(T + 200),
        &DriftWarner::new(),
        &[id],
    )
    .await
    .expect("second soft_delete");
    tx.commit().await.expect("commit");
    assert_eq!(second, vec![EpochMillis::new(T + 200)]);
    let row = get_ids(&db.pool, &[id]).await;
    assert_eq!(row[0].deleted_at, Some(EpochMillis::new(T + 1)));
    assert_eq!(row[0].modified_at, Some(EpochMillis::new(T + 200)));
    assert_eq!(child_ids(&db.pool, "devicestatus_uploader").await, vec![id]);
    db.close().await;
}

#[tokio::test]
async fn soft_delete_unknown_id_is_missing() {
    let db = test_db::open().await;
    let ids = ids();
    let a = ids.next_id();
    write_at(&db.pool, T, &[insert(a, vals(T))])
        .await
        .expect("insert");
    let unknown = ids.next_id();
    let clock = last(&db.pool).await;
    let mut tx = db.pool.begin_with("BEGIN IMMEDIATE").await.expect("begin");
    let missing = soft_delete(
        &mut tx,
        EpochMillis::new(T + 50),
        &DriftWarner::new(),
        &[a, unknown],
    )
    .await;
    tx.rollback().await.expect("rollback");
    assert!(
        matches!(missing, Err(DeviceStatusError::Missing)),
        "{missing:?}"
    );
    let row = get_ids(&db.pool, &[a]).await;
    assert_eq!(row[0].deleted_at, None);
    assert_eq!(last(&db.pool).await, clock);
    db.close().await;
}

#[tokio::test]
async fn writes_across_chunk_boundaries_round_trip() {
    let db = test_db::open().await;
    let ids = ids();
    for n in [1_170, 1_171, 2_000] {
        let rows: Vec<CoreId> = (0..n).map(|_| ids.next_id()).collect();
        let writes: Vec<DeviceStatusWrite> = rows
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let subtrees = if i % 2 == 0 {
                    flags(true, false, true, false)
                } else {
                    flags(false, true, false, true)
                };
                insert(*id, with_flags(T + i as i64, subtrees))
            })
            .collect();
        write_at(&db.pool, T, &writes).await.expect("inserts");
        assert_eq!(count(&db.pool).await, n as i64);
        let stored = get_ids(&db.pool, &rows).await;
        assert_eq!(stored.len(), n);
        for (i, row) in stored.iter().enumerate() {
            assert_eq!(row.id, rows[i]);
            if i % 2 == 0 {
                assert!(row.values.subtrees.uploader);
                assert!(!row.values.subtrees.pump);
                assert!(row.values.subtrees.loop_status);
                assert!(!row.values.subtrees.openaps);
            } else {
                assert!(!row.values.subtrees.uploader);
                assert!(row.values.subtrees.pump);
                assert!(!row.values.subtrees.loop_status);
                assert!(row.values.subtrees.openaps);
            }
        }
        sqlx::query("DELETE FROM devicestatus")
            .execute(&db.pool)
            .await
            .expect("clear");
        sqlx::query("UPDATE change_clock SET last = 0")
            .execute(&db.pool)
            .await
            .expect("reset clock");
    }
    db.close().await;
}

#[test]
fn insert_chunk_stays_below_bind_limit() {
    assert_eq!(insert_binds_per_row(), 7);
    assert_eq!(insert_rows_per_chunk(), 1_170);
    assert_eq!(soft_delete_binds_per_row(), 2);
    assert_eq!(soft_delete_rows_per_chunk(), 4_096);
    assert!(insert_rows_per_chunk() * insert_binds_per_row() <= WRITE_BINDS_PER_STATEMENT);
    assert!(
        soft_delete_rows_per_chunk() * soft_delete_binds_per_row() <= WRITE_BINDS_PER_STATEMENT
    );
}

#[tokio::test]
async fn nul_in_device_round_trips() {
    let db = test_db::open().await;
    let ids = ids();
    let id = ids.next_id();
    let mut values = vals(T);
    values.device = Some(text1024("a\0b"));
    write_at(&db.pool, T, &[insert(id, values.clone())])
        .await
        .expect("insert");
    assert_eq!(
        get_ids(&db.pool, &[id]).await[0]
            .values
            .device
            .as_ref()
            .map(BoundedText::as_str),
        Some("a\0b")
    );

    let mut with_nul = "x".repeat(1_023);
    with_nul.push('\0');
    assert_eq!(with_nul.chars().count(), 1_024);
    let id_with_nul = ids.next_id();
    let mut values = vals(T);
    values.device = Some(text1024(&with_nul));
    write_at(&db.pool, T, &[insert(id_with_nul, values)])
        .await
        .expect("insert 1024 chars with NUL");
    assert_eq!(
        get_ids(&db.pool, &[id_with_nul]).await[0]
            .values
            .device
            .as_ref()
            .map(BoundedText::as_str),
        Some(with_nul.as_str())
    );
    db.close().await;
}

async fn seed_rows(pool: &SqlitePool, n: usize) -> Vec<CoreId> {
    let ids = ids();
    let rows: Vec<CoreId> = (0..n).map(|_| ids.next_id()).collect();
    let writes: Vec<DeviceStatusWrite> = rows
        .iter()
        .enumerate()
        .map(|(i, id)| {
            insert(
                *id,
                with_flags(
                    T + i as i64,
                    flags(i % 2 == 0, i % 3 == 0, i % 5 == 0, i % 7 == 0),
                ),
            )
        })
        .collect();
    write_at(pool, T, &writes).await.expect("seed");
    rows
}

fn assert_parent_pk(plan: &str, alias: &str) {
    assert!(
        plan.contains("sqlite_autoindex_devicestatus_1 (id=?)"),
        "{plan}"
    );
    let prefix = format!("SEARCH {alias} USING ");
    assert!(
        plan.lines()
            .any(|line| line.contains(&prefix) && line.contains("(id=?)")),
        "{plan}"
    );
    assert!(
        plan.lines().all(|line| {
            !line.starts_with("SCAN devicestatus")
                && !line.starts_with("SCAN t")
                && !line.contains("SCAN t ")
        }),
        "{plan}"
    );
}

fn assert_child_pk(plan: &str) {
    assert!(plan.contains("CORRELATED SCALAR SUBQUERY"), "{plan}");
    assert_eq!(
        plan.lines()
            .filter(|line| line.contains("SEARCH c USING PRIMARY KEY (parent_id=?)"))
            .count(),
        4,
        "{plan}"
    );
    assert!(
        plan.lines()
            .all(|line| !line.starts_with("SCAN c") && !line.contains("SCAN c ")),
        "{plan}"
    );
}

async fn assert_plans(pool: &SqlitePool, rows: &[CoreId]) {
    let one = &rows[..1];
    let one_plan = query_plan_bound(
        pool,
        &plan_sql(&build_get_many_query(one)),
        Some(&ids_json(one)),
    )
    .await;
    assert_parent_pk(&one_plan, "t");
    assert_child_pk(&one_plan);

    let full_plan = query_plan_bound(
        pool,
        &plan_sql(&build_get_many_query(rows)),
        Some(&ids_json(rows)),
    )
    .await;
    assert_parent_pk(&full_plan, "t");
    assert_child_pk(&full_plan);

    let soft_full: Vec<_> = rows
        .iter()
        .take(soft_delete_rows_per_chunk())
        .map(|id| (*id, T))
        .collect();
    let soft_full_plan =
        query_plan_sql(pool, &plan_sql(&build_soft_delete_query(&soft_full))).await;
    assert_parent_pk(&soft_full_plan, "devicestatus");

    let soft_one = vec![(rows[0], T)];
    let soft_one_plan = query_plan_sql(pool, &plan_sql(&build_soft_delete_query(&soft_one))).await;
    assert_parent_pk(&soft_one_plan, "devicestatus");

    let delete_plan = query_plan_bound(
        pool,
        &plan_sql(&build_delete_query(rows)),
        Some(&ids_json(rows)),
    )
    .await;
    assert_parent_pk(&delete_plan, "devicestatus");

    let delete_one_plan = query_plan_bound(
        pool,
        &plan_sql(&build_delete_query(&rows[..1])),
        Some(&ids_json(&rows[..1])),
    )
    .await;
    assert_parent_pk(&delete_one_plan, "devicestatus");
}

#[tokio::test]
async fn explain_query_plans_use_primary_keys() {
    let db = test_db::open().await;
    let rows = seed_rows(&db.pool, 4_096).await;
    assert!(rows.len() >= 2_000);
    assert_plans(&db.pool, &rows).await;
    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    assert_plans(&db.pool, &rows).await;
    db.close().await;
}

#[tokio::test]
async fn migration_creates_no_secondary_indexes() {
    let db = test_db::open().await;
    let parent: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_index_list('devicestatus') ORDER BY name")
            .fetch_all(&db.pool)
            .await
            .expect("parent indexes");
    assert_eq!(parent, ["sqlite_autoindex_devicestatus_1"]);
    for table in CHILD_TABLES {
        let indexes: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT name FROM pragma_index_list('{table}') ORDER BY name"
        )))
        .fetch_all(&db.pool)
        .await
        .expect("child indexes");
        assert!(
            indexes
                .iter()
                .all(|name| name.starts_with("sqlite_autoindex_")),
            "{table}: {indexes:?}"
        );
        assert_eq!(indexes.len(), 1, "{table}: {indexes:?}");
    }
    db.close().await;
}

#[tokio::test]
async fn migration_applies_on_populated_db() {
    let db = open_unmigrated().await;
    let files = migration_files();
    let current = files
        .iter()
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains("devicestatus") && !name.contains("ns_"))
        })
        .expect("devicestatus migration");
    let current_version = migration_version(current);
    for path in &files {
        if migration_version(path) < current_version {
            apply_sql_file(&db.pool, path).await;
        }
    }
    let treatment_id = vec![1u8; 16];
    let entry_id = vec![2u8; 16];
    sqlx::query("INSERT INTO treatments (id, occurred_at, event_type) VALUES (?1, 0, 'synthetic')")
        .bind(treatment_id.clone())
        .execute(&db.pool)
        .await
        .expect("seed treatment");
    sqlx::query("INSERT INTO entries (id, measured_at, device) VALUES (?1, 0, 'synthetic-cgm')")
        .bind(entry_id.clone())
        .execute(&db.pool)
        .await
        .expect("seed entry");

    apply_sql_file(&db.pool, current).await;

    let stored_treatment: Vec<u8> =
        sqlx::query_scalar("SELECT id FROM treatments WHERE event_type = 'synthetic'")
            .fetch_one(&db.pool)
            .await
            .expect("treatment survives");
    let stored_entry: Vec<u8> =
        sqlx::query_scalar("SELECT id FROM entries WHERE device = 'synthetic-cgm'")
            .fetch_one(&db.pool)
            .await
            .expect("entry survives");
    assert_eq!(stored_treatment, treatment_id);
    assert_eq!(stored_entry, entry_id);
    assert_eq!(count(&db.pool).await, 0);
    for table in CHILD_TABLES {
        assert_eq!(child_count(&db.pool, table).await, 0, "{table}");
        let strict: i64 =
            sqlx::query_scalar("SELECT strict FROM pragma_table_list WHERE name = ?1")
                .bind(table)
                .fetch_one(&db.pool)
                .await
                .expect("strict");
        assert_eq!(strict, 1, "{table}");
    }
    let parent_strict: i64 =
        sqlx::query_scalar("SELECT strict FROM pragma_table_list WHERE name = 'devicestatus'")
            .fetch_one(&db.pool)
            .await
            .expect("parent strict");
    assert_eq!(parent_strict, 1);
    db.close().await;
}

#[cfg(debug_assertions)]
#[tokio::test]
#[should_panic(expected = "must be unique")]
async fn duplicate_ids_panic_in_debug() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let _ = write_at(&db.pool, T, &[insert(id, vals(T)), insert(id, vals(T + 1))]).await;
}

#[cfg(debug_assertions)]
#[tokio::test]
#[should_panic(expected = "must be unique")]
async fn duplicate_ids_panic_in_debug_soft_delete() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, vals(T))])
        .await
        .expect("insert");
    let mut tx = db.pool.begin_with("BEGIN IMMEDIATE").await.expect("begin");
    let _ = soft_delete(
        &mut tx,
        EpochMillis::new(T + 1),
        &DriftWarner::new(),
        &[id, id],
    )
    .await;
}

#[test]
fn child_insert_row_count_is_checked() {
    require_child_row_count(3, 3).expect("match");
    let err = require_child_row_count(2, 3).expect_err("mismatch");
    assert!(matches!(err, DeviceStatusError::Db(_)), "{err:?}");
}

#[tokio::test]
async fn devicestatus_write_shares_the_callers_warner() {
    let db = test_db::open().await;
    let ids = ids();
    write_at(&db.pool, T + 600_000, &[insert(ids.next_id(), vals(T))])
        .await
        .expect("advance clock");

    let warner = DriftWarner::new();
    let now = EpochMillis::new(T);
    let mut tx = db.pool.begin_with("BEGIN IMMEDIATE").await.expect("begin");
    let stamps = write(&mut tx, now, &warner, &[insert(ids.next_id(), vals(T))])
        .await
        .expect("write");
    tx.commit().await.expect("commit");
    let last = *stamps.last().expect("stamp");
    assert!(DriftWarner::new().maybe_warn(last, now));
    assert!(!warner.maybe_warn(last, now));
    db.close().await;
}

#[tokio::test]
async fn devicestatus_soft_delete_shares_the_callers_warner() {
    let db = test_db::open().await;
    let ids = ids();
    let id = ids.next_id();
    write_at(&db.pool, T + 600_000, &[insert(id, vals(T))])
        .await
        .expect("advance clock");

    let warner = DriftWarner::new();
    let now = EpochMillis::new(T);
    let mut tx = db.pool.begin_with("BEGIN IMMEDIATE").await.expect("begin");
    let stamps = soft_delete(&mut tx, now, &warner, &[id])
        .await
        .expect("soft_delete");
    tx.commit().await.expect("commit");
    let last = *stamps.last().expect("stamp");
    assert!(DriftWarner::new().maybe_warn(last, now));
    assert!(!warner.maybe_warn(last, now));
    db.close().await;
}
