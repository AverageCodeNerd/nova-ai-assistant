use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use nova_notifications::{NotificationError, NotificationSeverity};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::status::authorized;
use crate::api::tasks::ApiError;
use crate::api::AppState;

#[derive(Debug, Deserialize, Default)]
pub struct TokenQuery {
    token: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct ListQuery {
    token: Option<String>,
    limit: Option<i64>,
}

#[derive(Debug, Deserialize, Default)]
pub struct TokenBody {
    token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateRequest {
    title: String,
    message: String,
    #[serde(default)]
    severity: Option<String>,
    token: Option<String>,
}

fn require_auth(
    state: &AppState,
    headers: &HeaderMap,
    query_token: Option<&str>,
    body_token: Option<&str>,
) -> Result<(), ApiError> {
    if authorized(state, headers, query_token.or(body_token)) {
        Ok(())
    } else {
        Err(ApiError {
            status: StatusCode::UNAUTHORIZED,
            message: "unauthorized".to_string(),
        })
    }
}

fn map_error(error: NotificationError) -> ApiError {
    let status = match error {
        NotificationError::NotFound(_) => StatusCode::NOT_FOUND,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    ApiError {
        status,
        message: error.to_string(),
    }
}

fn to_json<T: serde::Serialize>(value: T) -> Result<Json<Value>, ApiError> {
    serde_json::to_value(value)
        .map(Json)
        .map_err(|e| ApiError {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: e.to_string(),
        })
}

pub async fn status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    to_json(state.notifications.status().map_err(map_error)?)
}

pub async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    to_json(
        state
            .notifications
            .list(query.limit.unwrap_or(100))
            .map_err(map_error)?,
    )
}

pub async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<CreateRequest>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    let severity = match req.severity.as_deref().unwrap_or("info") {
        "success" => NotificationSeverity::Success,
        "warning" => NotificationSeverity::Warning,
        "error" => NotificationSeverity::Error,
        _ => NotificationSeverity::Info,
    };
    to_json(
        state
            .notifications
            .record(req.title, req.message, severity, "user_test")
            .map_err(map_error)?,
    )
}

pub async fn mark_read(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<TokenBody>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    state.notifications.mark_read(&id).map_err(map_error)?;
    to_json(json!({ "updated": true, "id": id }))
}

pub async fn mark_all_read(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<TokenBody>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    to_json(json!({ "updated": state.notifications.mark_all_read().map_err(map_error)? }))
}

pub async fn dismiss(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<TokenBody>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    let dismissed = state.notifications.dismiss(&id).map_err(map_error)?;
    to_json(json!({ "dismissed": dismissed, "id": id }))
}

pub async fn clear(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<TokenBody>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    to_json(json!({ "cleared": state.notifications.clear().map_err(map_error)? }))
}
