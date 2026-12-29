//! SQL for `activity`: chunked INSERT, chunked replace
//! `WITH v AS MATERIALIZED (VALUES …) UPDATE … FROM v WHERE id = v.column1 AND id IN (SELECT column1 FROM v)`,
//! SELECT by ids, DELETE.
//!
//! Column names and bind order come from [`value_columns`], so they can't drift apart. SQL text is built only from
//! those `'static` names and integer constants; every value is bound. Each batched statement is built in one
//! function used by production and by the EXPLAIN tests.

use std::sync::LazyLock;

use sqlx::sqlite::SqliteRow;
use sqlx::{QueryBuilder, Row, Sqlite, SqliteConnection};

use super::{Activity, ActivityValues, ActivityWrite, Validity};
use crate::db::WRITE_BINDS_PER_STATEMENT;
use crate::id::CoreId;
use crate::row::{Bind, decode, finite, ids_json, instant, push, real};
use crate::text::BoundedText;
use crate::time::{DocInstant, EpochMillis};

const VALUE_COLUMN_COUNT: usize = 7;
const INSERT_BINDS_PER_ROW: usize = 4 + VALUE_COLUMN_COUNT;
const REPLACE_BINDS_PER_ROW: usize = 3 + VALUE_COLUMN_COUNT;
const INSERT_ROWS_PER_CHUNK: usize = WRITE_BINDS_PER_STATEMENT / INSERT_BINDS_PER_ROW;
const REPLACE_ROWS_PER_CHUNK: usize = WRITE_BINDS_PER_STATEMENT / REPLACE_BINDS_PER_ROW;

const _: () = {
    assert!(INSERT_BINDS_PER_ROW == 11);
    assert!(REPLACE_BINDS_PER_ROW == 10);
    assert!(INSERT_ROWS_PER_CHUNK == 744);
    assert!(REPLACE_ROWS_PER_CHUNK == 819);
    assert!(INSERT_ROWS_PER_CHUNK * INSERT_BINDS_PER_ROW <= WRITE_BINDS_PER_STATEMENT);
    assert!(REPLACE_ROWS_PER_CHUNK * REPLACE_BINDS_PER_ROW <= WRITE_BINDS_PER_STATEMENT);
};

/// The value columns in table order. Bind `5 + i` of an insert row and `4 + i` of a replace row.
fn value_columns(v: &ActivityValues) -> [(&'static str, Bind<'_>); VALUE_COLUMN_COUNT] {
    [
        ("occurred_at", Bind::Int(Some(v.occurred_at.get().get()))),
        ("kind", Bind::Text(v.kind.as_ref().map(BoundedText::as_str))),
        ("bpm", real(v.bpm)),
        ("steps", real(v.steps)),
        ("accuracy", real(v.accuracy)),
        ("heartrate", real(v.heartrate)),
        (
            "author",
            Bind::Text(v.author.as_ref().map(BoundedText::as_str)),
        ),
    ]
}

pub(super) static VALUE_COLUMNS: [&str; VALUE_COLUMN_COUNT] = [
    "occurred_at",
    "kind",
    "bpm",
    "steps",
    "accuracy",
    "heartrate",
    "author",
];

pub(super) fn insert_rows_per_chunk() -> usize {
    INSERT_ROWS_PER_CHUNK
}

pub(super) fn replace_rows_per_chunk() -> usize {
    REPLACE_ROWS_PER_CHUNK
}

static INSERT_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "INSERT INTO activity (id, modified_at, server_created_at, deleted_at, {}) ",
        VALUE_COLUMNS.join(", ")
    )
});

static REPLACE_SET: LazyLock<String> = LazyLock::new(|| {
    let set: Vec<String> = VALUE_COLUMNS
        .iter()
        .enumerate()
        .map(|(i, name)| format!("{name} = v.column{col}", col = i + 4))
        .collect();
    format!(
        ") UPDATE activity SET {}, modified_at = v.column2, \
         deleted_at = CASE WHEN v.column3 THEN coalesce(activity.deleted_at, v.column2) ELSE NULL END \
         FROM v WHERE activity.id = v.column1 AND activity.id IN (SELECT column1 FROM v) \
         RETURNING id, server_created_at",
        set.join(", ")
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

type InsertRow<'a> = (&'a CoreId, &'a ActivityValues, Validity, i64);
type ReplaceRow<'a> = (&'a CoreId, &'a ActivityValues, Validity, i64);

fn column_names_match(values: &ActivityValues) {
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

/// Builds one replace chunk: CTE + `id IN (SELECT column1 FROM v)`. Production and EXPLAIN tests share this.
pub(super) fn build_replace_query<'a>(chunk: &'a [ReplaceRow<'a>]) -> QueryBuilder<Sqlite> {
    if let Some((_, values, _, _)) = chunk.first() {
        column_names_match(values);
    }
    let mut query = QueryBuilder::<Sqlite>::new("WITH v AS MATERIALIZED (");
    query.push_values(chunk, |mut row, (id, values, validity, stamp)| {
        row.push_bind(id.as_bytes().to_vec());
        row.push_bind(*stamp);
        row.push_bind(*validity == Validity::Deleted);
        for (_, bind) in value_columns(values) {
            push(&mut row, bind);
        }
    });
    query.push(REPLACE_SET.as_str());
    query
}

/// Builds the `get_many` statement. Production and EXPLAIN tests share this.
pub(super) fn build_get_many_query(ids: &[CoreId]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(format!(
        "SELECT {} FROM json_each(",
        SELECT_COLUMNS.as_str()
    ));
    query.push_bind(ids_json(ids));
    query.push(") AS k CROSS JOIN activity t ON t.id = unhex(k.value) ORDER BY k.key");
    query
}

/// Builds the `delete` statement. Production and EXPLAIN tests share this.
pub(super) fn build_delete_query(ids: &[CoreId]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(
        "DELETE FROM activity WHERE id IN (SELECT unhex(value) FROM json_each(",
    );
    query.push_bind(ids_json(ids));
    query.push(")) RETURNING id, modified_at");
    query
}

/// Inserts the `Insert` writes, `stamps[i]` belonging to `writes[i]`.
pub(super) async fn insert(
    conn: &mut SqliteConnection,
    writes: &[ActivityWrite],
    stamps: &[EpochMillis],
) -> Result<(), sqlx::Error> {
    let rows: Vec<InsertRow<'_>> = writes
        .iter()
        .zip(stamps)
        .filter_map(|(w, stamp)| match w {
            ActivityWrite::Insert {
                id,
                values,
                validity,
            } => Some((id, values, *validity, stamp.get())),
            ActivityWrite::Replace { .. } => None,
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

/// Applies the `Replace` writes. Returns `(id, server_created_at)` for every RETURNING row.
pub(super) async fn replace(
    conn: &mut SqliteConnection,
    writes: &[ActivityWrite],
    stamps: &[EpochMillis],
) -> Result<Vec<(CoreId, Option<EpochMillis>)>, sqlx::Error> {
    let rows: Vec<ReplaceRow<'_>> = writes
        .iter()
        .zip(stamps)
        .filter_map(|(w, stamp)| match w {
            ActivityWrite::Replace {
                id,
                values,
                validity,
            } => Some((id, values, *validity, stamp.get())),
            ActivityWrite::Insert { .. } => None,
        })
        .collect();
    let mut returned = Vec::with_capacity(rows.len());
    for chunk in rows.chunks(replace_rows_per_chunk()) {
        let mut query = build_replace_query(chunk);
        let fetched =
            crate::db::build_batch_query(&mut query, chunk.len(), replace_rows_per_chunk())
                .fetch_all(&mut *conn)
                .await?;
        for row in fetched {
            returned.push((
                row.try_get::<CoreId, _>("id")?,
                instant(&row, "server_created_at")?,
            ));
        }
    }
    Ok(returned)
}

pub(super) async fn get_many(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Vec<Activity>, sqlx::Error> {
    let mut query = build_get_many_query(ids);
    let rows = query.build().fetch_all(conn).await?;
    rows.iter().map(activity_from_row).collect()
}

pub(super) async fn delete(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Vec<(CoreId, Option<EpochMillis>)>, sqlx::Error> {
    let mut query = build_delete_query(ids);
    let rows = query.build().fetch_all(conn).await?;
    let mut deleted = Vec::with_capacity(rows.len());
    for row in &rows {
        deleted.push((
            row.try_get::<CoreId, _>("id")?,
            instant(row, "modified_at")?,
        ));
    }
    Ok(deleted)
}

fn bounded<const MAX: usize>(
    row: &SqliteRow,
    col: &'static str,
) -> Result<Option<BoundedText<MAX>>, sqlx::Error> {
    row.try_get::<Option<String>, _>(col)?
        .map(|s| BoundedText::new(s).map_err(decode))
        .transpose()
}

pub(super) fn activity_from_row(row: &SqliteRow) -> Result<Activity, sqlx::Error> {
    let values = ActivityValues {
        occurred_at: DocInstant::new(row.try_get("occurred_at")?).map_err(decode)?,
        kind: bounded(row, "kind")?,
        bpm: finite(row, "bpm")?,
        steps: finite(row, "steps")?,
        accuracy: finite(row, "accuracy")?,
        heartrate: finite(row, "heartrate")?,
        author: bounded(row, "author")?,
    };
    Ok(Activity {
        id: row.try_get::<CoreId, _>("id")?,
        modified_at: instant(row, "modified_at")?,
        server_created_at: instant(row, "server_created_at")?,
        deleted_at: instant(row, "deleted_at")?,
        values,
    })
}
