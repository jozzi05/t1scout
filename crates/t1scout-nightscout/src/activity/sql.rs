//! SQL on `ns_activity`: id lookup, chunked insert and replace, match lookup.
//!
//! Nightscout key lists go in as one JSON bind (`json_each`). SQL text is built only from `'static` names
//! and integer constants; every value is bound. Each batched statement is built in one function used by
//! production and by the EXPLAIN tests.

use serde_json::json;
use sqlx::{QueryBuilder, Sqlite, SqliteConnection};
use t1scout_core::activity::ActivityWrite;
use t1scout_core::db::{WRITE_BINDS_PER_STATEMENT, build_batch_query};
use t1scout_core::id::CoreId;

use super::NsActivityError;
#[cfg(test)]
use super::doc::NsActivityRow;
use super::doc::V1ActivityDoc;
use super::plan::{IdHit, NsWrite};
use crate::doc::NsId;

/// `activity_id`, `ns_id`, `id_kind`, `extra`.
pub(super) const NS_BINDS_PER_ROW: usize = 4;
pub(super) const NS_ROWS_PER_CHUNK: usize = WRITE_BINDS_PER_STATEMENT / NS_BINDS_PER_ROW;
const _: () = assert!(NS_ROWS_PER_CHUNK * NS_BINDS_PER_ROW <= WRITE_BINDS_PER_STATEMENT);

const INSERT_SQL: &str = "INSERT INTO ns_activity (activity_id, ns_id, id_kind, extra) ";

const REPLACE_SET: &str = ") UPDATE ns_activity SET ns_id = v.column2, id_kind = v.column3, extra = v.column4 \
     FROM v WHERE ns_activity.activity_id = v.column1 \
     AND ns_activity.activity_id IN (SELECT column1 FROM v)";

const LOOKUP_HEAD: &str = "SELECT n.activity_id, n.ns_id_match FROM json_each(";
const LOOKUP_TAIL: &str = ") AS k CROSS JOIN ns_activity AS n ON n.ns_id_match = k.value";

/// Used by `delete_v1_by_id`. `?1` lookup key.
pub(super) const LOOKUP_ACTIVITY_ID_SQL: &str =
    "SELECT activity_id FROM ns_activity WHERE ns_id_match = ?1";

/// Test helper. `?1` lookup key.
#[cfg(test)]
pub(super) const LOOKUP_MATCH_SQL: &str = "SELECT activity_id, ns_id AS ext_ns_id, id_kind AS ext_id_kind, \
     json(extra) AS ext_extra FROM ns_activity WHERE ns_id_match = ?1";

/// One `ns_activity` row matched by `ns_id_match`. Test helper only.
#[cfg(test)]
#[derive(sqlx::FromRow)]
pub(super) struct MatchRow {
    pub(super) activity_id: CoreId,
    #[sqlx(flatten)]
    pub(super) ns: NsActivityRow,
}

/// Builds the ObjectId lookup. Production and EXPLAIN tests share this function.
pub(super) fn build_lookup_ids_query(keys: &[String]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(LOOKUP_HEAD);
    query.push_bind(json!(keys).to_string());
    query.push(LOOKUP_TAIL);
    query
}

type WriteRow<'a> = (&'a CoreId, &'a NsId, Option<&'a str>);

/// Builds one ns INSERT chunk. Production and EXPLAIN tests share this function.
pub(super) fn build_insert_query<'a>(chunk: &'a [WriteRow<'a>]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(INSERT_SQL);
    query.push_values(chunk, |mut row, (id, ns_id, extra)| {
        row.push_bind(id.as_bytes().to_vec());
        row.push_bind(ns_id.as_str().to_owned());
        row.push_bind(ns_id.id_kind());
        row.push("jsonb(");
        row.push_bind_unseparated(extra.map(str::to_owned));
        row.push_unseparated(")");
    });
    query
}

/// Builds one ns replace chunk: CTE + `activity_id IN (SELECT column1 FROM v)`. Production and EXPLAIN tests
/// share this function.
pub(super) fn build_replace_query<'a>(chunk: &'a [WriteRow<'a>]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new("WITH v AS MATERIALIZED (");
    query.push_values(chunk, |mut row, (id, ns_id, extra)| {
        row.push_bind(id.as_bytes().to_vec());
        row.push_bind(ns_id.as_str().to_owned());
        row.push_bind(ns_id.id_kind());
        row.push("jsonb(");
        row.push_bind_unseparated(extra.map(str::to_owned));
        row.push_unseparated(")");
    });
    query.push(REPLACE_SET);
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
    let mut query = build_lookup_ids_query(keys);
    query.build_query_as::<IdHit>().fetch_all(conn).await
}

fn extra_of(extra_doc: usize, docs: &[V1ActivityDoc]) -> Option<&str> {
    docs.get(extra_doc).and_then(|d| d.extra.as_text())
}

fn write_rows<'a>(
    core: &'a [ActivityWrite],
    writes: &'a [NsWrite],
    docs: &'a [V1ActivityDoc],
    insert: bool,
) -> Vec<WriteRow<'a>> {
    core.iter()
        .zip(writes)
        .filter_map(|(core_write, w)| {
            let is_insert = matches!(core_write, ActivityWrite::Insert { .. });
            if is_insert == insert {
                Some((&w.activity_id, &w.ns_id, extra_of(w.extra_doc, docs)))
            } else {
                None
            }
        })
        .collect()
}

/// Inserts the new ns rows.
pub(super) async fn insert_rows(
    conn: &mut SqliteConnection,
    core: &[ActivityWrite],
    writes: &[NsWrite],
    docs: &[V1ActivityDoc],
) -> Result<(), sqlx::Error> {
    let inserts = write_rows(core, writes, docs, true);
    for chunk in inserts.chunks(NS_ROWS_PER_CHUNK) {
        let mut query = build_insert_query(chunk);
        build_batch_query(&mut query, chunk.len(), NS_ROWS_PER_CHUNK)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// Replaces ns rows. Summed `rows_affected` must equal the number of replaces.
pub(super) async fn replace_rows(
    conn: &mut SqliteConnection,
    core: &[ActivityWrite],
    writes: &[NsWrite],
    docs: &[V1ActivityDoc],
) -> Result<(), NsActivityError> {
    let replaces = write_rows(core, writes, docs, false);
    let mut affected = 0_u64;
    for chunk in replaces.chunks(NS_ROWS_PER_CHUNK) {
        let mut query = build_replace_query(chunk);
        affected += build_batch_query(&mut query, chunk.len(), NS_ROWS_PER_CHUNK)
            .execute(&mut *conn)
            .await?
            .rows_affected();
    }
    if usize::try_from(affected).ok() != Some(replaces.len()) {
        return Err(NsActivityError::MissingNsRow);
    }
    Ok(())
}

/// Core id of the row whose `ns_id_match` is `key`. Soft-deleted core rows are not filtered here.
pub(super) async fn lookup_activity_id(
    conn: &mut SqliteConnection,
    key: &str,
) -> Result<Option<CoreId>, sqlx::Error> {
    sqlx::query_scalar::<_, CoreId>(LOOKUP_ACTIVITY_ID_SQL)
        .bind(key)
        .fetch_optional(conn)
        .await
}

/// One row whose `ns_id_match` is `key`. Soft-deleted core rows are not filtered here. Test helper only.
#[cfg(test)]
pub(super) async fn lookup_match(
    conn: &mut SqliteConnection,
    key: &str,
) -> Result<Option<MatchRow>, sqlx::Error> {
    sqlx::query_as::<_, MatchRow>(LOOKUP_MATCH_SQL)
        .bind(key)
        .fetch_optional(conn)
        .await
}
