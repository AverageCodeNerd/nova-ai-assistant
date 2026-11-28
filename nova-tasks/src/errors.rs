use thiserror::Error;

#[derive(Debug, Error)]
pub enum TaskError {
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("task not found: {0}")]
    NotFound(String),
    #[error("database error: {0}")]
    Database(String),
    #[error("io error: {0}")]
    Io(String),
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    #[error("approval required")]
    ApprovalRequired,
    #[error("approval rejected: {0}")]
    ApprovalRejected(String),
    #[error("task cancelled")]
    Cancelled,
    #[error("operation timed out after {0} ms")]
    Timeout(u64),
    #[error("tool error: {0}")]
    Tool(String),
    #[error("model error: {0}")]
    Model(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("dependency error: {0}")]
    Dependency(String),
    #[error("unavailable: {0}")]
    Unavailable(String),
}

impl From<rusqlite::Error> for TaskError {
    fn from(value: rusqlite::Error) -> Self {
        Self::Database(value.to_string())
    }
}

impl From<std::io::Error> for TaskError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value.to_string())
    }
}

impl From<serde_json::Error> for TaskError {
    fn from(value: serde_json::Error) -> Self {
        Self::Invalid(value.to_string())
    }
}

impl From<nova_models::ProviderError> for TaskError {
    fn from(value: nova_models::ProviderError) -> Self {
        Self::Model(value.to_string())
    }
}
