//! SQL on `ns_treatments`: identifier lookup, ObjectId lookup, chunked insert and replace, get.
//!
//! Identifier keys are bound `VALUES` parameters. ObjectId lists go in as one JSON bind (`json_each`). Column
//! names and bind order come from [`ns_columns`]. SQL text is built only from `'static` names and integer
//! constants; every value is bound. Each batched statement is built in one function used by production and by
//! the EXPLAIN tests.

use std::collections::HashMap;
use std::sync::LazyLock;

use sqlx::query_builder::Separated;
use sqlx::sqlite::SqliteRow;
use sqlx::{QueryBuilder, Row, Sqlite, SqliteConnection};
use t1scout_core::db::{WRITE_BINDS_PER_STATEMENT, build_batch_query};
use t1scout_core::id::CoreId;
use t1scout_core::text::BoundedText;
use t1scout_core::time::EpochMillis;

use super::NsTreatmentsError;
use super::doc::{NsTreatmentRow, V1TreatmentDoc};
use super::plan::{IdentHit, KeyNs, NsColumns, NsWrite, ObjectHit, RowExtra};
use crate::doc::NsId;
use crate::ids::ns_id_lookup_key;
use crate::sql::ids_json;

/// treatment_id, ns_id, id_kind, 20 columns, extra.
pub(super) const NS_BINDS_PER_ROW: usize = 24;

pub(super) fn insert_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / NS_BINDS_PER_ROW
}

pub(super) fn replace_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / NS_BINDS_PER_ROW
}

/// Two binds per identifier key: the identifier and its lookup key.
pub(super) const IDENT_BINDS_PER_KEY: usize = 2;

pub(super) fn ident_keys_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / IDENT_BINDS_PER_KEY
}

const NS_COLUMN_NAMES: [&str; 20] = [
    "identifier",
    "subject",
    "modified_by",
    "app",
    "is_read_only",
    "read_only",
    "readonly",
    "sync_identifier",
    "client_id",
    "client_uuid",
    "nsclient_id",
    "client_ids_numeric",
    "pump_id",
    "pump_serial",
    "pump_type",
    "profile_plugin",
    "is_announcement",
    "date_at",
    "units_text",
    "pre_bolus_min",
];

static INSERT_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "INSERT INTO ns_treatments (treatment_id, ns_id, id_kind, {}, extra) ",
        NS_COLUMN_NAMES.join(", ")
    )
});

static REPLACE_SET: LazyLock<String> = LazyLock::new(|| {
    let set: Vec<String> = NS_COLUMN_NAMES
        .iter()
        .enumerate()
        .map(|(i, name)| format!("{name} = v.column{col}", col = i + 4))
        .collect();
    format!(
        ") UPDATE ns_treatments SET ns_id = v.column2, id_kind = v.column3, {}, extra = v.column24 \
         FROM v WHERE ns_treatments.treatment_id = v.column1 \
         AND ns_treatments.treatment_id IN (SELECT column1 FROM v)",
        set.join(", ")
    )
});

pub(super) const GET_BY_MATCH_SQL: &str = "SELECT treatment_id, ns_id, id_kind, identifier, subject, \
     modified_by, app, is_read_only, read_only, readonly, sync_identifier, client_id, client_uuid, \
     nsclient_id, client_ids_numeric, pump_id, pump_serial, pump_type, profile_plugin, is_announcement, \
     date_at, units_text, pre_bolus_min, json(extra) AS extra FROM ns_treatments \
     WHERE ns_id_match = ?1 ORDER BY treatment_id";

pub(super) const GET_BY_UUID_SQL: &str = "SELECT treatment_id, ns_id, id_kind, identifier, subject, \
     modified_by, app, is_read_only, read_only, readonly, sync_identifier, client_id, client_uuid, \
     nsclient_id, client_ids_numeric, pump_id, pump_serial, pump_type, profile_plugin, is_announcement, \
     date_at, units_text, pre_bolus_min, json(extra) AS extra FROM ns_treatments \
     WHERE identifier = ?1 OR ns_id_match = ?1 ORDER BY treatment_id";

const OBJECT_LOOKUP_HEAD: &str =
    "SELECT n.treatment_id, n.ns_id, n.id_kind, n.identifier FROM json_each(";
const OBJECT_LOOKUP_TAIL: &str = ") AS k CROSS JOIN ns_treatments AS n ON n.ns_id_match = k.value";

const FETCH_KEYS_HEAD: &str = "SELECT n.treatment_id, n.ns_id, n.id_kind, n.identifier, \
     n.sync_identifier, n.client_id, n.client_uuid, n.nsclient_id, n.client_ids_numeric \
     FROM json_each(";
const FETCH_KEYS_TAIL: &str =
    ") AS k CROSS JOIN ns_treatments AS n ON n.treatment_id = unhex(k.value)";

#[derive(Clone, Copy)]
enum Bind<'a> {
    Int(Option<i64>),
    Real(Option<f64>),
    Text(Option<&'a str>),
}

fn ns_columns(c: &NsColumns) -> [(&'static str, Bind<'_>); 20] {
    [
        ("identifier", Bind::Text(c.identifier.as_deref())),
        (
            "subject",
            Bind::Text(c.subject.as_ref().map(BoundedText::as_str)),
        ),
        (
            "modified_by",
            Bind::Text(c.modified_by.as_ref().map(BoundedText::as_str)),
        ),
        ("app", Bind::Text(c.app.as_ref().map(BoundedText::as_str))),
        ("is_read_only", Bind::Int(c.is_read_only.map(i64::from))),
        ("read_only", Bind::Int(c.read_only.map(i64::from))),
        ("readonly", Bind::Int(c.readonly.map(i64::from))),
        (
            "sync_identifier",
            Bind::Text(c.sync_identifier.as_ref().map(BoundedText::as_str)),
        ),
        (
            "client_id",
            Bind::Text(c.client_id.as_ref().map(BoundedText::as_str)),
        ),
        (
            "client_uuid",
            Bind::Text(c.client_uuid.as_ref().map(BoundedText::as_str)),
        ),
        (
            "nsclient_id",
            Bind::Text(c.nsclient_id.as_ref().map(BoundedText::as_str)),
        ),
        ("client_ids_numeric", Bind::Int(Some(0))),
        ("pump_id", Bind::Int(c.pump_id)),
        (
            "pump_serial",
            Bind::Text(c.pump_serial.as_ref().map(BoundedText::as_str)),
        ),
        (
            "pump_type",
            Bind::Text(c.pump_type.as_ref().map(BoundedText::as_str)),
        ),
        (
            "profile_plugin",
            Bind::Text(c.profile_plugin.as_ref().map(BoundedText::as_str)),
        ),
        (
            "is_announcement",
            Bind::Int(c.is_announcement.map(i64::from)),
        ),
        ("date_at", Bind::Int(c.date_at.map(|d| d.get().get()))),
        (
            "units_text",
            Bind::Text(c.units_text.as_ref().map(BoundedText::as_str)),
        ),
        (
            "pre_bolus_min",
            Bind::Real(c.pre_bolus_min.map(t1scout_core::number::FiniteF64::get)),
        ),
    ]
}

fn push(row: &mut Separated<'_, Sqlite, &'static str>, bind: Bind<'_>) {
    match bind {
        Bind::Int(v) => row.push_bind(v),
        Bind::Real(v) => row.push_bind(v),
        Bind::Text(v) => row.push_bind(v.map(str::to_owned)),
    };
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

/// Builds one identifier-lookup chunk. Production and EXPLAIN tests share this function.
pub(super) fn build_identifier_lookup_query(keys: &[(String, String)]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new("WITH k AS MATERIALIZED (");
    query.push_values(keys, |mut row, (ident, lookup)| {
        row.push_bind(ident.clone());
        row.push_bind(lookup.clone());
    });
    query.push(
        ") SELECT k.column1 AS ident, n.treatment_id, n.ns_id, n.id_kind, n.identifier \
         FROM k CROSS JOIN ns_treatments AS n ON n.identifier = k.column1 \
         UNION ALL \
         SELECT k.column1, n.treatment_id, n.ns_id, n.id_kind, n.identifier \
         FROM k CROSS JOIN ns_treatments AS n \
         ON n.ns_id_match = k.column2 AND n.ns_id = k.column1 AND n.id_kind = 1",
    );
    query
}

/// Builds the ObjectId lookup. Production and EXPLAIN tests share this function.
pub(super) fn build_object_lookup_query(ids: &[String]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(OBJECT_LOOKUP_HEAD);
    query.push_bind(hex_json(ids));
    query.push(OBJECT_LOOKUP_TAIL);
    query
}

/// Builds the Nightscout key fetch. Production and EXPLAIN tests share this function.
pub(super) fn build_fetch_keys_query(ids: &[CoreId]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(FETCH_KEYS_HEAD);
    query.push_bind(ids_json(ids));
    query.push(FETCH_KEYS_TAIL);
    query
}

pub(super) fn hex_json(ids: &[String]) -> String {
    let mut out = String::from("[");
    for (i, id) in ids.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('"');
        out.push_str(id);
        out.push('"');
    }
    out.push(']');
    out
}

type WriteRow<'a> = (&'a CoreId, &'a NsId, &'a NsColumns, Option<&'a str>);

/// Builds one ns INSERT chunk. Production and EXPLAIN tests share this function.
pub(super) fn build_insert_query<'a>(chunk: &'a [WriteRow<'a>]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(INSERT_SQL.as_str());
    query.push_values(chunk, |mut row, (id, ns_id, columns, extra)| {
        row.push_bind(id.as_bytes().to_vec());
        row.push_bind(ns_id.as_str().to_owned());
        row.push_bind(ns_id.id_kind());
        for (_, bind) in ns_columns(columns) {
            push(&mut row, bind);
        }
        row.push("jsonb(");
        row.push_bind_unseparated(extra.map(str::to_owned));
        row.push_unseparated(")");
    });
    query
}

/// Builds one ns replace chunk: CTE + `treatment_id IN (SELECT column1 FROM v)`. Production and EXPLAIN tests
/// share this function.
pub(super) fn build_replace_query<'a>(chunk: &'a [WriteRow<'a>]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new("WITH v AS MATERIALIZED (");
    query.push_values(chunk, |mut row, (id, ns_id, columns, extra)| {
        row.push_bind(id.as_bytes().to_vec());
        row.push_bind(ns_id.as_str().to_owned());
        row.push_bind(ns_id.id_kind());
        for (_, bind) in ns_columns(columns) {
            push(&mut row, bind);
        }
        row.push("jsonb(");
        row.push_bind_unseparated(extra.map(str::to_owned));
        row.push_unseparated(")");
    });
    query.push(REPLACE_SET.as_str());
    query
}

/// Identifier lookup. Empty input runs no statement. Returns every stored row with that identifier.
pub(super) async fn lookup_identifiers(
    conn: &mut SqliteConnection,
    identifiers: &[&str],
) -> Result<Vec<IdentHit>, sqlx::Error> {
    if identifiers.is_empty() {
        return Ok(Vec::new());
    }
    let mut hits = Vec::new();
    for (chunk_offset, chunk) in identifiers.chunks(ident_keys_per_chunk()).enumerate() {
        let keys: Vec<(String, String)> = chunk
            .iter()
            .map(|ident| ((*ident).to_owned(), ns_id_lookup_key(ident).into_owned()))
            .collect();
        let mut query = build_identifier_lookup_query(&keys);
        let fetched = build_batch_query(&mut query, keys.len(), ident_keys_per_chunk())
            .fetch_all(&mut *conn)
            .await?;
        let offset = chunk_offset
            .checked_mul(ident_keys_per_chunk())
            .ok_or_else(|| {
                sqlx::Error::Protocol("identifier lookup chunk offset overflow".into())
            })?;
        let index_of: HashMap<&str, usize> = chunk
            .iter()
            .enumerate()
            .map(|(i, ident)| (*ident, i))
            .collect();
        for row in fetched {
            let ident: String = row.try_get("ident")?;
            let local = *index_of
                .get(ident.as_str())
                .ok_or_else(|| sqlx::Error::Protocol("identifier lookup key missing".into()))?;
            let ident_index = offset
                .checked_add(local)
                .ok_or_else(|| sqlx::Error::Protocol("identifier lookup index overflow".into()))?;
            hits.push(IdentHit {
                ident_index,
                treatment_id: core_id(&row, "treatment_id")?,
                ns_id: row.try_get("ns_id")?,
                id_kind: row.try_get("id_kind")?,
                identifier: row.try_get("identifier")?,
            });
        }
    }
    Ok(hits)
}

/// Nightscout columns of fallback-key hits, by core id. Empty input runs no statement.
pub(super) async fn fetch_keys(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Vec<KeyNs>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut query = build_fetch_keys_query(ids);
    let rows = query.build().fetch_all(conn).await?;
    rows.iter()
        .map(|row| {
            Ok(KeyNs {
                treatment_id: core_id(row, "treatment_id")?,
                ns_id: row.try_get("ns_id")?,
                id_kind: row.try_get("id_kind")?,
                identifier: row.try_get("identifier")?,
                sync_identifier: row.try_get("sync_identifier")?,
                client_id: row.try_get("client_id")?,
                client_uuid: row.try_get("client_uuid")?,
                nsclient_id: row.try_get("nsclient_id")?,
                client_ids_numeric: row.try_get("client_ids_numeric")?,
            })
        })
        .collect()
}

/// ObjectId lookup. Empty input runs no statement.
pub(super) async fn lookup_object_ids(
    conn: &mut SqliteConnection,
    ids: &[String],
) -> Result<Vec<ObjectHit>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut query = build_object_lookup_query(ids);
    let rows = query.build().fetch_all(conn).await?;
    rows.iter()
        .map(|row| {
            Ok(ObjectHit {
                treatment_id: core_id(row, "treatment_id")?,
                ns_id: row.try_get("ns_id")?,
                id_kind: row.try_get("id_kind")?,
                identifier: row.try_get("identifier")?,
            })
        })
        .collect()
}

fn extra_of(extra: RowExtra, docs: &[V1TreatmentDoc]) -> Option<&str> {
    match extra {
        RowExtra::Doc(i) => docs.get(i).and_then(|d| d.extra.as_text()),
    }
}

fn write_rows<'a>(
    writes: &'a [NsWrite],
    docs: &'a [V1TreatmentDoc],
    insert: bool,
) -> Vec<WriteRow<'a>> {
    writes
        .iter()
        .filter_map(|w| match (insert, w) {
            (
                true,
                NsWrite::Insert {
                    treatment_id,
                    ns_id,
                    columns,
                    extra,
                },
            )
            | (
                false,
                NsWrite::Replace {
                    treatment_id,
                    ns_id,
                    columns,
                    extra,
                },
            ) => Some((treatment_id, ns_id, columns, extra_of(*extra, docs))),
            _ => None,
        })
        .collect()
}

/// Inserts the new ns rows.
pub(super) async fn insert_rows(
    conn: &mut SqliteConnection,
    writes: &[NsWrite],
    docs: &[V1TreatmentDoc],
) -> Result<(), sqlx::Error> {
    let inserts = write_rows(writes, docs, true);
    for chunk in inserts.chunks(insert_rows_per_chunk()) {
        let mut query = build_insert_query(chunk);
        build_batch_query(&mut query, chunk.len(), insert_rows_per_chunk())
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// Replaces ns rows. Summed `rows_affected` must equal the number of replaces.
pub(super) async fn replace_rows(
    conn: &mut SqliteConnection,
    writes: &[NsWrite],
    docs: &[V1TreatmentDoc],
) -> Result<(), NsTreatmentsError> {
    let replaces = write_rows(writes, docs, false);
    let mut affected = 0_u64;
    for chunk in replaces.chunks(replace_rows_per_chunk()) {
        let mut query = build_replace_query(chunk);
        affected += build_batch_query(&mut query, chunk.len(), replace_rows_per_chunk())
            .execute(&mut *conn)
            .await?
            .rows_affected();
    }
    if usize::try_from(affected).ok() != Some(replaces.len()) {
        return Err(NsTreatmentsError::MissingNsRow);
    }
    Ok(())
}

fn flag(row: &SqliteRow, col: &str) -> Result<Option<bool>, sqlx::Error> {
    Ok(row.try_get::<Option<i64>, _>(col)?.map(|v| v != 0))
}

fn ns_row(row: &SqliteRow) -> Result<(CoreId, NsTreatmentRow), sqlx::Error> {
    let ns = NsTreatmentRow {
        ns_id: row.try_get("ns_id")?,
        id_kind: row.try_get("id_kind")?,
        identifier: row.try_get("identifier")?,
        subject: row.try_get("subject")?,
        modified_by: row.try_get("modified_by")?,
        app: row.try_get("app")?,
        is_read_only: flag(row, "is_read_only")?,
        read_only: flag(row, "read_only")?,
        readonly: flag(row, "readonly")?,
        sync_identifier: row.try_get("sync_identifier")?,
        client_id: row.try_get("client_id")?,
        client_uuid: row.try_get("client_uuid")?,
        nsclient_id: row.try_get("nsclient_id")?,
        client_ids_numeric: row.try_get("client_ids_numeric")?,
        pump_id: row.try_get("pump_id")?,
        pump_serial: row.try_get("pump_serial")?,
        pump_type: row.try_get("pump_type")?,
        profile_plugin: row.try_get("profile_plugin")?,
        is_announcement: flag(row, "is_announcement")?,
        date_at: row
            .try_get::<Option<i64>, _>("date_at")?
            .map(EpochMillis::new),
        units_text: row.try_get("units_text")?,
        pre_bolus_min: row.try_get("pre_bolus_min")?,
        extra: row.try_get("extra")?,
    };
    Ok((core_id(row, "treatment_id")?, ns))
}

/// UUID: identifier or `ns_id_match`. Otherwise `ns_id_match` of the lookup key. Soft-deleted rows included.
pub(super) async fn get(
    conn: &mut SqliteConnection,
    id: &str,
    uuid: bool,
) -> Result<Vec<(CoreId, NsTreatmentRow)>, sqlx::Error> {
    let sql = if uuid {
        GET_BY_UUID_SQL
    } else {
        GET_BY_MATCH_SQL
    };
    let key = if uuid {
        id.to_owned()
    } else {
        ns_id_lookup_key(id).into_owned()
    };
    let rows = sqlx::query(sql).bind(key).fetch_all(conn).await?;
    rows.iter().map(ns_row).collect()
}
