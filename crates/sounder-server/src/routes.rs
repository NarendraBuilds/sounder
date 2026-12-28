//! HTTP routes: `GET /ws` (WebSocket upgrade) and `GET /health`.

use std::sync::Arc;

use axum::Router;
use axum::extract::State;
use axum::extract::ws::WebSocketUpgrade;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use sounder_model::DECK_PROTOCOL_VERSION;

use crate::session;
use crate::shared::Shared;

/// Largest accepted client frame / message (PROTOCOL.md §5).
pub(crate) const MAX_FRAME_BYTES: usize = 1024 * 1024;

/// Build the router.
pub(crate) fn router(shared: Arc<Shared>) -> Router {
    Router::new().route("/ws", get(ws)).route("/health", get(health)).with_state(shared)
}

async fn ws(State(shared): State<Arc<Shared>>, upgrade: WebSocketUpgrade) -> Response {
    upgrade
        .max_message_size(MAX_FRAME_BYTES)
        .max_frame_size(MAX_FRAME_BYTES)
        .on_upgrade(move |socket| session::run(socket, shared))
}

async fn health(State(shared): State<Arc<Shared>>) -> Response {
    axum::Json(serde_json::json!({
        "ok": true,
        "proto": DECK_PROTOCOL_VERSION,
        "serverId": shared.config.server_id,
        "name": shared.config.server_name,
    }))
    .into_response()
}
