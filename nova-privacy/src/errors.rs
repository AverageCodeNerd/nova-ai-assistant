use thiserror::Error;

#[derive(Debug, Error)]
pub enum PrivacyError {
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("unknown consent category: {0}")]
    UnknownCategory(String),
    #[error("lock poisoned")]
    LockPoisoned,
}
