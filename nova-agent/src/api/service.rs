use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::status::authorized;
use crate::api::tasks::ApiError;
use crate::api::AppState;

#[derive(Debug, Deserialize)]
pub struct TokenQuery {
    token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct TokenBody {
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

fn ok(value: impl serde::Serialize) -> Result<Json<Value>, ApiError> {
    serde_json::to_value(value).map(Json).map_err(|e| ApiError {
        status: StatusCode::INTERNAL_SERVER_ERROR,
        message: e.to_string(),
    })
}

fn service_error(message: String) -> ApiError {
    ApiError {
        status: StatusCode::BAD_REQUEST,
        message,
    }
}

pub async fn status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    ok(state.service.status())
}

pub async fn install(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<TokenBody>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    let status = state.service.install().map_err(service_error)?;
    ok(status)
}

pub async fn uninstall(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<TokenBody>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    let status = state.service.uninstall().map_err(service_error)?;
    ok(status)
}

pub async fn enable(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<TokenBody>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    let status = state.service.enable().map_err(service_error)?;
    ok(status)
}

pub async fn disable(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<TokenBody>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    let status = state.service.disable().map_err(service_error)?;
    ok(status)
}

pub async fn start(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<TokenBody>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    let status = state.service.start().map_err(service_error)?;
    ok(status)
}

pub async fn stop(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<TokenBody>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    state
        .shutdown
        .send(())
        .await
        .map_err(|error| service_error(format!("shutdown signal failed: {error}")))?;
    ok(json!({
        "accepted": true,
        "message": "Agent is shutting down gracefully"
    }))
}

pub async fn restart(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<TokenBody>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    // The handler only records the request. The owning runtime performs the
    // bounded restart after graceful shutdown and lock handoff complete.
    state.restart.request();
    state
        .shutdown
        .send(())
        .await
        .map_err(|error| service_error(format!("shutdown signal failed: {error}")))?;

    ok(json!({
        "accepted": true,
        "message": "Restart requested; final outcome will be reported after shutdown"
    }))
}
