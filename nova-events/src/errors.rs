use thiserror::Error;

#[derive(Debug, Error)]
pub enum EventError {
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid rule: {0}")]
    Invalid(String),
    #[error("rule not found: {0}")]
    NotFound(String),
    #[error("lock poisoned")]
    LockPoisoned,
}
