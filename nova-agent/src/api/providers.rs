//! `/v1/providers`: optional cloud model providers (Claude, ChatGPT,
//! OpenRouter, OpenAI-compatible services). See docs/design/cloud-providers.md.
//!
//! API keys are write-only here: requests may set one, responses only say
//! whether one is stored and show its last characters.

use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use nova_privacy::{CLOUD_MEMORY_CONTEXT, CLOUD_MODELS};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

use crate::api::status::authorized;
use crate::api::tasks::ApiError;
use crate::api::AppState;
use crate::events::AgentEvent;
use crate::providers::{ProviderStore, ProviderStoreError, ProviderUpdate, ProviderView};

#[derive(Debug, Deserialize, Default)]
pub struct TokenQuery {
    token: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct UpdateRequest {
    #[serde(flatten)]
    update: ProviderUpdate,
    token: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct TokenBody {
    token: Option<String>,
}

#[derive(Debug, Serialize)]
struct ProviderEntry {
    #[serde(flatten)]
    view: ProviderView,
    /// Enabled and currently usable for chats.
    active: bool,
    /// Last problem building or reaching this provider.
    error: Option<String>,
}

fn error(status: StatusCode, message: impl Into<String>) -> ApiError {
    ApiError {
        status,
        message: message.into(),
    }
}

fn require_auth(
    state: &AppState,
    headers: &HeaderMap,
    token: Option<&str>,
) -> Result<(), ApiError> {
    if authorized(state, headers, token) {
        Ok(())
    } else {
        Err(error(StatusCode::UNAUTHORIZED, "unauthorized"))
    }
}

fn store(state: &AppState) -> Result<Arc<ProviderStore>, ApiError> {
    state.models.providers.clone().ok_or_else(|| {
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "cloud provider storage is not configured",
        )
    })
}

fn map_store_error(e: ProviderStoreError) -> ApiError {
    match e {
        ProviderStoreError::Invalid(m) => error(StatusCode::BAD_REQUEST, m),
        ProviderStoreError::NotFound(_) => error(StatusCode::NOT_FOUND, e.to_string()),
        ProviderStoreError::Storage(_) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

fn consent(state: &AppState, category: &str) -> Result<bool, ApiError> {
    state
        .privacy
        .can(category)
        .map_err(|e| error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

fn entry(state: &AppState, view: ProviderView) -> ProviderEntry {
    let active = state.models.registry.cloud_provider(&view.id).is_some();
    let error = state.models.provider_error(&view.id);
    ProviderEntry {
        view,
        active,
        error,
    }
}

fn emit(state: &AppState, id: &str, action: &str) {
    let message = serde_json::json!({ "provider": id, "action": action }).to_string();
    let _ = state
        .events
        .send(AgentEvent::new("providers.updated", message));
}

fn to_json<T: Serialize>(value: T) -> Result<Json<Value>, ApiError> {
    serde_json::to_value(value)
        .map(Json)
        .map_err(|e| error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

/// `GET /v1/providers`
pub async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref())?;
    let store = store(&state)?;
    let providers: Vec<ProviderEntry> = store
        .list()
        .into_iter()
        .map(|view| entry(&state, view))
        .collect();
    to_json(serde_json::json!({
        "cloud_models_allowed": consent(&state, CLOUD_MODELS)?,
        "cloud_memory_allowed": consent(&state, CLOUD_MEMORY_CONTEXT)?,
        "providers": providers,
    }))
}

/// `PUT /v1/providers/:id`: create a custom service or change a provider.
pub async fn update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<UpdateRequest>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, req.token.as_deref())?;
    let store = store(&state)?;
    let view = store.update(&id, req.update).map_err(map_store_error)?;
    state.models.reload_cloud_providers();
    emit(&state, &id, "updated");
    to_json(entry(&state, view))
}

/// `DELETE /v1/providers/:id/key`
pub async fn forget_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<TokenBody>>,
) -> Result<Json<Value>, ApiError> {
    let token = body.as_ref().and_then(|b| b.token.as_deref());
    require_auth(&state, &headers, token)?;
    let store = store(&state)?;
    let view = store.forget_key(&id).map_err(map_store_error)?;
    state.models.reload_cloud_providers();
    emit(&state, &id, "key_removed");
    to_json(entry(&state, view))
}

/// `DELETE /v1/providers/:id`: remove a custom service.
pub async fn remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<TokenBody>>,
) -> Result<StatusCode, ApiError> {
    let token = body.as_ref().and_then(|b| b.token.as_deref());
    require_auth(&state, &headers, token)?;
    let store = store(&state)?;
    store.remove(&id).map_err(map_store_error)?;
    state.models.reload_cloud_providers();
    emit(&state, &id, "removed");
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /v1/providers/:id/test`: check the stored key and ask the provider
/// for its model list. This contacts the provider, so it needs cloud consent.
pub async fn test(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<TokenBody>>,
) -> Result<Json<Value>, ApiError> {
    let token = body.as_ref().and_then(|b| b.token.as_deref());
    require_auth(&state, &headers, token)?;
    if !consent(&state, CLOUD_MODELS)? {
        return Err(error(
            StatusCode::FORBIDDEN,
            "turn on \"Cloud AI providers\" in Privacy before contacting a provider",
        ));
    }
    let provider = store(&state)?.build(&id).map_err(map_store_error)?;
    let result = match provider.check_key().await {
        Ok(()) => provider.list_models().await,
        Err(e) => Err(e),
    };
    match result {
        Ok(models) => to_json(serde_json::json!({
            "ok": true,
            "model_count": models.len(),
            "error": null,
        })),
        Err(e) => to_json(serde_json::json!({
            "ok": false,
            "model_count": 0,
            "error": e.to_string(),
        })),
    }
}
