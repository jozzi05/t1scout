//! SQL for `profile`: chunked INSERT, SELECT by ids (`json_each` + `unhex`), current visible row.
//!
//! Column names and bind order come from [`value_columns`], so they can't drift apart. SQL text is built only from
//! those `'static` names and integer constants; every value is bound. Each statement is built in one function used
//! by production and by the EXPLAIN tests.

use std::sync::LazyLock;

use sqlx::sqlite::SqliteRow;
use sqlx::{QueryBuilder, Row, Sqlite, SqliteConnection};

use super::{Profile, ProfileInsert, ProfileValues, Validity};
use crate::db::WRITE_BINDS_PER_STATEMENT;
use crate::glucose::GlucoseUnit;
use crate::id::CoreId;
use crate::row::{Bind, core_id, decode, ids_json, instant, push};
use crate::text::BoundedText;
use crate::time::{DocInstant, EpochMillis};

/// The value columns in table order. Bind `5 + i` of an insert row.
fn value_columns(v: &ProfileValues) -> [(&'static str, Bind<'_>); 4] {
    [
        ("recorded_at", Bind::Int(Some(v.recorded_at.get().get()))),
        ("valid_from", Bind::Int(v.valid_from.map(|t| t.get().get()))),
        (
            "default_store",
            Bind::Text(v.default_store.as_ref().map(BoundedText::as_str)),
        ),
        ("units", Bind::Text(Some(v.units.as_str()))),
    ]
}

static VALUE_COLUMNS: [&str; 4] = ["recorded_at", "valid_from", "default_store", "units"];

/// Insert row: id, modified_at, server_created_at, deleted_at, then the value columns.
fn insert_binds_per_row() -> usize {
    4 + VALUE_COLUMNS.len()
}

fn insert_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / insert_binds_per_row()
}

static INSERT_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "INSERT INTO profile (id, modified_at, server_created_at, deleted_at, {}) ",
        VALUE_COLUMNS.join(", ")
    )
});

static SELECT_COLUMNS: LazyLock<String> = LazyLock::new(|| {
    format!(
        "t.id, t.modified_at, t.server_created_at, t.deleted_at, {}",
        VALUE_COLUMNS
            .iter()
            .map(|name| format!("t.{name}"))
            .collect::<Vec<_>>()
            .join(", ")
    )
});

static CURRENT_SELECT: LazyLock<String> = LazyLock::new(|| {
    format!(
        "SELECT id, modified_at, server_created_at, deleted_at, {} FROM profile \
         WHERE deleted_at IS NULL \
         ORDER BY valid_from DESC NULLS LAST, id DESC \
         LIMIT 1",
        VALUE_COLUMNS.join(", ")
    )
});

type InsertRow<'a> = (&'a CoreId, &'a ProfileValues, Validity, i64);

fn column_names_match(values: &ProfileValues) {
    #[cfg(debug_assertions)]
    debug_assert!(
        value_columns(values)
            .iter()
            .map(|(name, _)| *name)
            .eq(VALUE_COLUMNS.iter().copied()),
        "value_columns names must match VALUE_COLUMNS"
    );
    #[cfg(not(debug_assertions))]
    let _ = values;
}

/// Builds one INSERT chunk. Production and EXPLAIN tests share this function.
pub(super) fn build_insert_query<'a>(chunk: &'a [InsertRow<'a>]) -> QueryBuilder<Sqlite> {
    if let Some((_, values, _, _)) = chunk.first() {
        column_names_match(values);
    }
    let mut query = QueryBuilder::<Sqlite>::new(INSERT_SQL.as_str());
    query.push_values(chunk, |mut row, (id, values, validity, stamp)| {
        row.push_bind(id.as_bytes().to_vec());
        row.push_bind(*stamp);
        row.push_bind(*stamp);
        row.push_bind((*validity == Validity::Deleted).then_some(*stamp));
        for (_, bind) in value_columns(values) {
            push(&mut row, bind);
        }
    });
    query
}

/// Builds the `get_many` statement. Production and EXPLAIN tests share this.
pub(super) fn build_get_many_query(ids: &[CoreId]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(format!(
        "SELECT {} FROM json_each(",
        SELECT_COLUMNS.as_str()
    ));
    query.push_bind(ids_json(ids));
    query.push(") AS k CROSS JOIN profile t ON t.id = unhex(k.value) ORDER BY k.key");
    query
}

/// Production `current` SQL. SQLite sorts NULL smallest, so DESC already puts NULLs last; `NULLS LAST` documents
/// that order.
pub(super) fn current_sql() -> &'static str {
    CURRENT_SELECT.as_str()
}

/// Inserts the writes, `stamps[i]` belonging to `writes[i]`.
pub(super) async fn insert(
    conn: &mut SqliteConnection,
    writes: &[ProfileInsert],
    stamps: &[EpochMillis],
) -> Result<(), sqlx::Error> {
    let rows: Vec<InsertRow<'_>> = writes
        .iter()
        .zip(stamps)
        .map(|write| {
            let (insert, stamp) = write;
            (&insert.id, &insert.values, insert.validity, stamp.get())
        })
        .collect();
    for chunk in rows.chunks(insert_rows_per_chunk()) {
        let mut query = build_insert_query(chunk);
        crate::db::build_batch_query(&mut query, chunk.len(), insert_rows_per_chunk())
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

pub(super) async fn get_many(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Vec<Profile>, sqlx::Error> {
    let mut query = build_get_many_query(ids);
    let rows = query.build().fetch_all(conn).await?;
    rows.iter().map(profile_from_row).collect()
}

pub(super) async fn current(conn: &mut SqliteConnection) -> Result<Option<Profile>, sqlx::Error> {
    let row = sqlx::query(sqlx::AssertSqlSafe(current_sql()))
        .fetch_optional(conn)
        .await?;
    row.map(|row| profile_from_row(&row)).transpose()
}

fn bounded<const MAX: usize>(
    row: &SqliteRow,
    col: &'static str,
) -> Result<Option<BoundedText<MAX>>, sqlx::Error> {
    row.try_get::<Option<String>, _>(col)?
        .map(|s| BoundedText::new(s).map_err(decode))
        .transpose()
}

fn glucose_unit(text: &str) -> Result<GlucoseUnit, sqlx::Error> {
    text.parse().map_err(decode)
}

fn profile_from_row(row: &SqliteRow) -> Result<Profile, sqlx::Error> {
    let recorded_at = DocInstant::new(row.try_get("recorded_at")?).map_err(decode)?;
    let valid_from = row
        .try_get::<Option<i64>, _>("valid_from")?
        .map(|ms| DocInstant::new(ms).map_err(decode))
        .transpose()?;
    let units_text: String = row.try_get("units")?;
    let values = ProfileValues {
        recorded_at,
        valid_from,
        default_store: bounded(row, "default_store")?,
        units: glucose_unit(&units_text)?,
    };
    Ok(Profile {
        id: core_id(row, "id")?,
        modified_at: instant(row, "modified_at")?,
        server_created_at: instant(row, "server_created_at")?,
        deleted_at: instant(row, "deleted_at")?,
        values,
    })
}
