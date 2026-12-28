//! SQL for `devicestatus`: chunked parent INSERT, chunked typed child INSERTs, SELECT by ids with four `LEFT JOIN`s
//! on child primary keys, chunked soft-delete
//! `WITH v AS MATERIALIZED (VALUES …) UPDATE … FROM v WHERE id = v.column1 AND id IN (SELECT column1 FROM v)`,
//! DELETE.
//!
//! SQL text is built only from `'static` names and integer constants; every value is bound. Each batched statement
//! is built in one function used by production and by the EXPLAIN tests.

use sqlx::sqlite::SqliteRow;
use sqlx::{QueryBuilder, Row, Sqlite, SqliteConnection};

use super::{
    DeviceStatus, DeviceStatusError, DeviceStatusValues, DeviceStatusWrite, LoopValues,
    OpenapsValues, PumpValues, UploaderValues, Validity, require_child_row_count,
};
use crate::db::WRITE_BINDS_PER_STATEMENT;
use crate::id::CoreId;
use crate::number::FiniteF64;
use crate::row::{BadColumn, core_id, decode, finite, ids_json, instant};
use crate::text::BoundedText;
use crate::time::{DocInstant, EpochMillis, UtcOffsetMinutes};

const INSERT_SQL: &str = "INSERT INTO devicestatus \
     (id, modified_at, server_created_at, deleted_at, recorded_at, utc_offset_min, device) ";

const UPLOADER_INSERT_SQL: &str = "INSERT INTO devicestatus_uploader (parent_id, battery) ";
const PUMP_INSERT_SQL: &str =
    "INSERT INTO devicestatus_pump (parent_id, reservoir, battery_percent, clock_at) ";
const LOOP_INSERT_SQL: &str = "INSERT INTO devicestatus_loop \
     (parent_id, iob, cob, enacted, enacted_at, failure_reason) ";
const OPENAPS_INSERT_SQL: &str = "INSERT INTO devicestatus_openaps (parent_id, iob) ";

const SELECT_SQL: &str = "SELECT t.id, t.modified_at, t.server_created_at, t.deleted_at, \
     t.recorded_at, t.utc_offset_min, t.device, \
     u.parent_id IS NOT NULL AS has_uploader, \
     u.battery AS uploader_battery, \
     p.parent_id IS NOT NULL AS has_pump, \
     p.reservoir, p.battery_percent, p.clock_at, \
     l.parent_id IS NOT NULL AS has_loop, \
     l.iob AS loop_iob, l.cob, l.enacted, l.enacted_at, l.failure_reason, \
     o.parent_id IS NOT NULL AS has_openaps, \
     o.iob AS openaps_iob \
     FROM json_each(";

const SELECT_JOINS: &str = ") AS k CROSS JOIN devicestatus t ON t.id = unhex(k.value) \
     LEFT JOIN devicestatus_uploader u ON u.parent_id = t.id \
     LEFT JOIN devicestatus_pump p ON p.parent_id = t.id \
     LEFT JOIN devicestatus_loop l ON l.parent_id = t.id \
     LEFT JOIN devicestatus_openaps o ON o.parent_id = t.id \
     ORDER BY k.key";

/// Insert row: id, modified_at, server_created_at, deleted_at, recorded_at, utc_offset_min, device.
pub(super) fn insert_binds_per_row() -> usize {
    7
}

pub(super) fn uploader_binds_per_row() -> usize {
    2
}

pub(super) fn pump_binds_per_row() -> usize {
    4
}

pub(super) fn loop_binds_per_row() -> usize {
    6
}

pub(super) fn openaps_binds_per_row() -> usize {
    2
}

pub(super) fn soft_delete_binds_per_row() -> usize {
    2
}

pub(super) fn insert_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / insert_binds_per_row()
}

pub(super) fn uploader_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / uploader_binds_per_row()
}

pub(super) fn pump_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / pump_binds_per_row()
}

pub(super) fn loop_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / loop_binds_per_row()
}

pub(super) fn openaps_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / openaps_binds_per_row()
}

pub(super) fn soft_delete_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / soft_delete_binds_per_row()
}

type InsertRow<'a> = (&'a CoreId, &'a DeviceStatusValues, Validity, i64);
type SoftDeleteRow = (CoreId, i64);
type UploaderInsertRow<'a> = (CoreId, &'a UploaderValues);
type PumpInsertRow<'a> = (CoreId, &'a PumpValues);
type LoopInsertRow<'a> = (CoreId, &'a LoopValues);
type OpenapsInsertRow<'a> = (CoreId, &'a OpenapsValues);

/// Builds one INSERT chunk. Production and EXPLAIN tests share this function.
pub(super) fn build_insert_query<'a>(chunk: &'a [InsertRow<'a>]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(INSERT_SQL);
    query.push_values(chunk, |mut row, (id, values, validity, stamp)| {
        row.push_bind(id.as_bytes().to_vec());
        row.push_bind(*stamp);
        row.push_bind(*stamp);
        row.push_bind((*validity == Validity::Deleted).then_some(*stamp));
        row.push_bind(values.recorded_at.get().get());
        row.push_bind(values.utc_offset.map(|o| i64::from(o.get())));
        row.push_bind(values.device.as_ref().map(|d| d.as_str().to_owned()));
    });
    query
}

/// Builds one uploader INSERT chunk. Production uses this function.
pub(super) fn build_uploader_insert_query<'a>(
    chunk: &'a [UploaderInsertRow<'a>],
) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(UPLOADER_INSERT_SQL);
    query.push_values(chunk, |mut row, (id, values)| {
        row.push_bind(id.as_bytes().to_vec());
        row.push_bind(values.battery);
    });
    query
}

/// Builds one pump INSERT chunk. Production uses this function.
pub(super) fn build_pump_insert_query<'a>(chunk: &'a [PumpInsertRow<'a>]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(PUMP_INSERT_SQL);
    query.push_values(chunk, |mut row, (id, values)| {
        row.push_bind(id.as_bytes().to_vec());
        row.push_bind(values.reservoir.map(FiniteF64::get));
        row.push_bind(values.battery_percent);
        row.push_bind(values.clock.map(|t| t.get().get()));
    });
    query
}

/// Builds one loop INSERT chunk. Production uses this function.
pub(super) fn build_loop_insert_query<'a>(chunk: &'a [LoopInsertRow<'a>]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(LOOP_INSERT_SQL);
    query.push_values(chunk, |mut row, (id, values)| {
        row.push_bind(id.as_bytes().to_vec());
        row.push_bind(values.iob.map(FiniteF64::get));
        row.push_bind(values.cob.map(FiniteF64::get));
        row.push_bind(i64::from(values.enacted));
        row.push_bind(values.enacted_at.map(|t| t.get().get()));
        row.push_bind(
            values
                .failure_reason
                .as_ref()
                .map(|text| text.as_str().to_owned()),
        );
    });
    query
}

/// Builds one openaps INSERT chunk. Production uses this function.
pub(super) fn build_openaps_insert_query<'a>(
    chunk: &'a [OpenapsInsertRow<'a>],
) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(OPENAPS_INSERT_SQL);
    query.push_values(chunk, |mut row, (id, values)| {
        row.push_bind(id.as_bytes().to_vec());
        row.push_bind(values.iob.map(FiniteF64::get));
    });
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
        ") UPDATE devicestatus SET modified_at = v.column2, \
         deleted_at = coalesce(devicestatus.deleted_at, v.column2) \
         FROM v WHERE devicestatus.id = v.column1 AND devicestatus.id IN (SELECT column1 FROM v)",
    );
    query
}

/// Builds the `get_many` statement. Production and EXPLAIN tests share this.
pub(super) fn build_get_many_query(ids: &[CoreId]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(SELECT_SQL);
    query.push_bind(ids_json(ids));
    query.push(SELECT_JOINS);
    query
}

/// Builds the `delete` statement. Production and EXPLAIN tests share this.
pub(super) fn build_delete_query(ids: &[CoreId]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(
        "DELETE FROM devicestatus WHERE id IN (SELECT unhex(value) FROM json_each(",
    );
    query.push_bind(ids_json(ids));
    query.push(")) RETURNING id, modified_at");
    query
}

fn child_rows<'a, T>(
    writes: &'a [DeviceStatusWrite],
    pick: impl Fn(&'a DeviceStatusValues) -> Option<&'a T>,
) -> Vec<(CoreId, &'a T)> {
    writes
        .iter()
        .filter_map(|write| match write {
            DeviceStatusWrite::Insert { id, values, .. } => pick(values).map(|child| (*id, child)),
        })
        .collect()
}

async fn insert_uploader(
    conn: &mut SqliteConnection,
    rows: &[UploaderInsertRow<'_>],
) -> Result<(), DeviceStatusError> {
    for chunk in rows.chunks(uploader_rows_per_chunk()) {
        let mut query = build_uploader_insert_query(chunk);
        let affected =
            crate::db::build_batch_query(&mut query, chunk.len(), uploader_rows_per_chunk())
                .execute(&mut *conn)
                .await
                .map_err(DeviceStatusError::Db)?
                .rows_affected();
        require_child_row_count(affected, chunk.len())?;
    }
    Ok(())
}

async fn insert_pump(
    conn: &mut SqliteConnection,
    rows: &[PumpInsertRow<'_>],
) -> Result<(), DeviceStatusError> {
    for chunk in rows.chunks(pump_rows_per_chunk()) {
        let mut query = build_pump_insert_query(chunk);
        let affected = crate::db::build_batch_query(&mut query, chunk.len(), pump_rows_per_chunk())
            .execute(&mut *conn)
            .await
            .map_err(DeviceStatusError::Db)?
            .rows_affected();
        require_child_row_count(affected, chunk.len())?;
    }
    Ok(())
}

async fn insert_loop(
    conn: &mut SqliteConnection,
    rows: &[LoopInsertRow<'_>],
) -> Result<(), DeviceStatusError> {
    for chunk in rows.chunks(loop_rows_per_chunk()) {
        let mut query = build_loop_insert_query(chunk);
        let affected = crate::db::build_batch_query(&mut query, chunk.len(), loop_rows_per_chunk())
            .execute(&mut *conn)
            .await
            .map_err(DeviceStatusError::Db)?
            .rows_affected();
        require_child_row_count(affected, chunk.len())?;
    }
    Ok(())
}

async fn insert_openaps(
    conn: &mut SqliteConnection,
    rows: &[OpenapsInsertRow<'_>],
) -> Result<(), DeviceStatusError> {
    for chunk in rows.chunks(openaps_rows_per_chunk()) {
        let mut query = build_openaps_insert_query(chunk);
        let affected =
            crate::db::build_batch_query(&mut query, chunk.len(), openaps_rows_per_chunk())
                .execute(&mut *conn)
                .await
                .map_err(DeviceStatusError::Db)?
                .rows_affected();
        require_child_row_count(affected, chunk.len())?;
    }
    Ok(())
}

/// Inserts the parent rows, then one batched INSERT per child table that has any payloads.
pub(super) async fn insert(
    conn: &mut SqliteConnection,
    writes: &[DeviceStatusWrite],
    stamps: &[EpochMillis],
) -> Result<(), DeviceStatusError> {
    let rows: Vec<InsertRow<'_>> = writes
        .iter()
        .zip(stamps)
        .map(|(w, stamp)| match w {
            DeviceStatusWrite::Insert {
                id,
                values,
                validity,
            } => (id, values, *validity, stamp.get()),
        })
        .collect();
    for chunk in rows.chunks(insert_rows_per_chunk()) {
        let mut query = build_insert_query(chunk);
        crate::db::build_batch_query(&mut query, chunk.len(), insert_rows_per_chunk())
            .execute(&mut *conn)
            .await
            .map_err(DeviceStatusError::Db)?;
    }
    insert_uploader(conn, &child_rows(writes, |v| v.uploader.as_ref())).await?;
    insert_pump(conn, &child_rows(writes, |v| v.pump.as_ref())).await?;
    insert_loop(conn, &child_rows(writes, |v| v.loop_status.as_ref())).await?;
    insert_openaps(conn, &child_rows(writes, |v| v.openaps.as_ref())).await?;
    Ok(())
}

pub(super) async fn get_many(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Vec<DeviceStatus>, sqlx::Error> {
    let mut query = build_get_many_query(ids);
    let rows = query.build().fetch_all(conn).await?;
    rows.iter().map(device_status_from_row).collect()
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
        deleted.push((core_id(row, "id")?, instant(row, "modified_at")?));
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

fn flag(row: &SqliteRow, col: &'static str) -> Result<bool, sqlx::Error> {
    match row.try_get::<i64, _>(col)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(decode(BadColumn(col))),
    }
}

fn doc_instant(row: &SqliteRow, col: &'static str) -> Result<Option<DocInstant>, sqlx::Error> {
    row.try_get::<Option<i64>, _>(col)?
        .map(|ms| DocInstant::new(ms).map_err(decode))
        .transpose()
}

fn device_status_from_row(row: &SqliteRow) -> Result<DeviceStatus, sqlx::Error> {
    let utc_offset = row
        .try_get::<Option<i64>, _>("utc_offset_min")?
        .map(|m| {
            i16::try_from(m)
                .ok()
                .and_then(|m| UtcOffsetMinutes::new(m).ok())
                .ok_or_else(|| decode(BadColumn("utc_offset_min")))
        })
        .transpose()?;
    let uploader = if flag(row, "has_uploader")? {
        Some(UploaderValues {
            battery: row.try_get("uploader_battery")?,
        })
    } else {
        None
    };
    let pump = if flag(row, "has_pump")? {
        Some(PumpValues {
            reservoir: finite(row, "reservoir")?,
            battery_percent: row.try_get("battery_percent")?,
            clock: doc_instant(row, "clock_at")?,
        })
    } else {
        None
    };
    let loop_status = if flag(row, "has_loop")? {
        Some(LoopValues {
            iob: finite(row, "loop_iob")?,
            cob: finite(row, "cob")?,
            enacted: flag(row, "enacted")?,
            enacted_at: doc_instant(row, "enacted_at")?,
            failure_reason: bounded(row, "failure_reason")?,
        })
    } else {
        None
    };
    let openaps = if flag(row, "has_openaps")? {
        Some(OpenapsValues {
            iob: finite(row, "openaps_iob")?,
        })
    } else {
        None
    };
    let values = DeviceStatusValues {
        recorded_at: DocInstant::new(row.try_get("recorded_at")?).map_err(decode)?,
        utc_offset,
        device: bounded(row, "device")?,
        uploader,
        pump,
        loop_status,
        openaps,
    };
    Ok(DeviceStatus {
        id: core_id(row, "id")?,
        modified_at: instant(row, "modified_at")?,
        server_created_at: instant(row, "server_created_at")?,
        deleted_at: instant(row, "deleted_at")?,
        values,
    })
}
