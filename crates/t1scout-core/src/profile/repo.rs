//! SQL for `profile`: chunked INSERT of parents, stores and schedules; SELECT by ids (`json_each` + `unhex`);
//! current visible row; child loads by parent id.
//!
//! Column names and bind order come from the column lists, so they can't drift apart. SQL text is built only from
//! those `'static` names and integer constants; every value is bound. Each statement is built in one function used
//! by production and by the EXPLAIN tests.

use std::collections::HashMap;
use std::sync::LazyLock;

use sqlx::sqlite::SqliteRow;
use sqlx::{QueryBuilder, Row, Sqlite, SqliteConnection};

use super::{
    GlucosePoint, Profile, ProfileInsert, ProfileSchedules, ProfileStore, ProfileValues,
    SchedulePoint, SecondOfDay, Validity,
};
use crate::db::WRITE_BINDS_PER_STATEMENT;
use crate::glucose::{Glucose, GlucoseUnit};
use crate::id::CoreId;
use crate::number::FiniteF64;
use crate::row::{BadColumn, Bind, decode, finite, ids_json, instant, push, real};
use crate::text::BoundedText;
use crate::time::{DocInstant, EpochMillis};

/// The value columns in table order. Bind `5 + i` of an insert row.
fn value_columns(v: &ProfileValues) -> [(&'static str, Bind<'_>); 4] {
    [
        ("recorded_at", Bind::Int(Some(v.recorded_at.get().get()))),
        ("valid_from", Bind::Int(v.valid_from.map(|t| t.get().get()))),
        (
            "default_store",
            Bind::Text(v.default_store.as_ref().map(BoundedText::as_str)),
        ),
        ("units", Bind::Text(Some(v.units.as_str()))),
    ]
}

static VALUE_COLUMNS: [&str; 4] = ["recorded_at", "valid_from", "default_store", "units"];

static STORE_COLUMNS: [&str; 8] = [
    "profile_id",
    "position",
    "name",
    "units",
    "dia",
    "carbs_hr",
    "delay",
    "timezone",
];

static SCHEDULE_COLUMNS: [&str; 6] = [
    "profile_id",
    "store_position",
    "kind",
    "position",
    "seconds",
    "value",
];

/// Insert row: id, modified_at, server_created_at, deleted_at, then the value columns.
fn insert_binds_per_row() -> usize {
    4 + VALUE_COLUMNS.len()
}

fn insert_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / insert_binds_per_row()
}

pub(super) fn store_binds_per_row() -> usize {
    STORE_COLUMNS.len()
}

pub(super) fn store_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / store_binds_per_row()
}

pub(super) fn schedule_binds_per_row() -> usize {
    SCHEDULE_COLUMNS.len()
}

pub(super) fn schedule_rows_per_chunk() -> usize {
    WRITE_BINDS_PER_STATEMENT / schedule_binds_per_row()
}

static INSERT_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "INSERT INTO profile (id, modified_at, server_created_at, deleted_at, {}) ",
        VALUE_COLUMNS.join(", ")
    )
});

static STORE_INSERT_SQL: LazyLock<String> =
    LazyLock::new(|| format!("INSERT INTO profile_store ({}) ", STORE_COLUMNS.join(", ")));

static SCHEDULE_INSERT_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "INSERT INTO profile_schedule ({}) ",
        SCHEDULE_COLUMNS.join(", ")
    )
});

static SELECT_COLUMNS: LazyLock<String> = LazyLock::new(|| {
    format!(
        "t.id, t.modified_at, t.server_created_at, t.deleted_at, {}",
        VALUE_COLUMNS
            .iter()
            .map(|name| format!("t.{name}"))
            .collect::<Vec<_>>()
            .join(", ")
    )
});

static CURRENT_SELECT: LazyLock<String> = LazyLock::new(|| {
    format!(
        "SELECT id, modified_at, server_created_at, deleted_at, {} FROM profile \
         WHERE deleted_at IS NULL \
         ORDER BY valid_from DESC NULLS LAST, id DESC \
         LIMIT 1",
        VALUE_COLUMNS.join(", ")
    )
});

type InsertRow<'a> = (&'a CoreId, &'a ProfileValues, Validity, i64);
pub(super) type StoreInsertRow<'a> = (&'a CoreId, i64, &'a ProfileStore);
pub(super) type ScheduleInsertRow<'a> = (&'a CoreId, i64, &'static str, i64, i64, f64);

fn column_names_match(values: &ProfileValues) {
    #[cfg(debug_assertions)]
    debug_assert!(
        value_columns(values)
            .iter()
            .map(|(name, _)| *name)
            .eq(VALUE_COLUMNS.iter().copied()),
        "value_columns names must match VALUE_COLUMNS"
    );
    #[cfg(not(debug_assertions))]
    let _ = values;
}

/// Encode a store or schedule position for INSERT. Caps keep every index far below `i64::MAX`; a failure is a
/// caller-side encode bug, not a stored-column decode.
fn position_i64(index: usize) -> Result<i64, sqlx::Error> {
    i64::try_from(index).map_err(|err| sqlx::Error::Encode(Box::new(err)))
}

fn seconds_i64(seconds: SecondOfDay) -> i64 {
    i64::from(seconds.get())
}

/// Builds one INSERT chunk. Production and EXPLAIN tests share this function.
pub(super) fn build_insert_query<'a>(chunk: &'a [InsertRow<'a>]) -> QueryBuilder<Sqlite> {
    if let Some((_, values, _, _)) = chunk.first() {
        column_names_match(values);
    }
    let mut query = QueryBuilder::<Sqlite>::new(INSERT_SQL.as_str());
    query.push_values(chunk, |mut row, (id, values, validity, stamp)| {
        row.push_bind(id.as_bytes().to_vec());
        row.push_bind(*stamp);
        row.push_bind(*stamp);
        row.push_bind((*validity == Validity::Deleted).then_some(*stamp));
        for (_, bind) in value_columns(values) {
            push(&mut row, bind);
        }
    });
    query
}

/// Builds one store INSERT chunk. Production and EXPLAIN tests share this function.
pub(super) fn build_store_insert_query<'a>(
    chunk: &'a [StoreInsertRow<'a>],
) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(STORE_INSERT_SQL.as_str());
    query.push_values(chunk, |mut row, (profile_id, position, store)| {
        row.push_bind(profile_id.as_bytes().to_vec());
        row.push_bind(*position);
        row.push_bind(store.name.as_str().to_owned());
        row.push_bind(store.units.as_str().to_owned());
        push(&mut row, real(store.dia));
        push(&mut row, real(store.carbs_hr));
        push(&mut row, real(store.delay));
        push(
            &mut row,
            Bind::Text(store.timezone.as_ref().map(BoundedText::as_str)),
        );
    });
    query
}

/// Builds one schedule INSERT chunk. Production and EXPLAIN tests share this function.
pub(super) fn build_schedule_insert_query<'a>(
    chunk: &'a [ScheduleInsertRow<'a>],
) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(SCHEDULE_INSERT_SQL.as_str());
    query.push_values(
        chunk,
        |mut row, (profile_id, store_position, kind, position, seconds, value)| {
            row.push_bind(profile_id.as_bytes().to_vec());
            row.push_bind(*store_position);
            row.push_bind(*kind);
            row.push_bind(*position);
            row.push_bind(*seconds);
            row.push_bind(*value);
        },
    );
    query
}

/// Builds the `get_many` statement. Production and EXPLAIN tests share this.
pub(super) fn build_get_many_query(ids: &[CoreId]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(format!(
        "SELECT {} FROM json_each(",
        SELECT_COLUMNS.as_str()
    ));
    query.push_bind(ids_json(ids));
    query.push(") AS k CROSS JOIN profile t ON t.id = unhex(k.value) ORDER BY k.key");
    query
}

/// Builds the store child-load statement. Production and EXPLAIN tests share this.
pub(super) fn build_load_stores_query(ids: &[CoreId]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(
        "SELECT profile_id, position, name, units, dia, carbs_hr, delay, timezone \
         FROM profile_store WHERE profile_id IN (SELECT unhex(value) FROM json_each(",
    );
    query.push_bind(ids_json(ids));
    query.push(")) ORDER BY profile_id, position");
    query
}

/// Builds the schedule child-load statement. Production and EXPLAIN tests share this.
pub(super) fn build_load_schedules_query(ids: &[CoreId]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(
        "SELECT profile_id, store_position, kind, position, seconds, value \
         FROM profile_schedule WHERE profile_id IN (SELECT unhex(value) FROM json_each(",
    );
    query.push_bind(ids_json(ids));
    query.push(")) ORDER BY profile_id, store_position, kind, position");
    query
}

/// Production `current` SQL. SQLite sorts NULL smallest, so DESC already puts NULLs last; `NULLS LAST` documents
/// that order.
pub(super) fn current_sql() -> &'static str {
    CURRENT_SELECT.as_str()
}

/// Visible ids whose `valid_from` equals the newest visible `valid_from` (`IS` matches the NULL group).
/// The subquery is a scalar; no visible rows → subquery NULL → outer match empty.
/// Production and EXPLAIN tests share this text.
pub(super) fn newest_ids_sql() -> &'static str {
    "SELECT id FROM profile \
     WHERE deleted_at IS NULL \
       AND valid_from IS ( \
           SELECT valid_from FROM profile \
           WHERE deleted_at IS NULL \
           ORDER BY valid_from DESC \
           LIMIT 1 \
       )"
}

pub(super) async fn newest_ids(conn: &mut SqliteConnection) -> Result<Vec<CoreId>, sqlx::Error> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(newest_ids_sql()))
        .fetch_all(conn)
        .await?;
    rows.iter()
        .map(|row| row.try_get::<CoreId, _>("id"))
        .collect()
}

/// Inserts the writes, `stamps[i]` belonging to `writes[i]`.
pub(super) async fn insert(
    conn: &mut SqliteConnection,
    writes: &[ProfileInsert],
    stamps: &[EpochMillis],
) -> Result<(), sqlx::Error> {
    let rows: Vec<InsertRow<'_>> = writes
        .iter()
        .zip(stamps)
        .map(|write| {
            let (insert, stamp) = write;
            (&insert.id, &insert.values, insert.validity, stamp.get())
        })
        .collect();
    for chunk in rows.chunks(insert_rows_per_chunk()) {
        let mut query = build_insert_query(chunk);
        crate::db::build_batch_query(&mut query, chunk.len(), insert_rows_per_chunk())
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

fn store_rows(writes: &[ProfileInsert]) -> Result<Vec<StoreInsertRow<'_>>, sqlx::Error> {
    let mut rows = Vec::new();
    for write in writes {
        for (i, store) in write.values.stores.iter().enumerate() {
            rows.push((&write.id, position_i64(i)?, store));
        }
    }
    Ok(rows)
}

fn push_schedule_points<'a>(
    rows: &mut Vec<ScheduleInsertRow<'a>>,
    profile_id: &'a CoreId,
    store_position: i64,
    kind: &'static str,
    points: impl Iterator<Item = (SecondOfDay, f64)>,
) -> Result<(), sqlx::Error> {
    for (i, (seconds, value)) in points.enumerate() {
        rows.push((
            profile_id,
            store_position,
            kind,
            position_i64(i)?,
            seconds_i64(seconds),
            value,
        ));
    }
    Ok(())
}

fn schedule_rows(writes: &[ProfileInsert]) -> Result<Vec<ScheduleInsertRow<'_>>, sqlx::Error> {
    let mut rows = Vec::new();
    for write in writes {
        for (i, store) in write.values.stores.iter().enumerate() {
            let store_position = position_i64(i)?;
            let schedules = &store.schedules;
            push_schedule_points(
                &mut rows,
                &write.id,
                store_position,
                "basal",
                schedules.basal.iter().map(|p| (p.seconds, p.value.get())),
            )?;
            push_schedule_points(
                &mut rows,
                &write.id,
                store_position,
                "carbratio",
                schedules
                    .carbratio
                    .iter()
                    .map(|p| (p.seconds, p.value.get())),
            )?;
            push_schedule_points(
                &mut rows,
                &write.id,
                store_position,
                "sens",
                schedules
                    .sens
                    .iter()
                    .map(|p| (p.seconds, p.value.value().get())),
            )?;
            push_schedule_points(
                &mut rows,
                &write.id,
                store_position,
                "target_low",
                schedules
                    .target_low
                    .iter()
                    .map(|p| (p.seconds, p.value.value().get())),
            )?;
            push_schedule_points(
                &mut rows,
                &write.id,
                store_position,
                "target_high",
                schedules
                    .target_high
                    .iter()
                    .map(|p| (p.seconds, p.value.value().get())),
            )?;
        }
    }
    Ok(rows)
}

pub(super) async fn insert_stores(
    conn: &mut SqliteConnection,
    writes: &[ProfileInsert],
) -> Result<(), sqlx::Error> {
    let rows = store_rows(writes)?;
    for chunk in rows.chunks(store_rows_per_chunk()) {
        let mut query = build_store_insert_query(chunk);
        crate::db::build_batch_query(&mut query, chunk.len(), store_rows_per_chunk())
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

pub(super) async fn insert_schedules(
    conn: &mut SqliteConnection,
    writes: &[ProfileInsert],
) -> Result<(), sqlx::Error> {
    let rows = schedule_rows(writes)?;
    for chunk in rows.chunks(schedule_rows_per_chunk()) {
        let mut query = build_schedule_insert_query(chunk);
        crate::db::build_batch_query(&mut query, chunk.len(), schedule_rows_per_chunk())
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

pub(super) async fn get_many(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Vec<Profile>, sqlx::Error> {
    let mut query = build_get_many_query(ids);
    let rows = query.build().fetch_all(conn).await?;
    rows.iter().map(profile_from_row).collect()
}

pub(super) async fn current(conn: &mut SqliteConnection) -> Result<Option<Profile>, sqlx::Error> {
    let row = sqlx::query(sqlx::AssertSqlSafe(current_sql()))
        .fetch_optional(conn)
        .await?;
    row.map(|row| profile_from_row(&row)).transpose()
}

struct StoreRow {
    profile_id: CoreId,
    position: i64,
    store: ProfileStore,
}

struct ScheduleRow {
    profile_id: CoreId,
    store_position: i64,
    kind: String,
    seconds: SecondOfDay,
    value: FiniteF64,
}

async fn load_stores(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Vec<StoreRow>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut query = build_load_stores_query(ids);
    let rows = query.build().fetch_all(conn).await?;
    rows.iter().map(store_from_row).collect()
}

async fn load_schedules(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Vec<ScheduleRow>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut query = build_load_schedules_query(ids);
    let rows = query.build().fetch_all(conn).await?;
    rows.iter().map(schedule_from_row).collect()
}

/// Loads stores and schedules for `parents` and attaches them. Empty parents → no SQL.
pub(super) async fn load_children(
    conn: &mut SqliteConnection,
    mut parents: Vec<Profile>,
) -> Result<Vec<Profile>, sqlx::Error> {
    if parents.is_empty() {
        return Ok(parents);
    }
    let ids: Vec<CoreId> = parents.iter().map(|p| p.id).collect();
    let stores = load_stores(conn, &ids).await?;
    let schedules = load_schedules(conn, &ids).await?;
    attach_children(&mut parents, stores, schedules)?;
    Ok(parents)
}

fn attach_children(
    parents: &mut [Profile],
    stores: Vec<StoreRow>,
    schedules: Vec<ScheduleRow>,
) -> Result<(), sqlx::Error> {
    let mut index: HashMap<CoreId, usize> = HashMap::new();
    for (i, parent) in parents.iter().enumerate() {
        index.insert(parent.id, i);
    }
    let mut store_index: HashMap<(CoreId, i64), (usize, usize)> = HashMap::new();
    for row in stores {
        let parent_i = *index
            .get(&row.profile_id)
            .ok_or_else(|| decode(BadColumn("profile_id")))?;
        let parent = parents
            .get_mut(parent_i)
            .ok_or_else(|| decode(BadColumn("profile_id")))?;
        let store_i = parent.values.stores.len();
        store_index.insert((row.profile_id, row.position), (parent_i, store_i));
        parent.values.stores.push(row.store);
    }
    for row in schedules {
        let (parent_i, store_i) = *store_index
            .get(&(row.profile_id, row.store_position))
            .ok_or_else(|| decode(BadColumn("store_position")))?;
        let store = parents
            .get_mut(parent_i)
            .and_then(|p| p.values.stores.get_mut(store_i))
            .ok_or_else(|| decode(BadColumn("store_position")))?;
        match row.kind.as_str() {
            "basal" => store.schedules.basal.push(SchedulePoint {
                seconds: row.seconds,
                value: row.value,
            }),
            "carbratio" => store.schedules.carbratio.push(SchedulePoint {
                seconds: row.seconds,
                value: row.value,
            }),
            "sens" => store.schedules.sens.push(glucose_point(row, store.units)?),
            "target_low" => store
                .schedules
                .target_low
                .push(glucose_point(row, store.units)?),
            "target_high" => store
                .schedules
                .target_high
                .push(glucose_point(row, store.units)?),
            _ => return Err(decode(BadColumn("kind"))),
        }
    }
    Ok(())
}

fn glucose_point(row: ScheduleRow, units: GlucoseUnit) -> Result<GlucosePoint, sqlx::Error> {
    Ok(GlucosePoint {
        seconds: row.seconds,
        value: Glucose::new(row.value, units).map_err(decode)?,
    })
}

fn bounded<const MAX: usize>(
    row: &SqliteRow,
    col: &'static str,
) -> Result<Option<BoundedText<MAX>>, sqlx::Error> {
    row.try_get::<Option<String>, _>(col)?
        .map(|s| BoundedText::new(s).map_err(decode))
        .transpose()
}

fn required_bounded<const MAX: usize>(
    row: &SqliteRow,
    col: &'static str,
) -> Result<BoundedText<MAX>, sqlx::Error> {
    BoundedText::new(row.try_get::<String, _>(col)?).map_err(decode)
}

fn glucose_unit(text: &str) -> Result<GlucoseUnit, sqlx::Error> {
    text.parse().map_err(decode)
}

fn profile_from_row(row: &SqliteRow) -> Result<Profile, sqlx::Error> {
    let recorded_at = DocInstant::new(row.try_get("recorded_at")?).map_err(decode)?;
    let valid_from = row
        .try_get::<Option<i64>, _>("valid_from")?
        .map(|ms| DocInstant::new(ms).map_err(decode))
        .transpose()?;
    let units_text: String = row.try_get("units")?;
    let values = ProfileValues {
        recorded_at,
        valid_from,
        default_store: bounded(row, "default_store")?,
        units: glucose_unit(&units_text)?,
        stores: Vec::new(),
    };
    Ok(Profile {
        id: row.try_get::<CoreId, _>("id")?,
        modified_at: instant(row, "modified_at")?,
        server_created_at: instant(row, "server_created_at")?,
        deleted_at: instant(row, "deleted_at")?,
        values,
    })
}

fn store_from_row(row: &SqliteRow) -> Result<StoreRow, sqlx::Error> {
    let units_text: String = row.try_get("units")?;
    Ok(StoreRow {
        profile_id: row.try_get::<CoreId, _>("profile_id")?,
        position: row.try_get("position")?,
        store: ProfileStore {
            name: required_bounded(row, "name")?,
            units: glucose_unit(&units_text)?,
            dia: finite(row, "dia")?,
            carbs_hr: finite(row, "carbs_hr")?,
            delay: finite(row, "delay")?,
            timezone: bounded(row, "timezone")?,
            schedules: ProfileSchedules::default(),
        },
    })
}

fn schedule_from_row(row: &SqliteRow) -> Result<ScheduleRow, sqlx::Error> {
    let seconds = SecondOfDay::try_from(row.try_get::<i64, _>("seconds")?).map_err(decode)?;
    let value = finite(row, "value")?.ok_or_else(|| decode(BadColumn("value")))?;
    Ok(ScheduleRow {
        profile_id: row.try_get::<CoreId, _>("profile_id")?,
        store_position: row.try_get("store_position")?,
        kind: row.try_get("kind")?,
        seconds,
        value,
    })
}
