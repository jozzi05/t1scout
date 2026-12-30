use std::path::Path;

use sqlx::SqlitePool;

use super::repo::{
    build_delete_query, build_get_many_query, build_soft_delete_query, insert_binds_per_row,
    insert_rows_per_chunk, loop_binds_per_row, loop_rows_per_chunk, openaps_binds_per_row,
    openaps_rows_per_chunk, pump_binds_per_row, pump_rows_per_chunk, soft_delete_binds_per_row,
    soft_delete_rows_per_chunk, uploader_binds_per_row, uploader_rows_per_chunk,
};
use super::*;
use crate::change_feed::{ChangeFeed, Collection, Op};
use crate::clock::DriftWarner;
use crate::db::{self, WRITE_BINDS_PER_STATEMENT, WriteTx};
use crate::id::IdSource;
use crate::number::FiniteF64;
use crate::row::ids_json;
use crate::test_db::{self, apply_sql_file, migration_files};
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

fn text16384(s: &str) -> BoundedText<16384> {
    BoundedText::new(s.to_owned()).expect("short text")
}

fn finite(f: f64) -> FiniteF64 {
    FiniteF64::try_from(f).expect("finite")
}

fn empty_uploader() -> UploaderValues {
    UploaderValues { battery: None }
}

fn empty_pump() -> PumpValues {
    PumpValues {
        reservoir: None,
        battery_percent: None,
        clock: None,
    }
}

fn empty_loop() -> LoopValues {
    LoopValues {
        iob: None,
        cob: None,
        enacted: false,
        enacted_at: None,
        failure_reason: None,
    }
}

fn empty_openaps() -> OpenapsValues {
    OpenapsValues { iob: None }
}

fn vals(at: i64) -> DeviceStatusValues {
    DeviceStatusValues {
        recorded_at: instant(at),
        utc_offset: None,
        device: None,
        uploader: None,
        pump: None,
        loop_status: None,
        openaps: None,
    }
}

fn with_children(
    at: i64,
    uploader: Option<UploaderValues>,
    pump: Option<PumpValues>,
    loop_status: Option<LoopValues>,
    openaps: Option<OpenapsValues>,
) -> DeviceStatusValues {
    DeviceStatusValues {
        recorded_at: instant(at),
        utc_offset: None,
        device: Some(text1024("synthetic-uploader")),
        uploader,
        pump,
        loop_status,
        openaps,
    }
}

fn present(
    at: i64,
    uploader: bool,
    pump: bool,
    loop_status: bool,
    openaps: bool,
) -> DeviceStatusValues {
    with_children(
        at,
        uploader.then(empty_uploader),
        pump.then(empty_pump),
        loop_status.then(empty_loop),
        openaps.then(empty_openaps),
    )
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
    let mut tx = WriteTx::begin_for_tests(pool, ChangeFeed::new())
        .await
        .expect("begin");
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
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .fetch_all(pool)
        .await
        .expect("child ids")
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

fn migration_version(path: &Path) -> u64 {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.split('_').next())
        .and_then(|version| version.parse().ok())
        .expect("migration version")
}

fn is_core_devicestatus_migration(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.contains("devicestatus") && !name.contains("ns_"))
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
async fn devicestatus_child_columns_are_strict_with_checks() {
    let db = test_db::open().await;
    for table in CHILD_TABLES {
        let row: (i64, i64) =
            sqlx::query_as("SELECT strict, wr FROM pragma_table_list WHERE name = ?1")
                .bind(table)
                .fetch_one(&db.pool)
                .await
                .expect("child table");
        assert_eq!(row, (1, 1), "{table} STRICT WITHOUT ROWID");
    }

    let parent = vec![0x11u8; 16];
    sqlx::query("INSERT INTO devicestatus (id, recorded_at) VALUES (?1, 0)")
        .bind(parent.clone())
        .execute(&db.pool)
        .await
        .expect("parent");

    sqlx::query("INSERT INTO devicestatus_uploader (parent_id, battery) VALUES (?1, NULL)")
        .bind(parent.clone())
        .execute(&db.pool)
        .await
        .expect("null battery");
    sqlx::query(
        "INSERT INTO devicestatus_pump (parent_id, reservoir, battery_percent, clock_at) \
         VALUES (?1, NULL, NULL, NULL)",
    )
    .bind(parent.clone())
    .execute(&db.pool)
    .await
    .expect("null pump columns");
    sqlx::query("INSERT INTO devicestatus_openaps (parent_id, iob) VALUES (?1, NULL)")
        .bind(parent.clone())
        .execute(&db.pool)
        .await
        .expect("null openaps iob");
    sqlx::query(
        "INSERT INTO devicestatus_loop \
         (parent_id, iob, cob, enacted, enacted_at, failure_reason) \
         VALUES (?1, NULL, NULL, 0, NULL, NULL)",
    )
    .bind(parent.clone())
    .execute(&db.pool)
    .await
    .expect("enacted 0");

    let parent_b = vec![0x22u8; 16];
    sqlx::query("INSERT INTO devicestatus (id, recorded_at) VALUES (?1, 0)")
        .bind(parent_b.clone())
        .execute(&db.pool)
        .await
        .expect("second parent");
    sqlx::query(
        "INSERT INTO devicestatus_loop \
         (parent_id, iob, cob, enacted, enacted_at, failure_reason) \
         VALUES (?1, NULL, NULL, 1, NULL, NULL)",
    )
    .bind(parent_b)
    .execute(&db.pool)
    .await
    .expect("enacted 1");

    let parent_c = vec![0x33u8; 16];
    sqlx::query("INSERT INTO devicestatus (id, recorded_at) VALUES (?1, 0)")
        .bind(parent_c.clone())
        .execute(&db.pool)
        .await
        .expect("third parent");

    for sql in [
        "INSERT INTO devicestatus_loop (parent_id, enacted) VALUES (?1, 2)",
        "INSERT INTO devicestatus_pump (parent_id, clock_at) VALUES (?1, 253402207201000)",
        "INSERT INTO devicestatus_pump (parent_id, clock_at) VALUES (?1, -377705023201001)",
        "INSERT INTO devicestatus_loop (parent_id, enacted_at) VALUES (?1, 253402207201000)",
        "INSERT INTO devicestatus_loop (parent_id, enacted_at) VALUES (?1, -377705023201001)",
        "INSERT INTO devicestatus_loop (parent_id, failure_reason) VALUES (?1, printf('%.16385c', 'a'))",
        "INSERT INTO devicestatus_pump (parent_id, reservoir) VALUES (?1, 9e999)",
        "INSERT INTO devicestatus_pump (parent_id, reservoir) VALUES (?1, -9e999)",
        "INSERT INTO devicestatus_openaps (parent_id, iob) VALUES (?1, 9e999)",
        "INSERT INTO devicestatus_loop (parent_id, iob) VALUES (?1, 9e999)",
        "INSERT INTO devicestatus_loop (parent_id, cob) VALUES (?1, -9e999)",
    ] {
        let err = sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
            .bind(parent_c.clone())
            .execute(&db.pool)
            .await
            .expect_err(sql);
        assert!(
            err.to_string().contains("CHECK constraint failed"),
            "{sql}: {err}"
        );
    }

    let ids = ids();
    let id = ids.next_id();
    let with_nul = "x".repeat(8_000) + "\0" + &"x".repeat(8_383);
    assert_eq!(with_nul.chars().count(), 16_384);
    assert_eq!(with_nul.find('\0'), Some(8_000));
    let mut values = vals(T);
    values.loop_status = Some(LoopValues {
        iob: None,
        cob: None,
        enacted: false,
        enacted_at: None,
        failure_reason: Some(text16384(&with_nul)),
    });
    write_at(&db.pool, T, &[insert(id, values)])
        .await
        .expect("write failure_reason with NUL");
    assert_eq!(
        get_ids(&db.pool, &[id]).await[0]
            .values
            .loop_status
            .as_ref()
            .and_then(|loop_status| loop_status.failure_reason.as_ref())
            .map(BoundedText::as_str),
        Some(with_nul.as_str())
    );
    db.close().await;
}

#[tokio::test]
async fn write_stamps_follow_slice_order() {
    let db = test_db::open().await;
    let ids = ids();
    let rows: Vec<CoreId> = (0..3).map(|_| ids.next_id()).collect();
    let writes: Vec<DeviceStatusWrite> = rows
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let mut values = vals(T);
            values.uploader = Some(UploaderValues {
                battery: Some(70 + i as i64),
            });
            insert(*id, values)
        })
        .collect();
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
        assert_eq!(
            row.values.uploader.as_ref().and_then(|u| u.battery),
            Some(70 + i as i64)
        );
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
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    assert_eq!(
        soft_delete(&mut tx, EpochMillis::new(T), &DriftWarner::new(), &[])
            .await
            .expect("empty soft_delete"),
        Vec::<EpochMillis>::new()
    );
    tx.commit().await.expect("commit");
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    assert_eq!(delete(&mut tx, &[]).await.expect("empty delete"), 0);
    tx.commit().await.expect("commit");
    let mut conn = db.pool.acquire().await.expect("acquire");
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
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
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
    let values = present(T, true, true, true, true);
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
    let values = present(T, true, false, true, false);
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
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
    let mut a_values = vals(T);
    a_values.uploader = Some(UploaderValues { battery: Some(80) });
    write_at(
        &db.pool,
        T,
        &[
            insert(a, a_values),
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
    assert_eq!(
        got[1].values.uploader.as_ref().and_then(|u| u.battery),
        Some(80)
    );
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
            insert(a, present(T, true, true, false, false)),
            insert(b, present(T, false, false, true, true)),
            insert(c, present(T, false, false, false, false)),
        ],
    )
    .await
    .expect("insert");
    let got = get_ids(&db.pool, &[b, c, a]).await;
    assert_eq!(got[0].id, b);
    assert!(got[0].values.uploader.is_none());
    assert!(got[0].values.pump.is_none());
    assert!(got[0].values.loop_status.is_some());
    assert!(got[0].values.openaps.is_some());
    assert_eq!(got[1].id, c);
    assert!(got[1].values.uploader.is_none());
    assert!(got[1].values.pump.is_none());
    assert!(got[1].values.loop_status.is_none());
    assert!(got[1].values.openaps.is_none());
    assert_eq!(got[2].id, a);
    assert!(got[2].values.uploader.is_some());
    assert!(got[2].values.pump.is_some());
    assert!(got[2].values.loop_status.is_none());
    assert!(got[2].values.openaps.is_none());
    assert_eq!(child_ids(&db.pool, "devicestatus_uploader").await, vec![a]);
    assert_eq!(child_ids(&db.pool, "devicestatus_pump").await, vec![a]);
    assert_eq!(child_ids(&db.pool, "devicestatus_loop").await, vec![b]);
    assert_eq!(child_ids(&db.pool, "devicestatus_openaps").await, vec![b]);
    db.close().await;
}

#[tokio::test]
async fn typed_child_values_round_trip_per_row() {
    let db = test_db::open().await;
    let ids = ids();
    let a = ids.next_id();
    let b = ids.next_id();
    let c = ids.next_id();
    let a_values = with_children(
        T,
        Some(UploaderValues { battery: Some(80) }),
        Some(PumpValues {
            reservoir: Some(finite(112.5)),
            battery_percent: Some(41),
            clock: Some(instant(T - 60_000)),
        }),
        None,
        None,
    );
    let b_values = with_children(
        T,
        None,
        None,
        Some(LoopValues {
            iob: Some(finite(0.4)),
            cob: Some(finite(12.0)),
            enacted: true,
            enacted_at: Some(instant(T - 30_000)),
            failure_reason: Some(text16384("synthetic-loop-failure")),
        }),
        Some(OpenapsValues {
            iob: Some(finite(0.5)),
        }),
    );
    write_at(
        &db.pool,
        T,
        &[
            insert(a, a_values.clone()),
            insert(b, b_values.clone()),
            insert(c, vals(T)),
        ],
    )
    .await
    .expect("insert");
    let got = get_ids(&db.pool, &[b, c, a]).await;
    assert_eq!(got[0].id, b);
    assert_eq!(got[0].values.loop_status, b_values.loop_status);
    assert_eq!(got[0].values.openaps, b_values.openaps);
    assert!(got[0].values.uploader.is_none());
    assert!(got[0].values.pump.is_none());
    assert_eq!(got[1].id, c);
    assert!(got[1].values.uploader.is_none());
    assert!(got[1].values.pump.is_none());
    assert!(got[1].values.loop_status.is_none());
    assert!(got[1].values.openaps.is_none());
    assert_eq!(got[2].id, a);
    assert_eq!(got[2].values.uploader, a_values.uploader);
    assert_eq!(got[2].values.pump, a_values.pump);
    assert!(got[2].values.loop_status.is_none());
    assert!(got[2].values.openaps.is_none());
    assert_eq!(child_ids(&db.pool, "devicestatus_uploader").await, vec![a]);
    assert_eq!(child_ids(&db.pool, "devicestatus_pump").await, vec![a]);
    assert_eq!(child_ids(&db.pool, "devicestatus_loop").await, vec![b]);
    assert_eq!(child_ids(&db.pool, "devicestatus_openaps").await, vec![b]);
    db.close().await;
}

#[tokio::test]
async fn empty_subtree_object_reads_back_present() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let mut values = vals(T);
    values.uploader = Some(UploaderValues { battery: None });
    write_at(&db.pool, T, &[insert(id, values)])
        .await
        .expect("insert");
    let got = get_ids(&db.pool, &[id]).await;
    assert_eq!(
        got[0].values.uploader,
        Some(UploaderValues { battery: None })
    );
    db.close().await;
}

#[tokio::test]
async fn absent_subtree_reads_back_none() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, vals(T))])
        .await
        .expect("insert");
    let got = get_ids(&db.pool, &[id]).await;
    assert_eq!(got[0].values.uploader, None);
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
            insert(a, present(T, true, true, true, true)),
            insert(b, present(T, true, false, false, false)),
        ],
    )
    .await
    .expect("insert");
    let clock = last(&db.pool).await;
    let unknown = ids.next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    assert_eq!(delete(&mut tx, &[a, unknown]).await.expect("delete"), 1);
    tx.commit().await.expect("commit");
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
        &[insert(id, present(T, true, false, false, false))],
    )
    .await
    .expect("insert");
    let now = T - 3_600_000;
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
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
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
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
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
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
                let values = if i % 2 == 0 {
                    with_children(
                        T + i as i64,
                        Some(UploaderValues {
                            battery: Some(i as i64),
                        }),
                        None,
                        Some(LoopValues {
                            iob: Some(finite(i as f64)),
                            cob: Some(finite((i as f64) + 0.5)),
                            enacted: i % 4 == 0,
                            enacted_at: Some(instant(T + i as i64)),
                            failure_reason: Some(text16384(&format!("synthetic-loop-{i}"))),
                        }),
                        None,
                    )
                } else {
                    with_children(
                        T + i as i64,
                        None,
                        Some(PumpValues {
                            reservoir: Some(finite(100.0 + (i as f64) * 0.1)),
                            battery_percent: Some(i as i64),
                            clock: Some(instant(T + i as i64)),
                        }),
                        None,
                        Some(OpenapsValues {
                            iob: Some(finite((i as f64) * 0.01)),
                        }),
                    )
                };
                insert(*id, values)
            })
            .collect();
        write_at(&db.pool, T, &writes).await.expect("inserts");
        assert_eq!(count(&db.pool).await, n as i64);
        let stored = get_ids(&db.pool, &rows).await;
        assert_eq!(stored.len(), n);
        for (i, row) in stored.iter().enumerate() {
            assert_eq!(row.id, rows[i]);
            if i % 2 == 0 {
                assert_eq!(
                    row.values.uploader,
                    Some(UploaderValues {
                        battery: Some(i as i64),
                    })
                );
                assert!(row.values.pump.is_none());
                assert_eq!(
                    row.values.loop_status,
                    Some(LoopValues {
                        iob: Some(finite(i as f64)),
                        cob: Some(finite((i as f64) + 0.5)),
                        enacted: i % 4 == 0,
                        enacted_at: Some(instant(T + i as i64)),
                        failure_reason: Some(text16384(&format!("synthetic-loop-{i}"))),
                    })
                );
                assert!(row.values.openaps.is_none());
            } else {
                assert!(row.values.uploader.is_none());
                assert_eq!(
                    row.values.pump,
                    Some(PumpValues {
                        reservoir: Some(finite(100.0 + (i as f64) * 0.1)),
                        battery_percent: Some(i as i64),
                        clock: Some(instant(T + i as i64)),
                    })
                );
                assert!(row.values.loop_status.is_none());
                assert_eq!(
                    row.values.openaps,
                    Some(OpenapsValues {
                        iob: Some(finite((i as f64) * 0.01)),
                    })
                );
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

    let n = 2_049;
    let rows: Vec<CoreId> = (0..n).map(|_| ids.next_id()).collect();
    let writes: Vec<DeviceStatusWrite> = rows
        .iter()
        .enumerate()
        .map(|(i, id)| {
            insert(
                *id,
                with_children(
                    T + i as i64,
                    None,
                    Some(PumpValues {
                        reservoir: Some(finite(90.0 + (i as f64) * 0.1)),
                        battery_percent: Some(i as i64),
                        clock: Some(instant(T + i as i64)),
                    }),
                    Some(LoopValues {
                        iob: Some(finite(i as f64)),
                        cob: Some(finite((i as f64) + 0.25)),
                        enacted: i % 2 == 0,
                        enacted_at: Some(instant(T + i as i64 + 1)),
                        failure_reason: Some(text16384(&format!("chunk-loop-{i}"))),
                    }),
                    None,
                ),
            )
        })
        .collect();
    write_at(&db.pool, T, &writes)
        .await
        .expect("child chunk inserts");
    assert_eq!(child_count(&db.pool, "devicestatus_loop").await, 2_049);
    assert_eq!(child_count(&db.pool, "devicestatus_pump").await, 2_049);
    let stored = get_ids(&db.pool, &rows).await;
    assert_eq!(stored.len(), n);
    for (i, row) in stored.iter().enumerate() {
        assert_eq!(row.id, rows[i]);
        assert_eq!(
            row.values.pump,
            Some(PumpValues {
                reservoir: Some(finite(90.0 + (i as f64) * 0.1)),
                battery_percent: Some(i as i64),
                clock: Some(instant(T + i as i64)),
            })
        );
        assert_eq!(
            row.values.loop_status,
            Some(LoopValues {
                iob: Some(finite(i as f64)),
                cob: Some(finite((i as f64) + 0.25)),
                enacted: i % 2 == 0,
                enacted_at: Some(instant(T + i as i64 + 1)),
                failure_reason: Some(text16384(&format!("chunk-loop-{i}"))),
            })
        );
        assert!(row.values.uploader.is_none());
        assert!(row.values.openaps.is_none());
    }
    db.close().await;
}

#[test]
fn insert_chunk_stays_below_bind_limit() {
    assert_eq!(insert_binds_per_row(), 7);
    assert_eq!(insert_rows_per_chunk(), 1_170);
    assert_eq!(uploader_binds_per_row(), 2);
    assert_eq!(uploader_rows_per_chunk(), 4_096);
    assert_eq!(pump_binds_per_row(), 4);
    assert_eq!(pump_rows_per_chunk(), 2_048);
    assert_eq!(loop_binds_per_row(), 6);
    assert_eq!(loop_rows_per_chunk(), 1_365);
    assert_eq!(openaps_binds_per_row(), 2);
    assert_eq!(openaps_rows_per_chunk(), 4_096);
    assert_eq!(soft_delete_binds_per_row(), 2);
    assert_eq!(soft_delete_rows_per_chunk(), 4_096);
    assert!(insert_rows_per_chunk() * insert_binds_per_row() <= WRITE_BINDS_PER_STATEMENT);
    assert!(uploader_rows_per_chunk() * uploader_binds_per_row() <= WRITE_BINDS_PER_STATEMENT);
    assert!(pump_rows_per_chunk() * pump_binds_per_row() <= WRITE_BINDS_PER_STATEMENT);
    assert!(loop_rows_per_chunk() * loop_binds_per_row() <= WRITE_BINDS_PER_STATEMENT);
    assert!(openaps_rows_per_chunk() * openaps_binds_per_row() <= WRITE_BINDS_PER_STATEMENT);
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
                present(T + i as i64, i % 2 == 0, i % 3 == 0, i % 5 == 0, i % 7 == 0),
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

fn assert_child_left_join(plan: &str) {
    for alias in ["u", "p", "l", "o"] {
        let prefix = format!("SEARCH {alias} USING PRIMARY KEY (parent_id=?)");
        assert!(
            plan.lines().any(|line| line.contains(&prefix)),
            "{alias}: {plan}"
        );
        assert!(
            plan.lines()
                .all(|line| !line.starts_with(&format!("SCAN {alias}"))
                    && !line.contains(&format!("SCAN {alias} "))),
            "{alias}: {plan}"
        );
    }
    for table in CHILD_TABLES {
        assert!(
            plan.lines()
                .all(|line| !line.contains(&format!("SCAN {table}"))),
            "{table}: {plan}"
        );
    }
}

fn assert_temp_btree_only_for_key_order(plan: &str) {
    for line in plan.lines() {
        if line.contains("USE TEMP B-TREE") {
            assert!(line.contains("USE TEMP B-TREE FOR ORDER BY"), "{plan}");
        }
    }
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
    assert_child_left_join(&one_plan);
    assert_temp_btree_only_for_key_order(&one_plan);

    let full_plan = query_plan_bound(
        pool,
        &plan_sql(&build_get_many_query(rows)),
        Some(&ids_json(rows)),
    )
    .await;
    assert_parent_pk(&full_plan, "t");
    assert_child_left_join(&full_plan);
    assert_temp_btree_only_for_key_order(&full_plan);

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
async fn migration_creates_recorded_at_index() {
    let db = test_db::open().await;
    let parent: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_index_list('devicestatus') ORDER BY name")
            .fetch_all(&db.pool)
            .await
            .expect("parent indexes");
    assert_eq!(
        parent,
        [
            "devicestatus_recorded_at",
            "sqlite_autoindex_devicestatus_1"
        ]
    );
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
            is_core_devicestatus_migration(path)
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| !name.contains("columns"))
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

#[tokio::test]
async fn migration_columns_apply_on_populated_db() {
    let db = open_unmigrated().await;
    let files = migration_files();
    let current = files
        .iter()
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains("devicestatus_columns"))
        })
        .expect("devicestatus columns migration");
    let current_version = migration_version(current);
    for path in &files {
        if migration_version(path) < current_version {
            apply_sql_file(&db.pool, path).await;
        }
    }

    let parent = vec![3u8; 16];
    sqlx::query("INSERT INTO devicestatus (id, recorded_at, device) VALUES (?1, ?2, 'synthetic')")
        .bind(parent.clone())
        .bind(T)
        .execute(&db.pool)
        .await
        .expect("seed parent");
    sqlx::query("INSERT INTO devicestatus_loop (parent_id) VALUES (?1)")
        .bind(parent.clone())
        .execute(&db.pool)
        .await
        .expect("seed loop presence");

    apply_sql_file(&db.pool, current).await;

    let surviving: CoreId = sqlx::query_scalar("SELECT parent_id FROM devicestatus_loop")
        .fetch_one(&db.pool)
        .await
        .expect("loop row survives");
    assert_eq!(surviving.as_bytes().as_slice(), parent.as_slice());
    for table in CHILD_TABLES {
        let row: (i64, i64) =
            sqlx::query_as("SELECT strict, wr FROM pragma_table_list WHERE name = ?1")
                .bind(table)
                .fetch_one(&db.pool)
                .await
                .expect("child table");
        assert_eq!(row, (1, 1), "{table} STRICT WITHOUT ROWID");
    }

    let got = get_ids(&db.pool, &[surviving]).await;
    assert_eq!(got.len(), 1);
    assert_eq!(
        got[0]
            .values
            .loop_status
            .as_ref()
            .map(|loop_status| loop_status.enacted),
        Some(false)
    );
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
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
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
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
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
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let stamps = soft_delete(&mut tx, now, &warner, &[id])
        .await
        .expect("soft_delete");
    tx.commit().await.expect("commit");
    let last = *stamps.last().expect("stamp");
    assert!(DriftWarner::new().maybe_warn(last, now));
    assert!(!warner.maybe_warn(last, now));
    db.close().await;
}

#[tokio::test]
async fn devicestatus_write_emits_create() {
    let db = test_db::open().await;
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let id = ids().next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
        .await
        .expect("begin");
    let stamps = write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[insert(id, vals(T))],
    )
    .await
    .expect("write");
    tx.commit().await.expect("commit");
    let batch = rx.try_recv().expect("batch");
    assert_eq!(batch.len(), 1);
    let event = batch.first().expect("event");
    assert_eq!(event.collection, Collection::DeviceStatus);
    assert_eq!(event.op, Op::Create);
    assert_eq!(event.id, id);
    assert_eq!(event.srv_modified, stamps.first().copied());
    db.close().await;
}

#[tokio::test]
async fn devicestatus_soft_delete_emits_delete() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, vals(T))])
        .await
        .expect("insert");
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
        .await
        .expect("begin");
    let stamps = soft_delete(&mut tx, EpochMillis::new(T + 1), &DriftWarner::new(), &[id])
        .await
        .expect("soft_delete");
    tx.commit().await.expect("commit");
    let batch = rx.try_recv().expect("batch");
    assert_eq!(batch.len(), 1);
    let event = batch.first().expect("event");
    assert_eq!(event.collection, Collection::DeviceStatus);
    assert_eq!(event.op, Op::Delete);
    assert_eq!(event.id, id);
    assert_eq!(event.srv_modified, stamps.first().copied());
    db.close().await;
}

#[tokio::test]
async fn devicestatus_hard_delete_returning_carries_last_stored_stamp() {
    let db = test_db::open().await;
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let source = ids();
    let a = source.next_id();
    let b = source.next_id();
    write_at(&db.pool, T, &[insert(a, vals(T)), insert(b, vals(T))])
        .await
        .expect("insert");
    let stored_a = get_ids(&db.pool, &[a]).await;
    sqlx::query("UPDATE devicestatus SET modified_at = NULL WHERE id = ?1")
        .bind(b.as_bytes().to_vec())
        .execute(&db.pool)
        .await
        .expect("null stamp");
    let mut tx = WriteTx::begin_for_tests(&db.pool, feed.clone())
        .await
        .expect("begin");
    assert_eq!(delete(&mut tx, &[a, b]).await.expect("delete"), 2);
    tx.commit().await.expect("commit");
    let batch = rx.try_recv().expect("batch");
    assert_eq!(batch.len(), 2);
    let a_event = batch.iter().find(|event| event.id == a).expect("a");
    let b_event = batch.iter().find(|event| event.id == b).expect("b");
    assert_eq!(a_event.op, Op::Delete);
    assert_eq!(a_event.collection, Collection::DeviceStatus);
    assert_eq!(a_event.srv_modified, stored_a[0].modified_at);
    assert_eq!(b_event.srv_modified, None);
    db.close().await;
}

#[tokio::test]
async fn stored_failure_reason_over_char_cap_is_column_decode() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let failure_reason = format!("\0{}", "a".repeat(16400));
    sqlx::query("INSERT INTO devicestatus (id, recorded_at) VALUES (?1, 0)")
        .bind(id.as_bytes().to_vec())
        .execute(&db.pool)
        .await
        .expect("insert parent");
    sqlx::query("INSERT INTO devicestatus_loop (parent_id, failure_reason) VALUES (?1, ?2)")
        .bind(id.as_bytes().to_vec())
        .bind(&failure_reason)
        .execute(&db.pool)
        .await
        .expect("insert over-long failure_reason past CHECK via NUL");

    let mut conn = db.pool.acquire().await.expect("acquire");
    let get_err = get_many(&mut conn, &[id])
        .await
        .expect_err("get_many rejects stored failure_reason");
    match get_err {
        DeviceStatusError::Db(sqlx::Error::ColumnDecode { index, .. }) => {
            assert_eq!(index, "\"failure_reason\"");
        }
        other => panic!("expected DeviceStatusError::Db(ColumnDecode), got {other:?}"),
    }
    drop(conn);
    db.close().await;
}
