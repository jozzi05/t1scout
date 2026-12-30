//! SQL on `ns_app_settings`: PUT lookup (`identifyingFilter`), `find_one` (`filterForOne`), every-form
//! SELECT, insert, replace.
//!
//! SQL text is built only from `'static` names; every value is bound. Production and EXPLAIN tests share the
//! lookup statements. PUT lookup reads the immutable JSON paths (`date`, `utcOffset`, `eventType`, `device`,
//! and `app` / `subject` / `modifiedBy` when those columns are NULL); it never loads the whole `extra` document.

use sqlx::SqliteConnection;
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

/// `find_one` columns. Combined into [`FoundSettings`] by [`flags_read_only`].
#[derive(sqlx::FromRow)]
struct FoundRow {
    app_settings_id: CoreId,
    is_read_only: Option<bool>,
    read_only: Option<bool>,
    readonly: Option<bool>,
}

impl From<FoundRow> for FoundSettings {
    fn from(row: FoundRow) -> Self {
        Self {
            app_settings_id: row.app_settings_id,
            read_only: flags_read_only(row.is_read_only, row.read_only, row.readonly),
        }
    }
}

/// Nightscout `findOne` (`filterForOne`). Production and EXPLAIN tests share [`FIND_ONE_SQL`].
pub(super) async fn find_one(
    conn: &mut SqliteConnection,
    identifier: &str,
    ns_id_match: &str,
) -> Result<Option<FoundSettings>, SettingsStoreError> {
    Ok(sqlx::query_as::<_, FoundRow>(FIND_ONE_SQL)
        .bind(identifier)
        .bind(ns_id_match)
        .fetch_optional(conn)
        .await?
        .map(Into::into))
}

/// Every stored form (`filterForEveryForm`). Production and EXPLAIN tests share [`EVERY_FORM_SQL`].
pub(super) async fn every_form(
    conn: &mut SqliteConnection,
    identifier: &str,
    ns_id_match: &str,
) -> Result<Vec<CoreId>, SettingsStoreError> {
    Ok(sqlx::query_scalar::<_, CoreId>(EVERY_FORM_SQL)
        .bind(identifier)
        .bind(ns_id_match)
        .fetch_all(conn)
        .await?)
}

/// PUT lookup. Production and EXPLAIN tests share [`PUT_LOOKUP_SQL`].
pub(super) async fn put_lookup(
    conn: &mut SqliteConnection,
    identifier: &str,
    ns_id_match: &str,
) -> Result<Option<NsAppSettings>, SettingsStoreError> {
    Ok(sqlx::query_as::<_, NsAppSettings>(PUT_LOOKUP_SQL)
        .bind(identifier)
        .bind(ns_id_match)
        .fetch_optional(conn)
        .await?)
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
        .bind(row.is_read_only)
        .bind(row.read_only)
        .bind(row.readonly)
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
        .bind(row.is_read_only)
        .bind(row.read_only)
        .bind(row.readonly)
        .bind(row.extra.as_text())
        .execute(conn)
        .await?
        .rows_affected())
}
