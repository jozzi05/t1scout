//! SQL for `treatments`: chunked INSERT, chunked replace/soft-delete
//! `WITH v AS MATERIALIZED (VALUES …) UPDATE … FROM v WHERE id = v.column1 AND id IN (SELECT column1 FROM v)`,
//! SELECT by ids, key lookup, DELETE.
//!
//! Column names and bind order come from [`value_columns`], so they can't drift apart. SQL text is built only from
//! those `'static` names and integer constants; every value is bound. Each batched statement is built in one
//! function used by production and by the EXPLAIN tests.

use std::fmt::Write;
use std::sync::LazyLock;

use sqlx::sqlite::SqliteRow;
use sqlx::{QueryBuilder, Row, Sqlite, SqliteConnection};

use super::{KeyHit, Treatment, TreatmentKey, TreatmentValues, TreatmentWrite, Validity};
use crate::db::WRITE_BINDS_PER_STATEMENT;
use crate::glucose::{Glucose, GlucoseTargets, GlucoseUnit};
use crate::id::CoreId;
use crate::row::{BadColumn, Bind, core_id, decode, finite, instant, push, real};
use crate::text::BoundedText;
use crate::time::{DocInstant, EpochMillis, UtcOffsetMinutes};

/// The value columns in table order. Bind `5 + i` of an insert row and `4 + i` of a replace row.
fn value_columns(v: &TreatmentValues) -> [(&'static str, Bind<'_>); 21] {
    [
        ("occurred_at", Bind::Int(Some(v.occurred_at.get().get()))),
        (
            "utc_offset_min",
            Bind::Int(v.utc_offset.map(|o| i64::from(o.get()))),
        ),
        (
            "event_type",
            Bind::Text(v.event_type.as_ref().map(BoundedText::as_str)),
        ),
        ("insulin", real(v.insulin)),
        ("carbs", real(v.carbs)),
        ("fat", real(v.fat)),
        ("protein", real(v.protein)),
        ("duration_min", real(v.duration_min)),
        ("rate", real(v.rate)),
        ("percent", real(v.percent)),
        ("absolute", real(v.absolute)),
        ("relative", real(v.relative)),
        (
            "notes",
            Bind::Text(v.notes.as_ref().map(BoundedText::as_str)),
        ),
        (
            "author",
            Bind::Text(v.author.as_ref().map(BoundedText::as_str)),
        ),
        ("glucose", real(v.glucose.map(Glucose::value))),
        (
            "glucose_unit",
            Bind::Text(v.glucose.map(|g| g.unit().as_str())),
        ),
        (
            "glucose_source",
            Bind::Text(v.glucose_source.as_ref().map(BoundedText::as_str)),
        ),
        ("target_top", real(v.targets.and_then(GlucoseTargets::top))),
        (
            "target_bottom",
            real(v.targets.and_then(GlucoseTargets::bottom)),
        ),
        (
            "target_unit",
            Bind::Text(v.targets.map(|t| t.unit().as_str())),
        ),
        (
            "profile_name",
            Bind::Text(v.profile_name.as_ref().map(BoundedText::as_str)),
        ),
    ]
}

static VALUE_COLUMNS: [&str; 21] = [
    "occurred_at",
    "utc_offset_min",
    "event_type",
    "insulin",
    "carbs",
    "fat",
    "protein",
    "duration_min",
    "rate",
    "percent",
    "absolute",
    "relative",
    "notes",
    "author",
    "glucose",
    "glucose_unit",
    "glucose_source",
    "target_top",
    "target_bottom",
    "target_unit",
    "profile_name",
];

/// Insert row: id, modified_at, server_created_at, deleted_at, then the value columns.
pub(super) fn insert_binds_per_row() -> usize {
    4 + VALUE_COLUMNS.len()
}

/// Replace row: id, stamp, deleted flag, then the value columns.
pub(super) fn replace_binds_per_row() -> usize {
    3 + VALUE_COLUMNS.len()
}

pub(super) fn find_keys_binds_per_row() -> usize {
    3
}

pub(super) fn soft_delete_binds_per_row() -> usize {
    2
}

pub(super) fn insert_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / insert_binds_per_row()
}

pub(super) fn replace_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / replace_binds_per_row()
}

pub(super) fn find_keys_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / find_keys_binds_per_row()
}

pub(super) fn soft_delete_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / soft_delete_binds_per_row()
}

static INSERT_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "INSERT INTO treatments (id, modified_at, server_created_at, deleted_at, {}) ",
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
        ") UPDATE treatments SET {}, modified_at = v.column2, \
         deleted_at = CASE WHEN v.column3 THEN coalesce(treatments.deleted_at, v.column2) ELSE NULL END \
         FROM v WHERE treatments.id = v.column1 AND treatments.id IN (SELECT column1 FROM v) \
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

type InsertRow<'a> = (&'a CoreId, &'a TreatmentValues, Validity, i64);
type ReplaceRow<'a> = (&'a CoreId, &'a TreatmentValues, Validity, i64);
type SoftDeleteRow = (CoreId, i64);
type FindKeyRow<'a> = (i64, TreatmentKey<'a>);

fn column_names_match(values: &TreatmentValues) {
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

/// Builds one `find_keys` chunk. `column1` is the global key index. Production and EXPLAIN tests share this.
pub(super) fn build_find_keys_query<'a>(chunk: &'a [FindKeyRow<'a>]) -> QueryBuilder<Sqlite> {
    let mut query =
        QueryBuilder::<Sqlite>::new("SELECT k.column1 AS key, t.id, t.carbs, t.insulin FROM (");
    query.push_values(chunk, |mut row, (index, key)| {
        row.push_bind(*index);
        row.push_bind(key.occurred_at.get().get());
        row.push_bind(key.event_type.map(str::to_owned));
    });
    query.push(
        ") AS k CROSS JOIN treatments t ON t.event_type IS k.column3 AND t.occurred_at = k.column2 \
         ORDER BY 1, t.id",
    );
    query
}

/// Builds one soft-delete chunk: CTE + `id IN (SELECT column1 FROM v)`. Production and EXPLAIN tests share this.
pub(super) fn build_soft_delete_query(chunk: &[SoftDeleteRow]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new("WITH v AS MATERIALIZED (");
    query.push_values(chunk, |mut row, (id, stamp)| {
        row.push_bind(id.as_bytes().to_vec());
        row.push_bind(*stamp);
    });
    query.push(
        ") UPDATE treatments SET modified_at = v.column2, \
         deleted_at = coalesce(treatments.deleted_at, v.column2) \
         FROM v WHERE treatments.id = v.column1 AND treatments.id IN (SELECT column1 FROM v)",
    );
    query
}

pub(super) fn ids_json(ids: &[CoreId]) -> String {
    let mut out = String::from("[");
    for (i, id) in ids.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('"');
        for b in id.as_bytes() {
            let _ = write!(out, "{b:02x}");
        }
        out.push('"');
    }
    out.push(']');
    out
}

/// Builds the `get_many` statement. Production and EXPLAIN tests share this.
pub(super) fn build_get_many_query(ids: &[CoreId]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(format!(
        "SELECT {} FROM json_each(",
        SELECT_COLUMNS.as_str()
    ));
    query.push_bind(ids_json(ids));
    query.push(") AS k CROSS JOIN treatments t ON t.id = unhex(k.value) ORDER BY k.key");
    query
}

/// Builds the `delete` statement. Production and EXPLAIN tests share this.
pub(super) fn build_delete_query(ids: &[CoreId]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(
        "DELETE FROM treatments WHERE id IN (SELECT unhex(value) FROM json_each(",
    );
    query.push_bind(ids_json(ids));
    query.push("))");
    query
}

/// Inserts the `Insert` writes, `stamps[i]` belonging to `writes[i]`.
pub(super) async fn insert(
    conn: &mut SqliteConnection,
    writes: &[TreatmentWrite],
    stamps: &[EpochMillis],
) -> Result<(), sqlx::Error> {
    let rows: Vec<InsertRow<'_>> = writes
        .iter()
        .zip(stamps)
        .filter_map(|(w, stamp)| match w {
            TreatmentWrite::Insert {
                id,
                values,
                validity,
            } => Some((id, values, *validity, stamp.get())),
            TreatmentWrite::Replace { .. } => None,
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
    writes: &[TreatmentWrite],
    stamps: &[EpochMillis],
) -> Result<Vec<(CoreId, Option<EpochMillis>)>, sqlx::Error> {
    let rows: Vec<ReplaceRow<'_>> = writes
        .iter()
        .zip(stamps)
        .filter_map(|(w, stamp)| match w {
            TreatmentWrite::Replace {
                id,
                values,
                validity,
            } => Some((id, values, *validity, stamp.get())),
            TreatmentWrite::Insert { .. } => None,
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
            returned.push((core_id(&row, "id")?, instant(&row, "server_created_at")?));
        }
    }
    Ok(returned)
}

pub(super) async fn get_many(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Vec<Treatment>, sqlx::Error> {
    let mut query = build_get_many_query(ids);
    let rows = query.build().fetch_all(conn).await?;
    rows.iter().map(treatment_from_row).collect()
}

pub(super) async fn find_keys(
    conn: &mut SqliteConnection,
    keys: &[TreatmentKey<'_>],
) -> Result<Vec<KeyHit>, sqlx::Error> {
    let mut hits = Vec::new();
    for (chunk_offset, chunk_keys) in keys.chunks(find_keys_rows_per_chunk()).enumerate() {
        let offset = chunk_offset
            .checked_mul(find_keys_rows_per_chunk())
            .ok_or_else(|| sqlx::Error::Protocol("find_keys chunk offset overflow".into()))?;
        let mut rows: Vec<FindKeyRow<'_>> = Vec::with_capacity(chunk_keys.len());
        for (i, key) in chunk_keys.iter().enumerate() {
            let index = offset
                .checked_add(i)
                .and_then(|n| i64::try_from(n).ok())
                .ok_or_else(|| sqlx::Error::Protocol("find_keys key index overflow".into()))?;
            rows.push((index, *key));
        }
        let mut query = build_find_keys_query(&rows);
        let fetched =
            crate::db::build_batch_query(&mut query, rows.len(), find_keys_rows_per_chunk())
                .fetch_all(&mut *conn)
                .await?;
        for row in fetched {
            let key_i: i64 = row.try_get("key")?;
            let key = usize::try_from(key_i).map_err(|_| decode(BadColumn("key")))?;
            hits.push(KeyHit {
                key,
                id: core_id(&row, "id")?,
                carbs: finite(&row, "carbs")?,
                insulin: finite(&row, "insulin")?,
            });
        }
    }
    Ok(hits)
}

pub(super) async fn soft_delete(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
    stamps: &[EpochMillis],
) -> Result<u64, sqlx::Error> {
    let rows: Vec<SoftDeleteRow> = ids
        .iter()
        .zip(stamps)
        .map(|(id, stamp)| (*id, stamp.get()))
        .collect();
    let mut affected = 0;
    for chunk in rows.chunks(soft_delete_rows_per_chunk()) {
        let mut query = build_soft_delete_query(chunk);
        affected +=
            crate::db::build_batch_query(&mut query, chunk.len(), soft_delete_rows_per_chunk())
                .execute(&mut *conn)
                .await?
                .rows_affected();
    }
    Ok(affected)
}

pub(super) async fn delete(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<u64, sqlx::Error> {
    let mut query = build_delete_query(ids);
    Ok(query.build().execute(conn).await?.rows_affected())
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

fn glucose_from_row(row: &SqliteRow) -> Result<Option<Glucose>, sqlx::Error> {
    match (
        finite(row, "glucose")?,
        row.try_get::<Option<String>, _>("glucose_unit")?,
    ) {
        (None, None) => Ok(None),
        (Some(value), Some(unit)) => Glucose::new(value, glucose_unit(&unit)?)
            .map(Some)
            .map_err(decode),
        _ => Err(decode(BadColumn("glucose"))),
    }
}

fn targets_from_row(row: &SqliteRow) -> Result<Option<GlucoseTargets>, sqlx::Error> {
    match (
        finite(row, "target_top")?,
        finite(row, "target_bottom")?,
        row.try_get::<Option<String>, _>("target_unit")?,
    ) {
        (None, None, None) => Ok(None),
        (top, bottom, Some(unit)) => GlucoseTargets::new(glucose_unit(&unit)?, top, bottom)
            .map(Some)
            .map_err(decode),
        _ => Err(decode(BadColumn("target_unit"))),
    }
}

fn treatment_from_row(row: &SqliteRow) -> Result<Treatment, sqlx::Error> {
    let utc_offset = row
        .try_get::<Option<i64>, _>("utc_offset_min")?
        .map(|m| {
            i16::try_from(m)
                .ok()
                .and_then(|m| UtcOffsetMinutes::new(m).ok())
                .ok_or_else(|| decode(BadColumn("utc_offset_min")))
        })
        .transpose()?;
    let values = TreatmentValues {
        occurred_at: DocInstant::new(row.try_get("occurred_at")?).map_err(decode)?,
        utc_offset,
        event_type: bounded(row, "event_type")?,
        insulin: finite(row, "insulin")?,
        carbs: finite(row, "carbs")?,
        fat: finite(row, "fat")?,
        protein: finite(row, "protein")?,
        duration_min: finite(row, "duration_min")?,
        rate: finite(row, "rate")?,
        percent: finite(row, "percent")?,
        absolute: finite(row, "absolute")?,
        relative: finite(row, "relative")?,
        notes: bounded(row, "notes")?,
        author: bounded(row, "author")?,
        glucose: glucose_from_row(row)?,
        glucose_source: bounded(row, "glucose_source")?,
        targets: targets_from_row(row)?,
        profile_name: bounded(row, "profile_name")?,
    };
    Ok(Treatment {
        id: core_id(row, "id")?,
        modified_at: instant(row, "modified_at")?,
        server_created_at: instant(row, "server_created_at")?,
        deleted_at: instant(row, "deleted_at")?,
        values,
    })
}
