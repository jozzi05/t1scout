//! SQL for `devicestatus`: chunked parent INSERT, one `json_each` INSERT per flagged child table, SELECT by ids with
//! four correlated `EXISTS` flags, chunked soft-delete
//! `WITH v AS MATERIALIZED (VALUES …) UPDATE … FROM v WHERE id = v.column1 AND id IN (SELECT column1 FROM v)`,
//! DELETE.
//!
//! SQL text is built only from `'static` names and integer constants; every value is bound. Each batched statement
//! is built in one function used by production and by the EXPLAIN tests.

use sqlx::sqlite::SqliteRow;
use sqlx::{QueryBuilder, Row, Sqlite, SqliteConnection};

use super::{
    DeviceStatus, DeviceStatusError, DeviceStatusValues, DeviceStatusWrite, Subtrees, Validity,
    require_child_row_count,
};
use crate::db::WRITE_BINDS_PER_STATEMENT;
use crate::id::CoreId;
use crate::row::{BadColumn, core_id, decode, ids_json, instant};
use crate::text::BoundedText;
use crate::time::{DocInstant, EpochMillis, UtcOffsetMinutes};

const INSERT_SQL: &str = "INSERT INTO devicestatus \
     (id, modified_at, server_created_at, deleted_at, recorded_at, utc_offset_min, device) ";

const SELECT_SQL: &str = "SELECT t.id, t.modified_at, t.server_created_at, t.deleted_at, \
     t.recorded_at, t.utc_offset_min, t.device, \
     EXISTS (SELECT 1 FROM devicestatus_uploader c WHERE c.parent_id = t.id) AS has_uploader, \
     EXISTS (SELECT 1 FROM devicestatus_pump c WHERE c.parent_id = t.id) AS has_pump, \
     EXISTS (SELECT 1 FROM devicestatus_loop c WHERE c.parent_id = t.id) AS has_loop, \
     EXISTS (SELECT 1 FROM devicestatus_openaps c WHERE c.parent_id = t.id) AS has_openaps \
     FROM json_each(";

const CHILD_UPLOADER: &str = "devicestatus_uploader";
const CHILD_PUMP: &str = "devicestatus_pump";
const CHILD_LOOP: &str = "devicestatus_loop";
const CHILD_OPENAPS: &str = "devicestatus_openaps";

/// Insert row: id, modified_at, server_created_at, deleted_at, recorded_at, utc_offset_min, device.
pub(super) fn insert_binds_per_row() -> usize {
    7
}

pub(super) fn soft_delete_binds_per_row() -> usize {
    2
}

pub(super) fn insert_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / insert_binds_per_row()
}

pub(super) fn soft_delete_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / soft_delete_binds_per_row()
}

type InsertRow<'a> = (&'a CoreId, &'a DeviceStatusValues, Validity, i64);
type SoftDeleteRow = (CoreId, i64);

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

/// Builds one child-table INSERT. `table` is a `'static` name from this module. Production and EXPLAIN tests share
/// this function.
pub(super) fn build_child_insert_query(
    table: &'static str,
    ids: &[CoreId],
) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new("INSERT INTO ");
    query.push(table);
    query.push(" (parent_id) SELECT unhex(value) FROM json_each(");
    query.push_bind(ids_json(ids));
    query.push(")");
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
    query.push(") AS k CROSS JOIN devicestatus t ON t.id = unhex(k.value) ORDER BY k.key");
    query
}

/// Builds the `delete` statement. Production and EXPLAIN tests share this.
pub(super) fn build_delete_query(ids: &[CoreId]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(
        "DELETE FROM devicestatus WHERE id IN (SELECT unhex(value) FROM json_each(",
    );
    query.push_bind(ids_json(ids));
    query.push("))");
    query
}

fn flagged_ids(writes: &[DeviceStatusWrite], flag: fn(&Subtrees) -> bool) -> Vec<CoreId> {
    writes
        .iter()
        .filter_map(|write| match write {
            DeviceStatusWrite::Insert { id, values, .. } if flag(&values.subtrees) => Some(*id),
            DeviceStatusWrite::Insert { .. } => None,
        })
        .collect()
}

async fn insert_children(
    conn: &mut SqliteConnection,
    table: &'static str,
    ids: &[CoreId],
) -> Result<(), DeviceStatusError> {
    if ids.is_empty() {
        return Ok(());
    }
    let mut query = build_child_insert_query(table, ids);
    let affected = query
        .build()
        .execute(&mut *conn)
        .await
        .map_err(DeviceStatusError::Db)?
        .rows_affected();
    require_child_row_count(affected, ids.len())
}

/// Inserts the parent rows, then one child INSERT per table that has any flagged ids.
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
    insert_children(conn, CHILD_UPLOADER, &flagged_ids(writes, |s| s.uploader)).await?;
    insert_children(conn, CHILD_PUMP, &flagged_ids(writes, |s| s.pump)).await?;
    insert_children(conn, CHILD_LOOP, &flagged_ids(writes, |s| s.loop_status)).await?;
    insert_children(conn, CHILD_OPENAPS, &flagged_ids(writes, |s| s.openaps)).await?;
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

fn flag(row: &SqliteRow, col: &'static str) -> Result<bool, sqlx::Error> {
    match row.try_get::<i64, _>(col)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(decode(BadColumn(col))),
    }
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
    let values = DeviceStatusValues {
        recorded_at: DocInstant::new(row.try_get("recorded_at")?).map_err(decode)?,
        utc_offset,
        device: bounded(row, "device")?,
        subtrees: Subtrees {
            uploader: flag(row, "has_uploader")?,
            pump: flag(row, "has_pump")?,
            loop_status: flag(row, "has_loop")?,
            openaps: flag(row, "has_openaps")?,
        },
    };
    Ok(DeviceStatus {
        id: core_id(row, "id")?,
        modified_at: instant(row, "modified_at")?,
        server_created_at: instant(row, "server_created_at")?,
        deleted_at: instant(row, "deleted_at")?,
        values,
    })
}
