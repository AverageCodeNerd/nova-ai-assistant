use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use nova_events::{CreateRuleRequest, EventError, EventTrigger, UpdateRuleRequest};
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
pub struct TokenBody {
    token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateRequest {
    #[serde(flatten)]
    rule: CreateRuleRequest,
    token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateRequest {
    #[serde(flatten)]
    rule: UpdateRuleRequest,
    token: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct TriggersQuery {
    token: Option<String>,
    rule_id: Option<String>,
    limit: Option<i64>,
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

fn map_error(error: EventError) -> ApiError {
    let status = match error {
        EventError::Invalid(_) => StatusCode::BAD_REQUEST,
        EventError::NotFound(_) => StatusCode::NOT_FOUND,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    ApiError {
        status,
        message: error.to_string(),
    }
}

fn to_json<T: serde::Serialize>(value: T) -> Result<Json<Value>, ApiError> {
    serde_json::to_value(value).map(Json).map_err(|e| ApiError {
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
    to_json(state.monitors.status().map_err(map_error)?)
}

pub async fn list_rules(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    to_json(state.monitors.list_rules().map_err(map_error)?)
}

pub async fn create_rule(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<CreateRequest>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    to_json(state.monitors.create_rule(req.rule).map_err(map_error)?)
}

pub async fn get_rule(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<TokenQuery>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    to_json(state.monitors.get_rule(&id).map_err(map_error)?)
}

pub async fn update_rule(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<UpdateRequest>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    to_json(
        state
            .monitors
            .update_rule(&id, req.rule)
            .map_err(map_error)?,
    )
}

pub async fn delete_rule(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<TokenQuery>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    let deleted = state.monitors.delete_rule(&id).map_err(map_error)?;
    if !deleted {
        return Err(map_error(EventError::NotFound(id)));
    }
    to_json(json!({ "deleted": true, "id": id }))
}

pub async fn enable_rule(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<TokenBody>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    to_json(state.monitors.set_enabled(&id, true).map_err(map_error)?)
}

pub async fn disable_rule(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<TokenBody>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    to_json(state.monitors.set_enabled(&id, false).map_err(map_error)?)
}

/// Explicit on-demand scan. It still obeys the automation gate.
pub async fn scan(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<TokenBody>,
) -> Result<Json<Vec<EventTrigger>>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    state.monitors.tick().await.map(Json).map_err(map_error)
}

pub async fn list_triggers(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TriggersQuery>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    let triggers = state
        .monitors
        .list_triggers(query.rule_id.as_deref(), query.limit.unwrap_or(100))
        .map_err(map_error)?;
    to_json(triggers)
}
