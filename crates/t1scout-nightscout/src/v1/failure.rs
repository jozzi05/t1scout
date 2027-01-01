//! Shared v1 facade helpers for storage failures, engine query refusals and SQLite result codes.
//!
//! Logging helpers are `macro_rules!` macros so each event keeps the calling facade's `module_path!()`
//! target. A shared function would move every entries and profile line to `t1scout_nightscout::v1::failure`.
//! `tracing`'s `target:` must be a constant, and `#[track_caller]` is ignored by `tracing`. Helpers that
//! do not log are plain functions.

use std::borrow::Cow;

/// Logs a storage failure at `error` with the variant name and, when there is one, the SQLite result code; never
/// values, ids or health data. Logs only: the caller answers with its own error (writes `Mongo Error` through
/// `storage_failure!`, GET reads their own body), so each failure is logged exactly once.
/// `$code: Option<Cow<'_, str>>`; `None` writes no `code` field.
macro_rules! log_storage_failure {
    ($message:expr, $variant:expr, $code:expr) => {{
        let code: ::std::option::Option<::std::borrow::Cow<'_, str>> = $code;
        ::tracing::error!(variant = $variant, code = code.as_deref(), "{}", $message);
    }};
}

/// `log_storage_failure!`, then 500 `Mongo Error` (`V1Error::Mongo`).
macro_rules! storage_failure {
    ($message:expr, $variant:expr) => {
        $crate::v1::failure::storage_failure!($message, $variant, None)
    };
    ($message:expr, $variant:expr, $code:expr) => {{
        $crate::v1::failure::log_storage_failure!($message, $variant, $code);
        $crate::v1::V1Error::Mongo
    }};
}

/// An `InvalidQuery` from the engine. Bind, depth, list and regex caps are the client's: `warn` `v1 query refused`
/// with `variant = "Query(Invalid)"` → 400 (`V1Error::Query(ParseError::Invalid)`). `Limit` and `DeleteRows` can only
/// come from the facade's own clamp, so they answer `$bug`, which is evaluated only in that case (writes pass
/// `storage_failure!(…)`; a GET passes its own read failure).
macro_rules! engine_refusal {
    ($invalid:expr, $bug:expr) => {
        match $invalid {
            ::t1scout_core::query::InvalidQuery::Limit
            | ::t1scout_core::query::InvalidQuery::DeleteRows => $bug,
            invalid => {
                ::tracing::warn!(variant = "Query(Invalid)", "v1 query refused");
                $crate::v1::V1Error::Query($crate::v1_query::ParseError::Invalid(invalid))
            }
        }
    };
}

pub(super) use {engine_refusal, log_storage_failure, storage_failure};

/// The SQLite result code behind a database error (`SQLITE_FULL` "13", `SQLITE_BUSY` "5", …), for the operator.
pub(super) fn sqlite_code(err: &sqlx::Error) -> Option<Cow<'_, str>> {
    err.as_database_error().and_then(|e| e.code())
}

#[cfg(test)]
#[path = "failure_tests.rs"]
mod tests;
