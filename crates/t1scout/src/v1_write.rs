//! Shared start of every v1 body write (entries, profile, treatments POST and PUT): the caller check first, then the
//! body, then the audit context. An unauthorised caller's body is never buffered, and a missing credential answers
//! 401 before a 413 or a 400.

use axum::Extension;
use axum::body::Bytes;
use axum::extract::{FromRequest, Request};
use axum::response::{IntoResponse, Response};
use t1scout_core::audit::AuditContext;
use t1scout_core::auth::Permission;
use t1scout_nightscout::v1::V1Body;

use crate::AppState;
use crate::auth::{V1Caller, audit_context_from_caller};
use crate::client_ip::ResolvedClientIp;

/// The v1 write check (`permission` and the collection's read permission), then the buffered body and the audit
/// context.
pub(crate) async fn checked_body(
    caller: V1Caller,
    state: &AppState,
    ip: Option<Extension<ResolvedClientIp>>,
    req: Request,
    permission: Permission,
) -> Result<(AuditContext, Bytes), Response> {
    if let Err(denied) = caller.require_v1_write(permission) {
        return Err(denied.into_response());
    }
    let V1Body(body) = V1Body::from_request(req, state)
        .await
        .map_err(IntoResponse::into_response)?;
    Ok((
        audit_context_from_caller(caller.0, ip.map(|Extension(ip)| ip)),
        body,
    ))
}
