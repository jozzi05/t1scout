//! SQL on `ns_devicestatus`: id lookup, chunked insert, get.
//!
//! Id lists go in as one JSON bind (`json_each`). SQL text is built only from `'static` names and integer
//! constants; every value is bound. Each batched statement is built in one function used by production and by
//! the EXPLAIN tests.

use super::NsDevicestatusError;
use super::doc::{NsDevicestatusRow, V1DevicestatusDoc};
use crate::doc::NsId;
use crate::ids::ns_id_lookup_key;
use sqlx::sqlite::SqliteRow;
use sqlx::{QueryBuilder, Row, Sqlite, SqliteConnection};
use t1scout_core::db::{WRITE_BINDS_PER_STATEMENT, build_batch_query};
use t1scout_core::id::CoreId;

/// `devicestatus_id`, `ns_id`, `id_kind`, identifier, subject, modified_by, app, 3 flags, uploader_battery, original.
pub(super) const NS_BINDS_PER_ROW: usize = 12;

pub(super) fn insert_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / NS_BINDS_PER_ROW
}

const INSERT_SQL: &str = "INSERT INTO ns_devicestatus (devicestatus_id, ns_id, id_kind, identifier, \
     subject, modified_by, app, is_read_only, read_only, readonly, uploader_battery, original) ";

const LOOKUP_HEAD: &str = "SELECT n.devicestatus_id, n.ns_id FROM json_each(";
const LOOKUP_TAIL: &str = ") AS k CROSS JOIN ns_devicestatus AS n ON n.ns_id_match = k.value";

pub(super) const GET_SQL: &str = "SELECT n.devicestatus_id, n.ns_id, n.id_kind, n.identifier, n.subject, \
     n.modified_by, n.app, n.is_read_only, n.read_only, n.readonly, n.uploader_battery, \
     json(n.original) AS original FROM ns_devicestatus AS n WHERE n.ns_id_match = ?1";

/// One stored id hit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct IdHit {
    pub(super) devicestatus_id: CoreId,
    pub(super) ns_id: String,
}

fn core_id(row: &SqliteRow, col: &str) -> Result<CoreId, sqlx::Error> {
    let bytes: Vec<u8> = row.try_get(col)?;
    <[u8; 16]>::try_from(bytes)
        .map(CoreId::from_bytes)
        .map_err(|_| sqlx::Error::ColumnDecode {
            index: col.to_owned(),
            source: "not a 16-byte id".into(),
        })
}

fn flag(row: &SqliteRow, col: &str) -> Result<Option<bool>, sqlx::Error> {
    Ok(row.try_get::<Option<i64>, _>(col)?.map(|v| v != 0))
}

/// JSON array of lookup keys for a `json_each` bind.
pub(super) fn keys_json(keys: &[String]) -> String {
    serde_json::json!(keys).to_string()
}

/// Builds the id lookup. Production and EXPLAIN tests share this function.
pub(super) fn build_lookup_query(keys: &[String]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(LOOKUP_HEAD);
    query.push_bind(keys_json(keys));
    query.push(LOOKUP_TAIL);
    query
}

/// Stored rows whose `ns_id_match` is one of `keys`. Empty input runs no statement.
pub(super) async fn lookup_ids(
    conn: &mut SqliteConnection,
    keys: &[String],
) -> Result<Vec<IdHit>, sqlx::Error> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let mut query = build_lookup_query(keys);
    let rows = query.build().fetch_all(conn).await?;
    rows.iter()
        .map(|row| {
            Ok(IdHit {
                devicestatus_id: core_id(row, "devicestatus_id")?,
                ns_id: row.try_get("ns_id")?,
            })
        })
        .collect()
}

type WriteRow<'a> = (CoreId, NsId, &'a V1DevicestatusDoc);

/// Builds one ns INSERT chunk. Production and EXPLAIN tests share this function.
pub(super) fn build_insert_query(chunk: &[WriteRow<'_>]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(INSERT_SQL);
    query.push_values(chunk, |mut row, (id, ns_id, doc)| {
        row.push_bind(id.as_bytes().to_vec());
        row.push_bind(ns_id.as_str().to_owned());
        row.push_bind(ns_id.id_kind());
        row.push_bind(doc.identifier.as_ref().map(|t| t.as_str().to_owned()));
        row.push_bind(doc.subject.as_ref().map(|t| t.as_str().to_owned()));
        row.push_bind(doc.modified_by.as_ref().map(|t| t.as_str().to_owned()));
        row.push_bind(doc.app.as_ref().map(|t| t.as_str().to_owned()));
        row.push_bind(doc.is_read_only.map(i64::from));
        row.push_bind(doc.read_only.map(i64::from));
        row.push_bind(doc.readonly.map(i64::from));
        row.push_bind(doc.uploader_battery);
        row.push("jsonb(");
        row.push_bind_unseparated(doc.original.as_text().to_owned());
        row.push_unseparated(")");
    });
    query
}

/// Inserts the new ns rows. A chunk whose affected-row count differs is a bug.
pub(super) async fn insert_rows(
    conn: &mut SqliteConnection,
    rows: &[WriteRow<'_>],
) -> Result<(), NsDevicestatusError> {
    for chunk in rows.chunks(insert_rows_per_chunk()) {
        let mut query = build_insert_query(chunk);
        let affected = build_batch_query(&mut query, chunk.len(), insert_rows_per_chunk())
            .execute(&mut *conn)
            .await?
            .rows_affected();
        if usize::try_from(affected).ok() != Some(chunk.len()) {
            return Err(NsDevicestatusError::Internal);
        }
    }
    Ok(())
}

fn ns_row(row: &SqliteRow) -> Result<(CoreId, NsDevicestatusRow), sqlx::Error> {
    let ns = NsDevicestatusRow {
        ns_id: row.try_get("ns_id")?,
        id_kind: row.try_get("id_kind")?,
        identifier: row.try_get("identifier")?,
        subject: row.try_get("subject")?,
        modified_by: row.try_get("modified_by")?,
        app: row.try_get("app")?,
        is_read_only: flag(row, "is_read_only")?,
        read_only: flag(row, "read_only")?,
        readonly: flag(row, "readonly")?,
        uploader_battery: row.try_get("uploader_battery")?,
        original: row.try_get("original")?,
    };
    Ok((core_id(row, "devicestatus_id")?, ns))
}

/// 24-hex either case. Soft-deleted rows included.
pub(super) async fn get(
    conn: &mut SqliteConnection,
    id: &str,
) -> Result<Option<(CoreId, NsDevicestatusRow)>, sqlx::Error> {
    let Some(row) = sqlx::query(GET_SQL)
        .bind(ns_id_lookup_key(id).into_owned())
        .fetch_optional(conn)
        .await?
    else {
        return Ok(None);
    };
    Ok(Some(ns_row(&row)?))
}

/// Core id of the row whose `ns_id_match` is `key`, if any.
pub(super) async fn lookup_one(
    conn: &mut SqliteConnection,
    key: &str,
) -> Result<Option<CoreId>, sqlx::Error> {
    let Some(row) =
        sqlx::query("SELECT devicestatus_id FROM ns_devicestatus WHERE ns_id_match = ?1")
            .bind(key)
            .fetch_optional(conn)
            .await?
    else {
        return Ok(None);
    };
    Ok(Some(core_id(&row, "devicestatus_id")?))
}
