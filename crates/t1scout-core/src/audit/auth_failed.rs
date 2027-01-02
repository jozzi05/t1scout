//! Aggregated `auth_failed` audit rows: one row per client address and kind for one time window.
//!
//! The only writer of these rows. They have no write transaction of their own to ride on, so
//! [`insert_auth_failures`] opens one `BEGIN IMMEDIATE` and writes every group of a window in one
//! multi-row INSERT. The action is not an [`AuditAction`](super::AuditAction): the single-row path
//! cannot write it, because it has no `first_at` / `last_at`.

use std::net::IpAddr;

use sqlx::{QueryBuilder, Sqlite, SqlitePool};

use super::{AT_MAX, AT_MIN, Actor, AuditError};
use crate::db::{WRITE_BINDS_PER_STATEMENT, build_batch_query};
use crate::time::EpochMillis;

/// Storage token for `action`.
const ACTION: &str = "auth_failed";
/// Values bound per row by [`insert_auth_failures`].
const BINDS_PER_ROW: usize = 8;

/// Why the attempt failed. The storage token goes into `audit_log.target`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuthFailureKind {
    /// The API secret slot held a value that is not the secret.
    ApiSecret,
    /// A token or JWT slot held a value that resolves to no token.
    Token,
    /// A v1 request was refused for lack of permission (401), without a bad credential.
    Denied,
}

impl AuthFailureKind {
    /// Storage token for `target`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ApiSecret => "api_secret",
            Self::Token => "token",
            Self::Denied => "denied",
        }
    }
}

/// Failed attempts of one kind from one client address (an IPv4 address or an IPv6 /64 network
/// address; `None` when the address is unknown or the groups were full) within one window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuthFailureGroup {
    pub client_ip: Option<IpAddr>,
    pub kind: AuthFailureKind,
    /// At least 1.
    pub count: u32,
    pub first_at: EpochMillis,
    /// Never before `first_at`.
    pub last_at: EpochMillis,
}

/// Write one `auth_failed` row per group, all in one `BEGIN IMMEDIATE` transaction. The actor is
/// `anonymous`. An empty slice does nothing: no connection, no transaction. Every group is checked
/// before any SQL; one invalid group rejects the whole batch with [`AuditError::Invalid`].
pub async fn insert_auth_failures(
    pool: &SqlitePool,
    at: EpochMillis,
    groups: &[AuthFailureGroup],
) -> Result<(), AuditError> {
    if groups.is_empty() {
        return Ok(());
    }
    for group in groups {
        validate_group(at, group)?;
    }
    let rows_per_chunk = WRITE_BINDS_PER_STATEMENT / BINDS_PER_ROW;
    let mut tx = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(AuditError::Db)?;
    for chunk in groups.chunks(rows_per_chunk) {
        let mut query = QueryBuilder::<Sqlite>::new(
            "INSERT INTO audit_log (at, actor_kind, client_ip, action, count, target, first_at, last_at) ",
        );
        query.push_values(chunk, |mut row, group| {
            row.push_bind(at.get());
            row.push_bind(Actor::Anonymous.as_str());
            row.push_bind(group.client_ip.map(|ip| ip.to_string()));
            row.push_bind(ACTION);
            row.push_bind(i64::from(group.count));
            row.push_bind(group.kind.as_str());
            row.push_bind(group.first_at.get());
            row.push_bind(group.last_at.get());
        });
        build_batch_query(&mut query, chunk.len(), rows_per_chunk)
            .execute(&mut *tx)
            .await
            .map_err(AuditError::Db)?;
    }
    tx.commit().await.map_err(AuditError::Db)
}

/// Rust side of the `audit_log` CHECKs an `auth_failed` row can break. The pair of times is always
/// present and `client_ip` / `target` are always valid text, by the types.
fn validate_group(at: EpochMillis, group: &AuthFailureGroup) -> Result<(), AuditError> {
    let in_range = |ms: EpochMillis| (AT_MIN..=AT_MAX).contains(&ms.get());
    if in_range(at)
        && in_range(group.first_at)
        && in_range(group.last_at)
        && group.first_at <= group.last_at
        && group.count >= 1
    {
        Ok(())
    } else {
        Err(AuditError::Invalid)
    }
}

#[cfg(test)]
mod tests;
