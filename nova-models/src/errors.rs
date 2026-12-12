use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("provider unavailable: {0}")]
    Unavailable(String),
    #[error("model not found: {0}")]
    ModelNotFound(String),
    #[error("invalid request: {0}")]
    InvalidRequest(String),
    #[error("http error: {0}")]
    Http(String),
    #[error("stream error: {0}")]
    Stream(String),
    #[error("cancelled")]
    Cancelled,
    /// The provider rejected the credentials (HTTP 401/403). The message never
    /// contains the key itself.
    #[error("authentication failed: {0}")]
    Auth(String),
    /// The provider is rate limiting requests (HTTP 429). Carries the
    /// provider's `retry-after` hint in seconds when it sent one.
    #[error("rate limited by provider{}", retry_hint(.0))]
    RateLimited(Option<u64>),
}

fn retry_hint(seconds: &Option<u64>) -> String {
    seconds
        .map(|s| format!(" (retry after {s}s)"))
        .unwrap_or_default()
}
