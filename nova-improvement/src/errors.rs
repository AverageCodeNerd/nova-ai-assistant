use thiserror::Error;

#[derive(Debug, Error)]
pub enum ImprovementError {
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("toml error: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("toml write error: {0}")]
    TomlWrite(#[from] toml::ser::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid proposal: {0}")]
    Invalid(String),
    #[error("proposal not found: {0}")]
    NotFound(String),
    #[error("invalid proposal state: {0}")]
    InvalidState(String),
    #[error("lock poisoned")]
    LockPoisoned,
}
