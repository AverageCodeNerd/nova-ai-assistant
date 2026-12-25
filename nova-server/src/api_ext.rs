use crate::client_store::{ClientRecord, ClientStore, CreatedClient};
use crate::permissions::{has_permission, ClientPermissions};
use axum::{
    extract::{Extension, Path, Request, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use nova_agent::{engine::EngineHandle, state::AgentState};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone)]
pub struct ServerState {
    pub engine: Arc<EngineHandle>,
    pub clients: Arc<ClientStore>,
    pub started_at: Instant,
}

#[derive(Deserialize)]
pub struct CreateClientRequest {
    pub name: String,
    pub permissions: Vec<String>,
    #[serde(default)]
    pub ttl_seconds: Option<i64>,
}

/// Client management is an administrative capability: a credential may never
/// grant another credential more access than it already holds itself.
fn ensure_grantable(
    requested: &ClientPermissions,
    caller: &ClientPermissions,
) -> Result<(), String> {
    for name in requested.names() {
        if !has_permission(caller, name) {
            return Err(format!(
                "cannot grant permission '{name}' that the caller does not hold"
            ));
        }
    }
    Ok(())
}

pub async fn runtime_health(State(state): State<ServerState>) -> Json<Value> {
    let runtime = state.engine.runtime();
    Json(json!({
        "status": "ok",
        "state": runtime.state(),
        "uptime_seconds": runtime.uptime_seconds(),
        "server_uptime_seconds": state.started_at.elapsed().as_secs(),
        "version": state.engine.state().version,
    }))
}

pub async fn runtime_ready(State(state): State<ServerState>) -> impl IntoResponse {
    let state_value = state.engine.runtime().state();
    let ready = matches!(
        state_value,
        AgentState::Idle | AgentState::Busy | AgentState::Paused
    );
    if ready {
        (StatusCode::OK, Json(json!({ "ready": true })))
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "ready": false, "state": state_value })),
        )
    }
}

pub async fn runtime_dashboard(State(state): State<ServerState>, request: Request) -> Json<Value> {
    let granted = request.extensions().get::<ClientPermissions>().cloned();
    let can = |name: &str| -> bool {
        granted
            .as_ref()
            .map(|permissions| match name {
                "status" => permissions.status,
                "models" => permissions.models,
                "tasks" => permissions.tasks,
                "chat" => permissions.chat,
                "memory_read" => permissions.memory_read,
                "config" => permissions.config,
                _ => false,
            })
            .unwrap_or(false)
    };

    let mut result = json!({
        "connection": {
            "mode": "server",
            "state": state.engine.runtime().state(),
            "uptime_seconds": state.engine.runtime().uptime_seconds(),
            "version": state.engine.state().version,
        },
        "health": {
            "ready": matches!(state.engine.runtime().state(), AgentState::Idle | AgentState::Busy | AgentState::Paused)
        }
    });

    if can("tasks") {
        let tasks = state
            .engine
            .state()
            .tasks
            .list_tasks(None)
            .unwrap_or_default();
        let pending = state
            .engine
            .state()
            .tasks
            .pending_approvals()
            .unwrap_or_default();
        result["tasks"] = json!({
            "total": tasks.len(),
            "active": tasks.iter().filter(|task| matches!(task.status.as_str(), "running" | "queued" | "awaiting_approval")).count(),
            "pending_approvals": pending.len(),
        });
    }
    if can("models") {
        let provider = state.engine.state().models.registry.status().await;
        result["models"] =
            serde_json::to_value(provider).unwrap_or_else(|_| json!({ "available": false }));
    }
    if can("memory_read") {
        result["memory"] = json!({
            "auto_memory_baseline": state.engine.state().memory_auto_memory_baseline
        });
    }
    if can("status") {
        let intelligence = state.engine.state().intelligence.status().await.ok();
        result["intelligence"] = serde_json::to_value(intelligence).unwrap_or_else(|_| Value::Null);
        let notifications = state
            .engine
            .state()
            .notifications
            .list(20)
            .unwrap_or_default();
        result["notifications"] = json!({ "recent": notifications.len() });
    }
    if can("config") {
        result["config"] = json!({
            "server_config_available": true,
            "note": "Use /v1/developers/manifest for endpoint and permission metadata."
        });
    }
    Json(result)
}

pub async fn list_clients(
    State(state): State<ServerState>,
) -> Result<Json<Vec<ClientRecord>>, StatusCode> {
    state
        .clients
        .list()
        .map(Json)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

#[axum::debug_handler]
pub async fn create_client(
    State(state): State<ServerState>,
    Extension(caller): Extension<ClientPermissions>,
    Json(payload): Json<CreateClientRequest>,
) -> Result<Json<CreatedClient>, (StatusCode, String)> {
    if let Some(ttl) = payload.ttl_seconds {
        if ttl <= 0 {
            return Err((
                StatusCode::BAD_REQUEST,
                "ttl_seconds must be positive".to_string(),
            ));
        }
    }
    let permissions = ClientPermissions::from_names(&payload.permissions)
        .map_err(|error| (StatusCode::BAD_REQUEST, error))?;
    ensure_grantable(&permissions, &caller).map_err(|error| (StatusCode::FORBIDDEN, error))?;
    state
        .clients
        .create(&payload.name, &permissions, payload.ttl_seconds)
        .map(Json)
        .map_err(|error| (StatusCode::BAD_REQUEST, error))
}

pub async fn rotate_client(
    State(state): State<ServerState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    state
        .clients
        .rotate(&id)
        .map(|token| Json(json!({ "id": id, "token": token })))
        .map_err(|error| (StatusCode::BAD_REQUEST, error))
}

pub async fn update_client_permissions(
    State(state): State<ServerState>,
    Extension(caller): Extension<ClientPermissions>,
    Path(id): Path<String>,
    Json(permissions): Json<ClientPermissions>,
) -> Result<StatusCode, (StatusCode, String)> {
    ensure_grantable(&permissions, &caller).map_err(|error| (StatusCode::FORBIDDEN, error))?;
    state
        .clients
        .set_permissions(&id, &permissions)
        .map(|_| StatusCode::NO_CONTENT)
        .map_err(|error| (StatusCode::BAD_REQUEST, error))
}

pub async fn revoke_client(
    State(state): State<ServerState>,
    Path(id): Path<String>,
) -> Result<StatusCode, (StatusCode, String)> {
    state
        .clients
        .revoke(&id)
        .map(|_| StatusCode::NO_CONTENT)
        .map_err(|error| (StatusCode::BAD_REQUEST, error))
}

pub async fn delete_client(
    State(state): State<ServerState>,
    Path(id): Path<String>,
) -> Result<StatusCode, (StatusCode, String)> {
    state
        .clients
        .delete(&id)
        .map(|_| StatusCode::NO_CONTENT)
        .map_err(|error| (StatusCode::BAD_REQUEST, error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_management_cannot_grant_beyond_caller() {
        let caller = ClientPermissions {
            status: true,
            clients: true,
            ..ClientPermissions::default()
        };
        let same = ClientPermissions {
            status: true,
            clients: true,
            ..ClientPermissions::default()
        };
        assert!(ensure_grantable(&same, &caller).is_ok());

        let escalated = ClientPermissions {
            status: true,
            clients: true,
            chat: true,
            ..ClientPermissions::default()
        };
        assert!(ensure_grantable(&escalated, &caller)
            .unwrap_err()
            .contains("chat"));
    }
}

pub async fn developer_manifest(State(state): State<ServerState>) -> Json<Value> {
    Json(json!({
        "api_version": "v1",
        "engine_version": state.engine.state().version,
        "authentication": {
            "http": "Bearer token in Authorization header only",
            "websocket": "subprotocol nova-auth.<hex-token>",
            "forbidden": ["query-string tokens", "body token fields"]
        },
        "client_permissions": ClientPermissions::ALL_NAMES,
        "endpoint_groups": [
            { "prefix": "/health", "permission": null, "description": "public liveness" },
            { "prefix": "/v1/runtime/health", "permission": null, "description": "public liveness" },
            { "prefix": "/v1/runtime/ready", "permission": null, "description": "public readiness" },
            { "prefix": "/v1/status", "permission": "status", "description": "engine lifecycle status" },
            { "prefix": "/v1/events", "permission": "status", "description": "live agent event stream" },
            { "prefix": "/v1/models", "permission": "models", "description": "model discovery (local by default; ?scope=all adds consented cloud models)" },
            { "prefix": "/v1/model-guide", "permission": "config", "description": "host hardware, recommended local models, and model downloads" },
            { "prefix": "/v1/chat", "permission": "chat", "description": "streaming chat (local, or a consented cloud model)" },
            { "prefix": "/v1/chat/files", "permission": "execute", "description": "chat that can read and change files in the shared folders" },
            { "prefix": "/v1/chat/approve", "permission": "approvals", "description": "answer a file-change approval from chat" },
            { "prefix": "/v1/providers", "permission": "providers", "description": "optional cloud provider settings; API keys are write-only" },
            { "prefix": "/v1/memory", "permission": "memory_read/memory_write", "description": "memory, pending approvals, backup and restore" },
            { "prefix": "/v1/tasks", "permission": "tasks/execute/approvals", "description": "planned autonomous tasks" },
            { "prefix": "/v1/intelligence", "permission": "status/config", "description": "decisions, routing, verification, delegation" },
            { "prefix": "/v1/automation", "permission": "config", "description": "automation mode and capabilities" },
            { "prefix": "/v1/scheduler", "permission": "config", "description": "schedules and runs" },
            { "prefix": "/v1/events/monitors", "permission": "config", "description": "file and Git monitors" },
            { "prefix": "/v1/notifications", "permission": "status", "description": "local notification center" },
            { "prefix": "/v1/privacy", "permission": "config", "description": "consent management" },
            { "prefix": "/v1/improvement", "permission": "config", "description": "bounded local improvement proposals" },
            { "prefix": "/v1/clients", "permission": "clients", "description": "client credential management" },
            { "prefix": "/v1/service", "permission": "engine_control", "description": "disabled unless explicitly enabled in server config" },
            { "prefix": "/v1/runtime/dashboard", "permission": "dashboard", "description": "permission-filtered aggregate view" }
        ],
        "event_kinds": [
            "agent.started", "agent.stopping", "task.*", "intelligence.*", "decision.*",
            "delegation.*", "monitor.*", "scheduler.*", "automation.*", "privacy.*",
            "improvement.*", "notification.*"
        ],
        "notes": [
            "Inference is local by default. Cloud providers are opt-in (privacy consent plus a configured provider plus an explicitly chosen model) and are never used as a fallback.",
            "Client permissions never widen task permissions, trusted directories, approvals, privacy consent, or delegation limits; client management cannot grant beyond the caller's own permissions.",
            "See docs/api.md for typed request and response shapes."
        ]
    }))
}
