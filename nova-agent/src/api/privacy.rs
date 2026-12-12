use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use nova_privacy::{ConsentChoices, PrivacyError, CLOUD_MODELS, LOCAL_MEMORY};
use serde::Deserialize;
use serde_json::Value;

use crate::api::status::authorized;
use crate::api::tasks::ApiError;
use crate::api::AppState;
use crate::events::AgentEvent;

#[derive(Debug, Deserialize, Default)]
pub struct TokenQuery {
    token: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct TokenBody {
    token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SetupRequest {
    #[serde(flatten)]
    choices: ConsentChoices,
    token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ConsentRequest {
    enabled: bool,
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

fn map_error(error: PrivacyError) -> ApiError {
    let status = match error {
        PrivacyError::UnknownCategory(_) => StatusCode::BAD_REQUEST,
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

/// Applies the local memory consent choice to the running memory manager so
/// withdrawal takes effect without a restart.
async fn sync_memory_consent(state: &AppState) -> Result<(), ApiError> {
    let allowed =
        state.memory_auto_memory_baseline && state.privacy.can(LOCAL_MEMORY).map_err(map_error)?;
    let mut settings = state.memory.settings().await;
    if settings.auto_memory == allowed {
        return Ok(());
    }
    settings.auto_memory = allowed;
    state
        .memory
        .update_settings(settings)
        .await
        .map_err(|e| ApiError {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: e.to_string(),
        })?;
    Ok(())
}

/// Withdrawing cloud consent stops a reply that is still streaming from a
/// cloud provider, so nothing more is exchanged with it.
async fn enforce_cloud_consent(state: &AppState) -> Result<(), ApiError> {
    if !state.privacy.can(CLOUD_MODELS).map_err(map_error)? {
        state.models.abort_cloud_generation().await;
    }
    Ok(())
}

fn emit(state: &AppState, kind: &str, message: &str) {
    let _ = state.events.send(AgentEvent::new(kind, message));
}

pub async fn status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    to_json(state.privacy.status().map_err(map_error)?)
}

pub async fn setup(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SetupRequest>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    let status = state
        .privacy
        .complete_setup(&req.choices)
        .map_err(map_error)?;
    sync_memory_consent(&state).await?;
    enforce_cloud_consent(&state).await?;
    emit(
        &state,
        "privacy.setup_completed",
        "{\"message\":\"Privacy choices saved locally\"}",
    );
    to_json(status)
}

pub async fn set_consent(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(category): Path<String>,
    Json(req): Json<ConsentRequest>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    let status = state
        .privacy
        .set(&category, req.enabled)
        .map_err(map_error)?;
    sync_memory_consent(&state).await?;
    enforce_cloud_consent(&state).await?;
    emit(
        &state,
        "privacy.consent_updated",
        &format!("{{\"message\":\"Consent updated for {category}\"}}"),
    );
    to_json(status)
}

pub async fn withdraw_all(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<TokenBody>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    let status = state.privacy.withdraw_all().map_err(map_error)?;
    sync_memory_consent(&state).await?;
    enforce_cloud_consent(&state).await?;
    emit(
        &state,
        "privacy.withdrawn",
        "{\"message\":\"All consent categories withdrawn\"}",
    );
    to_json(status)
}
