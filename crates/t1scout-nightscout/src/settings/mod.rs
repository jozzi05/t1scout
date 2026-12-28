//! Nightscout app-settings store (#131): v3 `settings` PUT upsert (`identifyingFilter`) and permanent
//! delete (`filterForOne` + `filterForEveryForm`).
//!
//! The store runs SQL only on `ns_app_settings` and reaches `app_settings` through `t1scout_core::app_settings`
//! (ADR 0006 §1). A PUT is one `BEGIN IMMEDIATE` transaction holding the lookup, the clock tick, the core row and
//! the ns row: all or nothing. Caps and `Extra::check` run before the write lock. Permanent delete is one
//! `BEGIN IMMEDIATE` holding `find_one`, the every-form SELECT and the core delete (ns rows cascade). It takes
//! no clock tick.

mod sql;

use std::sync::Arc;

use serde_json::{Map, Value};
use sqlx::SqlitePool;
use t1scout_core::app_settings::{
    self as core, AppKey, AppSettingsError, AppSettingsValues, AppSettingsWrite, Validity,
};
use t1scout_core::change_feed::ChangeFeed;
use t1scout_core::clock::{Clock, DriftWarner};
use t1scout_core::db::WriteTx;
use t1scout_core::id::{CoreId, IdSource};
use t1scout_core::text::BoundedText;
use t1scout_core::time::EpochMillis;

use crate::doc::NsId;
use crate::ids::{NsIdSource, ns_id_lookup_key};
use crate::pipeline::caps::{self, CapError};
use crate::pipeline::extra::{Extra, ExtraBudget, ExtraError, SETTINGS_EXTRA_LIMITS};

/// Nightscout row of one app-settings document. Immutable fields that live in `extra` are the JSON
/// paths selected by PUT lookup, already parsed. The rest of `extra` is not loaded here.
/// `extra_app` / `extra_subject` / `extra_modified_by` hold a KD-63 non-string value when the column is NULL.
/// JSON `null` on those paths is read back as absent.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NsAppSettings {
    pub app_settings_id: CoreId,
    pub ns_id: NsId,
    pub identifier: Option<String>,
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
    pub extra_app: Option<Value>,
    pub extra_subject: Option<Value>,
    pub extra_modified_by: Option<Value>,
}

/// Already-normalised PUT body: path identifier forced, dates as the HTTP pipeline will send them.
/// `None` on a field means omitted (`undefined`). `Some(Value::Null)` is a sent JSON `null`.
#[derive(Debug)]
pub(crate) struct SettingsPut {
    /// Path identifier; truthy.
    pub identifier: String,
    /// Body `_id` if sent.
    pub ns_id: Option<NsId>,
    pub app: Option<Value>,
    pub subject: Option<Value>,
    pub modified_by: Option<Value>,
    pub is_read_only: Option<bool>,
    pub read_only: Option<bool>,
    pub readonly: Option<bool>,
    /// Kept as JSON for the `!==` check.
    pub date: Option<Value>,
    pub utc_offset: Option<Value>,
    pub event_type: Option<Value>,
    pub device: Option<Value>,
    /// Kept for the check; not written as the new stamp.
    pub srv_created: Option<Value>,
    pub srv_modified: Option<Value>,
    pub is_valid: Option<Value>,
    /// Unknown keys plus `date` / `utcOffset` / `eventType` / `device`, already [`Extra::check`]'d.
    pub extra: Extra,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsPutResult {
    Created {
        id: CoreId,
        modified_at: EpochMillis,
    },
    Replaced {
        id: CoreId,
        modified_at: EpochMillis,
    },
}

/// Narrow `find_one` hit: the core id and whether any stored read-only flag is true.
/// #149 widens this when GET needs more columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FoundSettings {
    pub app_settings_id: CoreId,
    pub read_only: bool,
}

/// A stored settings document as the store reads it (PUT lookup + core `get`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StoredSettings {
    pub id: CoreId,
    pub ns: NsAppSettings,
    pub modified_at: Option<EpochMillis>,
    pub server_created_at: Option<EpochMillis>,
    pub deleted_at: Option<EpochMillis>,
    pub app_key: String,
}

/// Errors of the settings store. Messages never include the identifier or document content.
///
/// Logging is done here, in the store: `Gone` / `ReadOnly` / `Immutable` / `NotFound` at `debug` (variant
/// name only); `DuplicateId`, `Extra`, `Cap`, `TooLong`, `EmptyIdentifier`, `NotObject` and `InvalidId` at
/// `warn` (variant name); only `Core`, `Db`, `Plan` and `ExtraText` at `error`. Never values, ids or
/// document content. The HTTP layer (#150) must not log these errors again.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SettingsStoreError {
    /// Later 400. Document depth / objects / properties.
    #[error("settings document exceeds a cap: {reason}")]
    Cap { reason: CapError },
    /// Later 400. Unknown fields exceed a settings `extra` cap.
    #[error("settings extra exceeds a cap: {reason}")]
    Extra { reason: ExtraError },
    /// Later 400. A modelled text column exceeds its CHECK length. The value is never included.
    #[error("settings field is too long")]
    TooLong,
    /// Later 400. Path identifier is empty.
    #[error("settings identifier is empty")]
    EmptyIdentifier,
    /// Later 400. PUT body is not a JSON object.
    #[error("settings body is not an object")]
    NotObject,
    /// Later 400. Body `_id` is not a non-empty string of at most 1 024 characters (KD-62).
    /// `_id: null` is treated as absent.
    #[error("settings _id is invalid")]
    InvalidId,
    /// Later 410. v3-doc-044.
    #[error("settings document is gone")]
    Gone,
    /// Later 422. v3-doc-070.
    #[error("settings document is read-only")]
    ReadOnly,
    /// Later 404. v3-doc-060 / v3-doc-062.
    #[error("settings document was not found")]
    NotFound,
    /// Later 400. v3-doc-071. `field` is the spec name, never a value.
    #[error("settings field cannot be modified")]
    Immutable { field: &'static str },
    /// Later 500 `Database error`. v3-doc-013.
    #[error("an _id is already used")]
    DuplicateId,
    /// 500. A selected `extra` path failed to parse as JSON. A bug: only `Extra::check` output is stored.
    #[error("checked extra path failed to parse")]
    ExtraText,
    /// 500.
    #[error(transparent)]
    Core(#[from] AppSettingsError),
    /// 500. A constraint error here is a bug: every CHECK is enforced in Rust first.
    #[error("settings storage failed")]
    Db(#[source] sqlx::Error),
    /// 500.
    #[error("settings prepare failed")]
    Plan(#[source] tokio::task::JoinError),
}

impl From<sqlx::Error> for SettingsStoreError {
    fn from(err: sqlx::Error) -> Self {
        Self::Db(err)
    }
}

impl SettingsStoreError {
    fn log(&self) {
        match self {
            Self::Gone => tracing::debug!(variant = "Gone"),
            Self::ReadOnly => tracing::debug!(variant = "ReadOnly"),
            Self::NotFound => tracing::debug!(variant = "NotFound"),
            Self::Immutable { .. } => tracing::debug!(variant = "Immutable"),
            Self::DuplicateId => tracing::warn!(variant = "DuplicateId"),
            Self::Extra { .. } => tracing::warn!(variant = "Extra"),
            Self::Cap { .. } => tracing::warn!(variant = "Cap"),
            Self::TooLong => tracing::warn!(variant = "TooLong"),
            Self::EmptyIdentifier => tracing::warn!(variant = "EmptyIdentifier"),
            Self::NotObject => tracing::warn!(variant = "NotObject"),
            Self::InvalidId => tracing::warn!(variant = "InvalidId"),
            Self::ExtraText => tracing::error!(variant = "ExtraText"),
            Self::Core(_) => tracing::error!(variant = "Core"),
            Self::Db(_) => tracing::error!(variant = "Db"),
            Self::Plan(_) => tracing::error!(variant = "Plan"),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct SettingsStore {
    pool: SqlitePool,
    clock: Clock,
    warner: Arc<DriftWarner>,
    ids: IdSource,
    ns_ids: NsIdSource,
    feed: ChangeFeed,
}

impl SettingsStore {
    pub(crate) fn new(
        pool: SqlitePool,
        clock: Clock,
        warner: Arc<DriftWarner>,
        ids: IdSource,
        ns_ids: NsIdSource,
        feed: ChangeFeed,
    ) -> Self {
        Self {
            pool,
            clock,
            warner,
            ids,
            ns_ids,
            feed,
        }
    }

    /// PUT upsert (v3-doc-041…046, 070…073). `doc` is the already-normalised body; the path identifier overwrites
    /// any body `identifier`. Caps and `Extra::check` run in `spawn_blocking` before `BEGIN IMMEDIATE`.
    pub(crate) async fn put(
        &self,
        identifier: String,
        doc: Value,
    ) -> Result<SettingsPutResult, SettingsStoreError> {
        let prepared = match tokio::task::spawn_blocking(move || prepare_put(identifier, doc)).await
        {
            Ok(prepared) => prepared,
            Err(join) => {
                let err = SettingsStoreError::Plan(join);
                err.log();
                return Err(err);
            }
        };
        let put = match prepared {
            Ok(put) => put,
            Err(err) => {
                err.log();
                return Err(err);
            }
        };
        match self.put_prepared(put).await {
            Ok(result) => Ok(result),
            Err(err) => {
                err.log();
                Err(err)
            }
        }
    }

    /// PUT-filter lookup used by store tests (v3-doc-045 needs `modified_at`). Soft-deleted rows are
    /// returned. Imported NULL `modified_at` stays NULL (settings have no date fallback).
    ///
    /// This is **not** the read path: GET (#149) and permanent delete (131.3) use `find_one`
    /// (`filterForOne`). HTTP `If-Unmodified-Since` mapping is #150.
    #[cfg(test)]
    pub(crate) async fn get_put_target(
        &self,
        identifier: &str,
    ) -> Result<Option<StoredSettings>, SettingsStoreError> {
        let mut tx = self.pool.begin().await?;
        let key = ns_id_lookup_key(identifier);
        let Some(ns) = sql::put_lookup(&mut tx, identifier, key.as_ref()).await? else {
            tx.commit().await?;
            return Ok(None);
        };
        let core = core::get(&mut tx, ns.app_settings_id).await?;
        tx.commit().await?;
        Ok(core.map(|core| StoredSettings {
            id: core.id,
            ns,
            modified_at: core.modified_at,
            server_created_at: core.server_created_at,
            deleted_at: core.deleted_at,
            app_key: core.values.app_key.as_str().to_owned(),
        }))
    }

    /// Nightscout `findOne` (`filterForOne`). Soft-deleted rows are included. #149 GET reuses this.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "first used by the v3 settings GET (#149)")
    )]
    pub(crate) async fn find_one(
        &self,
        identifier: &str,
    ) -> Result<Option<FoundSettings>, SettingsStoreError> {
        let mut conn = self.pool.acquire().await?;
        let key = ns_id_lookup_key(identifier);
        sql::find_one(&mut conn, identifier, key.as_ref()).await
    }

    /// Permanent delete by identifier (v3-doc-060 / v3-doc-062). Returns the number of core rows removed.
    /// Empty identifier → `EmptyIdentifier` before any transaction. No clock tick.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "first used by the v3 settings DELETE (#150)")
    )]
    pub(crate) async fn delete_permanent(
        &self,
        identifier: String,
    ) -> Result<u64, SettingsStoreError> {
        if identifier.is_empty() {
            let err = SettingsStoreError::EmptyIdentifier;
            err.log();
            return Err(err);
        }
        match self.delete_permanent_prepared(identifier).await {
            Ok(count) => Ok(count),
            Err(err) => {
                err.log();
                Err(err)
            }
        }
    }

    async fn delete_permanent_prepared(
        &self,
        identifier: String,
    ) -> Result<u64, SettingsStoreError> {
        let mut tx = WriteTx::begin(&self.pool, self.feed.clone()).await?;
        let result = self.delete_permanent_in_tx(&mut tx, &identifier).await;
        match result {
            Ok(count) => {
                tx.commit().await?;
                Ok(count)
            }
            Err(err) => {
                if let Err(rollback_err) = tx.rollback().await {
                    tracing::error!(variant = "Db", error = %rollback_err, "settings rollback failed");
                }
                Err(err)
            }
        }
    }

    async fn delete_permanent_in_tx(
        &self,
        tx: &mut WriteTx,
        identifier: &str,
    ) -> Result<u64, SettingsStoreError> {
        let key = ns_id_lookup_key(identifier);
        let Some(found) = sql::find_one(tx, identifier, key.as_ref()).await? else {
            return Err(SettingsStoreError::NotFound);
        };
        if found.read_only {
            return Err(SettingsStoreError::ReadOnly);
        }
        let ids = sql::every_form(tx, identifier, key.as_ref()).await?;
        if ids.is_empty() {
            return Err(SettingsStoreError::NotFound);
        }
        let deleted = core::delete(tx, &ids).await?;
        let expected = u64::try_from(ids.len())
            .map_err(|_| SettingsStoreError::Core(AppSettingsError::Missing))?;
        if deleted != expected {
            return Err(SettingsStoreError::Core(AppSettingsError::Missing));
        }
        // #161: one audit entry per request (collection app_settings, operation permanent delete, count) in this transaction.
        Ok(deleted)
    }

    async fn put_prepared(
        &self,
        put: SettingsPut,
    ) -> Result<SettingsPutResult, SettingsStoreError> {
        let mut tx = WriteTx::begin(&self.pool, self.feed.clone()).await?;
        let result = self.put_in_tx(&mut tx, put).await;
        match result {
            Ok(written) => {
                tx.commit().await?;
                Ok(written)
            }
            Err(err) => {
                if let Err(rollback_err) = tx.rollback().await {
                    tracing::error!(variant = "Db", error = %rollback_err, "settings rollback failed");
                }
                Err(err)
            }
        }
    }

    async fn put_in_tx(
        &self,
        tx: &mut WriteTx,
        put: SettingsPut,
    ) -> Result<SettingsPutResult, SettingsStoreError> {
        let key = ns_id_lookup_key(&put.identifier);
        let found = sql::put_lookup(tx, &put.identifier, key.as_ref()).await?;
        match found {
            None => self.insert(tx, put).await,
            Some(ns) => self.replace_found(tx, put, ns).await,
        }
    }

    async fn insert(
        &self,
        tx: &mut WriteTx,
        put: SettingsPut,
    ) -> Result<SettingsPutResult, SettingsStoreError> {
        let id = self.ids.next_id();
        let ns_id = match &put.ns_id {
            Some(ns_id) => ns_id.clone(),
            None => NsId::object(self.ns_ids.next_object_id()),
        };
        let app_key =
            AppKey::new(put.identifier.clone()).map_err(|_| SettingsStoreError::TooLong)?;
        let writes = [AppSettingsWrite::Insert {
            id,
            values: AppSettingsValues { app_key },
            validity: Validity::Valid,
        }];
        let written = core::write(tx, self.clock.now(), &self.warner, &writes).await?;
        let stamp = written
            .first()
            .map(|w| w.stamp)
            .ok_or(SettingsStoreError::Core(AppSettingsError::Missing))?;
        let ns = ns_write(id, &ns_id, &put);
        if let Err(err) = sql::insert(tx, &ns).await {
            if is_unique_violation(&err) {
                return Err(SettingsStoreError::DuplicateId);
            }
            return Err(err.into());
        }
        // #161: one audit entry per request (collection app_settings, operation PUT insert, count) in this transaction.
        Ok(SettingsPutResult::Created {
            id,
            modified_at: stamp,
        })
    }

    async fn replace_found(
        &self,
        tx: &mut WriteTx,
        put: SettingsPut,
        ns: NsAppSettings,
    ) -> Result<SettingsPutResult, SettingsStoreError> {
        let Some(core_row) = core::get(tx, ns.app_settings_id).await? else {
            return Err(SettingsStoreError::Core(AppSettingsError::Missing));
        };
        if core_row.deleted_at.is_some() {
            return Err(SettingsStoreError::Gone);
        }
        if read_only(&ns) {
            return Err(SettingsStoreError::ReadOnly);
        }
        if let Some(field) = immutable_mismatch(&put, &ns, &core_row) {
            return Err(SettingsStoreError::Immutable { field });
        }
        let writes = [AppSettingsWrite::Replace {
            id: core_row.id,
            values: AppSettingsValues {
                app_key: core_row.values.app_key,
            },
            validity: Validity::Valid,
        }];
        let written = core::write(tx, self.clock.now(), &self.warner, &writes).await?;
        let stamp = written
            .first()
            .map(|w| w.stamp)
            .ok_or(SettingsStoreError::Core(AppSettingsError::Missing))?;
        let ns_write = ns_write(core_row.id, &ns.ns_id, &put);
        let affected = sql::replace(tx, &ns_write).await?;
        if affected != 1 {
            return Err(SettingsStoreError::Core(AppSettingsError::Missing));
        }
        // #161: one audit entry per request (collection app_settings, operation PUT replace, count) in this transaction.
        Ok(SettingsPutResult::Replaced {
            id: core_row.id,
            modified_at: stamp,
        })
    }
}

fn ns_write<'a>(id: CoreId, ns_id: &'a NsId, put: &'a SettingsPut) -> sql::NsWrite<'a> {
    sql::NsWrite {
        id,
        ns_id,
        identifier: &put.identifier,
        subject: text_column(put.subject.as_ref()),
        modified_by: text_column(put.modified_by.as_ref()),
        app: text_column(put.app.as_ref()),
        is_read_only: put.is_read_only,
        read_only: put.read_only,
        readonly: put.readonly,
        extra: &put.extra,
    }
}

fn text_column(value: Option<&Value>) -> Option<&str> {
    match value {
        Some(Value::String(s)) => Some(s.as_str()),
        _ => None,
    }
}

fn flags_read_only(
    is_read_only: Option<bool>,
    read_only: Option<bool>,
    readonly: Option<bool>,
) -> bool {
    is_read_only == Some(true) || read_only == Some(true) || readonly == Some(true)
}

fn read_only(ns: &NsAppSettings) -> bool {
    flags_read_only(ns.is_read_only, ns.read_only, ns.readonly)
}

fn is_unique_violation(err: &sqlx::Error) -> bool {
    err.as_database_error()
        .is_some_and(sqlx::error::DatabaseError::is_unique_violation)
}

/// Caps, field pull-out and `Extra::check`. Runs off the async runtime, before the write lock.
fn prepare_put(identifier: String, doc: Value) -> Result<SettingsPut, SettingsStoreError> {
    caps::check_document(&doc).map_err(|reason| SettingsStoreError::Cap { reason })?;
    if identifier.is_empty() {
        return Err(SettingsStoreError::EmptyIdentifier);
    }
    if BoundedText::<1024>::new(identifier.clone()).is_err() {
        return Err(SettingsStoreError::TooLong);
    }
    let Value::Object(mut map) = doc else {
        return Err(SettingsStoreError::NotObject);
    };
    let ns_id = take_ns_id(&mut map)?;
    let app = take_modelled_text(&mut map, "app");
    let subject = take_modelled_text(&mut map, "subject");
    let modified_by = take_modelled_text(&mut map, "modifiedBy");
    let is_read_only = take_flag(&mut map, "isReadOnly");
    let read_only = take_flag(&mut map, "readOnly");
    let readonly = take_flag(&mut map, "readonly");
    let date = map.shift_remove("date");
    let utc_offset = map.shift_remove("utcOffset");
    let event_type = map.shift_remove("eventType");
    let device = map.shift_remove("device");
    let srv_created = map.shift_remove("srvCreated");
    let srv_modified = map.shift_remove("srvModified");
    let is_valid = map.shift_remove("isValid");
    map.shift_remove("identifier");

    check_text_cap(app.as_ref(), 1024)?;
    check_text_cap(subject.as_ref(), 256)?;
    check_text_cap(modified_by.as_ref(), 256)?;

    let extra_fields = [
        ("date", date.clone()),
        ("utcOffset", utc_offset.clone()),
        ("eventType", event_type.clone()),
        ("device", device.clone()),
    ];
    for (key, value) in extra_fields {
        if let Some(value) = value
            && !value.is_null()
        {
            map.insert(key.to_owned(), value);
        }
    }
    let extra = Extra::check(map, "", &mut ExtraBudget::new(&SETTINGS_EXTRA_LIMITS))
        .map_err(|reason| SettingsStoreError::Extra { reason })?;
    Ok(SettingsPut {
        identifier,
        ns_id,
        app,
        subject,
        modified_by,
        is_read_only,
        read_only,
        readonly,
        date,
        utc_offset,
        event_type,
        device,
        srv_created,
        srv_modified,
        is_valid,
        extra,
    })
}

fn take_ns_id(map: &mut Map<String, Value>) -> Result<Option<NsId>, SettingsStoreError> {
    match map.shift_remove("_id") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => NsId::text(text)
            .map(Some)
            .map_err(|_| SettingsStoreError::InvalidId),
        Some(_) => Err(SettingsStoreError::InvalidId),
    }
}

/// A string is taken for the column. JSON `null` is stored as absent. Any other type stays in `map` so it
/// lands in `extra` under the same key (column NULL). The sent value is still returned for the immutable check.
fn take_modelled_text(map: &mut Map<String, Value>, key: &str) -> Option<Value> {
    match map.get(key) {
        Some(Value::String(_)) => map.shift_remove(key),
        Some(Value::Null) => {
            map.shift_remove(key);
            Some(Value::Null)
        }
        Some(_) => map.get(key).cloned(),
        None => None,
    }
}

fn take_flag(map: &mut Map<String, Value>, key: &str) -> Option<bool> {
    match map.get(key) {
        Some(Value::Bool(v)) => {
            let v = *v;
            map.shift_remove(key);
            Some(v)
        }
        Some(Value::Null) => {
            map.shift_remove(key);
            None
        }
        _ => None,
    }
}

fn check_text_cap(value: Option<&Value>, max: usize) -> Result<(), SettingsStoreError> {
    let Some(Value::String(s)) = value else {
        return Ok(());
    };
    if s.chars().count() > max {
        return Err(SettingsStoreError::TooLong);
    }
    Ok(())
}

/// First immutable field that differs, in v3-doc-071 order.
fn immutable_mismatch(
    put: &SettingsPut,
    ns: &NsAppSettings,
    core: &t1scout_core::app_settings::AppSettings,
) -> Option<&'static str> {
    let stored_identifier = normalised_identifier(ns);
    let stored_app = stored_text_or_extra(&ns.app, &ns.extra_app);
    let stored_created = core
        .server_created_at
        .map(|t| Value::Number(t.get().into()));
    let stored_subject = stored_text_or_extra(&ns.subject, &ns.extra_subject);
    let stored_modified = core.modified_at.map(|t| Value::Number(t.get().into()));
    let stored_modified_by = stored_text_or_extra(&ns.modified_by, &ns.extra_modified_by);
    let stored_valid = Value::Bool(core.deleted_at.is_none());

    let sent_identifier = Value::String(put.identifier.clone());
    if field_modified(
        Some(&sent_identifier),
        Some(&Value::String(stored_identifier)),
        ImmutableField::Identifier,
    ) {
        return Some("identifier");
    }
    let checks: [(&str, Option<&Value>, Option<&Value>, ImmutableField); 10] = [
        (
            "date",
            put.date.as_ref(),
            ns.date.as_ref(),
            ImmutableField::Date,
        ),
        (
            "utcOffset",
            put.utc_offset.as_ref(),
            ns.utc_offset.as_ref(),
            ImmutableField::UtcOffset,
        ),
        (
            "eventType",
            put.event_type.as_ref(),
            ns.event_type.as_ref(),
            ImmutableField::Other,
        ),
        (
            "device",
            put.device.as_ref(),
            ns.device.as_ref(),
            ImmutableField::Device,
        ),
        (
            "app",
            put.app.as_ref(),
            stored_app.as_ref(),
            ImmutableField::App,
        ),
        (
            "srvCreated",
            put.srv_created.as_ref(),
            stored_created.as_ref(),
            ImmutableField::Other,
        ),
        (
            "subject",
            put.subject.as_ref(),
            stored_subject.as_ref(),
            ImmutableField::Other,
        ),
        (
            "srvModified",
            put.srv_modified.as_ref(),
            stored_modified.as_ref(),
            ImmutableField::Other,
        ),
        (
            "modifiedBy",
            put.modified_by.as_ref(),
            stored_modified_by.as_ref(),
            ImmutableField::Other,
        ),
        (
            "isValid",
            put.is_valid.as_ref(),
            Some(&stored_valid),
            ImmutableField::IsValid,
        ),
    ];
    for (name, sent, stored, kind) in checks {
        if field_modified(sent, stored, kind) {
            return Some(name);
        }
    }
    None
}

#[derive(Clone, Copy)]
enum ImmutableField {
    Identifier,
    Date,
    UtcOffset,
    Device,
    App,
    IsValid,
    Other,
}

/// JavaScript `!==` on the normalised stored document. Unsent (`None`) is skipped. Numbers compare as `f64`.
/// A sent object or array is always a modification. NULL stored columns are `undefined`.
fn field_modified(sent: Option<&Value>, stored: Option<&Value>, kind: ImmutableField) -> bool {
    let Some(sent) = sent else {
        return false;
    };
    if let Some(stored) = stored {
        return !js_strict_eq(sent, stored);
    }
    match kind {
        ImmutableField::App | ImmutableField::Device => false,
        ImmutableField::IsValid => sent != &Value::Bool(true),
        ImmutableField::Date
        | ImmutableField::UtcOffset
        | ImmutableField::Identifier
        | ImmutableField::Other => true,
    }
}

fn js_strict_eq(sent: &Value, stored: &Value) -> bool {
    match (sent, stored) {
        (Value::Number(a), Value::Number(b)) => match (a.as_f64(), b.as_f64()) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        },
        (Value::String(a), Value::String(b)) => a == b,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Null, Value::Null) => true,
        (Value::Object(_) | Value::Array(_), _) | (_, Value::Object(_) | Value::Array(_)) => false,
        _ => false,
    }
}

/// Column string when present; otherwise the `extra` path (KD-63). JSON `null` is already absent.
fn stored_text_or_extra(column: &Option<String>, extra: &Option<Value>) -> Option<Value> {
    match column {
        Some(text) => Some(Value::String(text.clone())),
        None => extra.clone(),
    }
}

/// Stored `identifier` when it is a non-empty string; otherwise `ns_id` as stored (v3-common-050).
fn normalised_identifier(ns: &NsAppSettings) -> String {
    match ns.identifier.as_deref() {
        Some(id) if !id.is_empty() => id.to_owned(),
        _ => ns.ns_id.as_str().to_owned(),
    }
}

#[cfg(test)]
pub(crate) use sql::{EVERY_FORM_SQL, FIND_ONE_SQL, PUT_LOOKUP_SQL};

#[cfg(test)]
mod tests;
