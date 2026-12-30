//! Pieces shared by the cloud providers (Anthropic, OpenAI and
//! OpenAI-compatible services): API keys, HTTP error mapping, and turning an
//! SSE response into NOVA's `StreamChunk` stream.

use crate::errors::ProviderError;
use crate::sse::{SseDecoder, SseEvent};
use crate::types::{ChatMessage, ChatResponse, Role, StreamChunk, TokenUsage};
use futures_util::stream::BoxStream;
use futures_util::StreamExt;
use nova_platform::outbound::{NetworkError, OutboundPolicy};
use reqwest::{Client, Response, StatusCode};
use std::fmt;
use std::time::Duration;

/// Longest provider error message passed on to the user.
const MAX_ERROR_MESSAGE: usize = 300;

/// An API key for a cloud provider.
///
/// It cannot be printed: `Debug` and `Display` are redacted, so the key never
/// reaches logs, error messages, or API responses by accident.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(String);

impl ApiKey {
    /// Accept a key after trimming surrounding whitespace. Keys are sent in an
    /// HTTP header, so empty keys and keys with whitespace or control
    /// characters are rejected.
    pub fn new(key: impl Into<String>) -> Result<Self, ProviderError> {
        let key = key.into().trim().to_string();
        if key.is_empty() {
            return Err(ProviderError::InvalidRequest("API key is empty".into()));
        }
        if key.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(ProviderError::InvalidRequest(
                "API key contains spaces or control characters".into(),
            ));
        }
        Ok(Self(key))
    }

    /// The last four characters, for "Key saved …a1b2" style display.
    pub fn hint(&self) -> String {
        let chars: Vec<char> = self.0.chars().collect();
        let tail: String = chars[chars.len().saturating_sub(4)..].iter().collect();
        format!("…{tail}")
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }

    /// The raw key, only for writing it to NOVA's owner-only key file.
    /// Never use this for display, logging, or API responses.
    pub fn expose_for_storage(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(<redacted>)")
    }
}

impl fmt::Display for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// HTTP client for a cloud provider under NOVA's shared rustls policy.
pub(crate) fn build_client() -> Result<Client, NetworkError> {
    OutboundPolicy::default()
        .with_request_timeout(Duration::from_secs(300))
        .build_client()
}

pub(crate) fn transport_error(error: reqwest::Error, base_url: &str) -> ProviderError {
    ProviderError::Unavailable(NetworkError::from_reqwest(&error, base_url).to_string())
}

/// Map a non-success provider response to a `ProviderError`.
///
/// Auth failures get a fixed message: some providers echo part of the key in
/// their 401 text, and it must not travel further.
pub(crate) async fn error_from_response(response: Response, model: Option<&str>) -> ProviderError {
    let status = response.status();
    let retry_after = response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    let body = response.text().await.unwrap_or_default();
    error_from_status(status, retry_after, &body, model)
}

pub(crate) fn error_from_status(
    status: StatusCode,
    retry_after: Option<u64>,
    body: &str,
    model: Option<&str>,
) -> ProviderError {
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
            ProviderError::Auth(format!("the provider rejected the API key (http {status})"))
        }
        StatusCode::TOO_MANY_REQUESTS => ProviderError::RateLimited(retry_after),
        StatusCode::NOT_FOUND => match model {
            Some(model) => ProviderError::ModelNotFound(model.to_string()),
            None => ProviderError::Http(format!("http {status}")),
        },
        StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY => {
            ProviderError::InvalidRequest(
                provider_message(body).unwrap_or_else(|| format!("http {status}")),
            )
        }
        _ => match provider_message(body) {
            Some(message) => ProviderError::Http(format!("http {status}: {message}")),
            None => ProviderError::Http(format!("http {status}")),
        },
    }
}

/// Like `error_from_response`, for OpenRouter. Its 403 and 404 usually are
/// not about the key or a missing model (moderation, budget limits, no host
/// that supports tools), so its own explanation is passed on.
pub(crate) async fn openrouter_error(response: Response, model: Option<&str>) -> ProviderError {
    let status = response.status();
    if !matches!(
        status,
        StatusCode::PAYMENT_REQUIRED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
    ) {
        return error_from_response(response, model).await;
    }
    let body = response.text().await.unwrap_or_default();
    match (status, provider_message(&body)) {
        (StatusCode::PAYMENT_REQUIRED, message) => ProviderError::Http(format!(
            "OpenRouter needs more credits or a higher key limit: {}",
            message.unwrap_or_else(|| format!("http {status}"))
        )),
        (_, Some(message)) => ProviderError::Http(format!("OpenRouter: {message}")),
        (_, None) => error_from_status(status, None, &body, model),
    }
}

/// Extract `error.message` (the shape both Anthropic and OpenAI use),
/// shortened for display.
pub(crate) fn provider_message(body: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let message = value
        .pointer("/error/message")
        .and_then(|m| m.as_str())
        .or_else(|| value.get("message").and_then(|m| m.as_str()))?
        .trim();
    if message.is_empty() {
        return None;
    }
    Some(truncate(message, MAX_ERROR_MESSAGE))
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut short: String = text.chars().take(max).collect();
    short.push('…');
    short
}

/// What a provider-specific decoder makes of one SSE event.
pub(crate) enum Decoded {
    /// Text to append to the reply.
    Text(String),
    /// The reply is complete.
    Done,
    /// The provider reported an error inside the stream.
    Error(ProviderError),
    /// Nothing for the user (pings, metadata).
    Skip,
}

/// Drive an SSE response on a background task and expose it as NOVA chunks.
///
/// `decode` interprets each event. The stream ends with exactly one
/// `done: true` chunk, or with an error if the connection closes before the
/// provider said it was finished. Dropping the returned stream stops the
/// task and closes the connection (used for cancellation).
pub(crate) fn spawn_sse_stream<F>(
    response: Response,
    model: String,
    base_url: String,
    mut decode: F,
) -> BoxStream<'static, Result<StreamChunk, ProviderError>>
where
    F: FnMut(&SseEvent, &mut SseDecoderState) -> Decoded + Send + 'static,
{
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<StreamChunk, ProviderError>>(64);
    tokio::spawn(async move {
        let mut bytes = response.bytes_stream();
        let mut decoder = SseDecoder::new();
        let mut state = SseDecoderState::default();
        let chunk = |content: String, done: bool| StreamChunk {
            model: model.clone(),
            content,
            done,
            usage: None,
        };

        loop {
            // Stop as soon as the consumer drops the stream (cancel), even
            // while the provider is only sending keep-alives.
            let next = tokio::select! {
                next = bytes.next() => next,
                _ = tx.closed() => return,
            };
            let (events, eof) = match next {
                Some(Ok(data)) => (decoder.push(&data), false),
                Some(Err(error)) => {
                    let failure = NetworkError::from_reqwest(&error, &base_url);
                    let _ = tx
                        .send(Err(ProviderError::Stream(failure.to_string())))
                        .await;
                    return;
                }
                None => (decoder.finish().into_iter().collect::<Vec<_>>(), true),
            };
            for event in &events {
                let item = match decode(event, &mut state) {
                    Decoded::Text(text) if text.is_empty() => continue,
                    Decoded::Text(text) => Ok(chunk(text, false)),
                    Decoded::Skip => continue,
                    Decoded::Done => {
                        let mut last = chunk(String::new(), true);
                        last.usage = state.usage;
                        let _ = tx.send(Ok(last)).await;
                        return;
                    }
                    Decoded::Error(error) => {
                        let _ = tx.send(Err(error)).await;
                        return;
                    }
                };
                if tx.send(item).await.is_err() {
                    return; // consumer dropped the stream: cancel
                }
            }
            if eof {
                let end = if state.finish_seen {
                    let mut last = chunk(String::new(), true);
                    last.usage = state.usage;
                    Ok(last)
                } else {
                    Err(ProviderError::Stream(
                        "connection closed before the reply was complete".into(),
                    ))
                };
                let _ = tx.send(end).await;
                return;
            }
        }
    });
    Box::pin(tokio_stream::wrappers::ReceiverStream::new(rx))
}

/// Small amount of per-stream state a decoder may record.
#[derive(Debug, Default)]
pub(crate) struct SseDecoderState {
    /// The provider signalled a finish reason (OpenAI-compatible servers that
    /// close the connection without a final `[DONE]`).
    pub finish_seen: bool,
    /// Token counts reported so far.
    pub usage: Option<TokenUsage>,
}

/// Collect a chunk stream into a single non-streaming response.
pub(crate) async fn collect_stream(
    mut stream: BoxStream<'static, Result<StreamChunk, ProviderError>>,
    model: String,
) -> Result<ChatResponse, ProviderError> {
    let mut content = String::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        content.push_str(&chunk.content);
        if chunk.done {
            break;
        }
    }
    Ok(ChatResponse {
        model,
        message: ChatMessage {
            role: Role::Assistant,
            content,
        },
        done: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_key_is_never_printed() {
        let key = ApiKey::new("  sk-test-secret-a1b2 ").unwrap();
        assert_eq!(format!("{key:?}"), "ApiKey(<redacted>)");
        assert_eq!(format!("{key}"), "<redacted>");
        assert_eq!(key.hint(), "…a1b2");
        assert_eq!(key.expose(), "sk-test-secret-a1b2");
    }

    #[test]
    fn api_key_rejects_empty_and_header_breaking_values() {
        assert!(ApiKey::new("   ").is_err());
        assert!(ApiKey::new("sk-abc\r\nX-Injected: 1").is_err());
        assert!(ApiKey::new("sk abc").is_err());
        assert_eq!(ApiKey::new("ab").unwrap().hint(), "…ab");
    }

    #[test]
    fn statuses_map_to_specific_errors_without_leaking_auth_text() {
        let auth = error_from_status(
            StatusCode::UNAUTHORIZED,
            None,
            r#"{"error":{"message":"Incorrect API key provided: sk-abc***xyz"}}"#,
            None,
        );
        match auth {
            ProviderError::Auth(message) => assert!(!message.contains("sk-")),
            other => panic!("expected auth error, got {other:?}"),
        }
        assert!(matches!(
            error_from_status(StatusCode::TOO_MANY_REQUESTS, Some(7), "", None),
            ProviderError::RateLimited(Some(7))
        ));
        assert!(matches!(
            error_from_status(StatusCode::NOT_FOUND, None, "", Some("gpt-x")),
            ProviderError::ModelNotFound(m) if m == "gpt-x"
        ));
        assert!(matches!(
            error_from_status(
                StatusCode::BAD_REQUEST,
                None,
                r#"{"type":"error","error":{"type":"invalid_request_error","message":"max_tokens too large"}}"#,
                None
            ),
            ProviderError::InvalidRequest(m) if m == "max_tokens too large"
        ));
        assert!(matches!(
            error_from_status(StatusCode::BAD_GATEWAY, None, "<html>", None),
            ProviderError::Http(m) if m == "http 502 Bad Gateway"
        ));
    }

    #[test]
    fn long_provider_messages_are_shortened() {
        let body = format!(r#"{{"error":{{"message":"{}"}}}}"#, "x".repeat(1000));
        let message = provider_message(&body).unwrap();
        assert_eq!(message.chars().count(), MAX_ERROR_MESSAGE + 1);
        assert!(message.ends_with('…'));
    }
}
