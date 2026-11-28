use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use nova_automation::{AutomationError, Capabilities, OperatingMode};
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

#[derive(Debug, Deserialize)]
pub struct ModeRequest {
    mode: OperatingMode,
    token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CapabilityRequest {
    enabled: bool,
    token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CapabilitiesRequest {
    capabilities: Capabilities,
    token: Option<String>,
}

fn require_auth(
    state: &AppState,
    headers: &HeaderMap,
    query_token: Option<&str>,
    body_token: Option<&str>,
) -> Result<(), ApiError> {
    let token = query_token.or(body_token);
    if authorized(state, headers, token) {
        Ok(())
    } else {
        Err(ApiError {
            status: StatusCode::UNAUTHORIZED,
            message: "unauthorized".to_string(),
        })
    }
}

fn map_error(error: AutomationError) -> ApiError {
    let status = match error {
        AutomationError::UnknownCapability(_) | AutomationError::InvalidSetting(_) => {
            StatusCode::BAD_REQUEST
        }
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
    to_json(state.automation.status())
}

pub async fn get_mode(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    let mode = state.automation.mode();
    to_json(json!({ "mode": mode.as_str(), "label": mode.label() }))
}

pub async fn set_mode(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ModeRequest>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    let status = state.automation.set_mode(req.mode).map_err(map_error)?;
    to_json(status)
}

pub async fn get_capabilities(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    let capabilities = state.automation.capabilities();
    let effective = state.automation.effective_capabilities();
    to_json(json!({
        "capabilities": capabilities.as_map(),
        "effective": EffectiveMap::from(effective).0,
    }))
}

pub async fn set_capabilities(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<CapabilitiesRequest>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    let status = state
        .automation
        .set_capabilities(req.capabilities)
        .map_err(map_error)?;
    to_json(status)
}

pub async fn set_capability(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(name): Path<String>,
    Json(req): Json<CapabilityRequest>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    let status = state
        .automation
        .set_capability(&name, req.enabled)
        .map_err(map_error)?;
    to_json(status)
}

pub async fn pause(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<TokenBody>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    let status = state.automation.pause_all().map_err(map_error)?;
    to_json(status)
}

pub async fn resume(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<TokenBody>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    let status = state.automation.resume_all().map_err(map_error)?;
    to_json(status)
}

struct EffectiveMap(Value);

impl From<nova_automation::EffectiveCapabilities> for EffectiveMap {
    fn from(value: nova_automation::EffectiveCapabilities) -> Self {
        let map = nova_automation::CAPABILITY_NAMES
            .iter()
            .map(|name| {
                let component = nova_automation::AutomationComponent::parse(name)
                    .expect("constant capability name");
                ((*name).to_string(), json!(value.enabled(component)))
            })
            .collect::<serde_json::Map<String, Value>>();
        Self(Value::Object(map))
    }
}
