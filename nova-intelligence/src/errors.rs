use thiserror::Error;

#[derive(Debug, Error)]
pub enum IntelligenceError {
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("provider error: {0}")]
    Provider(#[from] nova_models::ProviderError),
    #[error("task error: {0}")]
    Task(#[from] nova_tasks::TaskError),
    #[error("invalid request: {0}")]
    Invalid(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid state: {0}")]
    InvalidState(String),
    #[error("limit exceeded: {0}")]
    Limit(String),
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    #[error("lock poisoned")]
    LockPoisoned,
}
