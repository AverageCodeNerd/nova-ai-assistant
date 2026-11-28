use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use nova_memory::MemorySearchQuery;
use nova_tasks::{
    PermissionDecision, TaskError,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

use crate::api::status::authorized;
use crate::api::AppState;

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
}

impl ApiError {
    fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> axum::response::Response {
        (
            self.status,
            Json(serde_json::json!({ "error": self.message })),
        )
            .into_response()
    }
}

type ApiResult<T> = Result<T, ApiError>;

fn json_error(error: serde_json::Error) -> ApiError {
    ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
}

fn to_json<T: Serialize>(value: T) -> ApiResult<Value> {
    serde_json::to_value(value).map_err(json_error)
}

fn map_error(error: TaskError) -> ApiError {
    match error {
        TaskError::NotFound(message) => ApiError::new(StatusCode::NOT_FOUND, message),
        TaskError::Invalid(message) | TaskError::Dependency(message) => {
            ApiError::new(StatusCode::BAD_REQUEST, message)
        }
        TaskError::Conflict(message) | TaskError::ApprovalRejected(message) => {
            ApiError::new(StatusCode::CONFLICT, message)
        }
        TaskError::PermissionDenied(message) => {
            ApiError::new(StatusCode::FORBIDDEN, message)
        }
        TaskError::ApprovalRequired => {
            ApiError::new(StatusCode::CONFLICT, "approval required")
        }
        TaskError::Cancelled => ApiError::new(StatusCode::CONFLICT, "task cancelled"),
        TaskError::Timeout(ms) => {
            ApiError::new(StatusCode::GATEWAY_TIMEOUT, format!("operation timed out after {ms} ms"))
        }
        TaskError::Unavailable(message) | TaskError::Model(message) => {
            ApiError::new(StatusCode::SERVICE_UNAVAILABLE, message)
        }
        TaskError::Database(message) | TaskError::Io(message) | TaskError::Tool(message) => {
            ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, message)
        }
    }
}

#[derive(Debug, Deserialize, Default)]
pub struct TokenBody {
    pub token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateTaskRequest {
    pub objective: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default = "default_start")]
    pub start: bool,
    #[serde(default)]
    pub token: Option<String>,
}

fn default_start() -> bool {
    true
}

#[derive(Debug, Deserialize, Default)]
pub struct TaskQuery {
    pub token: Option<String>,
    pub project_id: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize, Default)]
pub struct NoteRequest {
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct TrustedDirectoryRequest {
    pub path: String,
    #[serde(default)]
    pub token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PermissionUpdateRequest {
    pub decisions: HashMap<String, PermissionDecision>,
    #[serde(default)]
    pub token: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ToolsResponse {
    pub tools: Vec<nova_tasks::ToolDefinition>,
}

fn require_auth(state: &AppState, headers: &HeaderMap, token: Option<&str>) -> ApiResult<()> {
    if authorized(state, headers, token) {
        Ok(())
    } else {
        Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"))
    }
}

async fn resolve_model(state: &AppState, requested: Option<String>) -> ApiResult<String> {
    if let Some(model) = requested {
        let model = model.trim().to_string();
        if !model.is_empty() {
            return Ok(model);
        }
    }
    if let Some(model) = state.tasks.default_model() {
        if !model.trim().is_empty() {
            return Ok(model);
        }
    }
    let models = state
        .models
        .list_models()
        .await
        .map_err(|e| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, e.to_string()))?;
    models
        .first()
        .map(|m| m.name.clone())
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "no local model is available"))
}

async fn memory_context(state: &AppState, objective: &str, project_id: Option<&str>) -> Vec<String> {
    let results = match state
        .memory
        .search(MemorySearchQuery {
            query: objective.to_string(),
            project_id: project_id.map(str::to_string),
            memory_type: None,
            limit: Some(8),
            semantic: true,
        })
        .await
    {
        Ok(results) => results,
        Err(_) => return Vec::new(),
    };
    results
        .into_iter()
        .filter(|r| r.score >= 0.18 && r.memory.confidence >= 0.35)
        .take(5)
        .map(|r| {
            let excerpt: String = r.memory.content.chars().take(300).collect();
            format!("[{} | {}] {}", r.memory.id, r.source_reference, excerpt)
        })
        .collect()
}

pub async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<CreateTaskRequest>,
) -> ApiResult<Json<Value>> {
    require_auth(&state, &headers, req.token.as_deref())?;
    let model = resolve_model(&state, req.model.clone()).await?;
    let task = state
        .tasks
        .create_task(&req.objective, model, req.project_id.clone())
        .await
        .map_err(map_error)?;
    let context = memory_context(&state, &req.objective, req.project_id.as_deref()).await;
    let task = state
        .tasks
        .plan_task(&task.id, &context)
        .await
        .map_err(map_error)?;
    let task = if req.start {
        state
            .tasks
            .start_task(&task.id)
            .await
            .map_err(map_error)?
    } else {
        task
    };
    Ok(Json(to_json(task)?))
}

pub async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TaskQuery>,
) -> ApiResult<Json<Vec<Value>>> {
    require_auth(&state, &headers, query.token.as_deref())?;
    let tasks = state
        .tasks
        .list_tasks(query.project_id.as_deref())
        .map_err(map_error)?;
    let values = tasks
        .into_iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<_>, _>>()
        .map_err(json_error)?;
    Ok(Json(values))
}

pub async fn get(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(query): Query<TaskQuery>,
) -> ApiResult<Json<Value>> {
    require_auth(&state, &headers, query.token.as_deref())?;
    let task = state.tasks.get_task(&id).map_err(map_error)?;
    Ok(Json(to_json(task)?))
}

pub async fn plan(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(query): Query<TaskQuery>,
    Json(body): Json<TokenBody>,
) -> ApiResult<Json<Value>> {
    let token = query.token.as_deref().or(body.token.as_deref());
    require_auth(&state, &headers, token)?;
    let task = state.tasks.get_task(&id).map_err(map_error)?;
    let context = memory_context(&state, &task.objective, task.project_id.as_deref()).await;
    let task = state
        .tasks
        .plan_task(&id, &context)
        .await
        .map_err(map_error)?;
    Ok(Json(to_json(task)?))
}

pub async fn get_plan(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(query): Query<TaskQuery>,
) -> ApiResult<Json<Value>> {
    require_auth(&state, &headers, query.token.as_deref())?;
    let plan = state.tasks.get_plan(&id).map_err(map_error)?;
    Ok(Json(to_json(plan)?))
}

pub async fn get_events(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(query): Query<TaskQuery>,
) -> ApiResult<Json<Vec<Value>>> {
    require_auth(&state, &headers, query.token.as_deref())?;
    let events = state
        .tasks
        .get_events(&id, query.limit.unwrap_or(200))
        .map_err(map_error)?;
    let values = events
        .into_iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<_>, _>>()
        .map_err(json_error)?;
    Ok(Json(values))
}

pub async fn get_history(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(query): Query<TaskQuery>,
) -> ApiResult<Json<Value>> {
    require_auth(&state, &headers, query.token.as_deref())?;
    let (results, errors) = state.tasks.get_history(&id).map_err(map_error)?;
    Ok(Json(serde_json::json!({
        "results": results,
        "errors": errors,
    })))
}

pub async fn start(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(query): Query<TaskQuery>,
    Json(body): Json<TokenBody>,
) -> ApiResult<Json<Value>> {
    let token = query.token.as_deref().or(body.token.as_deref());
    require_auth(&state, &headers, token)?;
    let task = state.tasks.start_task(&id).await.map_err(map_error)?;
    Ok(Json(to_json(task)?))
}

pub async fn pause(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(query): Query<TaskQuery>,
    Json(body): Json<TokenBody>,
) -> ApiResult<Json<Value>> {
    let token = query.token.as_deref().or(body.token.as_deref());
    require_auth(&state, &headers, token)?;
    let task = state.tasks.pause_task(&id).await.map_err(map_error)?;
    Ok(Json(to_json(task)?))
}

pub async fn resume(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(query): Query<TaskQuery>,
    Json(body): Json<TokenBody>,
) -> ApiResult<Json<Value>> {
    let token = query.token.as_deref().or(body.token.as_deref());
    require_auth(&state, &headers, token)?;
    let task = state.tasks.resume_task(&id).await.map_err(map_error)?;
    Ok(Json(to_json(task)?))
}

pub async fn cancel(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(query): Query<TaskQuery>,
    Json(body): Json<TokenBody>,
) -> ApiResult<Json<Value>> {
    let token = query.token.as_deref().or(body.token.as_deref());
    require_auth(&state, &headers, token)?;
    let task = state.tasks.cancel_task(&id).await.map_err(map_error)?;
    Ok(Json(to_json(task)?))
}

pub async fn pending_approvals(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TaskQuery>,
) -> ApiResult<Json<Vec<Value>>> {
    require_auth(&state, &headers, query.token.as_deref())?;
    let approvals = state.tasks.pending_approvals().map_err(map_error)?;
    let values = approvals
        .into_iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<_>, _>>()
        .map_err(json_error)?;
    Ok(Json(values))
}

pub async fn approve(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(query): Query<TaskQuery>,
    Json(body): Json<NoteRequest>,
) -> ApiResult<Json<Value>> {
    let token = query.token.as_deref().or(body.token.as_deref());
    require_auth(&state, &headers, token)?;
    let task = state
        .tasks
        .approve_action(&id, body.note.as_deref())
        .await
        .map_err(map_error)?;
    Ok(Json(to_json(task)?))
}

pub async fn reject(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(query): Query<TaskQuery>,
    Json(body): Json<NoteRequest>,
) -> ApiResult<Json<Value>> {
    let token = query.token.as_deref().or(body.token.as_deref());
    require_auth(&state, &headers, token)?;
    let task = state
        .tasks
        .reject_action(&id, body.note.as_deref())
        .await
        .map_err(map_error)?;
    Ok(Json(to_json(task)?))
}

pub async fn get_permissions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TaskQuery>,
) -> ApiResult<Json<Value>> {
    require_auth(&state, &headers, query.token.as_deref())?;
    Ok(Json(
        to_json(state.tasks.permission_settings())?,
    ))
}

pub async fn update_permissions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TaskQuery>,
    Json(body): Json<PermissionUpdateRequest>,
) -> ApiResult<Json<Value>> {
    let token = query.token.as_deref().or(body.token.as_deref());
    require_auth(&state, &headers, token)?;
    let settings = state
        .tasks
        .set_permission_decisions(body.decisions)
        .map_err(map_error)?;
    state
        .intelligence
        .set_allowed_permissions(crate::task_runtime::intelligence_permissions(&state.tasks));
    Ok(Json(to_json(settings)?))
}

pub async fn add_trusted_directory(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TaskQuery>,
    Json(body): Json<TrustedDirectoryRequest>,
) -> ApiResult<Json<Value>> {
    let token = query.token.as_deref().or(body.token.as_deref());
    require_auth(&state, &headers, token)?;
    let path = state
        .tasks
        .add_trusted_directory(&body.path)
        .map_err(map_error)?;
    Ok(Json(serde_json::json!({
        "path": path.to_string_lossy(),
        "settings": state.tasks.permission_settings(),
    })))
}

pub async fn remove_trusted_directory(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TaskQuery>,
    Json(body): Json<TrustedDirectoryRequest>,
) -> ApiResult<Json<Value>> {
    let token = query.token.as_deref().or(body.token.as_deref());
    require_auth(&state, &headers, token)?;
    let removed = state
        .tasks
        .remove_trusted_directory(&body.path)
        .map_err(map_error)?;
    Ok(Json(serde_json::json!({
        "removed": removed,
        "settings": state.tasks.permission_settings(),
    })))
}

pub async fn list_tools(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TaskQuery>,
) -> ApiResult<Json<ToolsResponse>> {
    require_auth(&state, &headers, query.token.as_deref())?;
    Ok(Json(ToolsResponse {
        tools: state.tasks.tool_definitions(),
    }))
}
