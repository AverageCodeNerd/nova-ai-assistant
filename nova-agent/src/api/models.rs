use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use nova_models::{ListedModel, ModelLocation};
use nova_privacy::CLOUD_MODELS;
use serde::Deserialize;

use crate::api::status::authorized;
use crate::api::AppState;

#[derive(Deserialize, Default)]
pub struct TokenQuery {
    pub token: Option<String>,
}

#[derive(Deserialize, Default)]
pub struct ListQuery {
    pub token: Option<String>,
    /// `all` adds the models of active cloud providers (when cloud consent is
    /// on). Anything else lists local models only, exactly as before.
    pub scope: Option<String>,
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
    Query(q): Query<ListQuery>,
    headers: axum::http::HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    if !authorized(&state, &headers, q.token.as_deref()) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    if q.scope.as_deref() != Some("all") {
        return match state.models.list_models().await {
            Ok(models) => Ok(Json(serde_json::to_value(models).unwrap())),
            Err(_) => Err(StatusCode::BAD_GATEWAY),
        };
    }

    // Local models are tagged; an unreachable Ollama must not hide cloud
    // models (and the other way round), so each side fails independently.
    let mut listed: Vec<ListedModel> = match state.models.list_models().await {
        Ok(models) => models
            .into_iter()
            .map(|info| ListedModel {
                info,
                provider: state.models.registry.provider().provider_name().to_string(),
                location: ModelLocation::Local,
            })
            .collect(),
        Err(e) => {
            tracing::debug!("local model listing failed: {e}");
            Vec::new()
        }
    };
    let cloud_allowed = state
        .privacy
        .can(CLOUD_MODELS)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if cloud_allowed {
        let (cloud, errors) = state.models.registry.list_cloud_models().await;
        state.models.record_provider_errors(errors);
        listed.extend(cloud);
    }
    Ok(Json(serde_json::to_value(listed).unwrap()))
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
