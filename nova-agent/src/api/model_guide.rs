//! The Models page: this computer, the model list, and downloads.

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::status::authorized;
use crate::api::tasks::ApiError;
use crate::api::AppState;
use crate::model_guide::{catalog, hardware, is_older, DownloadError};

#[derive(Debug, Deserialize)]
pub struct ModelRequest {
    model: String,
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

pub async fn guide(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers)?;
    let provider = state.models.registry.provider();
    let (hardware, version, installed) = tokio::join!(
        state.model_hardware.get_or_init(hardware::detect),
        provider.version(),
        provider.list_models(),
    );
    let available = installed.is_ok();
    let installed: Vec<String> = installed
        .unwrap_or_default()
        .into_iter()
        .map(|m| m.name)
        .collect();
    let models: Vec<Value> = catalog()
        .iter()
        .map(|model| {
            let needs_update = match (&version, &model.requires) {
                (Some(version), Some(required)) => is_older(version, required),
                _ => false,
            };
            let mut value = json!(model);
            value["installed_as"] = json!(model.installed_as(&installed));
            value["needs_ollama_update"] = json!(needs_update);
            value
        })
        .collect();
    Ok(Json(json!({
        "hardware": hardware,
        "disk_free_bytes": hardware::model_disk_free(),
        "ollama": { "available": available, "version": version },
        "models": models,
        "downloads": state.model_downloads.list(),
    })))
}

pub async fn downloads(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers)?;
    Ok(Json(json!({ "downloads": state.model_downloads.list() })))
}

pub async fn start_download(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<ModelRequest>,
) -> Result<StatusCode, ApiError> {
    require_auth(&state, &headers)?;
    let gb = |bytes: u64| format!("{:.1} GB", bytes as f64 / 1e9);
    state
        .model_downloads
        .start(
            state.models.registry.shared_provider(),
            &request.model,
            hardware::model_disk_free(),
        )
        .map_err(|error| match error {
            DownloadError::UnknownModel => ApiError {
                status: StatusCode::NOT_FOUND,
                message: "this model is not in the list".to_string(),
            },
            DownloadError::AlreadyRunning => ApiError {
                status: StatusCode::CONFLICT,
                message: "this model is already downloading".to_string(),
            },
            DownloadError::DiskFull { needed, free } => ApiError {
                status: StatusCode::INSUFFICIENT_STORAGE,
                message: format!(
                    "not enough disk space: this needs {}, and {} is free",
                    gb(needed),
                    gb(free)
                ),
            },
        })?;
    Ok(StatusCode::ACCEPTED)
}

pub async fn cancel_download(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<ModelRequest>,
) -> Result<StatusCode, ApiError> {
    require_auth(&state, &headers)?;
    if state.model_downloads.cancel(&request.model) {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError {
            status: StatusCode::NOT_FOUND,
            message: "this model is not downloading".to_string(),
        })
    }
}
