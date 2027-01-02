//! v1 credential checks: `GET /api/v1/verifyauth` (auth-v1-010…012) and `GET /api/v1/experiments/test`
//! (auth-v1-020, ADR 0005 §6). Both only report on the caller `V1Caller` resolved and write nothing. A bad
//! credential is counted by the extractor as a failed authentication, also on `verifyauth`'s 200.

use axum::Json;
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use t1scout_nightscout::v1::verifyauth::{CredentialOutcome, verifyauth_body};
use t1scout_nightscout::v1::{JSON_CONTENT_TYPE, V1Payload};

use super::{AuthRejection, Identity, V1Caller};

#[derive(Serialize)]
struct ExperimentsOk {
    status: &'static str,
}

/// Always 200 once the caller resolved; a storage failure while resolving is the extractor's 500.
pub(crate) async fn verifyauth(V1Caller(caller, _failure_counted): V1Caller) -> V1Payload {
    let outcome = match caller.identity {
        Identity::Anonymous => CredentialOutcome::Anonymous,
        Identity::Unresolved => CredentialOutcome::Unresolved,
        Identity::ApiSecret => CredentialOutcome::ApiSecret,
        Identity::Token(_) => CredentialOutcome::Token,
    };
    V1Payload::json(verifyauth_body(caller.permissions, outcome))
}

/// `{"status":"ok"}` for any resolved credential, also a token without roles. Nightscout requires
/// `authorization:debug:test`, which only `*` grants (ADR 0005 §6).
pub(crate) async fn experiments_test(caller: V1Caller) -> Result<Response, AuthRejection> {
    caller.require_authenticated()?;
    Ok((
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static(JSON_CONTENT_TYPE),
        )],
        Json(ExperimentsOk { status: "ok" }),
    )
        .into_response())
}

#[cfg(test)]
mod tests;
