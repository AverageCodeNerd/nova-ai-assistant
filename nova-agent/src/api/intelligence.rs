use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use nova_intelligence::{
    ContextAssembly, ContextAssemblyRequest, DecisionInput, DecisionRequest, Delegation,
    DelegationRequest, ExperienceKind, ExperienceRecord, FeedbackRequest, IntelligenceError,
    IntelligenceSettingsPatch, IntelligenceStartupConfig, IntelligenceStatus, ModelRoute,
    PlanValidationRequest, ResolveDecisionInput, RoutingPreferences, RoutingTaskKind,
    VerificationEvidence, VerificationRecord, VerificationStage,
};
use nova_memory::{MemorySource, MemoryType, PendingMemory, Persistence, Sensitivity};
use nova_privacy::LOCAL_MEMORY;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::status::authorized;
use crate::api::tasks::ApiError;
use crate::api::AppState;

#[derive(Debug, Deserialize, Default)]
pub struct ListQuery {
    pub token: Option<String>,
    pub outstanding: Option<bool>,
    pub limit: Option<i64>,
    pub task_id: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct TokenQuery {
    pub token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SettingsBody {
    #[serde(flatten)]
    pub patch: IntelligenceSettingsPatch,
    #[serde(default)]
    pub token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SelectModelBody {
    pub task_kind: String,
    pub required_context_tokens: u64,
    #[serde(default)]
    pub available_memory_mb: Option<u64>,
    #[serde(default)]
    pub token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ContextBody {
    #[serde(flatten)]
    pub request: ContextAssemblyRequest,
    #[serde(default)]
    pub token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RoutingPreferencesBody {
    #[serde(flatten)]
    pub preferences: RoutingPreferences,
    #[serde(default)]
    pub token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RecordVerificationBody {
    pub stage: String,
    pub evidence: VerificationEvidence,
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub retry_count: u32,
    #[serde(default)]
    pub token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PlanBody {
    #[serde(flatten)]
    pub request: PlanValidationRequest,
    #[serde(default)]
    pub token: Option<String>,
}

fn api_error(status: StatusCode, message: impl Into<String>) -> ApiError {
    ApiError {
        status,
        message: message.into(),
    }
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
        Err(api_error(StatusCode::UNAUTHORIZED, "unauthorized"))
    }
}

fn map_error(error: IntelligenceError) -> ApiError {
    let status = match error {
        IntelligenceError::Invalid(_) => StatusCode::BAD_REQUEST,
        IntelligenceError::NotFound(_) => StatusCode::NOT_FOUND,
        IntelligenceError::InvalidState(_) => StatusCode::CONFLICT,
        IntelligenceError::Limit(_) => StatusCode::TOO_MANY_REQUESTS,
        IntelligenceError::PermissionDenied(_) => StatusCode::FORBIDDEN,
        IntelligenceError::Provider(_) => StatusCode::BAD_GATEWAY,
        IntelligenceError::Task(_) => StatusCode::SERVICE_UNAVAILABLE,
        IntelligenceError::Database(_)
        | IntelligenceError::Serialization(_)
        | IntelligenceError::Io(_)
        | IntelligenceError::LockPoisoned => StatusCode::INTERNAL_SERVER_ERROR,
    };
    api_error(status, error.to_string())
}

fn to_json<T: serde::Serialize>(value: T) -> Result<Json<Value>, ApiError> {
    serde_json::to_value(value)
        .map(Json)
        .map_err(|error| api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))
}

fn memory_type(kind: ExperienceKind) -> MemoryType {
    match kind {
        ExperienceKind::UserPreference => MemoryType::Profile,
        ExperienceKind::ProjectConvention => MemoryType::Project,
        ExperienceKind::RepeatedCorrection
        | ExperienceKind::SuccessfulApproach
        | ExperienceKind::ProblemSolution => MemoryType::Procedural,
        ExperienceKind::FailedApproach => MemoryType::Semantic,
    }
}

pub async fn status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Result<Json<IntelligenceStatus>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    state
        .intelligence
        .status()
        .await
        .map(Json)
        .map_err(map_error)
}

pub async fn get_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Result<Json<IntelligenceStartupConfig>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    Ok(Json(state.intelligence.config()))
}

pub async fn update_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Json(body): Json<SettingsBody>,
) -> Result<Json<IntelligenceStartupConfig>, ApiError> {
    require_auth(
        &state,
        &headers,
        query.token.as_deref(),
        body.token.as_deref(),
    )?;
    state
        .intelligence
        .update_config(body.patch)
        .map(Json)
        .map_err(map_error)
}

pub async fn list_decisions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<DecisionRequest>>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    state
        .intelligence
        .decisions(
            query.outstanding.unwrap_or(false),
            query.limit.unwrap_or(100),
        )
        .map(Json)
        .map_err(map_error)
}

pub async fn create_decision(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Json(input): Json<DecisionInput>,
) -> Result<Json<DecisionRequest>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    state
        .intelligence
        .create_decision(input)
        .map(Json)
        .map_err(map_error)
}

pub async fn get_decision(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Result<Json<DecisionRequest>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    state
        .intelligence
        .decision(&id)
        .map(Json)
        .map_err(map_error)
}

pub async fn resolve_decision(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Json(input): Json<ResolveDecisionInput>,
) -> Result<Json<DecisionRequest>, ApiError> {
    require_auth(
        &state,
        &headers,
        query.token.as_deref().or(input.token.as_deref()),
        None,
    )?;
    state
        .intelligence
        .resolve_decision(&id, input)
        .map(Json)
        .map_err(map_error)
}

pub async fn list_routes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<ModelRoute>>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    state
        .intelligence
        .routes(query.limit.unwrap_or(100))
        .map(Json)
        .map_err(map_error)
}

pub async fn get_routing_preferences(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Result<Json<RoutingPreferences>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    state
        .intelligence
        .routing_preferences()
        .map(Json)
        .map_err(map_error)
}

pub async fn update_routing_preferences(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Json(body): Json<RoutingPreferencesBody>,
) -> Result<Json<RoutingPreferences>, ApiError> {
    require_auth(
        &state,
        &headers,
        query.token.as_deref(),
        body.token.as_deref(),
    )?;
    state
        .intelligence
        .update_routing_preferences(body.preferences)
        .map(Json)
        .map_err(map_error)
}

pub async fn select_model(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Json(body): Json<SelectModelBody>,
) -> Result<Json<ModelRoute>, ApiError> {
    require_auth(
        &state,
        &headers,
        query.token.as_deref(),
        body.token.as_deref(),
    )?;
    let kind = RoutingTaskKind::parse(&body.task_kind);
    state
        .intelligence
        .select_model(kind, body.required_context_tokens, body.available_memory_mb)
        .await
        .map(Json)
        .map_err(map_error)
}

pub async fn assemble_context(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Json(body): Json<ContextBody>,
) -> Result<Json<ContextAssembly>, ApiError> {
    require_auth(
        &state,
        &headers,
        query.token.as_deref(),
        body.token.as_deref(),
    )?;
    state
        .intelligence
        .assemble_context(body.request)
        .map(Json)
        .map_err(map_error)
}

pub async fn list_delegations(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<Delegation>>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    let _ = state
        .intelligence
        .refresh_delegations()
        .await
        .map_err(map_error)?;
    state
        .intelligence
        .delegations(query.limit.unwrap_or(100))
        .map(Json)
        .map_err(map_error)
}

pub async fn get_delegation(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Result<Json<Delegation>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    state
        .intelligence
        .delegation(&id)
        .map(Json)
        .map_err(map_error)
}

pub async fn delegate(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Json(request): Json<DelegationRequest>,
) -> Result<Json<Delegation>, ApiError> {
    let token = request.token.clone();
    require_auth(
        &state,
        &headers,
        query.token.as_deref().or(token.as_deref()),
        None,
    )?;
    state
        .intelligence
        .delegate(request)
        .await
        .map(Json)
        .map_err(map_error)
}

pub async fn refresh_delegations(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Json(body): Json<crate::api::tasks::TokenBody>,
) -> Result<Json<Vec<Delegation>>, ApiError> {
    require_auth(
        &state,
        &headers,
        query.token.as_deref(),
        body.token.as_deref(),
    )?;
    state
        .intelligence
        .refresh_delegations()
        .await
        .map(Json)
        .map_err(map_error)
}

pub async fn list_verifications(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<VerificationRecord>>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    let task_id = query.task_id.filter(|value| !value.trim().is_empty());
    state
        .intelligence
        .verifications(task_id, query.limit.unwrap_or(100))
        .map(Json)
        .map_err(map_error)
}

pub async fn validate_plan(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Json(body): Json<PlanBody>,
) -> Result<Json<Value>, ApiError> {
    require_auth(
        &state,
        &headers,
        query.token.as_deref(),
        body.token.as_deref(),
    )?;
    to_json(
        state
            .intelligence
            .validate_plan(body.request)
            .map_err(map_error)?,
    )
}

pub async fn record_verification(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Json(body): Json<RecordVerificationBody>,
) -> Result<Json<VerificationRecord>, ApiError> {
    require_auth(
        &state,
        &headers,
        query.token.as_deref(),
        body.token.as_deref(),
    )?;
    let stage = VerificationStage::parse(&body.stage);
    state
        .intelligence
        .verify(body.task_id, stage, body.evidence, body.retry_count)
        .map(Json)
        .map_err(map_error)
}

pub async fn list_experience(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<ExperienceRecord>>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    state
        .intelligence
        .experiences(query.limit.unwrap_or(100))
        .map(Json)
        .map_err(map_error)
}

pub async fn record_feedback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Json(body): Json<FeedbackRequest>,
) -> Result<Json<Value>, ApiError> {
    let token = body.token.clone();
    require_auth(
        &state,
        &headers,
        query.token.as_deref().or(token.as_deref()),
        None,
    )?;
    let consent = state.privacy.can(LOCAL_MEMORY).unwrap_or(false);
    let (record, candidate) = state
        .intelligence
        .record_experience(body)
        .map_err(map_error)?;

    let mut pending = None;
    if let Some(candidate) = candidate {
        if consent {
            let confidence = candidate.confidence.clamp(0.0, 1.0) as f32;
            let pending_memory = PendingMemory {
                id: String::new(),
                content: candidate.content,
                memory_type: memory_type(record.kind),
                category: candidate.category,
                tags: candidate.tags,
                source: MemorySource::Inferred,
                confidence,
                sensitivity: Sensitivity::Ordinary,
                persistence: Persistence::Persistent,
                project_id: None,
                content_hash: String::new(),
                created_at: 0,
            };
            match state.memory.create_pending(pending_memory).await {
                Ok(created) => {
                    if let Err(error) = state
                        .intelligence
                        .mark_memory_pending(&record.id, &created.id)
                    {
                        tracing::warn!("intelligence pending-memory link failed: {error}");
                    }
                    pending = Some(created);
                }
                Err(nova_memory::MemoryError::Conflict(_)) => {
                    // Existing memory or pending entry already covers this lesson.
                }
                Err(error) => {
                    return Err(api_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("pending memory proposal failed: {error}"),
                    ));
                }
            }
        }
    }

    Ok(Json(json!({
        "record": record,
        "memory_candidate": pending,
        "memory_consent_required": !consent,
    })))
}
