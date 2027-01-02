//! The KD-97 migration (`*_drop_record_credentials.sql`): top-level `token` / `secret` leave every stored `extra`
//! and device-status `original`; other keys keep their order; a row left empty becomes NULL (`original` `{}`);
//! rows without them are not rewritten. Generated values only.
//!
//! The rows are seeded on one connection with foreign keys off: the statement under test only reads and writes
//! the JSON column, so the core parent rows would add nothing but setup.

use sqlx::SqliteConnection;
use t1scout_core::test_db::{self, migration_files};

const EXTRA_TABLES: [(&str, &str); 8] = [
    ("ns_entries", "entry_id"),
    ("ns_treatments", "treatment_id"),
    ("ns_profile", "profile_id"),
    ("ns_profile_store", "profile_id"),
    ("ns_profile_schedule", "profile_id"),
    ("ns_activity", "activity_id"),
    ("ns_food", "food_id"),
    ("ns_app_settings", "app_settings_id"),
];

const ONLY: &str = r#"{"token":"tok-canary-537","secret":"sec-canary-537"}"#;
const MIXED: &str =
    r#"{"z":1,"token":"tok-canary-537","a":{"token":"nested"},"secret":"sec-canary-537","m":[1]}"#;
const MIXED_AFTER: &str = r#"{"z":1,"a":{"token":"nested"},"m":[1]}"#;
const CLEAN: &str = r#"{"b":1,"a":2}"#;
/// `json(NULL)`, `hex(NULL)`: SQLite's `hex` of NULL is the empty string.
const NULL: (Option<String>, Option<String>) = (None, Some(String::new()));

fn key(n: u8) -> Vec<u8> {
    vec![n; 16]
}

async fn run_migration(conn: &mut SqliteConnection) {
    let path = migration_files()
        .into_iter()
        .find(|path| {
            path.to_string_lossy()
                .ends_with("_drop_record_credentials.sql")
        })
        .expect("the KD-97 migration");
    let sql = std::fs::read_to_string(path).expect("read migration");
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(&mut *conn)
        .await
        .expect("apply migration");
}

async fn insert(conn: &mut SqliteConnection, table: &str, pk: &str, n: u8, json: Option<&str>) {
    let sql = match table {
        "ns_profile_store" => {
            format!("INSERT INTO {table} ({pk}, position, extra) VALUES (?1, 0, jsonb(?2))")
        }
        "ns_profile_schedule" => format!(
            "INSERT INTO {table} ({pk}, store_position, kind, position, extra) \
             VALUES (?1, 0, 'basal', 0, jsonb(?2))"
        ),
        _ => format!(
            "INSERT INTO {table} ({pk}, ns_id, id_kind, extra) VALUES (?1, hex(?1), 1, jsonb(?2))"
        ),
    };
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(key(n))
        .bind(json)
        .execute(&mut *conn)
        .await
        .expect("seed");
}

async fn extras(
    conn: &mut SqliteConnection,
    table: &str,
    pk: &str,
) -> Vec<(Option<String>, Option<String>)> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT json(extra), hex(extra) FROM {table} ORDER BY {pk}"
    )))
    .fetch_all(&mut *conn)
    .await
    .expect("extras")
}

#[tokio::test]
async fn the_migration_removes_stored_credentials_from_every_table() {
    let db = test_db::open().await;
    let mut conn = db.pool.acquire().await.expect("connection");
    sqlx::query("PRAGMA foreign_keys = OFF")
        .execute(&mut *conn)
        .await
        .expect("fk off");

    let mut before = Vec::new();
    for (table, pk) in EXTRA_TABLES {
        insert(&mut conn, table, pk, 1, Some(ONLY)).await;
        insert(&mut conn, table, pk, 2, Some(MIXED)).await;
        insert(&mut conn, table, pk, 3, Some(CLEAN)).await;
        insert(&mut conn, table, pk, 4, None).await;
        before.push(extras(&mut conn, table, pk).await);
    }
    for (n, json) in [(1, ONLY), (2, MIXED), (3, CLEAN)] {
        sqlx::query(
            "INSERT INTO ns_devicestatus (devicestatus_id, ns_id, id_kind, original) \
             VALUES (?1, hex(?1), 1, jsonb(?2))",
        )
        .bind(key(n))
        .bind(json)
        .execute(&mut *conn)
        .await
        .expect("seed devicestatus");
    }
    let clean_original: String =
        sqlx::query_scalar("SELECT hex(original) FROM ns_devicestatus WHERE devicestatus_id = ?1")
            .bind(key(3))
            .fetch_one(&mut *conn)
            .await
            .expect("hex");

    run_migration(&mut conn).await;

    for ((table, pk), before) in EXTRA_TABLES.into_iter().zip(before) {
        let after = extras(&mut conn, table, pk).await;
        assert_eq!(after[0], NULL, "{table}: credentials only → NULL");
        assert_eq!(after[1].0.as_deref(), Some(MIXED_AFTER), "{table}");
        assert_eq!(after[2], before[2], "{table}: untouched row rewritten");
        assert_eq!(after[3], NULL, "{table}");
    }
    let originals: Vec<(String, String)> = sqlx::query_as(
        "SELECT json(original), hex(original) FROM ns_devicestatus ORDER BY devicestatus_id",
    )
    .fetch_all(&mut *conn)
    .await
    .expect("originals");
    assert_eq!(originals[0].0, "{}");
    assert_eq!(originals[1].0, MIXED_AFTER);
    assert_eq!(originals[2].1, clean_original);

    // Once more: nothing left to change.
    run_migration(&mut conn).await;
    assert_eq!(
        extras(&mut conn, "ns_entries", "entry_id").await[1]
            .0
            .as_deref(),
        Some(MIXED_AFTER)
    );
    sqlx::query("PRAGMA foreign_keys = ON")
        .execute(&mut *conn)
        .await
        .expect("fk back on");
}
