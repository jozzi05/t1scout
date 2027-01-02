//! Engine.IO v4 / Socket.IO v5 on `/socket.io/`, authenticated on namespace CONNECT.

use std::time::Duration;

use axum::Router;
use axum::extract::FromRequestParts;
use socketioxide::ParserConfig;
use socketioxide::SocketIo;
use socketioxide::adapter::LocalAdapter;
use socketioxide::extract::SocketRef;
use socketioxide::handler::ConnectHandler;

use crate::AppState;
use crate::auth::{Identity, V1Caller};

/// Nightscout / Engine.IO `maxHttpBufferSize`. Also the WebSocket message and frame cap.
pub(crate) const MAX_PAYLOAD: usize = 1_000_000;

/// Build one engine, register namespaces, then route clones of that engine.
/// axum `{*rest}` does not match an empty segment, so `/socket.io`, `/socket.io/` and
/// `/socket.io/{*rest}` are all needed. The builder cannot fail.
pub(crate) fn attach<S>(
    router: Router<S>,
    state: &AppState,
    namespaces: impl FnOnce(&SocketIo, &AppState),
) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    // Byte cap is defence in depth: a polling POST and a WebSocket message are already capped at
    // [`MAX_PAYLOAD`], and [`ParserConfig::max_incoming_binaries`] is 1.
    let parser = ParserConfig::common()
        .max_incoming_binary_buf_size(MAX_PAYLOAD)
        .max_incoming_binaries(1)
        .packet_completion_timeout(Duration::from_secs(10));
    let (sio, io) = SocketIo::builder()
        .req_path("/socket.io")
        .ping_interval(Duration::from_secs(25))
        .ping_timeout(Duration::from_secs(20))
        .upgrade_timeout(Duration::from_secs(10))
        .connect_timeout(Duration::from_secs(45))
        .ack_timeout(Duration::from_secs(5))
        .max_payload(MAX_PAYLOAD as u64)
        .ws_max_message_size(MAX_PAYLOAD)
        .ws_max_frame_size(MAX_PAYLOAD)
        .max_buffer_size(128)
        .ws_read_buffer_size(4096)
        .with_parser(parser)
        .build_svc();
    namespaces(&io, state);
    router
        .route_service("/socket.io", sio.clone())
        .route_service("/socket.io/", sio.clone())
        .route_service("/socket.io/{*rest}", sio)
}

/// Register `path` with CONNECT authentication. The only registration path.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the /storage namespace (#177)")
)]
pub(crate) fn namespace<H, T>(io: &SocketIo, path: &'static str, state: AppState, handler: H)
where
    H: ConnectHandler<LocalAdapter, T>,
    T: Send + Sync + 'static,
{
    io.ns(
        path,
        handler.with(move |socket: SocketRef| {
            let state = state.clone();
            async move { authenticate(socket, state).await }
        }),
    );
}

/// Production namespaces. Empty until `/storage` and `/alarm` land.
pub(crate) fn register_namespaces(_io: &SocketIo, _state: &AppState) {}

/// CONNECT ignores the handshake `auth` payload and runs the same v1 credential sources as HTTP.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "first used by the /storage namespace (#177)")
)]
async fn authenticate(socket: SocketRef, state: AppState) -> Result<(), &'static str> {
    let mut parts = socket.req_parts().clone();
    match V1Caller::from_request_parts(&mut parts, &state).await {
        Ok(V1Caller(caller, _)) if caller.identity == Identity::Unresolved => Err("Unauthorized"),
        Ok(V1Caller(caller, _)) => {
            socket.extensions.insert(caller);
            Ok(())
        }
        Err(_) => Err("Internal Server Error"),
    }
}

#[cfg(test)]
mod tests;
