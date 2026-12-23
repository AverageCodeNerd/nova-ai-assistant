//! Saved chats: list, open, save, search and delete, plus the on/off setting.

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::status::authorized;
use crate::api::tasks::ApiError;
use crate::api::AppState;
use crate::conversations::{ConversationContent, ConversationError};

/// Request size limit for saving one chat. Long chats pass axum's 2 MB default.
pub const MAX_SAVE_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Deserialize)]
pub struct SearchRequest {
    query: String,
}

#[derive(Debug, Deserialize)]
pub struct SettingsRequest {
    saving: bool,
}

fn require_auth(state: &AppState, headers: &HeaderMap) -> Result<(), ApiError> {
    if authorized(state, headers, None) {
        Ok(())
    } else {
        Err(ApiError {
            status: StatusCode::UNAUTHORIZED,
            message: "unauthorized".to_string(),
        })
    }
}

fn map_error(error: ConversationError) -> ApiError {
    let status = match error {
        ConversationError::Invalid(_) => StatusCode::BAD_REQUEST,
        ConversationError::SavingOff => StatusCode::CONFLICT,
        ConversationError::NotFound => StatusCode::NOT_FOUND,
        ConversationError::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    ApiError {
        status,
        message: error.to_string(),
    }
}

pub async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers)?;
    let saving = state.conversations.saving().map_err(map_error)?;
    let conversations = state.conversations.list().map_err(map_error)?;
    Ok(Json(
        json!({ "saving": saving, "conversations": conversations }),
    ))
}

pub async fn search(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<SearchRequest>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers)?;
    let ids = state
        .conversations
        .search(&request.query)
        .map_err(map_error)?;
    Ok(Json(json!({ "ids": ids })))
}

pub async fn update_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<SettingsRequest>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers)?;
    state
        .conversations
        .set_saving(request.saving)
        .map_err(map_error)?;
    Ok(Json(json!({ "saving": request.saving })))
}

pub async fn get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<ConversationContent>, ApiError> {
    require_auth(&state, &headers)?;
    state.conversations.get(&id).map(Json).map_err(map_error)
}

pub async fn save(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(content): Json<ConversationContent>,
) -> Result<StatusCode, ApiError> {
    require_auth(&state, &headers)?;
    state.conversations.save(&id, &content).map_err(map_error)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    require_auth(&state, &headers)?;
    state.conversations.delete(&id).map_err(map_error)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete_all(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers)?;
    let deleted = state.conversations.delete_all().map_err(map_error)?;
    Ok(Json(json!({ "deleted": deleted })))
}
