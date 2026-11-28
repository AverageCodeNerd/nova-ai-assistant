use thiserror::Error;

#[derive(Debug, Error)]
pub enum SchedulerError {
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid schedule: {0}")]
    Invalid(String),
    #[error("schedule not found: {0}")]
    NotFound(String),
    #[error("schedule conflict: {0}")]
    Conflict(String),
    #[error("lock poisoned")]
    LockPoisoned,
}
