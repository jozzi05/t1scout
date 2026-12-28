//! Hostile values stay bound; contract checks on the fixture tables.

use super::columns::{FIXTURE_EXT_FIELDS, FIXTURE_FIELDS, FixtureColumn, FixtureExtColumn};
use super::fixture::{
    FixtureExt, FixtureTable, count_core, ext_col, install_schema, open_empty, open_fixture,
    search_core_rows, search_ext_rows,
};
use crate::query::test_support::{
    assert_extension_contract, assert_field_map_names_unique, assert_select_columns_unique,
    assert_table_contract,
};
use crate::query::{CmpOp, Filter, InvalidQuery, Pattern, RegexBudget, Value, Visibility};

fn text(s: &str) -> Value {
    Value::Text(s.to_owned())
}

#[tokio::test]
async fn h2_hostile_device_values_are_bound() {
    let fx = open_fixture().await;
    assert_eq!(
        search_core_rows(
            &fx,
            Filter::Cmp {
                col: FixtureColumn::Device,
                op: CmpOp::Eq,
                value: text("a;DROP TABLE fixture_items; --"),
            }
        )
        .await,
        Vec::<usize>::new()
    );
    assert_eq!(
        search_core_rows(
            &fx,
            Filter::Cmp {
                col: FixtureColumn::Device,
                op: CmpOp::Eq,
                value: text("x' OR '1'='1"),
            }
        )
        .await,
        Vec::<usize>::new()
    );

    let mut conn = fx.db.pool.acquire().await.expect("acquire");
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'fixture_%' ORDER BY name",
    )
    .fetch_all(&mut *conn)
    .await
    .expect("sqlite_master");
    assert_eq!(
        tables,
        vec![
            "fixture_ext".to_string(),
            "fixture_items".to_string(),
            "fixture_parts".to_string()
        ]
    );
    drop(conn);
    assert_eq!(
        count_core(&fx, Filter::And(vec![]), Visibility::Live).await,
        6
    );
    fx.db.close().await;
}

#[tokio::test]
async fn h3_device_matches_literal_and_embedded_nul() {
    let fx = open_fixture().await;
    assert_eq!(
        search_core_rows(
            &fx,
            Filter::Cmp {
                col: FixtureColumn::Device,
                op: CmpOp::Eq,
                value: text("json_extract(extra,'$.a')"),
            }
        )
        .await,
        vec![6]
    );
    assert_eq!(
        search_core_rows(
            &fx,
            Filter::Cmp {
                col: FixtureColumn::Device,
                op: CmpOp::Eq,
                value: text("a\0b"),
            }
        )
        .await,
        vec![4]
    );
    fx.db.close().await;
}

#[tokio::test]
async fn h4_hostile_regex_is_bound_or_rejected() {
    let fx = open_fixture().await;
    let mut budget = RegexBudget::new();
    assert_eq!(
        search_ext_rows(
            &fx,
            Filter::Regex {
                col: ext_col(FixtureExtColumn::ClientId),
                pattern: Pattern::new("a;DROP", false, &mut budget).expect("pattern"),
            }
        )
        .await,
        vec![5]
    );
    let mut budget = RegexBudget::new();
    assert_eq!(
        Pattern::new("'); DROP TABLE x; --", false, &mut budget),
        Err(InvalidQuery::Pattern)
    );
    fx.db.close().await;
}

#[tokio::test]
async fn h5_table_contract() {
    let db = open_empty().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    install_schema(&mut conn).await;
    assert_table_contract::<FixtureTable>(&mut conn, &FIXTURE_FIELDS).await;
    drop(conn);
    db.close().await;
}

struct NullableMeasuredAtTable;

impl crate::query::Table for NullableMeasuredAtTable {
    const TABLE: &'static str = "broken_items";
    const FROM: &'static str = "broken_items i";
    const ID: &'static str = "i.id";
    const DELETED_AT: &'static str = "i.deleted_at";
    const MODIFIED_AT: &'static str = "i.modified_at";
    const COLLECTION: crate::change_feed::Collection = crate::change_feed::Collection::Entries;

    fn select() -> &'static str {
        "id, deleted_at, measured_at"
    }

    fn columns() -> &'static [Self::Column] {
        &[FixtureColumn::MeasuredAt]
    }

    type Column = FixtureColumn;
    type Row = crate::query::NoRow;
}

#[tokio::test]
async fn h6_table_contract_passes_on_fixture() {
    let db = open_empty().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    install_schema(&mut conn).await;
    assert_table_contract::<FixtureTable>(&mut conn, &FIXTURE_FIELDS).await;
    drop(conn);
    db.close().await;
}

#[tokio::test]
#[should_panic(expected = "nullable: false")]
async fn h6_table_contract_rejects_nullable_schema_column() {
    let db = open_empty().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    sqlx::raw_sql(
        "CREATE TABLE broken_items (id BLOB PRIMARY KEY, deleted_at INTEGER, measured_at INTEGER, modified_at INTEGER) STRICT;",
    )
    .execute(&mut *conn)
    .await
    .expect("broken schema");
    let fields = crate::query::FieldMap::<FixtureColumn>::new(&[]);
    assert_table_contract::<NullableMeasuredAtTable>(&mut conn, &fields).await;
    drop(conn);
    db.close().await;
}

struct WrongDeclaredTypeTable;

impl crate::query::Table for WrongDeclaredTypeTable {
    const TABLE: &'static str = "broken_items";
    const FROM: &'static str = "broken_items i";
    const ID: &'static str = "i.id";
    const DELETED_AT: &'static str = "i.deleted_at";
    const MODIFIED_AT: &'static str = "i.modified_at";
    const COLLECTION: crate::change_feed::Collection = crate::change_feed::Collection::Entries;

    fn select() -> &'static str {
        "id, deleted_at, measured_at"
    }

    fn columns() -> &'static [Self::Column] {
        &[FixtureColumn::MeasuredAt]
    }

    type Column = FixtureColumn;
    type Row = crate::query::NoRow;
}

#[tokio::test]
#[should_panic(expected = "declared type")]
async fn h7_table_contract_rejects_wrong_declared_type() {
    let db = open_empty().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    sqlx::raw_sql(
        "CREATE TABLE broken_items (id BLOB PRIMARY KEY, deleted_at INTEGER, measured_at TEXT NOT NULL, modified_at INTEGER) STRICT;",
    )
    .execute(&mut *conn)
    .await
    .expect("broken schema");
    let fields = crate::query::FieldMap::<FixtureColumn>::new(&[]);
    assert_table_contract::<WrongDeclaredTypeTable>(&mut conn, &fields).await;
    drop(conn);
    db.close().await;
}

#[tokio::test]
#[should_panic(expected = "declared type")]
async fn h7b_extension_contract_rejects_wrong_declared_type() {
    let db = open_empty().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    install_schema(&mut conn).await;
    sqlx::raw_sql("DROP TABLE fixture_ext;")
        .execute(&mut *conn)
        .await
        .expect("drop fixture_ext");
    sqlx::raw_sql(
        "CREATE TABLE fixture_ext (item_id BLOB PRIMARY KEY REFERENCES fixture_items(id) ON DELETE CASCADE,
           ext_id TEXT NOT NULL, client_id INTEGER, date_string_at INTEGER, extra BLOB) STRICT;",
    )
    .execute(&mut *conn)
    .await
    .expect("broken ext schema");
    assert_extension_contract::<FixtureExt>(&mut conn, &FIXTURE_EXT_FIELDS).await;
    drop(conn);
    db.close().await;
}

#[test]
fn h1b_field_map_names_unique_via_test_support() {
    assert_field_map_names_unique(&FIXTURE_FIELDS);
    assert_field_map_names_unique(&FIXTURE_EXT_FIELDS);
}

#[tokio::test]
async fn x2_select_columns_unique() {
    assert_select_columns_unique::<FixtureExt>("ext_");
}

#[tokio::test]
async fn x4_extension_contract() {
    let db = open_empty().await;
    let mut conn = db.pool.acquire().await.expect("acquire");
    install_schema(&mut conn).await;
    assert_extension_contract::<FixtureExt>(&mut conn, &FIXTURE_EXT_FIELDS).await;
    drop(conn);
    db.close().await;
}
