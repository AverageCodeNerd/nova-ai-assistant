use thiserror::Error;

#[derive(Debug, Error)]
pub enum AutomationError {
    #[error("automation storage error: {0}")]
    Storage(#[from] rusqlite::Error),
    #[error("automation serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("automation I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("automation state lock was poisoned")]
    LockPoisoned,
    #[error("unknown capability: {0}")]
    UnknownCapability(String),
    #[error("invalid automation setting: {0}")]
    InvalidSetting(String),
}
