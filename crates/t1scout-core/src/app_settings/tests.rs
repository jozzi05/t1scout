use sqlx::SqlitePool;

use super::repo::{
    SELECT_SQL, build_delete_query, build_insert_query, build_replace_query,
    build_soft_delete_query,
};
use super::*;
use crate::change_feed::{ChangeFeed, Collection, Op};
use crate::clock::DriftWarner;
use crate::db::WriteTx;
use crate::id::IdSource;
use crate::row::ids_json;
use crate::test_db;
use crate::time::EpochMillis;

const T: i64 = 1_768_464_000_000;
const LIMIT: i64 = EpochMillis::HTTP_DATE_LIMIT.get();

fn ids() -> IdSource {
    IdSource::sequence(T as u64, 1)
}

fn key(s: &str) -> AppKey {
    AppKey::new(s.to_owned()).expect("app key")
}

fn vals(s: &str) -> AppSettingsValues {
    AppSettingsValues { app_key: key(s) }
}

fn insert(id: CoreId, values: AppSettingsValues) -> AppSettingsWrite {
    AppSettingsWrite::Insert {
        id,
        values,
        validity: Validity::Valid,
    }
}

fn replace(id: CoreId, values: AppSettingsValues) -> AppSettingsWrite {
    AppSettingsWrite::Replace {
        id,
        values,
        validity: Validity::Valid,
    }
}

async fn write_at(
    pool: &SqlitePool,
    now: i64,
    writes: &[AppSettingsWrite],
) -> Result<Vec<AppSettingsWritten>, AppSettingsError> {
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
    sqlx::query_scalar("SELECT count(*) FROM app_settings")
        .fetch_one(pool)
        .await
        .expect("count")
}

async fn read(pool: &SqlitePool, id: CoreId) -> Option<AppSettings> {
    let mut conn = pool.acquire().await.expect("acquire");
    get(&mut conn, id).await.expect("get")
}

async fn query_plan_sql(pool: &SqlitePool, sql: &str) -> String {
    query_plan_bound(pool, sql, None, None).await
}

async fn query_plan_bound(
    pool: &SqlitePool,
    sql: &str,
    json: Option<&str>,
    blob: Option<&[u8]>,
) -> String {
    let placeholders = sql.bytes().filter(|b| *b == b'?').count();
    let mut query = sqlx::query(sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {sql}")));
    if let Some(json) = json {
        query = query.bind(json.to_owned());
        for _ in 1..placeholders {
            query = query.bind(Option::<i64>::None);
        }
    } else if let Some(blob) = blob {
        query = query.bind(blob.to_vec());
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

fn assert_no_scan(plan: &str) {
    assert!(
        plan.lines()
            .all(|line| !line.starts_with("SCAN app_settings")),
        "{plan}"
    );
}

fn assert_pk_search(plan: &str) {
    let prefix = "SEARCH app_settings USING ";
    let suffix = "(id=?)";
    assert!(
        plan.lines()
            .any(|line| line.starts_with(prefix) && line.ends_with(suffix)),
        "{plan}"
    );
    assert_no_scan(plan);
}

#[tokio::test]
async fn app_settings_table_is_strict_with_blob_pk_and_only_pk_index() {
    let db = test_db::open().await;
    let strict: i64 =
        sqlx::query_scalar("SELECT strict FROM pragma_table_list WHERE name = 'app_settings'")
            .fetch_one(&db.pool)
            .await
            .expect("app_settings exists");
    assert_eq!(strict, 1);

    let id_type: String =
        sqlx::query_scalar("SELECT type FROM pragma_table_info('app_settings') WHERE name = 'id'")
            .fetch_one(&db.pool)
            .await
            .expect("id column");
    assert_eq!(id_type, "BLOB");
    let id_pk: i64 =
        sqlx::query_scalar("SELECT pk FROM pragma_table_info('app_settings') WHERE name = 'id'")
            .fetch_one(&db.pool)
            .await
            .expect("id pk");
    assert_eq!(id_pk, 1);

    sqlx::query("INSERT INTO app_settings (id, app_key) VALUES (randomblob(16), 'aaps')")
        .execute(&db.pool)
        .await
        .expect("16-byte id");
    let short = sqlx::query("INSERT INTO app_settings (id, app_key) VALUES (randomblob(15), 'x')")
        .execute(&db.pool)
        .await
        .expect_err("15-byte id");
    assert!(
        short.to_string().contains("CHECK constraint failed"),
        "{short}"
    );

    let indexes: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_index_list('app_settings') ORDER BY name")
            .fetch_all(&db.pool)
            .await
            .expect("index list");
    assert_eq!(indexes, ["sqlite_autoindex_app_settings_1"]);
    db.close().await;
}

#[test]
fn app_key_rejects_empty_and_over_1024_and_accepts_bounds() {
    let empty = AppKey::new(String::new()).expect_err("empty");
    assert_eq!(empty, AppKeyError::Empty);
    assert!(!empty.to_string().contains("secret-app-key"));
    assert!(!format!("{empty:?}").contains("secret-app-key"));

    let at_max = "a".repeat(1024);
    assert_eq!(
        AppKey::new(at_max.clone()).expect("1024").as_str(),
        at_max.as_str()
    );

    let too_long = format!("secret-app-key{}", "x".repeat(1_011));
    assert_eq!(too_long.chars().count(), 1025);
    let err = AppKey::new(too_long.clone()).expect_err("1025");
    assert_eq!(err, AppKeyError::TooLong { max: 1024 });
    assert!(!err.to_string().contains(&too_long));
    assert!(!err.to_string().contains("secret-app-key"));
    assert!(!format!("{err:?}").contains("secret-app-key"));

    let multi = "ą".repeat(1024);
    assert_eq!(multi.chars().count(), 1024);
    assert_eq!(
        AppKey::new(multi.clone())
            .expect("1024 multi-byte")
            .as_str(),
        multi.as_str()
    );
}

#[tokio::test]
async fn app_key_nul_parity_with_sql_check() {
    let db = test_db::open().await;
    let long_nul = format!("\0{}", "x".repeat(1100));
    assert_eq!(
        AppKey::new(long_nul.clone()),
        Err(AppKeyError::TooLong { max: 1024 })
    );
    sqlx::query("INSERT INTO app_settings (id, app_key) VALUES (randomblob(16), ?1)")
        .bind(&long_nul)
        .execute(&db.pool)
        .await
        .expect("SQL CHECK accepts NUL-prefixed long text");

    let short_nul = "\0x";
    assert_eq!(
        AppKey::new(short_nul.to_owned()).expect("NUL x").as_str(),
        short_nul
    );
    sqlx::query("INSERT INTO app_settings (id, app_key) VALUES (randomblob(16), ?1)")
        .bind(short_nul)
        .execute(&db.pool)
        .await
        .expect("SQL CHECK accepts \\0x");

    let empty = sqlx::query("INSERT INTO app_settings (id, app_key) VALUES (randomblob(16), '')")
        .execute(&db.pool)
        .await
        .expect_err("empty app_key");
    assert!(
        empty.to_string().contains("CHECK constraint failed"),
        "{empty}"
    );
    db.close().await;
}

#[tokio::test]
async fn stored_app_key_over_char_cap_is_column_decode() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let long_nul = format!("\0{}", "x".repeat(1100));
    sqlx::query("INSERT INTO app_settings (id, app_key) VALUES (?1, ?2)")
        .bind(id.as_bytes().to_vec())
        .bind(&long_nul)
        .execute(&db.pool)
        .await
        .expect("insert over-long app_key past CHECK via NUL");

    let mut conn = db.pool.acquire().await.expect("acquire");
    let get_err = get(&mut conn, id)
        .await
        .expect_err("get rejects stored app_key");
    match get_err {
        AppSettingsError::Db(sqlx::Error::ColumnDecode { index, .. }) => {
            assert_eq!(index, "app_key");
        }
        other => panic!("expected AppSettingsError::Db(ColumnDecode), got {other:?}"),
    }
    drop(conn);
    db.close().await;
}

#[tokio::test]
async fn stored_nul_app_key_reads_back_exactly() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let short_nul = "\0x";
    sqlx::query("INSERT INTO app_settings (id, app_key) VALUES (?1, ?2)")
        .bind(id.as_bytes().to_vec())
        .bind(short_nul)
        .execute(&db.pool)
        .await
        .expect("insert NUL-containing app_key");

    let row = read(&db.pool, id).await.expect("stored");
    assert_eq!(row.values.app_key.as_str(), "\0x");
    db.close().await;
}

#[tokio::test]
async fn insert_stamps_and_second_write_advances_clock() {
    let db = test_db::open().await;
    let source = ids();
    let id = source.next_id();
    let written = write_at(&db.pool, T, &[insert(id, vals("aaps"))])
        .await
        .expect("insert");
    assert_eq!(
        written,
        vec![AppSettingsWritten {
            stamp: EpochMillis::new(T),
            server_created_at: Some(EpochMillis::new(T)),
        }]
    );
    let row = read(&db.pool, id).await.expect("stored");
    assert_eq!(row.modified_at, Some(EpochMillis::new(T)));
    assert_eq!(row.server_created_at, Some(EpochMillis::new(T)));
    assert_eq!(row.deleted_at, None);
    assert_eq!(row.values.app_key.as_str(), "aaps");

    let second = source.next_id();
    let written = write_at(&db.pool, T, &[insert(second, vals("aaps-state"))])
        .await
        .expect("second");
    assert_eq!(
        written,
        vec![AppSettingsWritten {
            stamp: EpochMillis::new(T + 1),
            server_created_at: Some(EpochMillis::new(T + 1)),
        }]
    );
    let stored = read(&db.pool, second).await.expect("second stored");
    assert_eq!(stored.modified_at, Some(EpochMillis::new(T + 1)));
    assert_eq!(stored.server_created_at, Some(EpochMillis::new(T + 1)));
    assert_eq!(stored.deleted_at, None);
    db.close().await;
}

#[tokio::test]
async fn insert_deleted_sets_deleted_at_to_stamp() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(
        &db.pool,
        T,
        &[AppSettingsWrite::Insert {
            id,
            values: vals("aaps"),
            validity: Validity::Deleted,
        }],
    )
    .await
    .expect("insert deleted");
    assert_eq!(
        read(&db.pool, id).await.expect("stored").deleted_at,
        Some(EpochMillis::new(T))
    );
    db.close().await;
}

#[tokio::test]
async fn replace_keeps_server_created_at_and_replaces_key() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, vals("aaps"))])
        .await
        .expect("insert");
    let written = write_at(&db.pool, T + 10, &[replace(id, vals("imported"))])
        .await
        .expect("replace");
    assert_eq!(
        written,
        vec![AppSettingsWritten {
            stamp: EpochMillis::new(T + 10),
            server_created_at: Some(EpochMillis::new(T)),
        }]
    );
    let row = read(&db.pool, id).await.expect("stored");
    assert_eq!(row.server_created_at, Some(EpochMillis::new(T)));
    assert_eq!(row.modified_at, Some(EpochMillis::new(T + 10)));
    assert_eq!(row.values.app_key.as_str(), "imported");
    db.close().await;
}

#[tokio::test]
async fn mixed_replace_insert_replace_stamps_in_slice_order() {
    let db = test_db::open().await;
    let source = ids();
    let a = source.next_id();
    let b = source.next_id();
    write_at(
        &db.pool,
        T - 20,
        &[insert(a, vals("aaps")), insert(b, vals("aaps-state"))],
    )
    .await
    .expect("seed a and b");
    let c = source.next_id();
    let written = write_at(
        &db.pool,
        T,
        &[
            replace(a, vals("aaps-replaced")),
            insert(c, vals("new-key")),
            replace(b, vals("aaps-state-replaced")),
        ],
    )
    .await
    .expect("mixed write");
    assert_eq!(
        written,
        vec![
            AppSettingsWritten {
                stamp: EpochMillis::new(T),
                server_created_at: Some(EpochMillis::new(T - 20)),
            },
            AppSettingsWritten {
                stamp: EpochMillis::new(T + 1),
                server_created_at: Some(EpochMillis::new(T + 1)),
            },
            AppSettingsWritten {
                stamp: EpochMillis::new(T + 2),
                server_created_at: Some(EpochMillis::new(T - 19)),
            },
        ]
    );

    let row_a = read(&db.pool, a).await.expect("a stored");
    assert_eq!(row_a.modified_at, Some(EpochMillis::new(T)));
    assert_eq!(row_a.server_created_at, Some(EpochMillis::new(T - 20)));
    assert_eq!(row_a.deleted_at, None);
    assert_eq!(row_a.values.app_key.as_str(), "aaps-replaced");

    let row_c = read(&db.pool, c).await.expect("c stored");
    assert_eq!(row_c.modified_at, Some(EpochMillis::new(T + 1)));
    assert_eq!(row_c.server_created_at, Some(EpochMillis::new(T + 1)));
    assert_eq!(row_c.deleted_at, None);
    assert_eq!(row_c.values.app_key.as_str(), "new-key");

    let row_b = read(&db.pool, b).await.expect("b stored");
    assert_eq!(row_b.modified_at, Some(EpochMillis::new(T + 2)));
    assert_eq!(row_b.server_created_at, Some(EpochMillis::new(T - 19)));
    assert_eq!(row_b.deleted_at, None);
    assert_eq!(row_b.values.app_key.as_str(), "aaps-state-replaced");
    db.close().await;
}

#[tokio::test]
async fn replace_valid_clears_deleted_at() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(
        &db.pool,
        T,
        &[AppSettingsWrite::Insert {
            id,
            values: vals("aaps"),
            validity: Validity::Deleted,
        }],
    )
    .await
    .expect("insert deleted");
    write_at(&db.pool, T + 10, &[replace(id, vals("aaps"))])
        .await
        .expect("replace valid");
    assert_eq!(read(&db.pool, id).await.expect("stored").deleted_at, None);
    db.close().await;
}

#[tokio::test]
async fn replace_deleted_keeps_first_deleted_at() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(
        &db.pool,
        T,
        &[AppSettingsWrite::Insert {
            id,
            values: vals("aaps"),
            validity: Validity::Deleted,
        }],
    )
    .await
    .expect("insert deleted");
    write_at(
        &db.pool,
        T + 10,
        &[AppSettingsWrite::Replace {
            id,
            values: vals("aaps"),
            validity: Validity::Deleted,
        }],
    )
    .await
    .expect("replace deleted");
    assert_eq!(
        read(&db.pool, id).await.expect("stored").deleted_at,
        Some(EpochMillis::new(T))
    );
    db.close().await;
}

#[tokio::test]
async fn replace_unknown_is_missing_and_rollback_restores_clock() {
    let db = test_db::open().await;
    let unknown = ids().next_id();
    let result = write_at(&db.pool, T, &[replace(unknown, vals("aaps"))]).await;
    assert!(
        matches!(result, Err(AppSettingsError::Missing)),
        "{result:?}"
    );
    assert_eq!(last(&db.pool).await, 0);
    assert_eq!(count(&db.pool).await, 0);
    db.close().await;
}

#[tokio::test]
async fn soft_delete_sets_deleted_at_and_get_still_returns_row() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, vals("aaps"))])
        .await
        .expect("insert");
    let now = T - 3_600_000;
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let stamps = soft_delete(&mut tx, EpochMillis::new(now), &DriftWarner::new(), &[id])
        .await
        .expect("soft_delete");
    tx.commit().await.expect("commit");
    assert_eq!(stamps, vec![EpochMillis::new(T + 1)]);
    let row = read(&db.pool, id).await.expect("still stored");
    // First soft delete stores `deleted_at` from the stamp (v3-doc-061).
    assert_eq!(row.deleted_at, Some(EpochMillis::new(T + 1)));
    assert_eq!(row.modified_at, Some(EpochMillis::new(T + 1)));
    assert_eq!(row.server_created_at, Some(EpochMillis::new(T)));
    assert!(T + 1 > now);
    db.close().await;
}

#[tokio::test]
async fn soft_delete_twice_keeps_first_deleted_at() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, vals("aaps"))])
        .await
        .expect("insert");
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    soft_delete(
        &mut tx,
        EpochMillis::new(T + 100),
        &DriftWarner::new(),
        &[id],
    )
    .await
    .expect("first");
    tx.commit().await.expect("commit");
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let stamps = soft_delete(
        &mut tx,
        EpochMillis::new(T + 200),
        &DriftWarner::new(),
        &[id],
    )
    .await
    .expect("second");
    tx.commit().await.expect("commit");
    assert_eq!(stamps, vec![EpochMillis::new(T + 200)]);
    let row = read(&db.pool, id).await.expect("stored");
    assert_eq!(row.modified_at, Some(EpochMillis::new(T + 200)));
    assert_eq!(row.deleted_at, Some(EpochMillis::new(T + 100)));
    db.close().await;
}

#[tokio::test]
async fn soft_delete_unknown_is_missing_and_rollback_changes_nothing() {
    let db = test_db::open().await;
    let unknown = ids().next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let missing = soft_delete(
        &mut tx,
        EpochMillis::new(T),
        &DriftWarner::new(),
        &[unknown],
    )
    .await;
    tx.rollback().await.expect("rollback");
    assert!(
        matches!(missing, Err(AppSettingsError::Missing)),
        "{missing:?}"
    );
    assert_eq!(last(&db.pool).await, 0);
    assert_eq!(count(&db.pool).await, 0);
    db.close().await;
}

#[tokio::test]
async fn get_unknown_returns_none() {
    let db = test_db::open().await;
    assert_eq!(read(&db.pool, ids().next_id()).await, None);
    db.close().await;
}

#[tokio::test]
async fn hard_delete_removes_one_row_and_counts() {
    let db = test_db::open().await;
    let source = ids();
    let a = source.next_id();
    let b = source.next_id();
    write_at(
        &db.pool,
        T,
        &[insert(a, vals("aaps")), insert(b, vals("aaps-state"))],
    )
    .await
    .expect("insert");
    let clock = last(&db.pool).await;
    let unknown = source.next_id();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    assert_eq!(delete(&mut tx, &[a]).await.expect("delete one"), 1);
    assert_eq!(delete(&mut tx, &[unknown]).await.expect("unknown"), 0);
    assert_eq!(delete(&mut tx, &[]).await.expect("empty"), 0);
    tx.commit().await.expect("commit");
    assert_eq!(count(&db.pool).await, 1);
    assert!(read(&db.pool, a).await.is_none());
    assert!(read(&db.pool, b).await.is_some());
    assert_eq!(last(&db.pool).await, clock);
    db.close().await;
}

#[tokio::test]
async fn exhausted_clock_rejects_write_and_soft_delete() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, vals("aaps"))])
        .await
        .expect("insert");
    sqlx::query("UPDATE change_clock SET last = ?1")
        .bind(LIMIT - 1)
        .execute(&db.pool)
        .await
        .expect("set last");
    let before = read(&db.pool, id).await.expect("stored");

    let other = IdSource::sequence(T as u64, 2).next_id();
    let write_err = write_at(&db.pool, T, &[insert(other, vals("other"))]).await;
    assert!(
        matches!(write_err, Err(AppSettingsError::ClockExhausted)),
        "{write_err:?}"
    );
    assert_eq!(count(&db.pool).await, 1);
    assert_eq!(read(&db.pool, id).await.expect("unchanged"), before);

    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let delete_err = soft_delete(&mut tx, EpochMillis::new(T), &DriftWarner::new(), &[id]).await;
    tx.rollback().await.expect("rollback");
    assert!(
        matches!(delete_err, Err(AppSettingsError::ClockExhausted)),
        "{delete_err:?}"
    );
    assert_eq!(read(&db.pool, id).await.expect("unchanged"), before);
    assert_eq!(last(&db.pool).await, LIMIT - 1);
    db.close().await;
}

#[tokio::test]
async fn empty_write_and_over_max_skip_the_clock() {
    let db = test_db::open().await;
    assert_eq!(
        write_at(&db.pool, T, &[]).await.expect("empty"),
        Vec::<AppSettingsWritten>::new()
    );
    assert_eq!(last(&db.pool).await, 0);

    let source = ids();
    let over: Vec<AppSettingsWrite> = (0..=MAX_WRITE_APP_SETTINGS)
        .map(|_| insert(source.next_id(), vals("aaps")))
        .collect();
    let result = write_at(&db.pool, T, &over).await;
    assert!(
        matches!(result, Err(AppSettingsError::TooMany)),
        "{result:?}"
    );
    assert_eq!(last(&db.pool).await, 0);
    assert_eq!(count(&db.pool).await, 0);
    db.close().await;
}

#[tokio::test]
async fn soft_delete_over_max_is_too_many() {
    let db = test_db::open().await;
    let source = ids();
    let id = source.next_id();
    write_at(&db.pool, T, &[insert(id, vals("aaps"))])
        .await
        .expect("insert");
    let clock = last(&db.pool).await;
    let before = read(&db.pool, id).await.expect("row");
    let over: Vec<CoreId> = (0..=MAX_WRITE_APP_SETTINGS)
        .map(|_| source.next_id())
        .collect();
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let result = soft_delete(&mut tx, EpochMillis::new(T + 1), &DriftWarner::new(), &over).await;
    tx.rollback().await.expect("rollback");
    assert!(
        matches!(result, Err(AppSettingsError::TooMany)),
        "{result:?}"
    );
    assert_eq!(last(&db.pool).await, clock);
    assert_eq!(count(&db.pool).await, 1);
    assert_eq!(read(&db.pool, id).await.expect("unchanged"), before);
    db.close().await;
}

#[cfg(debug_assertions)]
#[tokio::test]
#[should_panic(expected = "must be unique")]
async fn duplicate_ids_panic_in_debug_write() {
    let db = test_db::open().await;
    let id = ids().next_id();
    let _ = write_at(
        &db.pool,
        T,
        &[insert(id, vals("aaps")), insert(id, vals("loop"))],
    )
    .await;
}

#[cfg(debug_assertions)]
#[tokio::test]
#[should_panic(expected = "must be unique")]
async fn duplicate_ids_panic_in_debug_soft_delete() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, vals("aaps"))])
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

async fn seed_rows(pool: &SqlitePool, n: i64) -> Vec<CoreId> {
    sqlx::query(
        "INSERT INTO app_settings (id, modified_at, server_created_at, app_key)
         WITH RECURSIVE seq(i) AS (
           SELECT 0
           UNION ALL
           SELECT i + 1 FROM seq WHERE i + 1 < ?1
         )
         SELECT unhex(printf('%032x', i)), ?2, ?2, 'synthetic-key' FROM seq",
    )
    .bind(n)
    .bind(T)
    .execute(pool)
    .await
    .expect("populate app_settings");
    sqlx::query_scalar("SELECT id FROM app_settings ORDER BY id")
        .fetch_all(pool)
        .await
        .expect("ids")
}

async fn assert_plans(pool: &SqlitePool, rows: &[CoreId]) {
    let values = vals("synthetic-key");
    let insert_one: Vec<_> = rows
        .iter()
        .take(1)
        .map(|id| (id, &values, Validity::Valid, T))
        .collect();
    let insert_plan = query_plan_sql(pool, &plan_sql(&build_insert_query(&insert_one))).await;
    assert_no_scan(&insert_plan);

    let replace_one: Vec<_> = rows
        .iter()
        .take(1)
        .map(|id| (id, &values, Validity::Valid, T))
        .collect();
    let replace_one_sql = plan_sql(&build_replace_query(&replace_one));
    assert!(
        replace_one_sql.contains("id IN (SELECT column1 FROM v)"),
        "{replace_one_sql}"
    );
    let replace_one_plan = query_plan_sql(pool, &replace_one_sql).await;
    assert_pk_search(&replace_one_plan);

    let replace_fifty: Vec<_> = rows
        .iter()
        .take(50)
        .map(|id| (id, &values, Validity::Valid, T))
        .collect();
    let replace_fifty_sql = plan_sql(&build_replace_query(&replace_fifty));
    assert!(
        replace_fifty_sql.contains("id IN (SELECT column1 FROM v)"),
        "{replace_fifty_sql}"
    );
    let replace_fifty_plan = query_plan_sql(pool, &replace_fifty_sql).await;
    assert_pk_search(&replace_fifty_plan);

    let get_id = rows.first().copied().expect("seeded row");
    let get_plan = query_plan_bound(pool, SELECT_SQL, None, Some(get_id.as_bytes())).await;
    assert_pk_search(&get_plan);

    let soft_one: Vec<_> = rows.iter().take(1).map(|id| (*id, T)).collect();
    let soft_one_sql = plan_sql(&build_soft_delete_query(&soft_one));
    assert!(
        soft_one_sql.contains("id IN (SELECT column1 FROM v)"),
        "{soft_one_sql}"
    );
    let soft_one_plan = query_plan_sql(pool, &soft_one_sql).await;
    assert_pk_search(&soft_one_plan);

    let soft_fifty: Vec<_> = rows.iter().take(50).map(|id| (*id, T)).collect();
    let soft_fifty_sql = plan_sql(&build_soft_delete_query(&soft_fifty));
    assert!(
        soft_fifty_sql.contains("id IN (SELECT column1 FROM v)"),
        "{soft_fifty_sql}"
    );
    let soft_fifty_plan = query_plan_sql(pool, &soft_fifty_sql).await;
    assert_pk_search(&soft_fifty_plan);

    let delete_one = rows.get(..1).expect("one row");
    let delete_one_plan = query_plan_bound(
        pool,
        &plan_sql(&build_delete_query(delete_one)),
        Some(&ids_json(delete_one)),
        None,
    )
    .await;
    assert_pk_search(&delete_one_plan);

    let delete_fifty = rows.get(..50).expect("fifty rows");
    let delete_fifty_plan = query_plan_bound(
        pool,
        &plan_sql(&build_delete_query(delete_fifty)),
        Some(&ids_json(delete_fifty)),
        None,
    )
    .await;
    assert_pk_search(&delete_fifty_plan);
}

#[tokio::test]
async fn explain_query_plans_use_primary_key() {
    let db = test_db::open().await;
    let rows = seed_rows(&db.pool, 2_048).await;
    assert_eq!(rows.len(), 2_048);
    assert_plans(&db.pool, &rows).await;
    sqlx::query("ANALYZE")
        .execute(&db.pool)
        .await
        .expect("ANALYZE");
    assert_plans(&db.pool, &rows).await;
    db.close().await;
}

#[tokio::test]
async fn app_settings_write_shares_the_callers_warner() {
    let db = test_db::open().await;
    let ids = ids();
    write_at(
        &db.pool,
        T + 600_000,
        &[insert(ids.next_id(), vals("aaps"))],
    )
    .await
    .expect("advance clock");

    let warner = DriftWarner::new();
    let now = EpochMillis::new(T);
    let mut tx = WriteTx::begin_for_tests(&db.pool, ChangeFeed::new())
        .await
        .expect("begin");
    let written = write(
        &mut tx,
        now,
        &warner,
        &[insert(ids.next_id(), vals("loop"))],
    )
    .await
    .expect("write");
    tx.commit().await.expect("commit");
    let stamps: Vec<EpochMillis> = written.into_iter().map(|row| row.stamp).collect();
    let last = *stamps.last().expect("stamp");
    assert!(DriftWarner::new().maybe_warn(last, now));
    assert!(!warner.maybe_warn(last, now));
    db.close().await;
}

#[tokio::test]
async fn app_settings_soft_delete_shares_the_callers_warner() {
    let db = test_db::open().await;
    let ids = ids();
    let id = ids.next_id();
    write_at(&db.pool, T + 600_000, &[insert(id, vals("aaps"))])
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
async fn app_settings_soft_delete_emits_delete() {
    let db = test_db::open().await;
    let id = ids().next_id();
    write_at(&db.pool, T, &[insert(id, vals("aaps"))])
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
    assert_eq!(event.collection, Collection::AppSettings);
    assert_eq!(event.op, Op::Delete);
    assert_eq!(event.id, id);
    assert_eq!(event.srv_modified, stamps.first().copied());
    db.close().await;
}

#[tokio::test]
async fn app_settings_hard_delete_returning_carries_last_stored_stamp() {
    let db = test_db::open().await;
    let feed = ChangeFeed::new();
    let mut rx = feed.subscribe();
    let source = ids();
    let a = source.next_id();
    let b = source.next_id();
    write_at(
        &db.pool,
        T,
        &[insert(a, vals("aaps")), insert(b, vals("aaps-state"))],
    )
    .await
    .expect("insert");
    let stored_a = read(&db.pool, a).await.expect("stored");
    sqlx::query("UPDATE app_settings SET modified_at = NULL WHERE id = ?1")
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
    assert_eq!(a_event.collection, Collection::AppSettings);
    assert_eq!(a_event.srv_modified, stored_a.modified_at);
    assert_eq!(b_event.srv_modified, None);
    db.close().await;
}
