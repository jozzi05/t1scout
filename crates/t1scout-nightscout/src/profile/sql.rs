//! SQL on `ns_profile`: `_id` existence lookup, chunked insert, load by core ids, Nightscout tie rank.
//!
//! SQL text is built only from `'static` names and integer constants; every value is bound. Each statement is
//! built in one function used by production and by the EXPLAIN tests.

use std::fmt::Write;
use std::sync::LazyLock;

use sqlx::sqlite::SqliteRow;
use sqlx::{QueryBuilder, Row, Sqlite, SqliteConnection};
use t1scout_core::db::{WRITE_BINDS_PER_STATEMENT, build_batch_query};
use t1scout_core::id::CoreId;

use super::{NsProfileError, NsProfileRow};
use crate::doc::NsId;

/// profile_id, ns_id, id_kind, identifier, subject, modified_by, app, three flags, units_text, extra.
pub(super) const NS_BINDS_PER_ROW: usize = 12;

pub(super) fn insert_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / NS_BINDS_PER_ROW
}

static INSERT_SQL: LazyLock<String> = LazyLock::new(|| {
    "INSERT INTO ns_profile (profile_id, ns_id, id_kind, identifier, subject, modified_by, app, \
     is_read_only, read_only, readonly, units_text, extra) "
        .to_owned()
});

const LOAD_HEAD: &str = "SELECT n.profile_id, n.ns_id, n.id_kind, n.identifier, n.subject, n.modified_by, n.app, \
     n.is_read_only, n.read_only, n.readonly, n.units_text, json(n.extra) AS extra \
     FROM json_each(";
// Load is keyed by the caller id list (`json_each`). `join_ns` matches rows by core id, so the statement
// does not sort; that keeps the plan free of `USE TEMP B-TREE FOR ORDER BY`.
const LOAD_TAIL: &str = ") AS k CROSS JOIN ns_profile AS n ON n.profile_id = unhex(k.value)";

const LOOKUP_HEAD: &str = "SELECT 1 FROM json_each(";
const LOOKUP_TAIL: &str = ") AS k CROSS JOIN ns_profile AS n ON n.ns_id_match = k.value LIMIT 1";

/// LEFT JOIN so a tie id with no `ns_profile` row sorts first (`profile_id IS NULL`) and becomes `MissingNsRow`.
/// Sorted input is the newest `valid_from` tie set from `profile::newest_ids` (equality SEARCH on one key).
const TIE_RANK_HEAD: &str = "SELECT n.profile_id FROM json_each(";
const TIE_RANK_TAIL: &str = ") AS k LEFT JOIN ns_profile AS n ON n.profile_id = unhex(k.value) \
     ORDER BY (n.profile_id IS NULL) DESC, n.id_kind ASC, n.ns_id DESC, n.profile_id DESC LIMIT 1";

/// JSON array of lowercase hex ids for a `json_each` bind.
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

/// JSON array of lookup keys. `serde_json` escapes quotes, backslashes and control characters.
#[expect(clippy::expect_used, reason = "Vec<String> serialises")]
pub(super) fn keys_json(keys: &[String]) -> String {
    serde_json::to_string(keys).expect("Vec<String> serialises")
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

fn ns_from_row(row: &SqliteRow) -> Result<NsProfileRow, NsProfileError> {
    let id_kind: i64 = row.try_get("id_kind")?;
    let ns_id_text: String = row.try_get("ns_id")?;
    let ns_id = NsId::stored(ns_id_text, id_kind).map_err(|_| sqlx::Error::ColumnDecode {
        index: "ns_id".to_owned(),
        source: "stored _id failed NsId".into(),
    })?;
    Ok(NsProfileRow {
        profile_id: core_id(row, "profile_id")?,
        ns_id,
        identifier: row.try_get("identifier")?,
        subject: row.try_get("subject")?,
        modified_by: row.try_get("modified_by")?,
        app: row.try_get("app")?,
        is_read_only: flag(row, "is_read_only")?,
        read_only: flag(row, "read_only")?,
        readonly: flag(row, "readonly")?,
        units_text: row.try_get("units_text")?,
        extra: row.try_get("extra")?,
    })
}

fn flag_bind(value: Option<bool>) -> Option<i64> {
    value.map(i64::from)
}

/// Builds the `_id` existence lookup. Production and EXPLAIN tests share this function.
pub(super) fn build_lookup_query(keys: &[String]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(LOOKUP_HEAD);
    query.push_bind(keys_json(keys));
    query.push(LOOKUP_TAIL);
    query
}

/// Builds the load-by-core-ids statement. Production and EXPLAIN tests share this function.
pub(super) fn build_load_query(ids: &[CoreId]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(LOAD_HEAD);
    query.push_bind(ids_json(ids));
    query.push(LOAD_TAIL);
    query
}

/// Builds the Nightscout tie-rank statement. Production and EXPLAIN tests share this function.
pub(super) fn build_tie_rank_query(ids: &[CoreId]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(TIE_RANK_HEAD);
    query.push_bind(ids_json(ids));
    query.push(TIE_RANK_TAIL);
    query
}

pub(super) struct NsInsert<'a> {
    pub id: CoreId,
    pub ns_id: &'a NsId,
    pub identifier: Option<&'a str>,
    pub subject: Option<&'a str>,
    pub modified_by: Option<&'a str>,
    pub app: Option<&'a str>,
    pub is_read_only: Option<bool>,
    pub read_only: Option<bool>,
    pub readonly: Option<bool>,
    pub units_text: Option<&'a str>,
    pub extra: Option<&'a str>,
}

/// Builds one ns INSERT chunk. Production and EXPLAIN tests share this function.
pub(super) fn build_insert_query<'a>(chunk: &'a [NsInsert<'a>]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(INSERT_SQL.as_str());
    query.push_values(chunk, |mut row, insert| {
        row.push_bind(insert.id.as_bytes().to_vec());
        row.push_bind(insert.ns_id.as_str().to_owned());
        row.push_bind(insert.ns_id.id_kind());
        row.push_bind(insert.identifier.map(str::to_owned));
        row.push_bind(insert.subject.map(str::to_owned));
        row.push_bind(insert.modified_by.map(str::to_owned));
        row.push_bind(insert.app.map(str::to_owned));
        row.push_bind(flag_bind(insert.is_read_only));
        row.push_bind(flag_bind(insert.read_only));
        row.push_bind(flag_bind(insert.readonly));
        row.push_bind(insert.units_text.map(str::to_owned));
        row.push("jsonb(");
        row.push_bind_unseparated(insert.extra.map(str::to_owned));
        row.push_unseparated(")");
    });
    query
}

/// `_id` lookup. Empty keys run no statement. Soft-deleted rows occupy `ns_id_match`.
pub(super) async fn id_taken(
    conn: &mut SqliteConnection,
    keys: &[String],
) -> Result<bool, sqlx::Error> {
    if keys.is_empty() {
        return Ok(false);
    }
    let mut query = build_lookup_query(keys);
    let hit: Option<i64> = query.build_query_scalar().fetch_optional(conn).await?;
    Ok(hit.is_some())
}

pub(super) async fn insert_rows(
    conn: &mut SqliteConnection,
    rows: &[NsInsert<'_>],
) -> Result<(), sqlx::Error> {
    for chunk in rows.chunks(insert_rows_per_chunk()) {
        let mut query = build_insert_query(chunk);
        build_batch_query(&mut query, chunk.len(), insert_rows_per_chunk())
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

pub(super) async fn load_by_ids(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Vec<NsProfileRow>, NsProfileError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut query = build_load_query(ids);
    let rows = query.build().fetch_all(conn).await?;
    rows.iter().map(ns_from_row).collect()
}

/// Nightscout `_id DESC` among the newest `valid_from` tie set. `None` when the winning row has no `ns_profile`.
pub(super) async fn tie_rank(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Option<CoreId>, NsProfileError> {
    if ids.is_empty() {
        return Ok(None);
    }
    let mut query = build_tie_rank_query(ids);
    let row = query.build().fetch_optional(conn).await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let bytes: Option<Vec<u8>> = row.try_get("profile_id")?;
    match bytes {
        None => Ok(None),
        Some(bytes) => {
            let id = <[u8; 16]>::try_from(bytes).map_err(|_| sqlx::Error::ColumnDecode {
                index: "profile_id".to_owned(),
                source: "not a 16-byte id".into(),
            })?;
            Ok(Some(CoreId::from_bytes(id)))
        }
    }
}
