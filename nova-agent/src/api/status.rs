use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde::Serialize;

use crate::api::AppState;
use crate::state::AgentState;

#[derive(Serialize)]
pub struct StatusResponse {
    pub state: AgentState,
    pub uptime_seconds: u64,
    pub version: &'static str,
}

#[derive(Deserialize, Default)]
pub struct TokenQuery {
    pub token: Option<String>,
}

/// Authenticated status endpoint.
pub async fn status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TokenQuery>,
) -> Result<Json<StatusResponse>, StatusCode> {
    if !authorized(&state, &headers, q.token.as_deref()) {
        return Err(StatusCode::UNAUTHORIZED);
    }

    Ok(Json(StatusResponse {
        state: state.runtime.state(),
        uptime_seconds: state.runtime.uptime_seconds(),
        version: state.version,
    }))
}

pub fn authorized(state: &AppState, headers: &HeaderMap, query_token: Option<&str>) -> bool {
    // In-process desktop dispatch uses a process-local secret injected by the
    // Tauri command. Network transports never know this value.
    if let Some(value) = headers.get("x-nova-internal") {
        if let Ok(secret) = value.to_str() {
            if constant_eq(secret, &state.internal_secret) {
                return true;
            }
        }
    }
    // Legacy compatibility: Authorization: Bearer <token> or ?token=<token>.
    // The Phase 7 server runtime restricts these to loopback and ultimately
    // replaces them with per-client credentials.
    if let Some(h) = headers.get("authorization") {
        if let Ok(s) = h.to_str() {
            if let Some(tok) = s.strip_prefix("Bearer ") {
                if constant_eq(tok, &state.token) {
                    return true;
                }
            }
        }
    }
    if let Some(t) = query_token {
        if constant_eq(t, &state.token) {
            return true;
        }
    }
    // Browsers cannot set an Authorization header on a WebSocket handshake.
    // Credentials are carried in a subprotocol as `nova-auth.<hex-token>` so
    // they never appear in the URL or server access logs.
    if let Some(value) = headers.get("sec-websocket-protocol") {
        if let Ok(protocols) = value.to_str() {
            for protocol in protocols.split(',') {
                if let Some(encoded) = protocol.trim().strip_prefix("nova-auth.") {
                    if let Ok(bytes) = hex::decode(encoded) {
                        if let Ok(token) = String::from_utf8(bytes) {
                            if constant_eq(&token, &state.token) {
                                return true;
                            }
                        }
                    }
                }
            }
        }
    }
    false
}

fn constant_eq(left: &str, right: &str) -> bool {
    subtle::ConstantTimeEq::ct_eq(left.as_bytes(), right.as_bytes()).into()
}
