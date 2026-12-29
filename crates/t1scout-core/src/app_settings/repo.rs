//! SQL for `app_settings`: one INSERT, one replace/soft-delete
//! `WITH v AS MATERIALIZED (VALUES …) UPDATE … FROM v WHERE id = v.column1 AND id IN (SELECT column1 FROM v)`,
//! SELECT by id, DELETE.
//!
//! SQL text is built only from `'static` names and integer constants; every value is bound. Each statement is
//! built in one function used by production and by the EXPLAIN tests. Varying-length statements go through
//! `build_batch_query` with `rows_per_chunk = 1`, so only a one-row statement stays cached.

use sqlx::sqlite::SqliteRow;
use sqlx::{QueryBuilder, Row, Sqlite, SqliteConnection};

use super::{AppKey, AppSettings, AppSettingsValues, AppSettingsWrite, Validity};
use crate::id::CoreId;
use crate::row::{decode, ids_json, instant};
use crate::time::EpochMillis;

const INSERT_SQL: &str =
    "INSERT INTO app_settings (id, modified_at, server_created_at, deleted_at, app_key) ";

const REPLACE_SET: &str = ") UPDATE app_settings SET app_key = v.column4, modified_at = v.column2, \
     deleted_at = CASE WHEN v.column3 THEN coalesce(app_settings.deleted_at, v.column2) ELSE NULL END \
     FROM v WHERE app_settings.id = v.column1 AND app_settings.id IN (SELECT column1 FROM v) \
     RETURNING id, server_created_at";

pub(super) const SELECT_SQL: &str = "SELECT id, modified_at, server_created_at, deleted_at, app_key \
     FROM app_settings WHERE id = ?1";

type InsertRow<'a> = (&'a CoreId, &'a AppSettingsValues, Validity, i64);
type ReplaceRow<'a> = (&'a CoreId, &'a AppSettingsValues, Validity, i64);
type SoftDeleteRow = (CoreId, i64);

/// Builds the INSERT. Production and EXPLAIN tests share this function.
pub(super) fn build_insert_query<'a>(rows: &'a [InsertRow<'a>]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(INSERT_SQL);
    query.push_values(rows, |mut row, (id, values, validity, stamp)| {
        row.push_bind(id.as_bytes().to_vec());
        row.push_bind(*stamp);
        row.push_bind(*stamp);
        row.push_bind((*validity == Validity::Deleted).then_some(*stamp));
        row.push_bind(values.app_key.as_str().to_owned());
    });
    query
}

/// Builds the replace: CTE + `id IN (SELECT column1 FROM v)`. Production and EXPLAIN tests share this.
pub(super) fn build_replace_query<'a>(rows: &'a [ReplaceRow<'a>]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new("WITH v AS MATERIALIZED (");
    query.push_values(rows, |mut row, (id, values, validity, stamp)| {
        row.push_bind(id.as_bytes().to_vec());
        row.push_bind(*stamp);
        row.push_bind(*validity == Validity::Deleted);
        row.push_bind(values.app_key.as_str().to_owned());
    });
    query.push(REPLACE_SET);
    query
}

/// Builds the soft-delete: CTE + `id IN (SELECT column1 FROM v)`. Production and EXPLAIN tests share this.
pub(super) fn build_soft_delete_query(rows: &[SoftDeleteRow]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new("WITH v AS MATERIALIZED (");
    query.push_values(rows, |mut row, (id, stamp)| {
        row.push_bind(id.as_bytes().to_vec());
        row.push_bind(*stamp);
    });
    query.push(
        ") UPDATE app_settings SET modified_at = v.column2, \
         deleted_at = coalesce(app_settings.deleted_at, v.column2) \
         FROM v WHERE app_settings.id = v.column1 AND app_settings.id IN (SELECT column1 FROM v)",
    );
    query
}

/// Builds the `delete` statement. Production and EXPLAIN tests share this.
pub(super) fn build_delete_query(ids: &[CoreId]) -> QueryBuilder<Sqlite> {
    let mut query = QueryBuilder::<Sqlite>::new(
        "DELETE FROM app_settings WHERE id IN (SELECT unhex(value) FROM json_each(",
    );
    query.push_bind(ids_json(ids));
    query.push(")) RETURNING id, modified_at");
    query
}

/// Inserts the `Insert` writes, `stamps[i]` belonging to `writes[i]`. At most one statement.
pub(super) async fn insert(
    conn: &mut SqliteConnection,
    writes: &[AppSettingsWrite],
    stamps: &[EpochMillis],
) -> Result<(), sqlx::Error> {
    let rows: Vec<InsertRow<'_>> = writes
        .iter()
        .zip(stamps)
        .filter_map(|(w, stamp)| match w {
            AppSettingsWrite::Insert {
                id,
                values,
                validity,
            } => Some((id, values, *validity, stamp.get())),
            AppSettingsWrite::Replace { .. } => None,
        })
        .collect();
    if rows.is_empty() {
        return Ok(());
    }
    let mut query = build_insert_query(&rows);
    crate::db::build_batch_query(&mut query, rows.len(), 1)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Applies the `Replace` writes. Returns `(id, server_created_at)` for every RETURNING row. At most one statement.
pub(super) async fn replace(
    conn: &mut SqliteConnection,
    writes: &[AppSettingsWrite],
    stamps: &[EpochMillis],
) -> Result<Vec<(CoreId, Option<EpochMillis>)>, sqlx::Error> {
    let rows: Vec<ReplaceRow<'_>> = writes
        .iter()
        .zip(stamps)
        .filter_map(|(w, stamp)| match w {
            AppSettingsWrite::Replace {
                id,
                values,
                validity,
            } => Some((id, values, *validity, stamp.get())),
            AppSettingsWrite::Insert { .. } => None,
        })
        .collect();
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let mut query = build_replace_query(&rows);
    let fetched = crate::db::build_batch_query(&mut query, rows.len(), 1)
        .fetch_all(&mut *conn)
        .await?;
    let mut returned = Vec::with_capacity(fetched.len());
    for row in fetched {
        returned.push((
            row.try_get::<CoreId, _>("id")?,
            instant(&row, "server_created_at")?,
        ));
    }
    Ok(returned)
}

pub(super) async fn get(
    conn: &mut SqliteConnection,
    id: CoreId,
) -> Result<Option<AppSettings>, sqlx::Error> {
    let row = sqlx::query(sqlx::AssertSqlSafe(SELECT_SQL))
        .bind(id.as_bytes().to_vec())
        .fetch_optional(conn)
        .await?;
    row.map(|row| app_settings_from_row(&row)).transpose()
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
    let mut query = build_soft_delete_query(&rows);
    Ok(crate::db::build_batch_query(&mut query, rows.len(), 1)
        .execute(&mut *conn)
        .await?
        .rows_affected())
}

pub(super) async fn delete(
    conn: &mut SqliteConnection,
    ids: &[CoreId],
) -> Result<Vec<(CoreId, Option<EpochMillis>)>, sqlx::Error> {
    let mut query = build_delete_query(ids);
    let rows = query.build().fetch_all(conn).await?;
    let mut deleted = Vec::with_capacity(rows.len());
    for row in &rows {
        deleted.push((
            row.try_get::<CoreId, _>("id")?,
            instant(row, "modified_at")?,
        ));
    }
    Ok(deleted)
}

fn app_settings_from_row(row: &SqliteRow) -> Result<AppSettings, sqlx::Error> {
    let app_key = AppKey::new(row.try_get::<String, _>("app_key")?).map_err(decode)?;
    Ok(AppSettings {
        id: row.try_get::<CoreId, _>("id")?,
        modified_at: instant(row, "modified_at")?,
        server_created_at: instant(row, "server_created_at")?,
        deleted_at: instant(row, "deleted_at")?,
        values: AppSettingsValues { app_key },
    })
}
