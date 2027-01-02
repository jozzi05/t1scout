//! SQL on `ns_entries`: key and id lookups, `extra` group fetch and update, chunked insert and masked patch, get.
//!
//! Lists go in as one JSON bind (`json_each`), driven by `CROSS JOIN` so each item is one index search. Column names,
//! bind order and patch mask bits all come from [`ns_columns`]; SQL text is built only from `'static` names and
//! integer constants, every value is bound.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde_json::{Value, json};
use sqlx::query_builder::Separated;
use sqlx::sqlite::SqliteRow;
use sqlx::{QueryBuilder, Row, Sqlite, SqliteConnection};
use t1scout_core::db::{WRITE_BINDS_PER_STATEMENT, build_batch_query};
use t1scout_core::entries::{Change, EntriesError};
use t1scout_core::id::CoreId;
use t1scout_core::text::BoundedText;
use t1scout_core::time::{DocInstant, EpochMillis};

use super::NsEntriesError;
use super::doc::{NsEntryRow, NsId, V1EntryDoc};
use super::import::StoredId;
use super::plan::{NsPatch, NsWrite, RowExtra, StoredRow};
use crate::pipeline::extra::Extra;
use crate::sql::ns_name;

#[derive(Debug, Clone, Copy)]
enum Bind<'a> {
    Int(Option<i64>),
    Text(Option<&'a str>),
}

fn text<const MAX: usize>(c: &Change<Option<BoundedText<MAX>>>) -> Change<Bind<'_>> {
    c.as_ref()
        .map(|v| Bind::Text(v.as_ref().map(BoundedText::as_str)))
}

fn instant(c: Change<Option<DocInstant>>) -> Change<Bind<'static>> {
    c.map(|v| Bind::Int(v.map(|i| i.get().get())))
}

/// The patchable columns in table order. Column `i` is mask bit `1 << i` of a patch and bind `3 + i` of its VALUES
/// row; an insert binds them after `entry_id, ns_id, id_kind`.
fn ns_columns(p: &NsPatch) -> [(&'static str, Change<Bind<'_>>); 12] {
    [
        ("identifier", text(&p.identifier)),
        ("subject", text(&p.subject)),
        ("modified_by", text(&p.modified_by)),
        ("app", text(&p.app)),
        (
            "is_read_only",
            p.is_read_only.map(|v| Bind::Int(v.map(i64::from))),
        ),
        (
            "read_only",
            p.read_only.map(|v| Bind::Int(v.map(i64::from))),
        ),
        ("readonly", p.readonly.map(|v| Bind::Int(v.map(i64::from)))),
        ("client_id", text(&p.client_id)),
        ("type_text", text(&p.type_text)),
        ("sys_time_at", instant(p.sys_time_at)),
        ("date_string_at", instant(p.date_string_at)),
        ("direction_text", text(&p.direction_text)),
    ]
}

static NS_COLUMNS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    ns_columns(&NsPatch::default())
        .iter()
        .map(|(name, _)| *name)
        .collect()
});

/// entry_id, ns_id, id_kind, the patchable columns, extra.
pub(super) fn insert_binds_per_row() -> usize {
    4 + NS_COLUMNS.len()
}

/// entry_id, mask, the patchable columns (`Keep` binds NULL).
pub(super) fn patch_binds_per_row() -> usize {
    2 + NS_COLUMNS.len()
}

/// entry_id, ns_id, id_kind, the patchable columns, extra.
pub(super) fn replace_binds_per_row() -> usize {
    4 + NS_COLUMNS.len()
}

/// entry_id, merged text.
pub(super) const EXTRA_BINDS_PER_ROW: usize = 2;

pub(super) fn insert_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / insert_binds_per_row()
}

pub(super) fn patch_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / patch_binds_per_row()
}

pub(super) fn replace_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / replace_binds_per_row()
}

pub(super) const EXTRA_ROWS_PER_CHUNK: usize = WRITE_BINDS_PER_STATEMENT / EXTRA_BINDS_PER_ROW;

static INSERT_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "INSERT INTO ns_entries (entry_id, ns_id, id_kind, {}, extra) ",
        NS_COLUMNS.join(", ")
    )
});

/// Batched update of unique keys (callers dedupe). `IN (SELECT column1 FROM v)` lets SQLite search
/// `ns_entries.entry_id` whatever `sqlite_stat1` says. `MATERIALIZED` records that `v` is read twice.
const CTE_HEAD: &str = "WITH v AS MATERIALIZED (";

static PATCH_SQL: LazyLock<String> = LazyLock::new(|| {
    let set: Vec<String> = NS_COLUMNS
        .iter()
        .enumerate()
        .map(|(i, name)| {
            format!(
                "{name} = CASE WHEN v.column2 & {bit} THEN v.column{col} ELSE ns_entries.{name} END",
                bit = 1_i64 << i,
                col = i + 3
            )
        })
        .collect();
    format!(
        ") UPDATE ns_entries SET {} FROM v \
         WHERE ns_entries.entry_id = v.column1 AND ns_entries.entry_id IN (SELECT column1 FROM v)",
        set.join(", ")
    )
});

/// Every column set, `_id` and `extra` included: bind `4 + i` is column `i`, the last one `extra`.
static REPLACE_SQL: LazyLock<String> = LazyLock::new(|| {
    let set: Vec<String> = NS_COLUMNS
        .iter()
        .enumerate()
        .map(|(i, name)| format!("{name} = v.column{}", i + 4))
        .collect();
    format!(
        ") UPDATE ns_entries SET ns_id = v.column2, id_kind = v.column3, {}, extra = jsonb(v.column{}) FROM v \
         WHERE ns_entries.entry_id = v.column1 AND ns_entries.entry_id IN (SELECT column1 FROM v)",
        set.join(", "),
        NS_COLUMNS.len() + 4
    )
});

const EXTRA_UPDATE_SQL: &str = ") UPDATE ns_entries SET extra = jsonb(v.column2) FROM v \
     WHERE ns_entries.entry_id = v.column1 AND ns_entries.entry_id IN (SELECT column1 FROM v)";

/// One row per key, the oldest (smallest UUID v7) of several stored with that key (KD-18). `?1`: `[[ms, type], …]`.
pub(super) const KEY_LOOKUP_SQL: &str = "SELECT min(n.entry_id) AS entry_id, n.ns_id, n.sys_time_at, n.type_text, \
     coalesce(length(n.extra), 0) AS extra_len \
     FROM json_each(?1) AS k CROSS JOIN ns_entries AS n \
     ON n.sys_time_at = k.value ->> 0 AND n.type_text = k.value ->> 1 \
     GROUP BY n.sys_time_at, n.type_text";

/// `?1`: `[lowercase hex, …]`.
pub(super) const ID_LOOKUP_SQL: &str = "SELECT n.entry_id, n.ns_id, n.sys_time_at, n.type_text, \
     coalesce(length(n.extra), 0) AS extra_len \
     FROM json_each(?1) AS k CROSS JOIN ns_entries AS n ON n.ns_id_match = k.value";

/// `?1`: `[lookup key, …]`.
pub(super) const FIND_STORED_SQL: &str = "SELECT k.value AS id_key, n.entry_id, n.ns_id, n.id_kind \
     FROM json_each(?1) AS k CROSS JOIN ns_entries AS n ON n.ns_id_match = k.value";

/// `?1`: `[entry_id hex, …]`.
pub(super) const EXTRA_FETCH_SQL: &str = "SELECT n.entry_id, json(n.extra) AS extra \
     FROM json_each(?1) AS k CROSS JOIN ns_entries AS n ON n.entry_id = unhex(k.value)";

pub(super) const GET_SQL: &str = "SELECT entry_id, ns_id, id_kind, identifier, subject, modified_by, app, \
     is_read_only, read_only, readonly, client_id, type_text, sys_time_at, date_string_at, direction_text, \
     json(extra) AS extra FROM ns_entries WHERE ns_id_match = ?1";

/// v3-common-051 GET. `?1` identifier, `?2` lookup key. Partial index qualifies because `=` implies `IS NOT NULL`.
pub(super) const GET_BY_IDENTIFIER_SQL: &str = "SELECT entry_id, ns_id, id_kind, identifier, subject, modified_by, app, \
     is_read_only, read_only, readonly, client_id, type_text, sys_time_at, date_string_at, direction_text, \
     json(extra) AS extra FROM ns_entries \
     WHERE identifier = ?1 OR ns_id_match = ?2 \
     ORDER BY identifier DESC, id_kind ASC, ns_id DESC \
     LIMIT 1";

/// Winner candidates and every-form flag. `?1` identifier, `?2` lookup key. Cap bounds the fetch.
/// `coalesce(..., 0)` keeps `every_form` 0/1 even if a WHERE change admitted a NULL expression.
pub(super) const DELETE_LOOKUP_SQL: &str = "SELECT entry_id, identifier, id_kind, ns_id, \
     is_read_only, read_only, readonly, \
     coalesce(identifier = ?1 OR ((identifier IS NULL OR identifier = '') AND ns_id_match = ?2), 0) AS every_form \
     FROM ns_entries \
     WHERE identifier = ?1 OR ns_id_match = ?2 \
     ORDER BY identifier DESC, id_kind ASC, ns_id DESC \
     LIMIT 10001";

/// v1 DELETE by `_id`. `?1` lookup key.
pub(super) const V1_DELETE_LOOKUP_SQL: &str =
    "SELECT entry_id FROM ns_entries WHERE ns_id_match = ?1";

fn stored_row(row: &SqliteRow) -> Result<StoredRow, sqlx::Error> {
    let extra_len: i64 = row.try_get("extra_len")?;
    Ok(StoredRow {
        entry_id: row.try_get::<CoreId, _>("entry_id")?,
        ns_id: row.try_get("ns_id")?,
        sys_time_at: row.try_get("sys_time_at")?,
        type_text: row.try_get("type_text")?,
        extra_len: usize::try_from(extra_len).unwrap_or(0),
    })
}

/// Stored rows for the keys (sysTime ms, type), at most one per key.
pub(super) async fn lookup_keys(
    conn: &mut SqliteConnection,
    keys: &[(i64, &str)],
) -> Result<Vec<StoredRow>, sqlx::Error> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let list = Value::Array(keys.iter().map(|(ms, t)| json!([ms, t])).collect());
    let rows = sqlx::query(KEY_LOOKUP_SQL)
        .bind(list.to_string())
        .fetch_all(conn)
        .await?;
    rows.iter().map(stored_row).collect()
}

/// Stored rows whose `ns_id_match` is one of `ids` (lowercase hex).
pub(super) async fn lookup_ids(
    conn: &mut SqliteConnection,
    ids: &[String],
) -> Result<Vec<StoredRow>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows = sqlx::query(ID_LOOKUP_SQL)
        .bind(json!(ids).to_string())
        .fetch_all(conn)
        .await?;
    rows.iter().map(stored_row).collect()
}

/// Stored rows whose `ns_id_match` is one of `keys`, with their `_id`.
pub(super) async fn find_stored(
    conn: &mut SqliteConnection,
    keys: &[&str],
) -> Result<Vec<StoredId>, sqlx::Error> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    sqlx::query_as(FIND_STORED_SQL)
        .bind(json!(keys).to_string())
        .fetch_all(conn)
        .await
}

/// The stored `extra` (JSON text) of `ids`.
pub(super) async fn fetch_extra(
    conn: &mut SqliteConnection,
    ids: impl Iterator<Item = CoreId>,
) -> Result<HashMap<CoreId, Option<String>>, sqlx::Error> {
    let hex: Vec<String> = ids.map(|id| id.as_uuid().simple().to_string()).collect();
    let rows = sqlx::query(EXTRA_FETCH_SQL)
        .bind(json!(hex).to_string())
        .fetch_all(conn)
        .await?;
    rows.iter()
        .map(|row| Ok((row.try_get::<CoreId, _>("entry_id")?, row.try_get("extra")?)))
        .collect()
}

pub(super) fn extra_update_query(chunk: &[(CoreId, String)]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(CTE_HEAD);
    query.push_values(chunk, |mut row, (id, text)| {
        row.push_bind(id.as_bytes().to_vec());
        row.push_bind(text.as_str());
    });
    query.push(EXTRA_UPDATE_SQL);
    query
}

fn require_all_updated(affected: u64, targeted: usize) -> Result<u64, NsEntriesError> {
    if usize::try_from(affected).ok() != Some(targeted) {
        return Err(NsEntriesError::Core(EntriesError::Missing));
    }
    Ok(affected)
}

pub(super) async fn update_extra(
    conn: &mut SqliteConnection,
    merged: &[(CoreId, String)],
) -> Result<u64, NsEntriesError> {
    let mut affected = 0_u64;
    for chunk in merged.chunks(EXTRA_ROWS_PER_CHUNK) {
        let mut query = extra_update_query(chunk);
        affected += build_batch_query(&mut query, chunk.len(), EXTRA_ROWS_PER_CHUNK)
            .execute(&mut *conn)
            .await?
            .rows_affected();
    }
    require_all_updated(affected, merged.len())
}

fn push(row: &mut Separated<'_, Sqlite, &'static str>, bind: Change<Bind<'_>>) {
    match bind {
        Change::Set(Bind::Int(v)) => row.push_bind(v),
        Change::Set(Bind::Text(v)) => row.push_bind(v.map(str::to_owned)),
        Change::Keep => row.push_bind(Option::<i64>::None),
    };
}

/// Inserts the new rows; the `extra` of a single document is bound from that document.
pub(super) async fn insert_rows(
    conn: &mut SqliteConnection,
    writes: &[NsWrite],
    docs: &[V1EntryDoc],
) -> Result<(), sqlx::Error> {
    let inserts: Vec<_> = writes
        .iter()
        .filter_map(|w| match w {
            NsWrite::Insert {
                entry_id,
                ns_id,
                patch,
                extra,
            } => {
                let extra = match extra {
                    RowExtra::None => None,
                    RowExtra::Doc(i) => docs.get(*i).and_then(|d| d.extra.as_text()),
                    RowExtra::Folded(e) => e.as_text(),
                };
                Some((entry_id, ns_id, patch, extra))
            }
            NsWrite::Patch { .. } => None,
        })
        .collect();
    for chunk in inserts.chunks(insert_rows_per_chunk()) {
        let mut query = QueryBuilder::<Sqlite>::new(INSERT_SQL.as_str());
        query.push_values(chunk, |mut row, (entry_id, ns_id, patch, extra)| {
            row.push_bind(entry_id.as_bytes().to_vec());
            row.push_bind(ns_id.as_str().to_owned());
            row.push_bind(ns_id.id_kind());
            for (_, change) in ns_columns(patch) {
                push(&mut row, change);
            }
            row.push("jsonb(");
            row.push_bind_unseparated(extra.map(str::to_owned));
            row.push_unseparated(")");
        });
        build_batch_query(&mut query, chunk.len(), insert_rows_per_chunk())
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

pub(super) fn patch_query(chunk: &[(&CoreId, &NsPatch)]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(CTE_HEAD);
    query.push_values(chunk, |mut row, (entry_id, patch)| {
        let columns = ns_columns(patch);
        let mask = columns
            .iter()
            .enumerate()
            .filter(|(_, (_, change))| matches!(change, Change::Set(_)))
            .fold(0_i64, |mask, (i, _)| mask | (1 << i));
        row.push_bind(entry_id.as_bytes().to_vec());
        row.push_bind(mask);
        for (_, change) in columns {
            push(&mut row, change);
        }
    });
    query.push(PATCH_SQL.as_str());
    query
}

/// Applies the masked `$set` of the merged rows and returns the number of matches.
pub(super) async fn patch_rows(
    conn: &mut SqliteConnection,
    writes: &[NsWrite],
) -> Result<u64, NsEntriesError> {
    let patches: Vec<_> = writes
        .iter()
        .filter_map(|w| match w {
            NsWrite::Patch { entry_id, patch } => Some((entry_id, patch)),
            NsWrite::Insert { .. } => None,
        })
        .collect();
    let mut affected = 0_u64;
    for chunk in patches.chunks(patch_rows_per_chunk()) {
        let mut query = patch_query(chunk);
        affected += build_batch_query(&mut query, chunk.len(), patch_rows_per_chunk())
            .execute(&mut *conn)
            .await?
            .rows_affected();
    }
    require_all_updated(affected, patches.len())
}

/// The whole new `ns_entries` row of a replaced entry. `patch` has every column `Set`; a `Keep` would write NULL.
#[derive(Debug)]
pub(super) struct NsReplace {
    pub(super) entry_id: CoreId,
    pub(super) ns_id: NsId,
    pub(super) patch: NsPatch,
    pub(super) extra: Extra,
}

/// Builds one replace chunk. Production and EXPLAIN tests share this.
pub(super) fn replace_query(chunk: &[NsReplace]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(CTE_HEAD);
    query.push_values(chunk, |mut row, replace| {
        row.push_bind(replace.entry_id.as_bytes().to_vec());
        row.push_bind(replace.ns_id.as_str().to_owned());
        row.push_bind(replace.ns_id.id_kind());
        for (_, change) in ns_columns(&replace.patch) {
            push(&mut row, change);
        }
        row.push_bind(replace.extra.as_text().map(str::to_owned));
    });
    query.push(REPLACE_SQL.as_str());
    query
}

/// Replaces the rows whole. Distinct `entry_id`s; fails with `Missing` unless every one was updated.
pub(super) async fn replace_rows(
    conn: &mut SqliteConnection,
    replaces: &[NsReplace],
) -> Result<(), NsEntriesError> {
    let mut affected = 0_u64;
    for chunk in replaces.chunks(replace_rows_per_chunk()) {
        let mut query = replace_query(chunk);
        affected += build_batch_query(&mut query, chunk.len(), replace_rows_per_chunk())
            .execute(&mut *conn)
            .await?
            .rows_affected();
    }
    require_all_updated(affected, replaces.len())?;
    Ok(())
}

/// Decodes an `ns_entries` row. `prefix` is `""` on the get path and `"ext_"` on query aliases.
pub(super) fn ns_entry_row(row: &SqliteRow, prefix: &str) -> Result<NsEntryRow, sqlx::Error> {
    let instant = |col: &str| -> Result<Option<EpochMillis>, sqlx::Error> {
        row.try_get(ns_name(prefix, col).as_str())
    };
    let id_kind: i64 = row.try_get(ns_name(prefix, "id_kind").as_str())?;
    Ok(NsEntryRow {
        ns_id: row.try_get(ns_name(prefix, "ns_id").as_str())?,
        object_id: id_kind == 0,
        identifier: row.try_get(ns_name(prefix, "identifier").as_str())?,
        subject: row.try_get(ns_name(prefix, "subject").as_str())?,
        modified_by: row.try_get(ns_name(prefix, "modified_by").as_str())?,
        app: row.try_get(ns_name(prefix, "app").as_str())?,
        is_read_only: row.try_get(ns_name(prefix, "is_read_only").as_str())?,
        read_only: row.try_get(ns_name(prefix, "read_only").as_str())?,
        readonly: row.try_get(ns_name(prefix, "readonly").as_str())?,
        client_id: row.try_get(ns_name(prefix, "client_id").as_str())?,
        type_text: row.try_get(ns_name(prefix, "type_text").as_str())?,
        sys_time_at: instant("sys_time_at")?,
        date_string_at: instant("date_string_at")?,
        direction_text: row.try_get(ns_name(prefix, "direction_text").as_str())?,
        extra: row.try_get(ns_name(prefix, "extra").as_str())?,
    })
}

/// The ns row whose `ns_id_match` is `key`, with its core id.
pub(super) async fn get(
    conn: &mut SqliteConnection,
    key: &str,
) -> Result<Option<(CoreId, NsEntryRow)>, sqlx::Error> {
    let Some(row) = sqlx::query(GET_SQL).bind(key).fetch_optional(conn).await? else {
        return Ok(None);
    };
    Ok(Some((
        row.try_get::<CoreId, _>("entry_id")?,
        ns_entry_row(&row, "")?,
    )))
}

/// v3-common-051 winner: identifier OR `ns_id_match`, Mongo identifier DESC order.
pub(super) async fn get_by_identifier(
    conn: &mut SqliteConnection,
    identifier: &str,
    key: &str,
) -> Result<Option<(CoreId, NsEntryRow)>, sqlx::Error> {
    let Some(row) = sqlx::query(GET_BY_IDENTIFIER_SQL)
        .bind(identifier)
        .bind(key)
        .fetch_optional(conn)
        .await?
    else {
        return Ok(None);
    };
    Ok(Some((
        row.try_get::<CoreId, _>("entry_id")?,
        ns_entry_row(&row, "")?,
    )))
}

/// One delete-lookup candidate. Winner is the first row (051 order).
pub(super) struct DeleteCandidate {
    pub(super) entry_id: CoreId,
    pub(super) is_read_only: Option<bool>,
    pub(super) read_only: Option<bool>,
    pub(super) readonly: Option<bool>,
    pub(super) every_form: bool,
}

impl DeleteCandidate {
    pub(super) fn read_only_flag(&self) -> bool {
        self.is_read_only == Some(true)
            || self.read_only == Some(true)
            || self.readonly == Some(true)
    }
}

fn delete_candidate(row: &SqliteRow) -> Result<DeleteCandidate, sqlx::Error> {
    let every_form: i64 = row.try_get("every_form")?;
    Ok(DeleteCandidate {
        entry_id: row.try_get::<CoreId, _>("entry_id")?,
        is_read_only: row.try_get("is_read_only")?,
        read_only: row.try_get("read_only")?,
        readonly: row.try_get("readonly")?,
        every_form: every_form == 1,
    })
}

/// Lookup for v3 DELETE: up to 10 001 candidates in 051 order.
pub(super) async fn delete_lookup(
    conn: &mut SqliteConnection,
    identifier: &str,
    key: &str,
) -> Result<Vec<DeleteCandidate>, sqlx::Error> {
    let rows = sqlx::query(DELETE_LOOKUP_SQL)
        .bind(identifier)
        .bind(key)
        .fetch_all(conn)
        .await?;
    rows.iter().map(delete_candidate).collect()
}

/// Core id of the row whose `ns_id_match` is `key`, if any.
pub(super) async fn lookup_ns_id(
    conn: &mut SqliteConnection,
    key: &str,
) -> Result<Option<CoreId>, sqlx::Error> {
    let Some(row) = sqlx::query(V1_DELETE_LOOKUP_SQL)
        .bind(key)
        .fetch_optional(conn)
        .await?
    else {
        return Ok(None);
    };
    Ok(Some(row.try_get::<CoreId, _>("entry_id")?))
}

/// Builds the `modified_by` UPDATE. Production and EXPLAIN tests share this.
pub(super) fn modified_by_query(name: &str, ids: &[CoreId]) -> QueryBuilder<Sqlite> {
    let hex: Vec<String> = ids
        .iter()
        .map(|id| id.as_uuid().simple().to_string())
        .collect();
    let mut query = QueryBuilder::<Sqlite>::new("UPDATE ns_entries SET modified_by = ");
    query.push_bind(name.to_owned());
    query.push(" WHERE entry_id IN (SELECT unhex(value) FROM json_each(");
    query.push_bind(json!(hex).to_string());
    query.push("))");
    query
}

/// Sets `modified_by` on `ids`. Affected-row count must equal `ids.len()` (release builds too).
pub(super) async fn update_modified_by(
    conn: &mut SqliteConnection,
    name: &str,
    ids: &[CoreId],
) -> Result<u64, NsEntriesError> {
    if ids.is_empty() {
        return Ok(0);
    }
    let mut query = modified_by_query(name, ids);
    let affected = query.build().execute(conn).await?.rows_affected();
    require_all_updated(affected, ids.len())
}
