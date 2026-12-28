//! SQL on `ns_food`: `find_one` (`filterForOne`), identifying lookup (`identifyingFilter`), fallback
//! ns-by-PK, chunked insert and replace.
//!
//! SQL text is built only from `'static` names and integer constants; every value is bound. Production
//! and EXPLAIN tests share the lookup statements and the insert/replace builders. Identifying lookup
//! reads `extra -> '$.…'` paths; it never loads the whole `extra` document.
//!
//! The identifier index is partial (`WHERE identifier IS NOT NULL`). `identifier = ?` implies that
//! predicate, so the OR lookup plans as `SEARCH … (identifier=?)`. The partial index prevents a misplan
//! of the identifying `IS NULL` arm.

use serde_json::Value;
use sqlx::sqlite::SqliteRow;
use sqlx::{QueryBuilder, Row, Sqlite, SqliteConnection};
use t1scout_core::db::{WRITE_BINDS_PER_STATEMENT, build_batch_query};
use t1scout_core::id::CoreId;
use t1scout_core::time::DocInstant;

use super::NsFoodError;
use super::doc::NsFoodRow;
use crate::doc::NsId;
use crate::sql::{ids_json, ns_name};

const INSERT_BINDS_PER_ROW: usize = 12;
const REPLACE_BINDS_PER_ROW: usize = 10;
const INSERT_ROWS_PER_CHUNK: usize = WRITE_BINDS_PER_STATEMENT / INSERT_BINDS_PER_ROW;
const REPLACE_ROWS_PER_CHUNK: usize = WRITE_BINDS_PER_STATEMENT / REPLACE_BINDS_PER_ROW;

const _: () = {
    assert!(INSERT_ROWS_PER_CHUNK == 682);
    assert!(REPLACE_ROWS_PER_CHUNK == 819);
    assert!(INSERT_ROWS_PER_CHUNK * INSERT_BINDS_PER_ROW <= WRITE_BINDS_PER_STATEMENT);
    assert!(REPLACE_ROWS_PER_CHUNK * REPLACE_BINDS_PER_ROW <= WRITE_BINDS_PER_STATEMENT);
};

/// Read / DELETE lookup (`filterForOne`). Bound `?1` = path identifier, `?2` = `ns_id_lookup_key(?1)`.
/// Soft-deleted rows are returned (`deleted_at` lives on the core row). SQLite `ORDER BY identifier DESC`
/// puts NULL last and `''` above NULL, like Mongo; `TEXT` compares as BINARY. `id_kind ASC` then
/// `ns_id DESC` is ObjectId before string, then larger `_id`.
pub(crate) const FIND_ONE_SQL: &str = "SELECT food_id, ns_id, id_kind, identifier, date_at, app, subject, modified_by, \
     is_read_only, read_only, readonly, json(extra) AS extra \
     FROM ns_food \
     WHERE identifier = ?1 \
        OR ns_id_match = ?2 \
     ORDER BY identifier DESC, id_kind ASC, ns_id DESC \
     LIMIT 1";

/// PUT / PATCH / POST dedup lookup (`identifyingFilter`). Bound `?1` = path identifier,
/// `?2` = `ns_id_lookup_key(?1)`. Soft-deleted rows are returned. Unary `+` keeps the `IS NULL` arm
/// from being rewritten; the partial identifier index prevents a misplan when ANALYZE stats show few
/// NULL identifiers. Identifying lookup reads extra JSON paths; it does not load the whole extra document.
pub(crate) const IDENTIFYING_LOOKUP_SQL: &str = "SELECT food_id, ns_id, id_kind, identifier, date_at, app, subject, modified_by, \
     is_read_only, read_only, readonly, \
     extra -> '$.date' AS date, extra -> '$.utcOffset' AS utc_offset, \
     extra -> '$.eventType' AS event_type, extra -> '$.device' AS device, \
     extra -> '$.app' AS extra_app, extra -> '$.subject' AS extra_subject, \
     extra -> '$.modifiedBy' AS extra_modified_by \
     FROM ns_food \
     WHERE identifier = ?1 \
        OR (+identifier IS NULL AND ns_id_match = ?2) \
     ORDER BY identifier DESC, id_kind ASC, ns_id DESC \
     LIMIT 1";

/// Fallback (c) ns rows: core ids from `food::find_occurred_at`, identifier NULL. Bound `?1` =
/// [`ids_json`]. Same identifying columns as [`IDENTIFYING_LOOKUP_SQL`].
pub(crate) const FALLBACK_NS_SQL: &str = "SELECT food_id, ns_id, id_kind, identifier, date_at, app, subject, modified_by, \
     is_read_only, read_only, readonly, \
     extra -> '$.date' AS date, extra -> '$.utcOffset' AS utc_offset, \
     extra -> '$.eventType' AS event_type, extra -> '$.device' AS device, \
     extra -> '$.app' AS extra_app, extra -> '$.subject' AS extra_subject, \
     extra -> '$.modifiedBy' AS extra_modified_by \
     FROM ns_food \
     WHERE food_id IN (SELECT unhex(value) FROM json_each(?1)) \
       AND +identifier IS NULL";

const INSERT_SQL: &str = "INSERT INTO ns_food (food_id, ns_id, id_kind, identifier, date_at, app, subject, modified_by, \
     is_read_only, read_only, readonly, extra) ";

const REPLACE_SET: &str = ") UPDATE ns_food SET identifier = v.column2, date_at = v.column3, app = v.column4, \
     subject = v.column5, modified_by = v.column6, is_read_only = v.column7, \
     read_only = v.column8, readonly = v.column9, extra = jsonb(v.column10) \
     FROM v \
     WHERE ns_food.food_id = v.column1 AND ns_food.food_id IN (SELECT column1 FROM v)";

pub(super) fn insert_rows_per_chunk() -> usize {
    INSERT_ROWS_PER_CHUNK
}

pub(crate) fn replace_rows_per_chunk() -> usize {
    REPLACE_ROWS_PER_CHUNK
}

pub(crate) struct NsWrite<'a> {
    pub food_id: CoreId,
    pub ns_id: &'a NsId,
    pub identifier: Option<&'a str>,
    pub date_at: Option<i64>,
    pub app: Option<&'a str>,
    pub subject: Option<&'a str>,
    pub modified_by: Option<&'a str>,
    pub is_read_only: Option<bool>,
    pub read_only: Option<bool>,
    pub readonly: Option<bool>,
    pub extra: Option<&'a str>,
}

fn flag_bind(value: Option<bool>) -> Option<i64> {
    value.map(i64::from)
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

fn flag(row: &SqliteRow, prefix: &str, col: &str) -> Result<Option<bool>, sqlx::Error> {
    Ok(row
        .try_get::<Option<i64>, _>(ns_name(prefix, col).as_str())?
        .map(|v| v != 0))
}

fn ns_id_of(row: &SqliteRow, prefix: &str) -> Result<NsId, sqlx::Error> {
    let id_kind: i64 = row.try_get(ns_name(prefix, "id_kind").as_str())?;
    let ns_id_text: String = row.try_get(ns_name(prefix, "ns_id").as_str())?;
    NsId::stored(ns_id_text, id_kind).map_err(|_| sqlx::Error::ColumnDecode {
        index: ns_name(prefix, "ns_id"),
        source: "stored _id failed NsId".into(),
    })
}

fn date_at_of(row: &SqliteRow, prefix: &str) -> Result<Option<DocInstant>, sqlx::Error> {
    let col = ns_name(prefix, "date_at");
    row.try_get::<Option<i64>, _>(col.as_str())?
        .map(|ms| {
            DocInstant::new(ms).map_err(|_| sqlx::Error::ColumnDecode {
                index: col.clone(),
                source: "stored date_at is out of range".into(),
            })
        })
        .transpose()
}

/// Parse one `extra -> '$.…'` text. SQL NULL is a missing field. Any other parse failure is a bug: stored
/// `extra` is `Extra::check` output.
fn json_path(row: &SqliteRow, col: &str) -> Result<Option<Value>, NsFoodError> {
    let text: Option<String> = row.try_get(col)?;
    match text {
        None => Ok(None),
        Some(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|_| NsFoodError::Internal),
    }
}

/// Like [`json_path`], but JSON `null` is read back as absent (KD-63 / KD-79).
fn json_path_or_absent(row: &SqliteRow, col: &str) -> Result<Option<Value>, NsFoodError> {
    Ok(json_path(row, col)?.filter(|value| !value.is_null()))
}

/// Identifying lookup row: Nightscout columns and selected `extra` paths. The core row is loaded
/// after the winner is chosen.
pub(super) struct IdentifyingRow {
    pub food_id: CoreId,
    pub ns_id: NsId,
    pub identifier: Option<String>,
    pub date_at: Option<DocInstant>,
    pub app: Option<String>,
    pub subject: Option<String>,
    pub modified_by: Option<String>,
    pub is_read_only: Option<bool>,
    pub read_only: Option<bool>,
    pub readonly: Option<bool>,
    pub date: Option<Value>,
    pub utc_offset: Option<Value>,
    pub event_type: Option<Value>,
    pub device: Option<Value>,
    pub extra_app: Option<Value>,
    pub extra_subject: Option<Value>,
    pub extra_modified_by: Option<Value>,
}

fn identifying_from_row(row: &SqliteRow) -> Result<IdentifyingRow, NsFoodError> {
    Ok(IdentifyingRow {
        food_id: core_id(row, "food_id")?,
        ns_id: ns_id_of(row, "")?,
        identifier: row.try_get("identifier")?,
        date_at: date_at_of(row, "")?,
        app: row.try_get("app")?,
        subject: row.try_get("subject")?,
        modified_by: row.try_get("modified_by")?,
        is_read_only: flag(row, "", "is_read_only")?,
        read_only: flag(row, "", "read_only")?,
        readonly: flag(row, "", "readonly")?,
        date: json_path(row, "date")?,
        utc_offset: json_path(row, "utc_offset")?,
        event_type: json_path(row, "event_type")?,
        device: json_path(row, "device")?,
        extra_app: json_path_or_absent(row, "extra_app")?,
        extra_subject: json_path_or_absent(row, "extra_subject")?,
        extra_modified_by: json_path_or_absent(row, "extra_modified_by")?,
    })
}

pub(super) struct FindOneRow {
    pub food_id: CoreId,
    pub ns: NsFoodRow,
}

fn find_one_from_row(row: &SqliteRow) -> Result<FindOneRow, NsFoodError> {
    Ok(FindOneRow {
        food_id: core_id(row, "food_id")?,
        ns: ns_food_row(row, "")?,
    })
}

/// Nightscout `findOne` (`filterForOne`). Production and EXPLAIN tests share [`FIND_ONE_SQL`].
pub(super) async fn find_one(
    conn: &mut SqliteConnection,
    identifier: &str,
    ns_id_match: &str,
) -> Result<Option<FindOneRow>, NsFoodError> {
    let row = sqlx::query(FIND_ONE_SQL)
        .bind(identifier)
        .bind(ns_id_match)
        .fetch_optional(conn)
        .await?;
    row.map(|row| find_one_from_row(&row)).transpose()
}

/// Identifying lookup. Production and EXPLAIN tests share [`IDENTIFYING_LOOKUP_SQL`].
pub(super) async fn identifying_lookup(
    conn: &mut SqliteConnection,
    identifier: &str,
    ns_id_match: &str,
) -> Result<Option<IdentifyingRow>, NsFoodError> {
    let row = sqlx::query(IDENTIFYING_LOOKUP_SQL)
        .bind(identifier)
        .bind(ns_id_match)
        .fetch_optional(conn)
        .await?;
    row.map(|row| identifying_from_row(&row)).transpose()
}

/// Fallback ns-by-PK. Empty `ids` runs no statement. Production and EXPLAIN tests share [`FALLBACK_NS_SQL`].
pub(super) async fn fallback_ns(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Vec<IdentifyingRow>, NsFoodError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows = sqlx::query(FALLBACK_NS_SQL)
        .bind(ids_json(ids))
        .fetch_all(conn)
        .await?;
    rows.iter().map(identifying_from_row).collect()
}

/// Builds one INSERT chunk. Production and EXPLAIN tests share this function.
pub(super) fn build_insert_query<'a>(chunk: &'a [NsWrite<'a>]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(INSERT_SQL);
    query.push_values(chunk, |mut row, write| {
        row.push_bind(write.food_id.as_bytes().to_vec());
        row.push_bind(write.ns_id.as_str().to_owned());
        row.push_bind(write.ns_id.id_kind());
        row.push_bind(write.identifier.map(str::to_owned));
        row.push_bind(write.date_at);
        row.push_bind(write.app.map(str::to_owned));
        row.push_bind(write.subject.map(str::to_owned));
        row.push_bind(write.modified_by.map(str::to_owned));
        row.push_bind(flag_bind(write.is_read_only));
        row.push_bind(flag_bind(write.read_only));
        row.push_bind(flag_bind(write.readonly));
        row.push("jsonb(");
        row.push_bind_unseparated(write.extra.map(str::to_owned));
        row.push_unseparated(")");
    });
    query
}

/// Builds one replace chunk: CTE + `food_id IN (SELECT column1 FROM v)`. Production and EXPLAIN tests
/// share this function. Does not SET `ns_id` / `id_kind`.
pub(crate) fn build_replace_query<'a>(chunk: &'a [NsWrite<'a>]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new("WITH v AS MATERIALIZED (");
    query.push_values(chunk, |mut row, write| {
        row.push_bind(write.food_id.as_bytes().to_vec());
        row.push_bind(write.identifier.map(str::to_owned));
        row.push_bind(write.date_at);
        row.push_bind(write.app.map(str::to_owned));
        row.push_bind(write.subject.map(str::to_owned));
        row.push_bind(write.modified_by.map(str::to_owned));
        row.push_bind(flag_bind(write.is_read_only));
        row.push_bind(flag_bind(write.read_only));
        row.push_bind(flag_bind(write.readonly));
        row.push_bind(write.extra.map(str::to_owned));
    });
    query.push(REPLACE_SET);
    query
}

/// Inserts ns rows. Unique `ns_id_match` is left to the caller (`DuplicateId`).
pub(super) async fn insert_rows(
    conn: &mut SqliteConnection,
    rows: &[NsWrite<'_>],
) -> Result<(), sqlx::Error> {
    for chunk in rows.chunks(insert_rows_per_chunk()) {
        let mut query = build_insert_query(chunk);
        build_batch_query(&mut query, chunk.len(), insert_rows_per_chunk())
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// Decodes an `ns_food` companion. `prefix` is `""` on the get path and `"ext_"` on query aliases.
/// A stored `extra` that is not JSON is [`sqlx::Error::ColumnDecode`].
pub(super) fn ns_food_row(row: &SqliteRow, prefix: &str) -> Result<NsFoodRow, sqlx::Error> {
    let extra_col = ns_name(prefix, "extra");
    let extra_text: Option<String> = row.try_get(extra_col.as_str())?;
    let extra = match extra_text {
        None => None,
        Some(text) => Some(
            serde_json::from_str(&text).map_err(|_| sqlx::Error::ColumnDecode {
                index: extra_col,
                source: "stored extra is not JSON".into(),
            })?,
        ),
    };
    Ok(NsFoodRow {
        ns_id: ns_id_of(row, prefix)?,
        identifier: row.try_get(ns_name(prefix, "identifier").as_str())?,
        date_at: date_at_of(row, prefix)?,
        app: row.try_get(ns_name(prefix, "app").as_str())?,
        subject: row.try_get(ns_name(prefix, "subject").as_str())?,
        modified_by: row.try_get(ns_name(prefix, "modified_by").as_str())?,
        is_read_only: flag(row, prefix, "is_read_only")?,
        read_only: flag(row, prefix, "read_only")?,
        readonly: flag(row, prefix, "readonly")?,
        extra,
    })
}

/// Replaces ns rows. Returns the summed affected-row count.
pub(super) async fn replace_rows(
    conn: &mut SqliteConnection,
    rows: &[NsWrite<'_>],
) -> Result<u64, sqlx::Error> {
    let mut affected = 0_u64;
    for chunk in rows.chunks(replace_rows_per_chunk()) {
        let mut query = build_replace_query(chunk);
        affected += build_batch_query(&mut query, chunk.len(), replace_rows_per_chunk())
            .execute(&mut *conn)
            .await?
            .rows_affected();
    }
    Ok(affected)
}
