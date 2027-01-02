//! Append-only audit log: types, CHECK parity, and the INSERT writers.
//!
//! [`WriteTx::commit`](crate::db::WriteTx::commit) builds one row from the change events already
//! recorded on the transaction. Collection writers do not insert audit rows themselves. A composite core
//! service (token create) sets several explicit entries; they are written by the same single INSERT.
//! Aggregated failed-authentication rows have no write transaction to ride on; [`auth_failed`]
//! writes them, one batch per time window.
//!
//! Log order is `id`. `at` is the store clock read before `BEGIN IMMEDIATE`, so later readers
//! page by `id` only.

mod auth_failed;

use std::net::IpAddr;

use sqlx::SqliteConnection;

pub use auth_failed::{AuthFailureGroup, AuthFailureKind, insert_auth_failures};

use crate::change_feed::{ChangeEvent, Collection, Op};
use crate::id::CoreId;
use crate::import::ImportSource;
use crate::time::EpochMillis;

/// Inclusive upper bound of `audit_log.target` (`length(target) <= 256`).
const TARGET_MAX: usize = 256;

/// Inclusive lower bound of `audit_log.at` (epoch ms).
const AT_MIN: i64 = 0;
/// Inclusive upper bound of `audit_log.at`: last millisecond an HTTP date can express, matching
/// the column CHECK (`EpochMillis::HTTP_DATE_LIMIT` is exclusive).
const AT_MAX: i64 = 253_402_300_799_999;

/// Who caused the event. `User` is added when a caller exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Actor {
    System,
    Token(CoreId),
    ApiSecret,
    Anonymous,
}

impl Actor {
    /// Storage token for `actor_kind`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Token(_) => "token",
            Self::ApiSecret => "api_secret",
            Self::Anonymous => "anonymous",
        }
    }

    /// Token id when [`Self::Token`]; otherwise `None` (CHECK: actor_id only with token/user).
    pub const fn actor_id(self) -> Option<CoreId> {
        match self {
            Self::Token(id) => Some(id),
            Self::System | Self::ApiSecret | Self::Anonymous => None,
        }
    }

    /// The actor of a stored `(actor_kind, actor_id)` pair, as [`Self::as_str`] and [`Self::actor_id`] wrote it.
    /// `None` for a pair no variant writes: a kind without a Rust variant (`user`), a token without a 16-byte id,
    /// or an id on a kind that has none. Callers treat `None` as an internal error.
    pub fn from_stored(kind: &str, id: Option<&[u8]>) -> Option<Self> {
        match (kind, id) {
            ("system", None) => Some(Self::System),
            ("api_secret", None) => Some(Self::ApiSecret),
            ("anonymous", None) => Some(Self::Anonymous),
            ("token", Some(bytes)) => <[u8; 16]>::try_from(bytes)
                .ok()
                .map(|bytes| Self::Token(CoreId::from_bytes(bytes))),
            _ => None,
        }
    }
}

/// Request (or test) context stored on the open write transaction.
/// `at` lives on [`crate::db::WriteTx`], taken from the store's [`crate::clock::Clock::now`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditContext {
    pub actor: Actor,
    pub client_ip: Option<IpAddr>,
}

/// Actions with a caller. The table CHECK lists later actions; Rust variants wait for callers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AuditAction {
    Write,
    SoftDelete,
    Delete,
    DeleteByFilter,
    CreateRole,
    SetRolePermissions,
    DeleteRole,
    InsertToken,
    AssignRole,
    RevokeToken,
    LegacyFlag,
    SecretEnable,
    /// Host recovery (`t1scout admin reset-secret`): the stored API secret was replaced.
    ResetSecret,
    /// One entry per import run (mig-rep-040), recorded with the run's first write.
    Import,
}

impl AuditAction {
    /// Storage token for `action`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Write => "write",
            Self::SoftDelete => "soft_delete",
            Self::Delete => "delete",
            Self::DeleteByFilter => "delete_by_filter",
            Self::CreateRole => "create_role",
            Self::SetRolePermissions => "set_role_permissions",
            Self::DeleteRole => "delete_role",
            Self::InsertToken => "insert_token",
            Self::AssignRole => "assign_role",
            Self::RevokeToken => "revoke_token",
            Self::LegacyFlag => "legacy_flag",
            Self::SecretEnable => "secret_enable",
            Self::ResetSecret => "reset_secret",
            Self::Import => "import",
        }
    }
}

/// Subjects with a caller. Collection `as_str` equals [`crate::query::Table::TABLE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AuditSubject {
    Entries,
    Treatments,
    DeviceStatus,
    Profile,
    Food,
    Activity,
    AppSettings,
    Roles,
    Tokens,
    TokenRoleAssignments,
    LegacyFlags,
}

impl AuditSubject {
    /// Storage token for `subject`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Entries => "entries",
            Self::Treatments => "treatments",
            Self::DeviceStatus => "devicestatus",
            Self::Profile => "profile",
            Self::Food => "food",
            Self::Activity => "activity",
            Self::AppSettings => "app_settings",
            Self::Roles => "roles",
            Self::Tokens => "tokens",
            Self::TokenRoleAssignments => "token_role_assignments",
            Self::LegacyFlags => "legacy_flags",
        }
    }
}

/// `audit_log.target`: role id hex for `assign_role`, legacy switch id for flag changes, `run <id> <source>` for an
/// import run.
/// Collection writes leave it unset. [`validate`] rejects empty or over-long switch ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AuditTarget {
    Role(CoreId),
    LegacySwitch(&'static str),
    ImportRun { run: i64, source: ImportSource },
}

impl AuditTarget {
    /// Canonical `target` text. Role ids are 32 lowercase hex characters (`Uuid::simple`).
    pub fn as_text(&self) -> String {
        match self {
            Self::Role(id) => id.as_uuid().simple().to_string(),
            Self::LegacySwitch(id) => (*id).to_owned(),
            Self::ImportRun { run, source } => format!("run {run} {}", source.as_str()),
        }
    }
}

impl From<Collection> for AuditSubject {
    fn from(collection: Collection) -> Self {
        match collection {
            Collection::Entries => Self::Entries,
            Collection::Treatments => Self::Treatments,
            Collection::DeviceStatus => Self::DeviceStatus,
            Collection::Profile => Self::Profile,
            Collection::Food => Self::Food,
            Collection::Activity => Self::Activity,
            Collection::AppSettings => Self::AppSettings,
        }
    }
}

/// One audit row. Collection writes fill this from change events at commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AuditEntry {
    pub action: AuditAction,
    pub subject: Option<AuditSubject>,
    pub document_ids: Vec<CoreId>,
    pub count: u32,
    pub target: Option<AuditTarget>,
}

/// Audit insert failures. [`Self::Invalid`] is a caller bug (500), never a client error.
#[derive(Debug, thiserror::Error)]
pub enum AuditError {
    #[error("audit storage failed")]
    Db(#[source] sqlx::Error),
    #[error("audit entry is invalid")]
    Invalid,
}

/// Insert one row per entry with **one** statement on the caller's connection. Never commits.
/// Called from [`crate::db::WriteTx::commit`]. Every entry is validated before any SQL; an empty
/// list or `count == 0` is a caller bug and returns [`AuditError::Invalid`].
///
/// Only the one-row text is cached: composite lists (a token and its roles) are rare and vary in length.
pub(crate) async fn insert(
    conn: &mut SqliteConnection,
    ctx: AuditContext,
    at: EpochMillis,
    entries: &[AuditEntry],
) -> Result<(), AuditError> {
    if entries.is_empty() {
        return Err(AuditError::Invalid);
    }
    for entry in entries {
        validate(at, entry)?;
    }
    let actor_id = ctx.actor.actor_id().map(|id| id.as_bytes().to_vec());
    let client_ip = ctx.client_ip.map(|ip| ip.to_string());
    let mut builder = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
        "INSERT INTO audit_log (at, actor_kind, actor_id, client_ip, action, subject, document_ids, count, target) ",
    );
    builder.push_values(entries, |mut row, entry| {
        row.push_bind(at.get())
            .push_bind(ctx.actor.as_str())
            .push_bind(actor_id.clone())
            .push_bind(client_ip.clone())
            .push_bind(entry.action.as_str())
            .push_bind(entry.subject.map(AuditSubject::as_str))
            .push_bind(ids_blob(&entry.document_ids))
            .push_bind(i64::from(entry.count))
            .push_bind(entry.target.as_ref().map(AuditTarget::as_text));
    });
    builder
        .build()
        .persistent(entries.len() == 1)
        .execute(&mut *conn)
        .await
        .map_err(AuditError::Db)?;
    Ok(())
}

/// Rust side of every `audit_log` CHECK. A CHECK violation after this is a bug (500).
/// Actor/id pairing is enforced by [`Actor`]; `client_ip` text is enforced by [`IpAddr`].
pub(crate) fn validate(at: EpochMillis, entry: &AuditEntry) -> Result<(), AuditError> {
    if !(AT_MIN..=AT_MAX).contains(&at.get()) {
        return Err(AuditError::Invalid);
    }
    if entry.count < 1 {
        return Err(AuditError::Invalid);
    }
    if !entry.document_ids.is_empty() {
        let bytes = entry
            .document_ids
            .len()
            .checked_mul(16)
            .ok_or(AuditError::Invalid)?;
        let count_bytes = usize::try_from(entry.count)
            .ok()
            .and_then(|n| n.checked_mul(16))
            .ok_or(AuditError::Invalid)?;
        if bytes != count_bytes {
            return Err(AuditError::Invalid);
        }
    }
    if let Some(target) = &entry.target {
        let text = target.as_text();
        if text.is_empty() || text.chars().count() > TARGET_MAX {
            return Err(AuditError::Invalid);
        }
    }
    Ok(())
}

fn ids_blob(ids: &[CoreId]) -> Option<Vec<u8>> {
    if ids.is_empty() {
        return None;
    }
    let mut blob = Vec::with_capacity(ids.len().saturating_mul(16));
    for id in ids {
        blob.extend_from_slice(id.as_bytes());
    }
    Some(blob)
}

/// One collection, Create/Update together or all Delete. Mixed collections or mixed ops fail.
pub(crate) fn entry_from_events(
    pending: &[ChangeEvent],
    action_override: Option<AuditAction>,
) -> Result<Option<AuditEntry>, AuditError> {
    let Some(first) = pending.first() else {
        return Ok(None);
    };
    let collection = first.collection;
    let mut saw_write = false;
    let mut saw_delete = false;
    let mut document_ids = Vec::with_capacity(pending.len());
    for event in pending {
        if event.collection != collection {
            return Err(AuditError::Invalid);
        }
        match event.op {
            Op::Create | Op::Update => saw_write = true,
            Op::Delete => saw_delete = true,
        }
        document_ids.push(event.id);
    }
    if saw_write && saw_delete {
        return Err(AuditError::Invalid);
    }
    let action = if saw_delete {
        match action_override {
            None | Some(AuditAction::SoftDelete) => AuditAction::SoftDelete,
            Some(AuditAction::Delete) => AuditAction::Delete,
            Some(AuditAction::DeleteByFilter) => AuditAction::DeleteByFilter,
            Some(
                AuditAction::Write
                | AuditAction::CreateRole
                | AuditAction::SetRolePermissions
                | AuditAction::DeleteRole
                | AuditAction::InsertToken
                | AuditAction::AssignRole
                | AuditAction::RevokeToken
                | AuditAction::LegacyFlag
                | AuditAction::SecretEnable
                | AuditAction::ResetSecret
                | AuditAction::Import,
            ) => return Err(AuditError::Invalid),
        }
    } else {
        match action_override {
            None | Some(AuditAction::Write) => AuditAction::Write,
            Some(_) => return Err(AuditError::Invalid),
        }
    };
    let count = u32::try_from(pending.len()).map_err(|_| AuditError::Invalid)?;
    Ok(Some(AuditEntry {
        action,
        subject: Some(AuditSubject::from(collection)),
        document_ids,
        count,
        target: None,
    }))
}

/// Test actor: system, no client IP.
#[cfg(any(test, feature = "test-support"))]
pub fn test_audit_context() -> AuditContext {
    AuditContext {
        actor: Actor::System,
        client_ip: None,
    }
}

/// Fixed `at` for tests that open [`crate::db::WriteTx`].
#[cfg(any(test, feature = "test-support"))]
pub const TEST_AUDIT_AT: EpochMillis = EpochMillis::new(1_768_464_000_000);

#[cfg(test)]
mod tests;
