//! Age delete of device status: chunks, audit, cascade, index plan, feed.

use std::time::Instant;

use sqlx::SqlitePool;

use super::query::{DEVICESTATUS_FIELDS, DeviceStatusColumn, DeviceStatusTable};
use super::{DeviceStatusError, delete_older_than};
use crate::audit::{TEST_AUDIT_AT, test_audit_context};
use crate::change_feed::{ChangeFeed, Collection, Op};
use crate::clock::DriftWarner;
use crate::db::WriteTx;
use crate::id::{CoreId, IdSource};
use crate::query::test_support::{assert_table_contract, explain_delete_where};
use crate::query::{CHUNK_PAUSE, CmpOp, Field, Filter, MAX_DELETE_ROWS, NoExt, QueryError, Value};
use crate::row::Validity;
use crate::test_db::{self, TestDb};
use crate::time::{DocInstant, EpochMillis};

use super::{
    DeviceStatusValues, DeviceStatusWrite, LoopValues, OpenapsValues, PumpValues, UploaderValues,
    write,
};

const T: i64 = 1_768_464_000_000;
const OLD: i64 = T;
const CUTOFF: i64 = T + 1_000;
const NEW: i64 = T + 2_000;
const MARKER: i64 = T + 500;
const PLAN_ROWS: i64 = 6_000;
const PARTIAL_CHUNK: u32 = 10;

fn cutoff() -> EpochMillis {
    EpochMillis::new(CUTOFF)
}

fn instant(ms: i64) -> DocInstant {
    DocInstant::new(ms).expect("instant in range")
}

async fn count_sql(pool: &SqlitePool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(pool)
        .await
        .expect("count")
}

async fn insert_rows(pool: &SqlitePool, count: i64, recorded_at: i64, id_base: i64) {
    sqlx::query(
        "WITH RECURSIVE seq(n) AS (
             SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < ?1
         )
         INSERT INTO devicestatus (id, modified_at, server_created_at, deleted_at, recorded_at)
         SELECT CAST(printf('%016d', ?2 + n) AS BLOB), ?3, ?3, NULL, ?4 FROM seq",
    )
    .bind(count)
    .bind(id_base)
    .bind(T)
    .bind(recorded_at)
    .execute(pool)
    .await
    .expect("insert rows");
}

async fn mark_newest_old(pool: &SqlitePool) {
    sqlx::query(
        "UPDATE devicestatus SET recorded_at = ?1
         WHERE id = (SELECT id FROM devicestatus WHERE recorded_at = ?2 ORDER BY id DESC LIMIT 1)",
    )
    .bind(MARKER)
    .bind(OLD)
    .execute(pool)
    .await
    .expect("mark newest old");
}

async fn delete_old(db: &TestDb, feed: ChangeFeed) -> Result<u64, DeviceStatusError> {
    delete_older_than(
        &db.pool,
        feed,
        test_audit_context(),
        TEST_AUDIT_AT,
        cutoff(),
    )
    .await
}

async fn audit_delete_rows(pool: &SqlitePool) -> Vec<(i64, i64)> {
    sqlx::query_as(
        "SELECT count, length(document_ids) FROM audit_log
         WHERE action = 'delete_by_filter' AND subject = 'devicestatus' ORDER BY id",
    )
    .fetch_all(pool)
    .await
    .expect("audit")
}

fn age_filter() -> Filter<Field<DeviceStatusColumn, crate::query::NoColumn>> {
    Filter::Cmp {
        col: Field::Core(DeviceStatusColumn::RecordedAt),
        op: CmpOp::Lt,
        value: Value::Instant(cutoff()),
    }
}

fn assert_recorded_at_plan(plan: &str) {
    assert!(
        plan.contains("SEARCH d USING COVERING INDEX devicestatus_recorded_at (recorded_at<?)"),
        "{plan}"
    );
    assert!(!plan.contains("SCAN d"), "{plan}");
    assert!(!plan.contains("SCAN devicestatus"), "{plan}");
}

async fn explain_age_delete(pool: &SqlitePool, max_rows: u32) -> String {
    let mut conn = pool.acquire().await.expect("acquire");
    let plan =
        explain_delete_where::<NoExt<DeviceStatusTable>>(&mut conn, &age_filter(), max_rows).await;
    drop(conn);
    plan
}

async fn insert_parent_with_children(pool: &SqlitePool, id: CoreId, recorded_at: i64, ns_id: &str) {
    let values = DeviceStatusValues {
        recorded_at: instant(recorded_at),
        utc_offset: None,
        device: None,
        uploader: Some(UploaderValues { battery: None }),
        pump: Some(PumpValues {
            reservoir: None,
            battery_percent: None,
            clock: None,
        }),
        loop_status: Some(LoopValues {
            iob: None,
            cob: None,
            enacted: false,
            enacted_at: None,
            failure_reason: None,
        }),
        openaps: Some(OpenapsValues { iob: None }),
    };
    let mut tx = WriteTx::begin_for_tests(pool, ChangeFeed::new())
        .await
        .expect("begin");
    write(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[DeviceStatusWrite::Insert {
            id,
            values,
            validity: Validity::Valid,
        }],
    )
    .await
    .expect("write");
    tx.commit().await.expect("commit");
    sqlx::query(
        "INSERT INTO ns_devicestatus (devicestatus_id, ns_id, id_kind, original)
         VALUES (?1, ?2, 0, jsonb('{}'))",
    )
    .bind(id.as_bytes().as_slice())
    .bind(ns_id)
    .execute(pool)
    .await
    .expect("ns");
}

async fn child_parent_count(pool: &SqlitePool, table: &str, id: CoreId) -> i64 {
    let sql = format!("SELECT count(*) FROM {table} WHERE parent_id = ?1");
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(id.as_bytes().as_slice())
        .fetch_one(pool)
        .await
        .expect("child")
}

#[tokio::test]
async fn delete_older_than_removes_more_than_one_chunk() {
    let db = test_db::open().await;
    insert_rows(&db.pool, 5_001, OLD, 0).await;
    insert_rows(&db.pool, 3, NEW, 100_000).await;
    let started = Instant::now();
    let deleted = delete_old(&db, ChangeFeed::new()).await.expect("delete");
    assert!(
        started.elapsed() >= CHUNK_PAUSE,
        "5 001 rows take at least one CHUNK_PAUSE"
    );
    assert_eq!(deleted, 5_001);
    assert_eq!(
        count_sql(&db.pool, "SELECT count(*) FROM devicestatus").await,
        3
    );
    let audit = audit_delete_rows(&db.pool).await;
    assert_eq!(audit, vec![(5_000, 16 * 5_000), (1, 16)]);
    db.close().await;
}

#[tokio::test]
async fn delete_older_than_keeps_row_at_cutoff() {
    let db = test_db::open().await;
    insert_rows(&db.pool, 1, CUTOFF - 1, 0).await;
    insert_rows(&db.pool, 1, CUTOFF, 10).await;
    let deleted = delete_old(&db, ChangeFeed::new()).await.expect("delete");
    assert_eq!(deleted, 1);
    let left: Vec<i64> = sqlx::query_scalar("SELECT recorded_at FROM devicestatus")
        .fetch_all(&db.pool)
        .await
        .expect("left");
    assert_eq!(left, vec![CUTOFF]);
    db.close().await;
}

#[tokio::test]
async fn delete_older_than_removes_child_and_companion_rows() {
    let db = test_db::open().await;
    let ids = IdSource::sequence(T as u64, 1);
    let gone = ids.next_id();
    let kept = ids.next_id();
    insert_parent_with_children(&db.pool, gone, OLD, "aaaaaaaaaaaaaaaaaaaaaaaa").await;
    insert_parent_with_children(&db.pool, kept, NEW, "bbbbbbbbbbbbbbbbbbbbbbbb").await;
    let deleted = delete_old(&db, ChangeFeed::new()).await.expect("delete");
    assert_eq!(deleted, 1);
    for table in [
        "devicestatus_uploader",
        "devicestatus_pump",
        "devicestatus_loop",
        "devicestatus_openaps",
    ] {
        assert_eq!(
            child_parent_count(&db.pool, table, gone).await,
            0,
            "{table}"
        );
        assert_eq!(
            child_parent_count(&db.pool, table, kept).await,
            1,
            "{table}"
        );
    }
    let ns_gone: i64 =
        sqlx::query_scalar("SELECT count(*) FROM ns_devicestatus WHERE devicestatus_id = ?1")
            .bind(gone.as_bytes().as_slice())
            .fetch_one(&db.pool)
            .await
            .expect("ns gone");
    let ns_kept: i64 =
        sqlx::query_scalar("SELECT count(*) FROM ns_devicestatus WHERE devicestatus_id = ?1")
            .bind(kept.as_bytes().as_slice())
            .fetch_one(&db.pool)
            .await
            .expect("ns kept");
    assert_eq!(ns_gone, 0);
    assert_eq!(ns_kept, 1);
    db.close().await;
}

#[tokio::test]
async fn delete_older_than_deletes_soft_deleted_old_rows() {
    let db = test_db::open().await;
    insert_rows(&db.pool, 1, OLD, 0).await;
    sqlx::query("UPDATE devicestatus SET deleted_at = ?1")
        .bind(T)
        .execute(&db.pool)
        .await
        .expect("soft delete");
    let deleted = delete_old(&db, ChangeFeed::new()).await.expect("delete");
    assert_eq!(deleted, 1);
    assert_eq!(
        count_sql(&db.pool, "SELECT count(*) FROM devicestatus").await,
        0
    );
    db.close().await;
}

#[tokio::test]
async fn delete_older_than_failed_chunk_keeps_committed_chunks() {
    let db = test_db::open().await;
    insert_rows(&db.pool, 5_001, OLD, 0).await;
    mark_newest_old(&db.pool).await;
    sqlx::query(
        "CREATE TRIGGER fail_second_chunk BEFORE DELETE ON devicestatus
         WHEN old.recorded_at = 1768464000500 BEGIN SELECT RAISE(ABORT, 't'); END",
    )
    .execute(&db.pool)
    .await
    .expect("trigger");
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let err = delete_old(&db, feed).await.expect_err("chunk 2 fails");
    assert!(
        matches!(err, DeviceStatusError::Query(QueryError::Db(_))),
        "{err:?}"
    );
    assert_eq!(
        count_sql(&db.pool, "SELECT count(*) FROM devicestatus").await,
        1
    );
    let marked: i64 =
        sqlx::query_scalar("SELECT count(*) FROM devicestatus WHERE recorded_at = ?1")
            .bind(MARKER)
            .fetch_one(&db.pool)
            .await
            .expect("marked");
    assert_eq!(marked, 1);
    let audit = audit_delete_rows(&db.pool).await;
    assert_eq!(audit, vec![(5_000, 16 * 5_000)]);
    let batch = rx.try_recv().expect("first chunk batch");
    assert_eq!(batch.len(), 5_000);
    assert!(rx.try_recv().is_err());
    let fk: Vec<(String,)> = sqlx::query_as("PRAGMA foreign_key_check")
        .fetch_all(&db.pool)
        .await
        .expect("fk");
    assert!(fk.is_empty(), "{fk:?}");
    let integrity: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(&db.pool)
        .await
        .expect("integrity");
    assert_eq!(integrity, "ok");
    db.close().await;
}

#[tokio::test]
async fn delete_older_than_uses_recorded_at_index() {
    let db = test_db::open().await;
    insert_rows(&db.pool, PLAN_ROWS, OLD, 0).await;
    insert_rows(&db.pool, 3, NEW, 100_000).await;
    assert_recorded_at_plan(&explain_age_delete(&db.pool, MAX_DELETE_ROWS).await);
    assert_recorded_at_plan(&explain_age_delete(&db.pool, PARTIAL_CHUNK).await);
    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    assert_recorded_at_plan(&explain_age_delete(&db.pool, MAX_DELETE_ROWS).await);
    assert_recorded_at_plan(&explain_age_delete(&db.pool, PARTIAL_CHUNK).await);
    db.close().await;
}

#[tokio::test]
async fn delete_older_than_with_nothing_old_writes_no_audit_row() {
    let db = test_db::open().await;
    insert_rows(&db.pool, 3, NEW, 0).await;
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let deleted = delete_old(&db, feed).await.expect("delete");
    assert_eq!(deleted, 0);
    assert!(audit_delete_rows(&db.pool).await.is_empty());
    assert!(rx.try_recv().is_err());
    db.close().await;
}

#[tokio::test]
async fn delete_older_than_publishes_two_feed_batches_after_commit() {
    let db = test_db::open().await;
    insert_rows(&db.pool, 5_001, OLD, 0).await;
    insert_rows(&db.pool, 3, NEW, 100_000).await;
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let deleted = delete_old(&db, feed).await.expect("delete");
    assert_eq!(deleted, 5_001);
    let first = rx.try_recv().expect("first batch");
    let second = rx.try_recv().expect("second batch");
    assert_eq!(first.len(), 5_000);
    assert_eq!(second.len(), 1);
    for event in first.iter().chain(second.iter()) {
        assert_eq!(event.op, Op::Delete);
        assert_eq!(event.collection, Collection::DeviceStatus);
    }
    assert!(rx.try_recv().is_err());
    db.close().await;
}

#[tokio::test]
async fn device_status_table_contract() {
    let db = test_db::open().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    assert_table_contract::<DeviceStatusTable>(&mut conn, &DEVICESTATUS_FIELDS).await;
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn delete_older_than_exact_multiple_of_chunk() {
    let db = test_db::open().await;
    insert_rows(&db.pool, 10_000, OLD, 0).await;
    let started = Instant::now();
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let deleted = delete_old(&db, feed).await.expect("delete");
    assert!(
        started.elapsed() >= CHUNK_PAUSE * 2,
        "10 000 rows take at least two CHUNK_PAUSE waits"
    );
    assert_eq!(deleted, 10_000);
    assert_eq!(
        count_sql(&db.pool, "SELECT count(*) FROM devicestatus").await,
        0
    );
    let audit = audit_delete_rows(&db.pool).await;
    assert_eq!(audit, vec![(5_000, 16 * 5_000), (5_000, 16 * 5_000)]);
    let first = rx.try_recv().expect("first batch");
    let second = rx.try_recv().expect("second batch");
    assert_eq!(first.len(), 5_000);
    assert_eq!(second.len(), 5_000);
    assert!(rx.try_recv().is_err());
    db.close().await;
}
