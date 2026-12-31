//! SQL on `ns_profile`, `ns_profile_store` and `ns_profile_schedule`: `_id` existence lookup, chunked insert,
//! load by core ids, Nightscout tie rank.
//!
//! SQL text is built only from `'static` names and integer constants; every value is bound. Each statement is
//! built in one function used by production and by the EXPLAIN tests.

use std::sync::LazyLock;

use sqlx::sqlite::SqliteRow;
use sqlx::{QueryBuilder, Row, Sqlite, SqliteConnection};
use t1scout_core::db::{WRITE_BINDS_PER_STATEMENT, build_batch_query};
use t1scout_core::id::{CoreId, ids_json};

use super::{NsItemLoaded, NsProfileError, NsProfileRow, NsStoreCompanionRow, ScheduleKind};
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

/// JSON array of lookup keys. `serde_json` escapes quotes, backslashes and control characters.
#[expect(clippy::expect_used, reason = "Vec<String> serialises")]
pub(super) fn keys_json(keys: &[String]) -> String {
    serde_json::to_string(keys).expect("Vec<String> serialises")
}

fn ns_from_row(row: &SqliteRow) -> Result<NsProfileRow, NsProfileError> {
    let id_kind: i64 = row.try_get("id_kind")?;
    let ns_id_text: String = row.try_get("ns_id")?;
    let ns_id = NsId::stored(ns_id_text, id_kind).map_err(|_| sqlx::Error::ColumnDecode {
        index: "ns_id".to_owned(),
        source: "stored _id failed NsId".into(),
    })?;
    Ok(NsProfileRow {
        profile_id: row.try_get::<CoreId, _>("profile_id")?,
        ns_id,
        identifier: row.try_get("identifier")?,
        subject: row.try_get("subject")?,
        modified_by: row.try_get("modified_by")?,
        app: row.try_get("app")?,
        is_read_only: row.try_get::<Option<bool>, _>("is_read_only")?,
        read_only: row.try_get::<Option<bool>, _>("read_only")?,
        readonly: row.try_get::<Option<bool>, _>("readonly")?,
        units_text: row.try_get("units_text")?,
        extra: row.try_get("extra")?,
    })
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
        row.push_bind(insert.is_read_only);
        row.push_bind(insert.read_only);
        row.push_bind(insert.readonly);
        row.push_bind(insert.units_text.map(str::to_owned));
        row.push("jsonb(");
        row.push_bind_unseparated(insert.extra.map(str::to_owned));
        row.push_unseparated(")");
    });
    query
}

/// Production and EXPLAIN tests share this statement. Unique index `ns_profile_ns_id`.
pub(super) const FIND_BY_MATCH_SQL: &str =
    "SELECT profile_id FROM ns_profile WHERE ns_id_match = ?";

/// The core id of the profile whose `_id` has lookup key `key` (either hex case), soft-deleted included.
pub(super) async fn find_by_match(
    conn: &mut SqliteConnection,
    key: &str,
) -> Result<Option<CoreId>, sqlx::Error> {
    sqlx::query_scalar::<_, CoreId>(FIND_BY_MATCH_SQL)
        .bind(key)
        .fetch_optional(conn)
        .await
}

/// Every Nightscout column of a replaced profile (`replaceOne`: an absent field is stored NULL), except
/// `identifier`, which keeps the stored value when the body has none (v1-profile-030). The `_id` is rewritten to
/// the posted ObjectId form, so a stored upper-case string `_id` (`id_kind` 1) becomes the ObjectId.
const UPDATE_NS_SQL: &str = "UPDATE ns_profile SET ns_id = ?, id_kind = ?, \
     identifier = coalesce(?, identifier), subject = ?, modified_by = ?, app = ?, is_read_only = ?, \
     read_only = ?, readonly = ?, units_text = ?, extra = jsonb(?) WHERE profile_id = ?";

/// Updates the `ns_profile` row of `row.id`. No row → [`NsProfileError::MissingNsRow`] (the caller found it in the
/// same transaction, so an invariant bug).
pub(super) async fn update_ns_row(
    conn: &mut SqliteConnection,
    row: &NsInsert<'_>,
) -> Result<(), NsProfileError> {
    let affected = sqlx::query(UPDATE_NS_SQL)
        .bind(row.ns_id.as_str())
        .bind(row.ns_id.id_kind())
        .bind(row.identifier)
        .bind(row.subject)
        .bind(row.modified_by)
        .bind(row.app)
        .bind(row.is_read_only)
        .bind(row.read_only)
        .bind(row.readonly)
        .bind(row.units_text)
        .bind(row.extra)
        .bind(row.id.as_bytes().to_vec())
        .execute(conn)
        .await?
        .rows_affected();
    if affected != 1 {
        return Err(NsProfileError::MissingNsRow);
    }
    Ok(())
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

/// profile_id, position, units_text, dia_text, carbs_hr_text, delay_text, extra.
pub(super) const STORE_BINDS_PER_ROW: usize = 7;
/// profile_id, store_position, kind, position, time_text, value_text, time_as_seconds_text, extra.
pub(super) const SCHEDULE_BINDS_PER_ROW: usize = 8;

pub(super) fn store_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / STORE_BINDS_PER_ROW
}

pub(super) fn schedule_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / SCHEDULE_BINDS_PER_ROW
}

const STORE_INSERT_SQL: &str = "INSERT INTO ns_profile_store (profile_id, position, units_text, dia_text, carbs_hr_text, \
     delay_text, extra) ";

const SCHEDULE_INSERT_SQL: &str = "INSERT INTO ns_profile_schedule (profile_id, store_position, kind, position, time_text, \
     value_text, time_as_seconds_text, extra) ";

const STORE_LOAD_HEAD: &str = "SELECT s.profile_id, s.position, s.units_text, s.dia_text, s.carbs_hr_text, \
     s.delay_text, json(s.extra) AS extra \
     FROM json_each(";
const STORE_LOAD_TAIL: &str =
    ") AS k CROSS JOIN ns_profile_store AS s ON s.profile_id = unhex(k.value)";

const SCHEDULE_LOAD_HEAD: &str = "SELECT s.profile_id, s.store_position, s.kind, s.position, s.time_text, \
     s.value_text, s.time_as_seconds_text, json(s.extra) AS extra \
     FROM json_each(";
const SCHEDULE_LOAD_TAIL: &str =
    ") AS k CROSS JOIN ns_profile_schedule AS s ON s.profile_id = unhex(k.value)";

pub(super) struct StoreInsert<'a> {
    pub id: CoreId,
    pub position: i64,
    pub units_text: Option<&'a str>,
    pub dia_text: Option<&'a str>,
    pub carbs_hr_text: Option<&'a str>,
    pub delay_text: Option<&'a str>,
    pub extra: Option<&'a str>,
}

pub(super) struct ScheduleInsert<'a> {
    pub id: CoreId,
    pub store_position: i64,
    pub kind: &'static str,
    pub position: i64,
    pub time_text: Option<&'a str>,
    pub value_text: Option<&'a str>,
    pub time_as_seconds_text: Option<&'a str>,
    pub extra: Option<&'a str>,
}

/// Builds one store-companion INSERT chunk. Production and EXPLAIN tests share this function.
pub(super) fn build_store_insert_query<'a>(chunk: &'a [StoreInsert<'a>]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(STORE_INSERT_SQL);
    query.push_values(chunk, |mut row, insert| {
        row.push_bind(insert.id.as_bytes().to_vec());
        row.push_bind(insert.position);
        row.push_bind(insert.units_text.map(str::to_owned));
        row.push_bind(insert.dia_text.map(str::to_owned));
        row.push_bind(insert.carbs_hr_text.map(str::to_owned));
        row.push_bind(insert.delay_text.map(str::to_owned));
        row.push("jsonb(");
        row.push_bind_unseparated(insert.extra.map(str::to_owned));
        row.push_unseparated(")");
    });
    query
}

/// Builds one schedule-companion INSERT chunk. Production and EXPLAIN tests share this function.
pub(super) fn build_schedule_insert_query<'a>(
    chunk: &'a [ScheduleInsert<'a>],
) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(SCHEDULE_INSERT_SQL);
    query.push_values(chunk, |mut row, insert| {
        row.push_bind(insert.id.as_bytes().to_vec());
        row.push_bind(insert.store_position);
        row.push_bind(insert.kind);
        row.push_bind(insert.position);
        row.push_bind(insert.time_text.map(str::to_owned));
        row.push_bind(insert.value_text.map(str::to_owned));
        row.push_bind(insert.time_as_seconds_text.map(str::to_owned));
        row.push("jsonb(");
        row.push_bind_unseparated(insert.extra.map(str::to_owned));
        row.push_unseparated(")");
    });
    query
}

/// Builds the store-companion load. Production and EXPLAIN tests share this function.
pub(super) fn build_store_load_query(ids: &[CoreId]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(STORE_LOAD_HEAD);
    query.push_bind(ids_json(ids));
    query.push(STORE_LOAD_TAIL);
    query
}

/// Builds the schedule-companion load. Production and EXPLAIN tests share this function.
pub(super) fn build_schedule_load_query(ids: &[CoreId]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(SCHEDULE_LOAD_HEAD);
    query.push_bind(ids_json(ids));
    query.push(SCHEDULE_LOAD_TAIL);
    query
}

fn require_chunk_rows(affected: u64, chunk_len: usize) -> Result<(), NsProfileError> {
    if usize::try_from(affected).ok() != Some(chunk_len) {
        return Err(NsProfileError::CompanionWrite);
    }
    Ok(())
}

pub(super) async fn insert_store_rows(
    conn: &mut SqliteConnection,
    rows: &[StoreInsert<'_>],
) -> Result<(), NsProfileError> {
    for chunk in rows.chunks(store_rows_per_chunk()) {
        let mut query = build_store_insert_query(chunk);
        let affected = build_batch_query(&mut query, chunk.len(), store_rows_per_chunk())
            .execute(&mut *conn)
            .await?
            .rows_affected();
        require_chunk_rows(affected, chunk.len())?;
    }
    Ok(())
}

pub(super) async fn insert_schedule_rows(
    conn: &mut SqliteConnection,
    rows: &[ScheduleInsert<'_>],
) -> Result<(), NsProfileError> {
    for chunk in rows.chunks(schedule_rows_per_chunk()) {
        let mut query = build_schedule_insert_query(chunk);
        let affected = build_batch_query(&mut query, chunk.len(), schedule_rows_per_chunk())
            .execute(&mut *conn)
            .await?
            .rows_affected();
        require_chunk_rows(affected, chunk.len())?;
    }
    Ok(())
}

fn store_companion_from_row(row: &SqliteRow) -> Result<NsStoreCompanionRow, NsProfileError> {
    Ok(NsStoreCompanionRow {
        profile_id: row.try_get::<CoreId, _>("profile_id")?,
        position: row.try_get("position")?,
        units_text: row.try_get("units_text")?,
        dia_text: row.try_get("dia_text")?,
        carbs_hr_text: row.try_get("carbs_hr_text")?,
        delay_text: row.try_get("delay_text")?,
        extra: row.try_get("extra")?,
    })
}

fn schedule_companion_from_row(
    row: &SqliteRow,
) -> Result<super::NsScheduleCompanionRow, NsProfileError> {
    let kind_text: String = row.try_get("kind")?;
    let kind = ScheduleKind::parse(&kind_text).ok_or_else(|| sqlx::Error::ColumnDecode {
        index: "kind".to_owned(),
        source: "unknown schedule kind".into(),
    })?;
    Ok(super::NsScheduleCompanionRow {
        profile_id: row.try_get::<CoreId, _>("profile_id")?,
        store_position: row.try_get("store_position")?,
        kind,
        position: row.try_get("position")?,
        item: NsItemLoaded {
            time_text: row.try_get("time_text")?,
            value_text: row.try_get("value_text")?,
            time_as_seconds_text: row.try_get("time_as_seconds_text")?,
            extra: row.try_get("extra")?,
        },
    })
}

pub(super) async fn load_store_companions(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Vec<NsStoreCompanionRow>, NsProfileError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut query = build_store_load_query(ids);
    let rows = query.build().fetch_all(conn).await?;
    rows.iter().map(store_companion_from_row).collect()
}

pub(super) async fn load_schedule_companions(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Vec<super::NsScheduleCompanionRow>, NsProfileError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut query = build_schedule_load_query(ids);
    let rows = query.build().fetch_all(conn).await?;
    rows.iter().map(schedule_companion_from_row).collect()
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
    Ok(row.try_get::<Option<CoreId>, _>("profile_id")?)
}
