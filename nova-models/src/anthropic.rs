//! Anthropic (Claude) provider using the Messages API.
//!
//! Not wired into the engine yet: see docs/design/cloud-providers.md.

use crate::cloud::{
    build_client, collect_stream, error_from_response, spawn_sse_stream, transport_error, ApiKey,
    Decoded, SseDecoderState,
};
use crate::errors::ProviderError;
use crate::provider::ModelProvider;
use crate::sse::SseEvent;
use crate::types::*;
use futures_util::stream::BoxStream;
use nova_platform::outbound::{validate_api_base_url, NetworkError};
use reqwest::{Client, RequestBuilder};
use serde::Deserialize;
use std::fmt;

pub const ANTHROPIC_BASE_URL: &str = "https://api.anthropic.com";
const ANTHROPIC_VERSION: &str = "2023-06-01";
/// The Messages API requires `max_tokens`.
pub const DEFAULT_MAX_TOKENS: u32 = 4096;

#[derive(Clone)]
pub struct AnthropicProvider {
    base_url: String,
    api_key: ApiKey,
    max_tokens: u32,
    client: Client,
}

impl fmt::Debug for AnthropicProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnthropicProvider")
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key)
            .field("max_tokens", &self.max_tokens)
            .finish()
    }
}

impl AnthropicProvider {
    /// Provider for the public Anthropic API.
    pub fn new(api_key: ApiKey) -> Result<Self, NetworkError> {
        Self::with_base_url(ANTHROPIC_BASE_URL, api_key)
    }

    /// Provider for another Anthropic-compatible endpoint (and tests). The URL
    /// must be HTTPS unless it is loopback.
    pub fn with_base_url(base_url: &str, api_key: ApiKey) -> Result<Self, NetworkError> {
        Ok(Self {
            base_url: validate_api_base_url(base_url)?,
            api_key,
            max_tokens: DEFAULT_MAX_TOKENS,
            client: build_client()?,
        })
    }

    pub fn with_max_tokens(mut self, max_tokens: u32) -> Self {
        self.max_tokens = max_tokens.max(1);
        self
    }

    fn authed(&self, builder: RequestBuilder) -> RequestBuilder {
        builder
            .header("x-api-key", self.api_key.expose())
            .header("anthropic-version", ANTHROPIC_VERSION)
    }
}

/// Build the Messages API request body.
///
/// Anthropic takes the system prompt as a top-level field, so every `System`
/// message (including NOVA's memory-context message) is merged into it, in
/// order. At least one user or assistant message is required.
pub fn messages_body(
    request: &ChatRequest,
    max_tokens: u32,
) -> Result<serde_json::Value, ProviderError> {
    let system: Vec<&str> = request
        .messages
        .iter()
        .filter(|m| m.role == Role::System)
        .map(|m| m.content.as_str())
        .collect();
    let messages: Vec<serde_json::Value> = request
        .messages
        .iter()
        .filter(|m| m.role != Role::System)
        .map(|m| serde_json::json!({ "role": m.role, "content": m.content }))
        .collect();
    if messages.is_empty() {
        return Err(ProviderError::InvalidRequest(
            "a conversation needs at least one user message".into(),
        ));
    }
    let mut body = serde_json::json!({
        "model": request.model,
        "max_tokens": max_tokens,
        "messages": messages,
        "stream": true,
    });
    if !system.is_empty() {
        body["system"] = serde_json::Value::String(system.join("\n\n"));
    }
    Ok(body)
}

/// Interpret one event of a Messages API stream.
pub(crate) fn decode_event(event: &SseEvent, state: &mut SseDecoderState) -> Decoded {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&event.data) else {
        return Decoded::Error(ProviderError::Stream(
            "unreadable event from provider".into(),
        ));
    };
    match value.get("type").and_then(|t| t.as_str()) {
        Some("content_block_delta") => {
            match value.pointer("/delta/type").and_then(|t| t.as_str()) {
                Some("text_delta") => Decoded::Text(
                    value
                        .pointer("/delta/text")
                        .and_then(|t| t.as_str())
                        .unwrap_or_default()
                        .to_string(),
                ),
                _ => Decoded::Skip, // thinking / tool-input deltas are not shown in v1
            }
        }
        Some("message_start") => {
            // Cached parts of the prompt are counted separately.
            let input_tokens = [
                "input_tokens",
                "cache_read_input_tokens",
                "cache_creation_input_tokens",
            ]
            .iter()
            .filter_map(|name| value.pointer("/message/usage")?.get(name)?.as_u64())
            .sum();
            if input_tokens > 0 {
                state.usage = Some(TokenUsage {
                    input_tokens,
                    ..TokenUsage::default()
                });
            }
            Decoded::Skip
        }
        Some("message_delta") => {
            let output = value
                .pointer("/usage/output_tokens")
                .and_then(|n| n.as_u64());
            if let (Some(usage), Some(output)) = (state.usage.as_mut(), output) {
                usage.output_tokens = output;
            }
            Decoded::Skip
        }
        Some("message_stop") => Decoded::Done,
        Some("error") => {
            let message = value
                .pointer("/error/message")
                .and_then(|m| m.as_str())
                .unwrap_or("provider reported an error");
            match value.pointer("/error/type").and_then(|t| t.as_str()) {
                Some("rate_limit_error") => Decoded::Error(ProviderError::RateLimited(None)),
                Some("authentication_error") | Some("permission_error") => Decoded::Error(
                    ProviderError::Auth("the provider rejected the API key".into()),
                ),
                _ => Decoded::Error(ProviderError::Stream(message.to_string())),
            }
        }
        _ => Decoded::Skip, // content_block_start/stop, ping
    }
}

#[derive(Deserialize)]
struct ModelsPage {
    #[serde(default)]
    data: Vec<AnthropicModel>,
    #[serde(default)]
    has_more: bool,
    #[serde(default)]
    last_id: Option<String>,
}

#[derive(Deserialize)]
struct AnthropicModel {
    id: String,
    #[serde(default)]
    created_at: Option<String>,
}

#[async_trait::async_trait]
impl ModelProvider for AnthropicProvider {
    fn provider_name(&self) -> &'static str {
        "anthropic"
    }

    fn base_url(&self) -> &str {
        &self.base_url
    }

    async fn status(&self) -> ProviderStatus {
        let error = self.list_models().await.err().map(|e| e.to_string());
        ProviderStatus {
            available: error.is_none(),
            provider: self.provider_name().to_string(),
            base_url: self.base_url.clone(),
            error,
        }
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        let mut models = Vec::new();
        let mut after: Option<String> = None;
        // Bounded paging: the account's model list is small.
        for _ in 0..10 {
            let mut request = self
                .client
                .get(format!("{}/v1/models", self.base_url))
                .query(&[("limit", "1000")]);
            if let Some(after_id) = &after {
                request = request.query(&[("after_id", after_id.as_str())]);
            }
            let response = self
                .authed(request)
                .send()
                .await
                .map_err(|e| transport_error(e, &self.base_url))?;
            if !response.status().is_success() {
                return Err(error_from_response(response, None).await);
            }
            let page: ModelsPage = response
                .json()
                .await
                .map_err(|_| ProviderError::Http(NetworkError::Body.to_string()))?;
            models.extend(page.data.into_iter().map(|m| ModelInfo {
                name: m.id,
                size: None,
                digest: None,
                modified_at: m.created_at,
                details: None,
                capabilities: vec!["completion".to_string()],
            }));
            match (page.has_more, page.last_id) {
                (true, Some(last)) => after = Some(last),
                _ => break,
            }
        }
        Ok(models)
    }

    async fn show_model(&self, name: &str) -> Result<ModelInfo, ProviderError> {
        if name.trim().is_empty() {
            return Err(ProviderError::InvalidRequest("empty model name".into()));
        }
        self.list_models()
            .await?
            .into_iter()
            .find(|m| m.name == name)
            .ok_or_else(|| ProviderError::ModelNotFound(name.to_string()))
    }

    async fn chat(&self, request: ChatRequest) -> Result<ChatResponse, ProviderError> {
        let model = request.model.clone();
        collect_stream(self.chat_stream(request).await?, model).await
    }

    async fn chat_with_tools(
        &self,
        request: ToolChatRequest,
    ) -> Result<ToolChatResponse, ProviderError> {
        let body = crate::tools::anthropic_body(&request, self.max_tokens)?;
        let response = self
            .authed(self.client.post(format!("{}/v1/messages", self.base_url)))
            .json(&body)
            .send()
            .await
            .map_err(|e| transport_error(e, &self.base_url))?;
        if !response.status().is_success() {
            return Err(error_from_response(response, Some(&request.model)).await);
        }
        let value: serde_json::Value = response
            .json()
            .await
            .map_err(|_| ProviderError::Http(NetworkError::Body.to_string()))?;
        crate::tools::parse_anthropic(&value)
    }

    async fn chat_stream(
        &self,
        request: ChatRequest,
    ) -> Result<BoxStream<'static, Result<StreamChunk, ProviderError>>, ProviderError> {
        if request.model.trim().is_empty() {
            return Err(ProviderError::InvalidRequest("empty model name".into()));
        }
        let body = messages_body(&request, self.max_tokens)?;
        let response = self
            .authed(self.client.post(format!("{}/v1/messages", self.base_url)))
            .header(reqwest::header::ACCEPT, "text/event-stream")
            .json(&body)
            .send()
            .await
            .map_err(|e| transport_error(e, &self.base_url))?;
        if !response.status().is_success() {
            return Err(error_from_response(response, Some(&request.model)).await);
        }
        Ok(spawn_sse_stream(
            response,
            request.model,
            self.base_url.clone(),
            decode_event,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(role: Role, content: &str) -> ChatMessage {
        ChatMessage {
            role,
            content: content.to_string(),
        }
    }

    fn event(data: &str) -> SseEvent {
        SseEvent {
            event: None,
            data: data.to_string(),
        }
    }

    #[test]
    fn system_messages_move_to_the_top_level_field() {
        let request = ChatRequest {
            model: "claude-test".into(),
            messages: vec![
                msg(Role::System, "Be brief."),
                msg(Role::User, "hi"),
                msg(Role::Assistant, "hello"),
                msg(Role::System, "Relevant memory: likes Rust."),
                msg(Role::User, "and?"),
            ],
            stream: true,
        };
        let body = messages_body(&request, 512).unwrap();
        assert_eq!(body["system"], "Be brief.\n\nRelevant memory: likes Rust.");
        assert_eq!(body["max_tokens"], 512);
        assert_eq!(body["stream"], true);
        let roles: Vec<&str> = body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["role"].as_str().unwrap())
            .collect();
        assert_eq!(roles, vec!["user", "assistant", "user"]);
    }

    #[test]
    fn no_system_field_without_system_messages_and_empty_chats_are_rejected() {
        let request = ChatRequest {
            model: "claude-test".into(),
            messages: vec![msg(Role::User, "hi")],
            stream: true,
        };
        assert!(messages_body(&request, 1).unwrap().get("system").is_none());

        let only_system = ChatRequest {
            model: "claude-test".into(),
            messages: vec![msg(Role::System, "x")],
            stream: true,
        };
        assert!(matches!(
            messages_body(&only_system, 1),
            Err(ProviderError::InvalidRequest(_))
        ));
    }

    #[test]
    fn stream_events_decode_to_text_done_and_errors() {
        let mut state = SseDecoderState::default();
        assert!(matches!(
            decode_event(
                &event(r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hi"}}"#),
                &mut state
            ),
            Decoded::Text(t) if t == "Hi"
        ));
        assert!(matches!(
            decode_event(
                &event(
                    r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"…"}}"#
                ),
                &mut state
            ),
            Decoded::Skip
        ));
        assert!(matches!(
            decode_event(&event(r#"{"type":"ping"}"#), &mut state),
            Decoded::Skip
        ));
        assert!(matches!(
            decode_event(&event(r#"{"type":"message_stop"}"#), &mut state),
            Decoded::Done
        ));
        assert!(matches!(
            decode_event(
                &event(r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#),
                &mut state
            ),
            Decoded::Error(ProviderError::Stream(m)) if m == "Overloaded"
        ));
        assert!(matches!(
            decode_event(
                &event(
                    r#"{"type":"error","error":{"type":"rate_limit_error","message":"slow down"}}"#
                ),
                &mut state
            ),
            Decoded::Error(ProviderError::RateLimited(None))
        ));
        assert!(matches!(
            decode_event(&event("not json"), &mut state),
            Decoded::Error(_)
        ));
    }

    #[test]
    fn debug_output_redacts_the_key() {
        let provider = AnthropicProvider::new(ApiKey::new("sk-ant-secret").unwrap()).unwrap();
        let debug = format!("{provider:?}");
        assert!(!debug.contains("sk-ant-secret"));
        assert!(debug.contains("<redacted>"));
        assert_eq!(provider.base_url(), "https://api.anthropic.com");
    }
}
