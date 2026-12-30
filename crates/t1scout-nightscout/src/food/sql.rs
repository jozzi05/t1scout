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
use sqlx::{QueryBuilder, Sqlite, SqliteConnection};
use t1scout_core::db::{WRITE_BINDS_PER_STATEMENT, build_batch_query};
use t1scout_core::id::{CoreId, ids_json};
use t1scout_core::time::DocInstant;

use super::NsFoodError;
use super::doc::NsFoodRow;
use crate::doc::{NsId, StoredNsId};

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
/// `ns_id DESC` is ObjectId before string, then larger `_id`. Nightscout columns are aliased `ext_*`
/// so the get path and the query-engine join decode through the same [`NsFoodRow`].
pub(crate) const FIND_ONE_SQL: &str = "SELECT food_id, ns_id AS ext_ns_id, id_kind AS ext_id_kind, identifier AS ext_identifier, \
     date_at AS ext_date_at, app AS ext_app, subject AS ext_subject, modified_by AS ext_modified_by, \
     is_read_only AS ext_is_read_only, read_only AS ext_read_only, readonly AS ext_readonly, json(extra) AS ext_extra \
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

/// Identifying lookup row: Nightscout columns and selected `extra` paths. The core row is loaded
/// after the winner is chosen. `extra_app` / `extra_subject` / `extra_modified_by` hold a KD-63
/// non-string value when the column is NULL. JSON `null` on those paths is read back as absent by
/// `#[sqlx(json(nullable))]`.
#[derive(sqlx::FromRow)]
pub(super) struct IdentifyingRow {
    pub food_id: CoreId,
    #[sqlx(flatten, try_from = "StoredNsId")]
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
    #[sqlx(json(nullable))]
    pub extra_app: Option<Value>,
    #[sqlx(json(nullable))]
    pub extra_subject: Option<Value>,
    #[sqlx(json(nullable))]
    pub extra_modified_by: Option<Value>,
}

#[derive(sqlx::FromRow)]
pub(super) struct FindOneRow {
    pub food_id: CoreId,
    #[sqlx(flatten)]
    pub ns: NsFoodRow,
}

/// Nightscout `findOne` (`filterForOne`). Production and EXPLAIN tests share [`FIND_ONE_SQL`].
pub(super) async fn find_one(
    conn: &mut SqliteConnection,
    identifier: &str,
    ns_id_match: &str,
) -> Result<Option<FindOneRow>, NsFoodError> {
    Ok(sqlx::query_as::<_, FindOneRow>(FIND_ONE_SQL)
        .bind(identifier)
        .bind(ns_id_match)
        .fetch_optional(conn)
        .await?)
}

/// Identifying lookup. Production and EXPLAIN tests share [`IDENTIFYING_LOOKUP_SQL`].
pub(super) async fn identifying_lookup(
    conn: &mut SqliteConnection,
    identifier: &str,
    ns_id_match: &str,
) -> Result<Option<IdentifyingRow>, NsFoodError> {
    Ok(sqlx::query_as::<_, IdentifyingRow>(IDENTIFYING_LOOKUP_SQL)
        .bind(identifier)
        .bind(ns_id_match)
        .fetch_optional(conn)
        .await?)
}

/// Fallback ns-by-PK. Empty `ids` runs no statement. Production and EXPLAIN tests share [`FALLBACK_NS_SQL`].
pub(super) async fn fallback_ns(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Vec<IdentifyingRow>, NsFoodError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    Ok(sqlx::query_as::<_, IdentifyingRow>(FALLBACK_NS_SQL)
        .bind(ids_json(ids))
        .fetch_all(conn)
        .await?)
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
        row.push_bind(write.is_read_only);
        row.push_bind(write.read_only);
        row.push_bind(write.readonly);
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
        row.push_bind(write.is_read_only);
        row.push_bind(write.read_only);
        row.push_bind(write.readonly);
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
