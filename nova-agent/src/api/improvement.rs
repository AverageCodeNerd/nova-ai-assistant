use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use nova_automation::AutomationComponent;
use nova_improvement::{ImprovementError, ALLOWED_TARGETS};
use nova_privacy::IMPROVEMENT_ANALYSIS;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::status::authorized;
use crate::api::tasks::ApiError;
use crate::api::AppState;
use crate::events::AgentEvent;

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
pub struct AnalyzeRequest {
    token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateRequest {
    title: String,
    rationale: String,
    target: String,
    proposed_value: i64,
    token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ReviewRequest {
    approved: bool,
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

fn require_gate(state: &AppState) -> Result<(), ApiError> {
    if !state
        .automation
        .can_run(AutomationComponent::ImprovementAnalysis)
    {
        return Err(ApiError {
            status: StatusCode::FORBIDDEN,
            message: "improvement analysis capability is unavailable in the current mode".into(),
        });
    }
    if !state.privacy.can(IMPROVEMENT_ANALYSIS).unwrap_or(false) {
        return Err(ApiError {
            status: StatusCode::FORBIDDEN,
            message: "local improvement analysis consent has not been granted".into(),
        });
    }
    Ok(())
}

fn map_error(error: ImprovementError) -> ApiError {
    let status = match error {
        ImprovementError::Invalid(_) | ImprovementError::InvalidState(_) => {
            StatusCode::BAD_REQUEST
        }
        ImprovementError::NotFound(_) => StatusCode::NOT_FOUND,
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

fn emit(state: &AppState, kind: &str, payload: Value) {
    let _ = state.events.send(AgentEvent::new(kind, payload.to_string()));
}

pub async fn status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    require_gate(&state)?;
    to_json(state.improvement.status().map_err(map_error)?)
}

pub async fn targets(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    require_gate(&state)?;
    to_json(ALLOWED_TARGETS)
}

pub async fn list_proposals(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    require_gate(&state)?;
    to_json(
        state
            .improvement
            .list_proposals(query.limit.unwrap_or(100))
            .map_err(map_error)?,
    )
}

pub async fn list_metrics(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, query.token.as_deref(), None)?;
    require_gate(&state)?;
    to_json(state.improvement.list_metrics().map_err(map_error)?)
}

pub async fn analyze(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<AnalyzeRequest>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    require_gate(&state)?;
    if let Ok(status) = state.notifications.status() {
        state
            .improvement
            .record_metric("notification_backlog", status.unread as i64)
            .map_err(map_error)?;
    }
    let proposals = state.improvement.analyze().map_err(map_error)?;
    for proposal in &proposals {
        emit(
            &state,
            "improvement.proposal_created",
            json!({ "id": proposal.id, "target": proposal.target }),
        );
    }
    to_json(proposals)
}

pub async fn create_proposal(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<CreateRequest>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    require_gate(&state)?;
    let proposal = state
        .improvement
        .create_proposal(req.title, req.rationale, req.target, req.proposed_value)
        .map_err(map_error)?;
    emit(
        &state,
        "improvement.proposal_created",
        json!({ "id": proposal.id, "target": proposal.target }),
    );
    to_json(proposal)
}

pub async fn review_proposal(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<ReviewRequest>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    require_gate(&state)?;
    let proposal = state
        .improvement
        .review(&id, req.approved)
        .map_err(map_error)?;
    emit(
        &state,
        if req.approved {
            "improvement.proposal_approved"
        } else {
            "improvement.proposal_rejected"
        },
        json!({ "id": proposal.id, "target": proposal.target }),
    );
    to_json(proposal)
}

pub async fn apply_proposal(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<TokenBody>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    require_gate(&state)?;
    let proposal = state.improvement.apply(&id).map_err(map_error)?;
    emit(
        &state,
        "improvement.proposal_applied",
        json!({
            "id": proposal.id,
            "target": proposal.target,
            "message": "Restart NOVA to load the reviewed improvement override"
        }),
    );
    to_json(proposal)
}

pub async fn rollback_proposal(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<TokenBody>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&state, &headers, None, req.token.as_deref())?;
    require_gate(&state)?;
    let proposal = state.improvement.rollback(&id).map_err(map_error)?;
    emit(
        &state,
        "improvement.proposal_rolled_back",
        json!({ "id": proposal.id, "target": proposal.target }),
    );
    to_json(proposal)
}
