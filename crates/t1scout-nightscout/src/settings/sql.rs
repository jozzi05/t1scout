//! SQL on `ns_app_settings`: PUT lookup (`identifyingFilter`), `find_one` (`filterForOne`), every-form
//! SELECT, insert, replace.
//!
//! SQL text is built only from `'static` names; every value is bound. Production and EXPLAIN tests share the
//! lookup statements. PUT lookup reads the immutable JSON paths (`date`, `utcOffset`, `eventType`, `device`,
//! and `app` / `subject` / `modifiedBy` when those columns are NULL); it never loads the whole `extra` document.

use serde_json::Value;
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqliteConnection};
use t1scout_core::id::CoreId;

use super::{FoundSettings, NsAppSettings, SettingsStoreError, flags_read_only};
use crate::doc::NsId;
use crate::pipeline::extra::Extra;

/// PUT / PATCH / POST dedup lookup (`identifyingFilter`). Bound `?1` = path identifier,
/// `?2` = `ns_id_lookup_key(?1)`. Soft-deleted rows are returned (`deleted_at` lives on the core row).
/// Immutable fields that live in `extra` are selected as `extra -> '$.…'` so a 1 MiB document is not parsed
/// under the write lock. `app` / `subject` / `modifiedBy` are also selected from `extra` so the immutable
/// check can see a KD-63 non-string value when the column is NULL.
pub(crate) const PUT_LOOKUP_SQL: &str = "SELECT app_settings_id, ns_id, id_kind, identifier, app, subject, modified_by, \
     is_read_only, read_only, readonly, \
     extra -> '$.date' AS date, extra -> '$.utcOffset' AS utc_offset, \
     extra -> '$.eventType' AS event_type, extra -> '$.device' AS device, \
     extra -> '$.app' AS extra_app, extra -> '$.subject' AS extra_subject, \
     extra -> '$.modifiedBy' AS extra_modified_by \
     FROM ns_app_settings \
     WHERE identifier = ?1 \
        OR (identifier IS NULL AND ns_id_match = ?2) \
     ORDER BY (identifier IS NOT NULL) DESC, id_kind ASC, ns_id DESC \
     LIMIT 1";

/// Read / DELETE lookup (`filterForOne`). Bound `?1` = path identifier, `?2` = `ns_id_lookup_key(?1)`.
/// Soft-deleted rows are returned (`deleted_at` lives on the core row). SQLite `ORDER BY identifier DESC`
/// puts NULL last and `''` above NULL, like Mongo; `TEXT` compares as BINARY. `id_kind ASC` then
/// `ns_id DESC` is ObjectId before string, then larger `_id`.
pub(crate) const FIND_ONE_SQL: &str = "SELECT app_settings_id, is_read_only, read_only, readonly \
     FROM ns_app_settings \
     WHERE identifier = ?1 OR ns_id_match = ?2 \
     ORDER BY identifier DESC, id_kind ASC, ns_id DESC \
     LIMIT 1";

/// Every stored form of a document (`filterForEveryForm`). Bound `?1` = path identifier,
/// `?2` = `ns_id_lookup_key(?1)`. Soft-deleted rows are included. A non-string identifier is never
/// stored, so `identifier IS NULL OR identifier = ''` covers Nightscout's empty-identifier set.
pub(crate) const EVERY_FORM_SQL: &str = "SELECT app_settings_id FROM ns_app_settings \
     WHERE identifier = ?1 \
        OR ((identifier IS NULL OR identifier = '') AND ns_id_match = ?2)";

const INSERT_SQL: &str = "INSERT INTO ns_app_settings \
     (app_settings_id, ns_id, id_kind, identifier, subject, modified_by, app, \
      is_read_only, read_only, readonly, extra) \
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, jsonb(?11))";

const REPLACE_SQL: &str = "UPDATE ns_app_settings SET identifier = ?2, subject = ?3, modified_by = ?4, app = ?5, \
     is_read_only = ?6, read_only = ?7, readonly = ?8, extra = jsonb(?9) \
     WHERE app_settings_id = ?1";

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

/// Parse one `extra -> '$.…'` text. SQL NULL is a missing field. Any other parse failure is a bug: stored
/// `extra` is `Extra::check` output.
fn json_path(row: &SqliteRow, col: &str) -> Result<Option<Value>, SettingsStoreError> {
    let text: Option<String> = row.try_get(col)?;
    match text {
        None => Ok(None),
        Some(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|_| SettingsStoreError::ExtraText),
    }
}

/// Like [`json_path`], but JSON `null` is read back as absent (KD-63).
fn json_path_or_absent(row: &SqliteRow, col: &str) -> Result<Option<Value>, SettingsStoreError> {
    Ok(json_path(row, col)?.filter(|value| !value.is_null()))
}

fn ns_from_row(row: &SqliteRow) -> Result<NsAppSettings, SettingsStoreError> {
    let id_kind: i64 = row.try_get("id_kind")?;
    let ns_id_text: String = row.try_get("ns_id")?;
    let ns_id = if id_kind == 0 {
        let oid =
            crate::ids::parse_object_id(&ns_id_text).ok_or_else(|| sqlx::Error::ColumnDecode {
                index: "ns_id".to_owned(),
                source: "stored ObjectId is not 24 hex".into(),
            })?;
        NsId::object(oid)
    } else {
        NsId::text(ns_id_text).map_err(|_| sqlx::Error::ColumnDecode {
            index: "ns_id".to_owned(),
            source: "stored string _id failed NsId".into(),
        })?
    };
    Ok(NsAppSettings {
        app_settings_id: core_id(row, "app_settings_id")?,
        ns_id,
        identifier: row.try_get("identifier")?,
        app: row.try_get("app")?,
        subject: row.try_get("subject")?,
        modified_by: row.try_get("modified_by")?,
        is_read_only: flag(row, "is_read_only")?,
        read_only: flag(row, "read_only")?,
        readonly: flag(row, "readonly")?,
        date: json_path(row, "date")?,
        utc_offset: json_path(row, "utc_offset")?,
        event_type: json_path(row, "event_type")?,
        device: json_path(row, "device")?,
        extra_app: json_path_or_absent(row, "extra_app")?,
        extra_subject: json_path_or_absent(row, "extra_subject")?,
        extra_modified_by: json_path_or_absent(row, "extra_modified_by")?,
    })
}

fn flag_bind(value: Option<bool>) -> Option<i64> {
    value.map(i64::from)
}

fn found_from_row(row: &SqliteRow) -> Result<FoundSettings, sqlx::Error> {
    Ok(FoundSettings {
        app_settings_id: core_id(row, "app_settings_id")?,
        read_only: flags_read_only(
            flag(row, "is_read_only")?,
            flag(row, "read_only")?,
            flag(row, "readonly")?,
        ),
    })
}

/// Nightscout `findOne` (`filterForOne`). Production and EXPLAIN tests share [`FIND_ONE_SQL`].
pub(super) async fn find_one(
    conn: &mut SqliteConnection,
    identifier: &str,
    ns_id_match: &str,
) -> Result<Option<FoundSettings>, SettingsStoreError> {
    let row = sqlx::query(FIND_ONE_SQL)
        .bind(identifier)
        .bind(ns_id_match)
        .fetch_optional(conn)
        .await?;
    row.map(|row| found_from_row(&row))
        .transpose()
        .map_err(Into::into)
}

/// Every stored form (`filterForEveryForm`). Production and EXPLAIN tests share [`EVERY_FORM_SQL`].
pub(super) async fn every_form(
    conn: &mut SqliteConnection,
    identifier: &str,
    ns_id_match: &str,
) -> Result<Vec<CoreId>, SettingsStoreError> {
    let rows = sqlx::query(EVERY_FORM_SQL)
        .bind(identifier)
        .bind(ns_id_match)
        .fetch_all(conn)
        .await?;
    let mut ids = Vec::with_capacity(rows.len());
    for row in rows {
        ids.push(core_id(&row, "app_settings_id")?);
    }
    Ok(ids)
}

/// PUT lookup. Production and EXPLAIN tests share [`PUT_LOOKUP_SQL`].
pub(super) async fn put_lookup(
    conn: &mut SqliteConnection,
    identifier: &str,
    ns_id_match: &str,
) -> Result<Option<NsAppSettings>, SettingsStoreError> {
    let row = sqlx::query(PUT_LOOKUP_SQL)
        .bind(identifier)
        .bind(ns_id_match)
        .fetch_optional(conn)
        .await?;
    row.map(|row| ns_from_row(&row)).transpose()
}

pub(super) struct NsWrite<'a> {
    pub id: CoreId,
    pub ns_id: &'a NsId,
    pub identifier: &'a str,
    pub subject: Option<&'a str>,
    pub modified_by: Option<&'a str>,
    pub app: Option<&'a str>,
    pub is_read_only: Option<bool>,
    pub read_only: Option<bool>,
    pub readonly: Option<bool>,
    pub extra: &'a Extra,
}

pub(super) async fn insert(
    conn: &mut SqliteConnection,
    row: &NsWrite<'_>,
) -> Result<(), sqlx::Error> {
    sqlx::query(INSERT_SQL)
        .bind(row.id.as_bytes().to_vec())
        .bind(row.ns_id.as_str())
        .bind(row.ns_id.id_kind())
        .bind(row.identifier)
        .bind(row.subject)
        .bind(row.modified_by)
        .bind(row.app)
        .bind(flag_bind(row.is_read_only))
        .bind(flag_bind(row.read_only))
        .bind(flag_bind(row.readonly))
        .bind(row.extra.as_text())
        .execute(conn)
        .await?;
    Ok(())
}

pub(super) async fn replace(
    conn: &mut SqliteConnection,
    row: &NsWrite<'_>,
) -> Result<u64, sqlx::Error> {
    Ok(sqlx::query(REPLACE_SQL)
        .bind(row.id.as_bytes().to_vec())
        .bind(row.identifier)
        .bind(row.subject)
        .bind(row.modified_by)
        .bind(row.app)
        .bind(flag_bind(row.is_read_only))
        .bind(flag_bind(row.read_only))
        .bind(flag_bind(row.readonly))
        .bind(row.extra.as_text())
        .execute(conn)
        .await?
        .rows_affected())
}
