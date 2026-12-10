use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Extension, Query, State,
    },
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
};

use serde::Deserialize;
use std::sync::Arc;
use std::time::Duration;

use crate::api::status::authorized;
use crate::api::AppState;
use crate::events::AgentEvent;

/// Optional transport-supplied guard for long-lived event streams. The server
/// uses it to close sockets when a client credential is revoked, rotated away,
/// or expires. In-process desktop sessions have no guard and are unaffected.
#[derive(Clone)]
pub struct EventAuthGuard {
    active: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl EventAuthGuard {
    pub fn new(active: Arc<dyn Fn() -> bool + Send + Sync>) -> Self {
        Self { active }
    }

    pub fn is_active(&self) -> bool {
        (self.active)()
    }
}

#[derive(Deserialize, Default)]
pub struct TokenQuery {
    pub token: Option<String>,
}

/// WebSocket endpoint for live agent events. Requires auth via query param or header.
pub async fn events(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TokenQuery>,
    guard: Option<Extension<EventAuthGuard>>,
) -> impl IntoResponse {
    if !authorized(&state, &headers, q.token.as_deref()) {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    // Browsers require the server to echo one of the offered subprotocols.
    // The token itself is validated by the transport middleware; here we only
    // select the `nova-auth.*` value so the WebSocket handshake can complete.
    let mut ws = ws;
    if let Some(protocol) = auth_protocol(&headers) {
        ws = ws.protocols([protocol]);
    }

    let rx = state.events.subscribe();
    let guard = guard.map(|Extension(guard)| guard);
    ws.on_upgrade(move |socket| handle_socket(socket, rx, guard))
}

fn auth_protocol(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::SEC_WEBSOCKET_PROTOCOL)?
        .to_str()
        .ok()?
        .split(',')
        .map(str::trim)
        .find(|protocol| protocol.starts_with("nova-auth."))
        .map(str::to_string)
}

async fn handle_socket(
    mut socket: WebSocket,
    mut rx: tokio::sync::broadcast::Receiver<AgentEvent>,
    guard: Option<EventAuthGuard>,
) {
    // Send an initial event so clients can confirm the stream is live.
    let welcome = AgentEvent::new("connection.established", "WebSocket connected");
    if let Ok(text) = serde_json::to_string(&welcome) {
        let _ = socket.send(Message::Text(text.into())).await;
    }

    let mut auth_tick = tokio::time::interval(Duration::from_secs(2));
    auth_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // The first tick completes immediately; wait before checking credentials.
    auth_tick.tick().await;

    loop {
        tokio::select! {
            // Revalidate remote credentials so revocation, rotation, and expiry
            // also terminate already-open event streams.
            _ = auth_tick.tick(), if guard.is_some() => {
                if guard.as_ref().is_some_and(|guard| !guard.is_active()) {
                    break;
                }
            }
            // Forward broadcast events to client.
            res = rx.recv() => {
                match res {
                    Ok(evt) => {
                        if let Ok(text) = serde_json::to_string(&evt) {
                            if socket.send(Message::Text(text.into())).await.is_err() {
                                break;
                            }
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
            // Handle incoming client messages (ping/close).
            msg = socket.recv() => {
                match msg {
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(Message::Ping(p))) => {
                        let _ = socket.send(Message::Pong(p)).await;
                    }
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
        }
    }
    let _ = socket.close().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_only_nova_auth_subprotocol() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::SEC_WEBSOCKET_PROTOCOL,
            "chat, nova-auth.616263".parse().unwrap(),
        );
        assert_eq!(auth_protocol(&headers).as_deref(), Some("nova-auth.616263"));

        let mut headers = HeaderMap::new();
        headers.insert(header::SEC_WEBSOCKET_PROTOCOL, "chat".parse().unwrap());
        assert_eq!(auth_protocol(&headers), None);
    }

    #[test]
    fn event_auth_guard_reflects_current_credential_state() {
        let active = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let shared = active.clone();
        let guard = EventAuthGuard::new(Arc::new(move || {
            shared.load(std::sync::atomic::Ordering::Relaxed)
        }));
        assert!(guard.is_active());
        active.store(false, std::sync::atomic::Ordering::Relaxed);
        assert!(!guard.is_active());
    }
}
