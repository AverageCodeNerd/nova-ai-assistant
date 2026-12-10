use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use nova_memory::{
    BackupInfo, Memory, MemoryError, MemorySearchQuery, MemorySearchResult, MemorySettings,
    MemoryStatus, MemoryType, PendingMemory,
};
use serde::de::DeserializeOwned;
use serde::Deserialize;

use crate::api::status::authorized;
use crate::api::AppState;
use crate::config::AgentConfig;

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    message: String,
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

fn map_memory_error(error: MemoryError) -> ApiError {
    match error {
        MemoryError::NotFound(id) => {
            ApiError::new(StatusCode::NOT_FOUND, format!("not found: {id}"))
        }
        MemoryError::Invalid(message) => ApiError::new(StatusCode::BAD_REQUEST, message),
        MemoryError::Conflict(message) => ApiError::new(StatusCode::CONFLICT, message),
        MemoryError::Directory(message) => ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("directory unavailable: {message}"),
        ),
        MemoryError::Embedding(message) => ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("embedding unavailable: {message}"),
        ),
        MemoryError::Io(message) => ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("io error: {message}"),
        ),
        MemoryError::Database(message) => ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("database error: {message}"),
        ),
    }
}

#[derive(Debug, Deserialize, Default)]
pub struct TokenQuery {
    pub token: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct ListQuery {
    pub token: Option<String>,
    pub project_id: Option<String>,
    pub memory_type: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MemoryInput {
    pub content: String,
    pub memory_type: String,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub confidence: Option<f32>,
    #[serde(default)]
    pub sensitivity: Option<String>,
    #[serde(default)]
    pub persistence: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub expires_at: Option<i64>,
}

fn parse_enum<T: DeserializeOwned>(value: &str, field: &str) -> ApiResult<T> {
    serde_json::from_value(serde_json::Value::String(value.to_string()))
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, format!("invalid {field}: {value}")))
}

impl MemoryInput {
    fn into_memory(self) -> ApiResult<Memory> {
        let memory_type: MemoryType = parse_enum(&self.memory_type, "memory_type")?;
        let category = self
            .category
            .unwrap_or_else(|| default_category(&memory_type).to_string());
        Ok(Memory {
            id: String::new(),
            content: self.content,
            memory_type,
            category,
            tags: self.tags,
            source: parse_enum(self.source.as_deref().unwrap_or("user"), "source")?,
            confidence: self.confidence.unwrap_or(1.0),
            sensitivity: parse_enum(
                self.sensitivity.as_deref().unwrap_or("ordinary"),
                "sensitivity",
            )?,
            persistence: parse_enum(
                self.persistence.as_deref().unwrap_or("persistent"),
                "persistence",
            )?,
            project_id: self.project_id,
            markdown_path: None,
            embedding_status: String::new(),
            content_hash: String::new(),
            markdown_hash: String::new(),
            created_at: 0,
            updated_at: 0,
            last_accessed_at: 0,
            expires_at: self.expires_at,
        })
    }
}

impl MemoryInput {
    fn into_pending(self) -> ApiResult<PendingMemory> {
        let memory_type: MemoryType = parse_enum(&self.memory_type, "memory_type")?;
        Ok(PendingMemory {
            id: String::new(),
            content: self.content,
            memory_type,
            category: self
                .category
                .unwrap_or_else(|| default_category(&memory_type).to_string()),
            tags: self.tags,
            source: parse_enum(self.source.as_deref().unwrap_or("inferred"), "source")?,
            confidence: self.confidence.unwrap_or(0.8),
            sensitivity: parse_enum(
                self.sensitivity.as_deref().unwrap_or("personal"),
                "sensitivity",
            )?,
            persistence: parse_enum(
                self.persistence.as_deref().unwrap_or("persistent"),
                "persistence",
            )?,
            project_id: self.project_id,
            content_hash: String::new(),
            created_at: 0,
        })
    }
}

fn default_category(memory_type: &MemoryType) -> &'static str {
    match memory_type {
        MemoryType::Profile => "profile",
        MemoryType::Episodic => "conversations",
        MemoryType::Semantic => "facts",
        MemoryType::Project => "projects",
        MemoryType::Procedural => "workflows",
        MemoryType::ShortTerm => "notes",
    }
}

#[derive(Debug, Deserialize)]
pub struct CreateBody {
    pub token: Option<String>,
    pub memory: MemoryInput,
}

#[derive(Debug, Deserialize)]
pub struct UpdateBody {
    pub token: Option<String>,
    pub memory: MemoryInput,
}

#[derive(Debug, Deserialize)]
pub struct CreatePendingBody {
    pub token: Option<String>,
    pub memory: MemoryInput,
}

#[derive(Debug, Deserialize)]
pub struct SearchBody {
    pub token: Option<String>,
    pub query: String,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub memory_type: Option<String>,
    #[serde(default)]
    pub semantic: Option<bool>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct ApproveBody {
    pub token: Option<String>,
    #[serde(default)]
    pub memory: Option<MemoryInput>,
}

#[derive(Debug, Deserialize)]
pub struct ConfigBody {
    pub token: Option<String>,
    #[serde(flatten)]
    pub settings: MemorySettings,
}

#[derive(Debug, Deserialize)]
pub struct EmptyBody {
    pub token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RestoreBody {
    pub token: Option<String>,
    pub path: String,
}

fn parse_type(value: &str) -> ApiResult<MemoryType> {
    parse_enum(value, "memory_type")
}

pub async fn status(
    State(state): State<AppState>,
    Query(query): Query<TokenQuery>,
    headers: axum::http::HeaderMap,
) -> ApiResult<Json<MemoryStatus>> {
    if !authorized(&state, &headers, query.token.as_deref()) {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
    }
    Ok(Json(state.memory.status().await))
}

pub async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
    headers: axum::http::HeaderMap,
) -> ApiResult<Json<Vec<Memory>>> {
    if !authorized(&state, &headers, query.token.as_deref()) {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
    }
    let memory_type = query.memory_type.as_deref().map(parse_type).transpose()?;
    state
        .memory
        .list_memories(query.project_id, memory_type)
        .await
        .map(Json)
        .map_err(map_memory_error)
}

pub async fn get(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<TokenQuery>,
    headers: axum::http::HeaderMap,
) -> ApiResult<Json<Memory>> {
    if !authorized(&state, &headers, query.token.as_deref()) {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
    }
    state
        .memory
        .get_memory(&id)
        .await
        .map(Json)
        .map_err(map_memory_error)
}

pub async fn create(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(body): Json<CreateBody>,
) -> ApiResult<Json<Memory>> {
    if !authorized(&state, &headers, body.token.as_deref()) {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
    }
    let memory = body.memory.into_memory()?;
    state
        .memory
        .create_memory(memory)
        .await
        .map(Json)
        .map_err(map_memory_error)
}

pub async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: axum::http::HeaderMap,
    Json(body): Json<UpdateBody>,
) -> ApiResult<Json<Memory>> {
    if !authorized(&state, &headers, body.token.as_deref()) {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
    }
    let mut memory = body.memory.into_memory()?;
    memory.id = id;
    state
        .memory
        .update_memory(memory)
        .await
        .map(Json)
        .map_err(map_memory_error)
}

pub async fn delete(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<TokenQuery>,
    headers: axum::http::HeaderMap,
) -> ApiResult<StatusCode> {
    if !authorized(&state, &headers, query.token.as_deref()) {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
    }
    state
        .memory
        .delete_memory(&id)
        .await
        .map_err(map_memory_error)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn search(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(body): Json<SearchBody>,
) -> ApiResult<Json<Vec<MemorySearchResult>>> {
    if !authorized(&state, &headers, body.token.as_deref()) {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
    }
    if body.query.trim().is_empty() {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "query cannot be empty",
        ));
    }
    let query = MemorySearchQuery {
        query: body.query,
        project_id: body.project_id,
        memory_type: body.memory_type.as_deref().map(parse_type).transpose()?,
        limit: body.limit,
        semantic: body.semantic.unwrap_or(true),
    };
    state
        .memory
        .search(query)
        .await
        .map(Json)
        .map_err(map_memory_error)
}

pub async fn create_pending(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(body): Json<CreatePendingBody>,
) -> ApiResult<Json<PendingMemory>> {
    if !authorized(&state, &headers, body.token.as_deref()) {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
    }
    let pending = body.memory.into_pending()?;
    state
        .memory
        .create_pending(pending)
        .await
        .map(Json)
        .map_err(map_memory_error)
}

pub async fn pending_list(
    State(state): State<AppState>,
    Query(query): Query<TokenQuery>,
    headers: axum::http::HeaderMap,
) -> ApiResult<Json<Vec<PendingMemory>>> {
    if !authorized(&state, &headers, query.token.as_deref()) {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
    }
    state
        .memory
        .list_pending()
        .await
        .map(Json)
        .map_err(map_memory_error)
}

pub async fn approve_pending(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: axum::http::HeaderMap,
    Json(body): Json<ApproveBody>,
) -> ApiResult<Json<Memory>> {
    if !authorized(&state, &headers, body.token.as_deref()) {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
    }
    let edited = body.memory.map(MemoryInput::into_memory).transpose()?;
    state
        .memory
        .approve_pending(&id, edited)
        .await
        .map(Json)
        .map_err(map_memory_error)
}

pub async fn reject_pending(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: axum::http::HeaderMap,
    Json(body): Json<EmptyBody>,
) -> ApiResult<StatusCode> {
    if !authorized(&state, &headers, body.token.as_deref()) {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
    }
    state
        .memory
        .reject_pending(&id)
        .await
        .map_err(map_memory_error)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn reindex(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(body): Json<EmptyBody>,
) -> ApiResult<Json<serde_json::Value>> {
    if !authorized(&state, &headers, body.token.as_deref()) {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
    }
    let count = state.memory.reindex().await.map_err(map_memory_error)?;
    Ok(Json(serde_json::json!({ "reindexed": count })))
}

pub async fn backup(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(body): Json<EmptyBody>,
) -> ApiResult<Json<serde_json::Value>> {
    if !authorized(&state, &headers, body.token.as_deref()) {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
    }
    let path = state.memory.backup().await.map_err(map_memory_error)?;
    Ok(Json(serde_json::json!({ "path": path })))
}

pub async fn list_backups(
    State(state): State<AppState>,
    Query(query): Query<TokenQuery>,
    headers: axum::http::HeaderMap,
) -> ApiResult<Json<Vec<BackupInfo>>> {
    if !authorized(&state, &headers, query.token.as_deref()) {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
    }
    state
        .memory
        .list_backups()
        .await
        .map(Json)
        .map_err(map_memory_error)
}

pub async fn restore_backup(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(body): Json<RestoreBody>,
) -> ApiResult<Json<serde_json::Value>> {
    if !authorized(&state, &headers, body.token.as_deref()) {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
    }
    if body.path.trim().is_empty() {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "backup path cannot be empty",
        ));
    }
    state
        .memory
        .restore_backup(&body.path)
        .await
        .map_err(map_memory_error)?;
    Ok(Json(serde_json::json!({ "restored": true })))
}

pub async fn delete_backup(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Query(query): Query<TokenQuery>,
    headers: axum::http::HeaderMap,
) -> ApiResult<StatusCode> {
    if !authorized(&state, &headers, query.token.as_deref()) {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
    }
    state
        .memory
        .delete_backup(&name)
        .await
        .map_err(map_memory_error)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn get_config(
    State(state): State<AppState>,
    Query(query): Query<TokenQuery>,
    headers: axum::http::HeaderMap,
) -> ApiResult<Json<MemorySettings>> {
    if !authorized(&state, &headers, query.token.as_deref()) {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
    }
    Ok(Json(state.memory.settings().await))
}

pub async fn update_config(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(body): Json<ConfigBody>,
) -> ApiResult<Json<MemorySettings>> {
    if !authorized(&state, &headers, body.token.as_deref()) {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
    }
    let settings = state
        .memory
        .update_settings(body.settings)
        .await
        .map_err(map_memory_error)?;

    let mut config = AgentConfig::load();
    config.memory.directory = Some(settings.directory.clone());
    config.memory.embedding_model = Some(settings.embedding_model.clone());
    config.memory.auto_memory = settings.auto_memory;
    config.memory.short_term_hours = settings.short_term_hours;
    config.memory.backup_retention = settings.backup_retention;
    if let Err(e) = config.save() {
        tracing::warn!("memory settings applied but agent config could not be saved: {e}");
    }
    Ok(Json(settings))
}
