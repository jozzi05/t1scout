//! SQL for `entries`: chunked INSERT, chunked masked `UPDATE … FROM` a materialized VALUES list, SELECT by id.
//!
//! Column names, bind order and patch mask bits all come from [`patch_columns`], so they can't drift apart. SQL text
//! is built only from those `'static` names and integer constants; every value is bound.

use std::sync::LazyLock;

use sqlx::sqlite::SqliteRow;
use sqlx::{QueryBuilder, Row, Sqlite, SqliteConnection};

use super::{
    Change, Direction, Entry, EntryKind, EntryPatch, EntryValues, EntryWrite, Validity,
    lookup_value,
};
use crate::db::WRITE_BINDS_PER_STATEMENT;
use crate::id::CoreId;
use crate::row::{BadColumn, Bind, decode, finite, ids_json, instant, int, push, real};
use crate::text::BoundedText;
use crate::time::{DocInstant, EpochMillis, UtcOffsetMinutes};

/// The value columns in table order. Column `i` is mask bit `1 << i` of a patch and bind `5 + i` of a VALUES row.
fn patch_columns(p: &EntryPatch) -> [(&'static str, Change<Bind<'_>>); 18] {
    [
        (
            "measured_at",
            p.measured_at.map(|v| int(Some(v.get().get()))),
        ),
        (
            "utc_offset_min",
            p.utc_offset.map(|v| int(v.map(|o| i64::from(o.get())))),
        ),
        ("kind", p.kind.map(|v| Bind::Text(v.map(EntryKind::as_str)))),
        ("sgv_mgdl", p.sgv_mgdl.map(real)),
        ("mbg_mgdl", p.mbg_mgdl.map(real)),
        (
            "direction",
            p.direction.map(|v| Bind::Text(v.map(Direction::as_str))),
        ),
        ("trend", p.trend.map(int)),
        ("trend_rate", p.trend_rate.map(real)),
        ("delta", p.delta.map(real)),
        ("noise", p.noise.map(int)),
        ("raw_filtered", p.raw_filtered.map(real)),
        ("raw_unfiltered", p.raw_unfiltered.map(real)),
        ("rssi", p.rssi.map(int)),
        (
            "device",
            p.device
                .as_ref()
                .map(|v| Bind::Text(v.as_ref().map(BoundedText::as_str))),
        ),
        ("cal_slope", p.cal_slope.map(real)),
        ("cal_intercept", p.cal_intercept.map(real)),
        ("cal_scale", p.cal_scale.map(real)),
        (
            "is_calibration",
            p.is_calibration.map(|v| int(v.map(i64::from))),
        ),
    ]
}

pub(super) static VALUE_COLUMNS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    patch_columns(&EntryPatch::default())
        .iter()
        .map(|(name, _)| *name)
        .collect()
});

/// Insert row: id, modified_at, server_created_at, deleted_at, then the value columns.
pub(super) fn insert_binds_per_row() -> usize {
    4 + VALUE_COLUMNS.len()
}

/// Patch row: id, stamp, deleted flag, mask, then the value columns (`Keep` binds NULL).
pub(super) fn patch_binds_per_row() -> usize {
    4 + VALUE_COLUMNS.len()
}

pub(super) fn insert_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / insert_binds_per_row()
}

pub(super) fn patch_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / patch_binds_per_row()
}

/// Soft-delete row: id, stamp.
pub(super) fn soft_delete_binds_per_row() -> usize {
    2
}

pub(super) fn soft_delete_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / soft_delete_binds_per_row()
}

static INSERT_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "INSERT INTO entries (id, modified_at, server_created_at, deleted_at, {}) ",
        VALUE_COLUMNS.join(", ")
    )
});

/// Batched patch of unique keys (callers dedupe). `IN (SELECT column1 FROM v)` lets SQLite search
/// `entries.id` whatever `sqlite_stat1` says. `MATERIALIZED` records that `v` is read twice.
const PATCH_HEAD: &str = "WITH v AS MATERIALIZED (";

/// `col = CASE WHEN v.column4 & bit THEN v.column<5+i> ELSE entries.col END` per value column.
static PATCH_TAIL_SQL: LazyLock<String> = LazyLock::new(|| {
    let set: Vec<String> = VALUE_COLUMNS
        .iter()
        .enumerate()
        .map(|(i, name)| {
            format!(
                "{name} = CASE WHEN v.column4 & {bit} THEN v.column{col} ELSE entries.{name} END",
                bit = 1_i64 << i,
                col = i + 5
            )
        })
        .collect();
    format!(
        ") UPDATE entries SET {}, modified_at = v.column2, \
         deleted_at = CASE WHEN v.column3 THEN coalesce(entries.deleted_at, v.column2) ELSE NULL END \
         FROM v WHERE entries.id = v.column1 AND entries.id IN (SELECT column1 FROM v)",
        set.join(", ")
    )
});

pub(super) static SELECT_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "SELECT id, modified_at, server_created_at, deleted_at, {} FROM entries WHERE id = ?1",
        VALUE_COLUMNS.join(", ")
    )
});

/// Inserts the `Insert` writes, `stamps[i]` belonging to `writes[i]`.
pub(super) async fn insert(
    conn: &mut SqliteConnection,
    writes: &[EntryWrite],
    stamps: &[EpochMillis],
) -> Result<(), sqlx::Error> {
    let rows: Vec<_> = writes
        .iter()
        .zip(stamps)
        .filter_map(|(w, stamp)| match w {
            EntryWrite::Insert {
                id,
                values,
                validity,
            } => Some((id, EntryPatch::set_all(values), *validity, stamp.get())),
            EntryWrite::Patch { .. } => None,
        })
        .collect();
    for chunk in rows.chunks(insert_rows_per_chunk()) {
        let mut query = QueryBuilder::<Sqlite>::new(INSERT_SQL.as_str());
        query.push_values(chunk, |mut row, (id, patch, validity, stamp)| {
            row.push_bind(id.as_bytes().to_vec());
            row.push_bind(*stamp);
            row.push_bind(*stamp);
            row.push_bind((*validity == Validity::Deleted).then_some(*stamp));
            for (_, change) in patch_columns(patch) {
                push(&mut row, set_value(change));
            }
        });
        crate::db::build_batch_query(&mut query, chunk.len(), insert_rows_per_chunk())
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// An insert sets every column; `Keep` can't occur there and binds NULL.
fn set_value(change: Change<Bind<'_>>) -> Bind<'_> {
    match change {
        Change::Set(bind) => bind,
        Change::Keep => Bind::Int(None),
    }
}

pub(super) fn patch_query(chunk: &[(&CoreId, &EntryPatch, Validity, i64)]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(PATCH_HEAD);
    query.push_values(chunk, |mut row, (id, patch, validity, stamp)| {
        let columns = patch_columns(patch);
        let mask = columns
            .iter()
            .enumerate()
            .filter(|(_, (_, change))| matches!(change, Change::Set(_)))
            .fold(0_i64, |mask, (i, _)| mask | (1 << i));
        row.push_bind(id.as_bytes().to_vec());
        row.push_bind(*stamp);
        row.push_bind(*validity == Validity::Deleted);
        row.push_bind(mask);
        for (_, change) in columns {
            push(&mut row, set_value(change));
        }
    });
    query.push(PATCH_TAIL_SQL.as_str());
    query
}

/// Applies the `Patch` writes; returns the rows the UPDATEs matched.
pub(super) async fn patch(
    conn: &mut SqliteConnection,
    writes: &[EntryWrite],
    stamps: &[EpochMillis],
) -> Result<u64, sqlx::Error> {
    let rows: Vec<_> = writes
        .iter()
        .zip(stamps)
        .filter_map(|(w, stamp)| match w {
            EntryWrite::Patch {
                id,
                patch,
                validity,
            } => Some((id, patch, *validity, stamp.get())),
            EntryWrite::Insert { .. } => None,
        })
        .collect();
    let mut affected = 0;
    for chunk in rows.chunks(patch_rows_per_chunk()) {
        let mut query = patch_query(chunk);
        affected += crate::db::build_batch_query(&mut query, chunk.len(), patch_rows_per_chunk())
            .execute(&mut *conn)
            .await?
            .rows_affected();
    }
    Ok(affected)
}

type SoftDeleteRow = (CoreId, i64);

/// Builds one soft-delete chunk: CTE + `id IN (SELECT column1 FROM v)`. Production and EXPLAIN tests share this.
pub(super) fn build_soft_delete_query(chunk: &[SoftDeleteRow]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new("WITH v AS MATERIALIZED (");
    query.push_values(chunk, |mut row, (id, stamp)| {
        row.push_bind(id.as_bytes().to_vec());
        row.push_bind(*stamp);
    });
    query.push(
        ") UPDATE entries SET modified_at = v.column2, \
         deleted_at = coalesce(entries.deleted_at, v.column2) \
         FROM v WHERE entries.id = v.column1 AND entries.id IN (SELECT column1 FROM v)",
    );
    query
}

/// Builds the `delete` statement. Production and EXPLAIN tests share this.
pub(super) fn build_delete_query(ids: &[CoreId]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(
        "DELETE FROM entries WHERE id IN (SELECT unhex(value) FROM json_each(",
    );
    query.push_bind(ids_json(ids));
    query.push(")) RETURNING id, modified_at");
    query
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

pub(super) async fn get(
    conn: &mut SqliteConnection,
    id: CoreId,
) -> Result<Option<Entry>, sqlx::Error> {
    let row = sqlx::query(sqlx::AssertSqlSafe(SELECT_SQL.as_str()))
        .bind(id.as_bytes().to_vec())
        .fetch_optional(conn)
        .await?;
    row.map(|row| entry_from_row(&row)).transpose()
}

fn enumerated<T: Copy>(
    row: &SqliteRow,
    col: &'static str,
    all: &[(T, &'static str)],
) -> Result<Option<T>, sqlx::Error> {
    row.try_get::<Option<String>, _>(col)?
        .map(|s| lookup_value(all, &s).ok_or_else(|| decode(BadColumn(col))))
        .transpose()
}

pub(super) fn entry_from_row(row: &SqliteRow) -> Result<Entry, sqlx::Error> {
    let utc_offset = row
        .try_get::<Option<i64>, _>("utc_offset_min")?
        .map(|m| {
            i16::try_from(m)
                .ok()
                .and_then(|m| UtcOffsetMinutes::new(m).ok())
                .ok_or_else(|| decode(BadColumn("utc_offset_min")))
        })
        .transpose()?;
    let device = row
        .try_get::<Option<String>, _>("device")?
        .map(|s| BoundedText::new(s).map_err(decode))
        .transpose()?;
    let values = EntryValues {
        measured_at: DocInstant::new(row.try_get("measured_at")?).map_err(decode)?,
        utc_offset,
        kind: enumerated(row, "kind", &EntryKind::ALL)?,
        sgv_mgdl: finite(row, "sgv_mgdl")?,
        mbg_mgdl: finite(row, "mbg_mgdl")?,
        direction: enumerated(row, "direction", &Direction::ALL)?,
        trend: row.try_get("trend")?,
        trend_rate: finite(row, "trend_rate")?,
        delta: finite(row, "delta")?,
        noise: row.try_get("noise")?,
        raw_filtered: finite(row, "raw_filtered")?,
        raw_unfiltered: finite(row, "raw_unfiltered")?,
        rssi: row.try_get("rssi")?,
        device,
        cal_slope: finite(row, "cal_slope")?,
        cal_intercept: finite(row, "cal_intercept")?,
        cal_scale: finite(row, "cal_scale")?,
        is_calibration: row.try_get::<Option<bool>, _>("is_calibration")?,
    };
    Ok(Entry {
        id: row.try_get::<CoreId, _>("id")?,
        modified_at: instant(row, "modified_at")?,
        server_created_at: instant(row, "server_created_at")?,
        deleted_at: instant(row, "deleted_at")?,
        values,
    })
}
