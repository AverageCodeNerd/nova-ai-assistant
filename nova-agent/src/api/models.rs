use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;

use crate::api::status::authorized;
use crate::api::AppState;

#[derive(Deserialize, Default)]
pub struct TokenQuery {
    pub token: Option<String>,
}

#[derive(Deserialize, Default)]
pub struct StatusQuery {
    pub token: Option<String>,
}

pub async fn models_status(
    State(state): State<AppState>,
    Query(q): Query<StatusQuery>,
    headers: axum::http::HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    if !authorized(&state, &headers, q.token.as_deref()) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let status = state.models.status().await;
    Ok(Json(serde_json::to_value(status).unwrap()))
}

pub async fn list_models(
    State(state): State<AppState>,
    Query(q): Query<TokenQuery>,
    headers: axum::http::HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    if !authorized(&state, &headers, q.token.as_deref()) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    match state.models.list_models().await {
        Ok(models) => Ok(Json(serde_json::to_value(models).unwrap())),
        Err(_) => Err(StatusCode::BAD_GATEWAY),
    }
}

pub async fn get_model(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Query(q): Query<TokenQuery>,
    headers: axum::http::HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    if !authorized(&state, &headers, q.token.as_deref()) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    // Validate name.
    if name.trim().is_empty() || name.contains("..") {
        return Err(StatusCode::BAD_REQUEST);
    }
    match state.models.show_model(&name).await {
        Ok(m) => Ok(Json(serde_json::to_value(m).unwrap())),
        Err(nova_models::ProviderError::ModelNotFound(_)) => Err(StatusCode::NOT_FOUND),
        Err(_) => Err(StatusCode::BAD_GATEWAY),
    }
}
