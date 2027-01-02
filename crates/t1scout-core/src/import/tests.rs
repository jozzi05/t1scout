use std::num::NonZeroU32;

use sqlx::SqlitePool;

use super::*;
use crate::change_feed::{ChangeEvent, ChangeFeed};
use crate::clock::tick;
use crate::entries::{
    self, Change, Direction, Entry, EntryKind, EntryPatch, EntryValues, EntryWrite,
};
use crate::id::IdSource;
use crate::number::FiniteF64;
use crate::profile::{self, ProfileValues, ProfileWrite};
use crate::row::Validity;
use crate::test_db;
use crate::time::DocInstant;

const T: i64 = 1_768_464_000_000;
/// A source `srvModified` some days before `T`.
const SOURCE: i64 = T - 5 * 86_400_000;
const LIMIT: i64 = EpochMillis::HTTP_DATE_LIMIT.get();
const CEILING: i64 = MAX_IMPORTED_STAMP.get();

fn ids() -> IdSource {
    IdSource::sequence(T as u64, 1)
}

fn ms(value: i64) -> EpochMillis {
    EpochMillis::new(value)
}

fn values() -> EntryValues {
    EntryValues {
        measured_at: DocInstant::new(SOURCE).expect("instant"),
        utc_offset: None,
        kind: Some(EntryKind::Sgv),
        sgv_mgdl: Some(FiniteF64::try_from(100.0).expect("finite")),
        mbg_mgdl: None,
        direction: Some(Direction::Flat),
        trend: None,
        trend_rate: None,
        delta: None,
        noise: None,
        raw_filtered: None,
        raw_unfiltered: None,
        rssi: None,
        device: None,
        cal_slope: None,
        cal_intercept: None,
        cal_scale: None,
        is_calibration: None,
    }
}

fn insert(id: CoreId) -> EntryWrite {
    EntryWrite::Insert {
        id,
        values: values(),
        validity: Validity::Valid,
    }
}

fn stamp(id: CoreId, modified_at: ImportModified) -> ImportStamp {
    ImportStamp {
        id,
        modified_at,
        server_created_at: Some(ms(SOURCE - 1_000)),
        deleted_at: None,
    }
}

async fn begin(pool: &SqlitePool, feed: &ChangeFeed) -> WriteTx {
    WriteTx::begin_for_tests(pool, feed.clone())
        .await
        .expect("begin")
}

/// Writes `writes` through the entries service in an open transaction.
async fn write_entries(tx: &mut WriteTx, writes: &[EntryWrite]) -> Vec<EpochMillis> {
    entries::write(tx, ms(T), &DriftWarner::new(), writes)
        .await
        .expect("entries write")
}

/// Inserts one entry per id and restamps them with `stamps`, in one committed transaction.
async fn import_entries(pool: &SqlitePool, ids: &[CoreId], stamps: &[ImportStamp]) {
    let feed = ChangeFeed::new();
    let mut tx = begin(pool, &feed).await;
    let writes: Vec<EntryWrite> = ids.iter().copied().map(insert).collect();
    write_entries(&mut tx, &writes).await;
    restamp(
        &mut tx,
        ms(T),
        &DriftWarner::new(),
        Collection::Entries,
        stamps,
    )
    .await
    .expect("restamp");
    tx.commit().await.expect("commit");
}

/// Runs `restamp` after writing `ids` in a transaction that is rolled back.
async fn try_restamp(
    pool: &SqlitePool,
    ids: &[CoreId],
    stamps: &[ImportStamp],
) -> Result<(), ImportStampError> {
    let feed = ChangeFeed::new();
    let mut tx = begin(pool, &feed).await;
    let writes: Vec<EntryWrite> = ids.iter().copied().map(insert).collect();
    write_entries(&mut tx, &writes).await;
    let result = restamp(
        &mut tx,
        ms(T),
        &DriftWarner::new(),
        Collection::Entries,
        stamps,
    )
    .await;
    tx.rollback().await.expect("rollback");
    result
}

async fn read(pool: &SqlitePool, id: CoreId) -> Entry {
    let mut conn = pool.acquire().await.expect("acquire");
    entries::get(&mut conn, id)
        .await
        .expect("get")
        .expect("row")
}

async fn last(pool: &SqlitePool) -> i64 {
    clock::last_stamp(pool).await.expect("clock").get()
}

async fn set_last(pool: &SqlitePool, value: i64) {
    sqlx::query("UPDATE change_clock SET last = ?1 WHERE id = 1")
        .bind(value)
        .execute(pool)
        .await
        .expect("set cursor");
}

async fn entry_count(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM entries")
        .fetch_one(pool)
        .await
        .expect("count")
}

#[tokio::test]
async fn restamp_sets_source_stamps_on_an_inserted_row() {
    let db = test_db::open().await;
    let id = ids().next_id();
    import_entries(
        &db.pool,
        &[id],
        &[stamp(id, ImportModified::Set(Some(ms(SOURCE))))],
    )
    .await;
    let row = read(&db.pool, id).await;
    assert_eq!(row.modified_at, Some(ms(SOURCE)));
    assert_eq!(row.server_created_at, Some(ms(SOURCE - 1_000)));
    assert_eq!(row.deleted_at, None);
    db.close().await;
}

#[tokio::test]
async fn restamp_set_none_stores_null_modified_and_created() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let none = ImportStamp {
        id,
        modified_at: ImportModified::Set(None),
        server_created_at: None,
        deleted_at: None,
    };
    import_entries(&db.pool, &[id], &[none]).await;
    let row = read(&db.pool, id).await;
    assert_eq!(row.modified_at, None);
    assert_eq!(row.server_created_at, None);
    db.close().await;
}

#[tokio::test]
async fn restamp_keep_leaves_the_written_stamp_and_sets_created() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let feed = ChangeFeed::new();
    let mut tx = begin(&db.pool, &feed).await;
    let written = write_entries(&mut tx, &[insert(id)]).await;
    restamp(
        &mut tx,
        ms(T),
        &DriftWarner::new(),
        Collection::Entries,
        &[stamp(id, ImportModified::Keep)],
    )
    .await
    .expect("restamp");
    tx.commit().await.expect("commit");
    let row = read(&db.pool, id).await;
    assert_eq!(row.modified_at, Some(written[0]));
    assert_eq!(row.server_created_at, Some(ms(SOURCE - 1_000)));
    db.close().await;
}

#[tokio::test]
async fn restamp_deleted_at_soft_deletes_the_row() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let deleted = ImportStamp {
        deleted_at: Some(ms(SOURCE)),
        ..stamp(id, ImportModified::Set(Some(ms(SOURCE))))
    };
    import_entries(&db.pool, &[id], &[deleted]).await;
    assert_eq!(read(&db.pool, id).await.deleted_at, Some(ms(SOURCE)));
    db.close().await;
}

#[tokio::test]
async fn restamp_replaced_row_gets_source_stamps() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let feed = ChangeFeed::new();
    let mut tx = begin(&db.pool, &feed).await;
    write_entries(&mut tx, &[insert(id)]).await;
    tx.commit().await.expect("commit");

    let mut tx = begin(&db.pool, &feed).await;
    let patch = EntryWrite::Patch {
        id,
        patch: EntryPatch {
            sgv_mgdl: Change::Set(Some(FiniteF64::try_from(120.0).expect("finite"))),
            ..EntryPatch::default()
        },
        validity: Validity::Valid,
    };
    write_entries(&mut tx, &[patch]).await;
    restamp(
        &mut tx,
        ms(T),
        &DriftWarner::new(),
        Collection::Entries,
        &[stamp(id, ImportModified::Set(Some(ms(SOURCE))))],
    )
    .await
    .expect("restamp");
    tx.commit().await.expect("commit");
    let row = read(&db.pool, id).await;
    assert_eq!(row.modified_at, Some(ms(SOURCE)));
    assert_eq!(row.server_created_at, Some(ms(SOURCE - 1_000)));
    db.close().await;
}

#[tokio::test]
async fn restamp_profile_row() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let feed = ChangeFeed::new();
    let mut tx = begin(&db.pool, &feed).await;
    profile::write(
        &mut tx,
        ms(T),
        &DriftWarner::new(),
        &[ProfileWrite::Insert {
            id,
            values: ProfileValues {
                recorded_at: DocInstant::new(SOURCE).expect("instant"),
                valid_from: Some(DocInstant::new(SOURCE).expect("instant")),
                default_store: None,
                units: crate::glucose::GlucoseUnit::MmolL,
                stores: Vec::new(),
            },
            validity: Validity::Valid,
        }],
    )
    .await
    .expect("profile write");
    restamp(
        &mut tx,
        ms(T),
        &DriftWarner::new(),
        Collection::Profile,
        &[stamp(id, ImportModified::Set(Some(ms(SOURCE))))],
    )
    .await
    .expect("restamp");
    tx.commit().await.expect("commit");
    let mut conn = db.pool.acquire().await.expect("acquire");
    let found = modified_at(&mut conn, Collection::Profile, &[id])
        .await
        .expect("modified_at");
    assert_eq!(found, vec![(id, Some(ms(SOURCE)))]);
    drop(conn);
    db.close().await;
}

const ALL: [Collection; 7] = [
    Collection::Entries,
    Collection::Treatments,
    Collection::DeviceStatus,
    Collection::Profile,
    Collection::Activity,
    Collection::AppSettings,
    Collection::Food,
];

#[tokio::test]
async fn every_collection_table_has_the_three_stamp_columns() {
    let db = test_db::open().await;
    for collection in ALL {
        let columns: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM pragma_table_info(?1) \
             WHERE name IN ('id', 'modified_at', 'server_created_at', 'deleted_at') ORDER BY name",
        )
        .bind(collection.table())
        .fetch_all(&db.pool)
        .await
        .expect("table info");
        assert_eq!(
            columns,
            ["deleted_at", "id", "modified_at", "server_created_at"],
            "{collection:?}"
        );
    }
    db.close().await;
}

#[test]
fn collection_table_matches_audit_subject() {
    for collection in ALL {
        assert_eq!(
            collection.table(),
            crate::audit::AuditSubject::from(collection).as_str()
        );
    }
}

#[tokio::test]
async fn restamp_empty_runs_no_sql() {
    let db = test_db::open().await;
    let feed = ChangeFeed::new();
    let mut tx = begin(&db.pool, &feed).await;
    // With the clock row gone, any statement of the restamp would fail.
    sqlx::query("DELETE FROM change_clock")
        .execute(&mut *tx)
        .await
        .expect("delete clock row");
    restamp(
        &mut tx,
        ms(T),
        &DriftWarner::new(),
        Collection::Entries,
        &[],
    )
    .await
    .expect("empty restamp");
    tx.rollback().await.expect("rollback");
    db.close().await;
}

#[tokio::test]
async fn restamp_over_the_cap_is_too_many() {
    let db = test_db::open().await;
    let ids = ids();
    let stamps: Vec<ImportStamp> = (0..=MAX_RESTAMP_ROWS)
        .map(|_| stamp(ids.next_id(), ImportModified::Keep))
        .collect();
    let result = try_restamp(&db.pool, &[], &stamps).await;
    assert!(
        matches!(result, Err(ImportStampError::TooMany)),
        "{result:?}"
    );
    db.close().await;
}

#[tokio::test]
async fn restamp_negative_modified_is_out_of_range() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let result = try_restamp(
        &db.pool,
        &[id],
        &[stamp(id, ImportModified::Set(Some(ms(-1))))],
    )
    .await;
    assert!(
        matches!(result, Err(ImportStampError::OutOfRange)),
        "{result:?}"
    );
    db.close().await;
}

#[tokio::test]
async fn restamp_modified_at_the_import_ceiling_is_out_of_range() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let at_ceiling = try_restamp(
        &db.pool,
        &[id],
        &[stamp(id, ImportModified::Set(Some(ms(CEILING))))],
    )
    .await;
    assert!(
        matches!(at_ceiling, Err(ImportStampError::OutOfRange)),
        "{at_ceiling:?}"
    );
    try_restamp(
        &db.pool,
        &[id],
        &[stamp(id, ImportModified::Set(Some(ms(CEILING - 1))))],
    )
    .await
    .expect("one below the ceiling is accepted");
    db.close().await;
}

#[tokio::test]
async fn restamp_created_at_http_date_limit_is_out_of_range() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let at_limit = ImportStamp {
        server_created_at: Some(ms(LIMIT)),
        ..stamp(id, ImportModified::Keep)
    };
    let result = try_restamp(&db.pool, &[id], &[at_limit]).await;
    assert!(
        matches!(result, Err(ImportStampError::OutOfRange)),
        "{result:?}"
    );

    // Above the import ceiling but below the HTTP limit: stored, and the clock does not move.
    let before = last(&db.pool).await;
    let above_ceiling = ImportStamp {
        server_created_at: Some(ms(CEILING + 1)),
        ..stamp(id, ImportModified::Set(Some(ms(SOURCE))))
    };
    import_entries(&db.pool, &[id], &[above_ceiling]).await;
    assert_eq!(
        read(&db.pool, id).await.server_created_at,
        Some(ms(CEILING + 1))
    );
    assert!(
        last(&db.pool).await < CEILING,
        "the clock must not follow srvCreated"
    );
    assert!(last(&db.pool).await >= before);
    db.close().await;
}

#[tokio::test]
async fn restamp_deleted_at_http_date_limit_is_out_of_range() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let at_limit = ImportStamp {
        deleted_at: Some(ms(LIMIT)),
        ..stamp(id, ImportModified::Keep)
    };
    let result = try_restamp(&db.pool, &[id], &[at_limit]).await;
    assert!(
        matches!(result, Err(ImportStampError::OutOfRange)),
        "{result:?}"
    );
    let below = ImportStamp {
        deleted_at: Some(ms(LIMIT - 1)),
        ..stamp(id, ImportModified::Keep)
    };
    try_restamp(&db.pool, &[id], &[below])
        .await
        .expect("one below the limit is accepted");
    db.close().await;
}

#[tokio::test]
async fn restamp_duplicate_id_is_refused_before_sql() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let feed = ChangeFeed::new();
    let mut tx = begin(&db.pool, &feed).await;
    write_entries(&mut tx, &[insert(id)]).await;
    sqlx::query("DELETE FROM change_clock")
        .execute(&mut *tx)
        .await
        .expect("delete clock row");
    let result = restamp(
        &mut tx,
        ms(T),
        &DriftWarner::new(),
        Collection::Entries,
        &[
            stamp(id, ImportModified::Keep),
            stamp(id, ImportModified::Keep),
        ],
    )
    .await;
    assert!(
        matches!(result, Err(ImportStampError::DuplicateId)),
        "{result:?}"
    );
    tx.rollback().await.expect("rollback");
    db.close().await;
}

#[tokio::test]
async fn restamp_row_not_written_in_this_transaction_is_refused() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let feed = ChangeFeed::new();
    let mut tx = begin(&db.pool, &feed).await;
    write_entries(&mut tx, &[insert(id)]).await;
    tx.commit().await.expect("commit");
    let original = read(&db.pool, id).await;

    let result = try_restamp(
        &db.pool,
        &[],
        &[stamp(id, ImportModified::Set(Some(ms(SOURCE))))],
    )
    .await;
    assert!(
        matches!(result, Err(ImportStampError::NotWrittenHere)),
        "{result:?}"
    );
    assert_eq!(read(&db.pool, id).await, original);
    db.close().await;
}

#[tokio::test]
async fn restamp_row_of_another_collection_is_refused() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let feed = ChangeFeed::new();
    let mut tx = begin(&db.pool, &feed).await;
    write_entries(&mut tx, &[insert(id)]).await;
    let result = restamp(
        &mut tx,
        ms(T),
        &DriftWarner::new(),
        Collection::Treatments,
        &[stamp(id, ImportModified::Keep)],
    )
    .await;
    assert!(
        matches!(result, Err(ImportStampError::NotWrittenHere)),
        "{result:?}"
    );
    tx.rollback().await.expect("rollback");
    db.close().await;
}

#[tokio::test]
async fn restamp_spanning_two_chunks_updates_every_row() {
    const ROWS: usize = 1_700;
    const { assert!(ROWS > RESTAMP_ROWS_PER_CHUNK) };
    let db = test_db::open().await;
    let source = ids();
    let ids: Vec<CoreId> = (0..ROWS).map(|_| source.next_id()).collect();
    let stamps: Vec<ImportStamp> = ids
        .iter()
        .zip(0_i64..)
        .map(|(id, i)| stamp(*id, ImportModified::Set(Some(ms(SOURCE + i)))))
        .collect();
    import_entries(&db.pool, &ids, &stamps).await;
    let restamped: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM entries WHERE modified_at BETWEEN ?1 AND ?2 AND server_created_at = ?3",
    )
    .bind(SOURCE)
    .bind(SOURCE + ROWS as i64 - 1)
    .bind(SOURCE - 1_000)
    .fetch_one(&db.pool)
    .await
    .expect("count");
    assert_eq!(restamped, ROWS as i64);
    assert_eq!(
        read(&db.pool, ids[ROWS - 1]).await.modified_at,
        Some(ms(SOURCE + ROWS as i64 - 1))
    );
    db.close().await;
}

#[tokio::test]
async fn restamp_rewrites_the_pending_event_stamp() {
    let db = test_db::open().await;
    let source = ids();
    let (with_stamp, without) = (source.next_id(), source.next_id());
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let mut tx = begin(&db.pool, &feed).await;
    write_entries(&mut tx, &[insert(with_stamp), insert(without)]).await;
    restamp(
        &mut tx,
        ms(T),
        &DriftWarner::new(),
        Collection::Entries,
        &[
            stamp(with_stamp, ImportModified::Set(Some(ms(SOURCE)))),
            stamp(without, ImportModified::Set(None)),
        ],
    )
    .await
    .expect("restamp");
    tx.commit().await.expect("commit");
    let batch = rx.try_recv().expect("batch");
    let stamps: Vec<(CoreId, Option<EpochMillis>)> = batch
        .iter()
        .map(|event| (event.id, event.srv_modified))
        .collect();
    assert_eq!(stamps, [(with_stamp, Some(ms(SOURCE))), (without, None)]);
    db.close().await;
}

#[tokio::test]
async fn restamp_keep_leaves_the_pending_event_stamp() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let mut tx = begin(&db.pool, &feed).await;
    let written = write_entries(&mut tx, &[insert(id)]).await;
    restamp(
        &mut tx,
        ms(T),
        &DriftWarner::new(),
        Collection::Entries,
        &[stamp(id, ImportModified::Keep)],
    )
    .await
    .expect("restamp");
    tx.commit().await.expect("commit");
    let batch = rx.try_recv().expect("batch");
    let events: Vec<ChangeEvent> = batch.to_vec();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].srv_modified, Some(written[0]));
    db.close().await;
}

#[tokio::test]
async fn restamp_raises_the_clock_to_the_largest_source_stamp() {
    let db = test_db::open().await;
    let source = ids();
    let (a, b) = (source.next_id(), source.next_id());
    let ahead = T + 3_600_000;
    import_entries(
        &db.pool,
        &[a, b],
        &[
            stamp(a, ImportModified::Set(Some(ms(ahead)))),
            stamp(b, ImportModified::Set(Some(ms(SOURCE)))),
        ],
    )
    .await;
    assert_eq!(last(&db.pool).await, ahead);

    let id = source.next_id();
    let feed = ChangeFeed::new();
    let mut tx = begin(&db.pool, &feed).await;
    let next = write_entries(&mut tx, &[insert(id)]).await;
    tx.commit().await.expect("commit");
    assert!(
        next[0].get() > ahead,
        "the next write must sort after the import"
    );
    db.close().await;
}

#[tokio::test]
async fn restamp_never_lowers_the_clock() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let cursor = T + 10_000_000;
    set_last(&db.pool, cursor).await;
    import_entries(
        &db.pool,
        &[id],
        &[stamp(id, ImportModified::Set(Some(ms(SOURCE))))],
    )
    .await;
    // The entries write itself ticked once above the cursor.
    assert_eq!(last(&db.pool).await, cursor + 1);
    db.close().await;
}

#[tokio::test]
async fn a_full_tick_succeeds_after_raising_to_the_largest_allowed_stamp() {
    let db = test_db::open().await;
    let id = ids().next_id();
    import_entries(
        &db.pool,
        &[id],
        &[stamp(id, ImportModified::Set(Some(ms(CEILING - 1))))],
    )
    .await;
    assert_eq!(last(&db.pool).await, CEILING - 1);
    let mut tx = db.pool.begin_with("BEGIN IMMEDIATE").await.expect("begin");
    let stamps = tick(
        &mut tx,
        ms(T),
        NonZeroU32::new(MAX_STAMPS_PER_TICK).expect("non-zero"),
        &DriftWarner::new(),
    )
    .await
    .expect("a full tick fits after the highest import");
    assert_eq!(stamps.first().get(), CEILING);
    tx.rollback().await.expect("rollback");
    db.close().await;
}

#[tokio::test]
async fn restamp_rolled_back_leaves_clock_and_rows() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let before = last(&db.pool).await;
    try_restamp(
        &db.pool,
        &[id],
        &[stamp(id, ImportModified::Set(Some(ms(T + 3_600_000))))],
    )
    .await
    .expect("restamp");
    assert_eq!(last(&db.pool).await, before);
    assert_eq!(entry_count(&db.pool).await, 0);
    db.close().await;
}

#[tokio::test]
async fn raise_reports_a_source_clock_ahead_to_the_drift_warner() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let warner = DriftWarner::new();
    let feed = ChangeFeed::new();
    let mut tx = begin(&db.pool, &feed).await;
    write_entries(&mut tx, &[insert(id)]).await;
    let ahead = ms(T + 2 * crate::clock::DRIFT_WARN_THRESHOLD_MS);
    restamp(
        &mut tx,
        ms(T),
        &warner,
        Collection::Entries,
        &[stamp(id, ImportModified::Set(Some(ahead)))],
    )
    .await
    .expect("restamp");
    tx.rollback().await.expect("rollback");
    // The raise already warned for this drift, so the same warner stays quiet; a fresh one would warn.
    assert!(!warner.maybe_warn(ahead, ms(T)));
    assert!(DriftWarner::new().maybe_warn(ahead, ms(T)));
    db.close().await;
}

async fn populate(pool: &SqlitePool, n: i64) {
    sqlx::query(
        "INSERT INTO entries (id, measured_at, modified_at, server_created_at, kind, sgv_mgdl)
         WITH RECURSIVE seq(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM seq WHERE i + 1 < ?1)
         SELECT unhex(printf('%032x', i)), ?2, ?2, ?2, 'sgv', 100.0 FROM seq",
    )
    .bind(n)
    .bind(T)
    .execute(pool)
    .await
    .expect("populate entries");
}

async fn analyze(pool: &SqlitePool) {
    sqlx::query("ANALYZE").execute(pool).await.expect("ANALYZE");
}

fn dummy_id(i: usize) -> CoreId {
    let mut bytes = [0_u8; 16];
    bytes[8..].copy_from_slice(&u64::try_from(i).expect("small").to_be_bytes());
    CoreId::from_bytes(bytes)
}

/// EXPLAIN QUERY PLAN of the production statement, every bind NULL (the plan does not depend on the values).
async fn plan(pool: &SqlitePool, query: &QueryBuilder<Sqlite>, binds: usize) -> String {
    let sql = format!("EXPLAIN QUERY PLAN {}", query.sql().as_str());
    let mut explain = sqlx::query(sqlx::AssertSqlSafe(sql));
    for _ in 0..binds {
        explain = explain.bind(Option::<i64>::None);
    }
    let rows = explain.fetch_all(pool).await.expect("EXPLAIN QUERY PLAN");
    let details: Vec<String> = rows
        .iter()
        .map(|row| sqlx::Row::get(row, "detail"))
        .collect();
    details.join("\n")
}

fn assert_pk_search(plan: &str) {
    assert!(
        plan.lines()
            .any(|line| line.starts_with("SEARCH entries USING ")
                && line.ends_with("sqlite_autoindex_entries_1 (id=?)")),
        "{plan}"
    );
    assert!(
        !plan.lines().any(|line| line.starts_with("SCAN entries")),
        "{plan}"
    );
}

#[tokio::test]
async fn restamp_plan_searches_the_primary_key() {
    let db = test_db::open().await;
    populate(&db.pool, 2_000).await;
    for analyzed in [false, true] {
        if analyzed {
            analyze(&db.pool).await;
        }
        for rows in [RESTAMP_ROWS_PER_CHUNK, 10, 1] {
            let stamps: Vec<ImportStamp> = (0..rows)
                .map(|i| stamp(dummy_id(i), ImportModified::Keep))
                .collect();
            let query = restamp_query(Collection::Entries, &stamps);
            assert_pk_search(&plan(&db.pool, &query, rows * RESTAMP_BINDS_PER_ROW).await);
        }
    }
    db.close().await;
}

#[tokio::test]
async fn modified_at_returns_stamps_and_skips_unknown_ids() {
    let db = test_db::open().await;
    let source = ids();
    let (known, unknown) = (source.next_id(), source.next_id());
    import_entries(
        &db.pool,
        &[known],
        &[stamp(known, ImportModified::Set(Some(ms(SOURCE))))],
    )
    .await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let found = modified_at(&mut conn, Collection::Entries, &[unknown, known])
        .await
        .expect("modified_at");
    assert_eq!(found, vec![(known, Some(ms(SOURCE)))]);
    assert!(
        modified_at(&mut conn, Collection::Entries, &[])
            .await
            .expect("empty")
            .is_empty()
    );
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn modified_at_null_is_none() {
    let db = test_db::open().await;
    let id = ids().next_id();
    import_entries(&db.pool, &[id], &[stamp(id, ImportModified::Set(None))]).await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    let found = modified_at(&mut conn, Collection::Entries, &[id])
        .await
        .expect("modified_at");
    assert_eq!(found, vec![(id, None)]);
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn modified_at_plan_searches_the_primary_key() {
    let db = test_db::open().await;
    populate(&db.pool, 2_000).await;
    for analyzed in [false, true] {
        if analyzed {
            analyze(&db.pool).await;
        }
        let ids: Vec<CoreId> = (0..10).map(dummy_id).collect();
        let query = modified_at_query(Collection::Entries, &ids);
        assert_pk_search(&plan(&db.pool, &query, 1).await);
    }
    db.close().await;
}
