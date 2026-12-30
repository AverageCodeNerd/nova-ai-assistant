//! OpenAI provider, also used for OpenRouter and OpenAI-compatible services
//! (Groq, Mistral, Together, LM Studio, …) through the Chat Completions API.
//!
//! See docs/design/cloud-providers.md.

use crate::cloud::{
    build_client, collect_stream, error_from_response, openrouter_error, spawn_sse_stream,
    transport_error, ApiKey, Decoded, SseDecoderState,
};
use crate::errors::ProviderError;
use crate::provider::ModelProvider;
use crate::sse::SseEvent;
use crate::types::*;
use futures_util::stream::BoxStream;
use nova_platform::outbound::{is_loopback_url, validate_api_base_url, NetworkError};
use reqwest::{Client, RequestBuilder, Response, Url};
use serde::Deserialize;
use std::fmt;

pub const OPENAI_BASE_URL: &str = "https://api.openai.com/v1";
pub const OPENROUTER_BASE_URL: &str = "https://openrouter.ai/api/v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flavor {
    OpenAi,
    OpenRouter,
    Compatible,
}

#[derive(Clone)]
pub struct OpenAiProvider {
    flavor: Flavor,
    base_url: String,
    api_key: Option<ApiKey>,
    client: Client,
}

impl fmt::Debug for OpenAiProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenAiProvider")
            .field("flavor", &self.flavor)
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key)
            .finish()
    }
}

impl OpenAiProvider {
    /// Provider for the public OpenAI API.
    pub fn openai(api_key: ApiKey) -> Result<Self, NetworkError> {
        Self::build(Flavor::OpenAi, OPENAI_BASE_URL, Some(api_key))
    }

    /// Provider for the public OpenRouter API.
    pub fn openrouter(api_key: ApiKey) -> Result<Self, NetworkError> {
        Self::openrouter_with_base_url(OPENROUTER_BASE_URL, api_key)
    }

    /// OpenRouter at another address (tests). HTTPS unless loopback.
    pub fn openrouter_with_base_url(base_url: &str, api_key: ApiKey) -> Result<Self, NetworkError> {
        Self::build(Flavor::OpenRouter, base_url, Some(api_key))
    }

    /// Provider for an OpenAI-compatible service. `base_url` is the address
    /// the service documents for its API, usually ending in `/v1`
    /// (for example `https://api.groq.com/openai/v1`). Remote services must use
    /// HTTPS and need a key; a key is optional only for a server on this
    /// computer (for example LM Studio on `http://127.0.0.1:1234/v1`).
    pub fn compatible(base_url: &str, api_key: Option<ApiKey>) -> Result<Self, NetworkError> {
        let provider = Self::build(Flavor::Compatible, base_url, api_key)?;
        if provider.api_key.is_none() {
            let url = Url::parse(&provider.base_url)
                .map_err(|_| NetworkError::InvalidTarget("URL could not be parsed"))?;
            if !is_loopback_url(&url) {
                return Err(NetworkError::InvalidTarget(
                    "an API key is required for remote services",
                ));
            }
        }
        Ok(provider)
    }

    /// OpenAI endpoint at another address (tests, proxies). HTTPS unless loopback.
    pub fn openai_with_base_url(base_url: &str, api_key: ApiKey) -> Result<Self, NetworkError> {
        Self::build(Flavor::OpenAi, base_url, Some(api_key))
    }

    fn build(
        flavor: Flavor,
        base_url: &str,
        api_key: Option<ApiKey>,
    ) -> Result<Self, NetworkError> {
        Ok(Self {
            flavor,
            base_url: validate_api_base_url(base_url)?,
            api_key,
            client: build_client()?,
        })
    }

    fn authed(&self, builder: RequestBuilder) -> RequestBuilder {
        match &self.api_key {
            Some(key) => builder.bearer_auth(key.expose()),
            None => builder,
        }
    }

    async fn response_error(&self, response: Response, model: Option<&str>) -> ProviderError {
        match self.flavor {
            Flavor::OpenRouter => openrouter_error(response, model).await,
            _ => error_from_response(response, model).await,
        }
    }
}

/// Build the Chat Completions request body. System messages stay in place:
/// the API accepts them as ordinary messages.
pub fn completions_body(request: &ChatRequest) -> Result<serde_json::Value, ProviderError> {
    if !request.messages.iter().any(|m| m.role != Role::System) {
        return Err(ProviderError::InvalidRequest(
            "a conversation needs at least one user message".into(),
        ));
    }
    Ok(serde_json::json!({
        "model": request.model,
        "messages": request.messages,
        "stream": true,
    }))
}

/// Interpret one event of a Chat Completions stream.
pub(crate) fn decode_event(event: &SseEvent, state: &mut SseDecoderState) -> Decoded {
    let data = event.data.trim();
    if data == "[DONE]" {
        return Decoded::Done;
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(data) else {
        return Decoded::Error(ProviderError::Stream(
            "unreadable event from provider".into(),
        ));
    };
    if let Some(error) = value.get("error") {
        let message = error
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("provider reported an error");
        return Decoded::Error(ProviderError::Stream(message.to_string()));
    }
    let tokens = |name: &str| value.pointer(name).and_then(|n| n.as_u64());
    if let (Some(input_tokens), Some(output_tokens)) = (
        tokens("/usage/prompt_tokens"),
        tokens("/usage/completion_tokens"),
    ) {
        state.usage = Some(TokenUsage {
            input_tokens,
            output_tokens,
            context_length: None,
        });
    }
    let Some(choice) = value.pointer("/choices/0") else {
        return Decoded::Skip; // usage-only or keep-alive payloads
    };
    if choice
        .get("finish_reason")
        .is_some_and(|reason| !reason.is_null())
    {
        state.finish_seen = true;
    }
    match choice.pointer("/delta/content").and_then(|c| c.as_str()) {
        Some(text) => Decoded::Text(text.to_string()),
        None => Decoded::Skip,
    }
}

#[derive(Deserialize)]
struct ModelsList {
    #[serde(default)]
    data: Vec<OpenAiModel>,
}

#[derive(Deserialize)]
struct OpenAiModel {
    id: String,
    /// Only OpenRouter reports these.
    #[serde(default)]
    supported_parameters: Option<Vec<String>>,
    #[serde(default)]
    context_length: Option<u64>,
}

impl OpenAiModel {
    fn into_info(self) -> ModelInfo {
        let mut capabilities = vec!["completion".to_string()];
        if self
            .supported_parameters
            .is_some_and(|p| p.iter().any(|name| name == "tools"))
        {
            capabilities.push("tools".to_string());
        }
        ModelInfo {
            name: self.id,
            size: None,
            digest: None,
            modified_at: None,
            details: self.context_length.map(|length| ModelDetails {
                context_length: Some(length),
                ..ModelDetails::default()
            }),
            capabilities,
        }
    }
}

#[async_trait::async_trait]
impl ModelProvider for OpenAiProvider {
    fn provider_name(&self) -> &'static str {
        match self.flavor {
            Flavor::OpenAi => "openai",
            Flavor::OpenRouter => "openrouter",
            Flavor::Compatible => "openai_compatible",
        }
    }

    fn base_url(&self) -> &str {
        &self.base_url
    }

    async fn status(&self) -> ProviderStatus {
        let result = match self.check_key().await {
            Ok(()) => self.list_models().await.map(|_| ()),
            Err(e) => Err(e),
        };
        let error = result.err().map(|e| e.to_string());
        ProviderStatus {
            available: error.is_none(),
            provider: self.provider_name().to_string(),
            base_url: self.base_url.clone(),
            error,
        }
    }

    /// OpenRouter's model list is public, so a wrong key would go unnoticed
    /// there. `/key` only answers for a valid one.
    async fn check_key(&self) -> Result<(), ProviderError> {
        if self.flavor != Flavor::OpenRouter {
            return Ok(());
        }
        let response = self
            .authed(self.client.get(format!("{}/key", self.base_url)))
            .send()
            .await
            .map_err(|e| transport_error(e, &self.base_url))?;
        if !response.status().is_success() {
            return Err(self.response_error(response, None).await);
        }
        Ok(())
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        let response = self
            .authed(self.client.get(format!("{}/models", self.base_url)))
            .send()
            .await
            .map_err(|e| transport_error(e, &self.base_url))?;
        if !response.status().is_success() {
            return Err(self.response_error(response, None).await);
        }
        let list: ModelsList = response
            .json()
            .await
            .map_err(|_| ProviderError::Http(NetworkError::Body.to_string()))?;
        let mut models: Vec<ModelInfo> =
            list.data.into_iter().map(OpenAiModel::into_info).collect();
        models.sort_by(|a, b| a.name.cmp(&b.name));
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
        let body = crate::tools::openai_body(&request)?;
        let response = self
            .authed(
                self.client
                    .post(format!("{}/chat/completions", self.base_url)),
            )
            .json(&body)
            .send()
            .await
            .map_err(|e| transport_error(e, &self.base_url))?;
        if !response.status().is_success() {
            return Err(self.response_error(response, Some(&request.model)).await);
        }
        let value: serde_json::Value = response
            .json()
            .await
            .map_err(|_| ProviderError::Http(NetworkError::Body.to_string()))?;
        crate::tools::parse_openai(&value)
    }

    async fn chat_stream(
        &self,
        request: ChatRequest,
    ) -> Result<BoxStream<'static, Result<StreamChunk, ProviderError>>, ProviderError> {
        if request.model.trim().is_empty() {
            return Err(ProviderError::InvalidRequest("empty model name".into()));
        }
        let mut body = completions_body(&request)?;
        // Some compatible services reject options they don't know.
        if self.flavor != Flavor::Compatible {
            body["stream_options"] = serde_json::json!({ "include_usage": true });
        }
        let response = self
            .authed(
                self.client
                    .post(format!("{}/chat/completions", self.base_url)),
            )
            .header(reqwest::header::ACCEPT, "text/event-stream")
            .json(&body)
            .send()
            .await
            .map_err(|e| transport_error(e, &self.base_url))?;
        if !response.status().is_success() {
            return Err(self.response_error(response, Some(&request.model)).await);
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

    fn event(data: &str) -> SseEvent {
        SseEvent {
            event: None,
            data: data.to_string(),
        }
    }

    #[test]
    fn body_keeps_system_messages_and_requires_a_user_turn() {
        let request = ChatRequest {
            model: "gpt-test".into(),
            messages: vec![
                ChatMessage {
                    role: Role::System,
                    content: "Be brief.".into(),
                },
                ChatMessage {
                    role: Role::User,
                    content: "hi".into(),
                },
            ],
            stream: true,
        };
        let body = completions_body(&request).unwrap();
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][1]["content"], "hi");
        assert_eq!(body["stream"], true);

        let only_system = ChatRequest {
            model: "gpt-test".into(),
            messages: vec![ChatMessage {
                role: Role::System,
                content: "x".into(),
            }],
            stream: true,
        };
        assert!(completions_body(&only_system).is_err());
    }

    #[test]
    fn stream_events_decode_to_text_done_and_errors() {
        let mut state = SseDecoderState::default();
        assert!(matches!(
            decode_event(&event(r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":""}}]}"#), &mut state),
            Decoded::Text(t) if t.is_empty()
        ));
        assert!(matches!(
            decode_event(&event(r#"{"choices":[{"index":0,"delta":{"content":"Hel"}}]}"#), &mut state),
            Decoded::Text(t) if t == "Hel"
        ));
        assert!(!state.finish_seen);
        assert!(matches!(
            decode_event(
                &event(r#"{"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#),
                &mut state
            ),
            Decoded::Skip
        ));
        assert!(state.finish_seen);
        assert!(matches!(
            decode_event(
                &event(r#"{"choices":[],"usage":{"total_tokens":5}}"#),
                &mut state
            ),
            Decoded::Skip
        ));
        assert!(state.usage.is_none(), "partial counts are ignored");
        decode_event(
            &event(r#"{"choices":[],"usage":{"prompt_tokens":12,"completion_tokens":5}}"#),
            &mut state,
        );
        let usage = state.usage.unwrap();
        assert_eq!((usage.input_tokens, usage.output_tokens), (12, 5));
        assert!(matches!(
            decode_event(&event("[DONE]"), &mut state),
            Decoded::Done
        ));
        assert!(matches!(
            decode_event(&event(r#"{"error":{"message":"context too long"}}"#), &mut state),
            Decoded::Error(ProviderError::Stream(m)) if m == "context too long"
        ));
    }

    #[test]
    fn compatible_services_need_a_key_unless_local() {
        assert!(OpenAiProvider::compatible("http://127.0.0.1:1234/v1", None).is_ok());
        assert!(matches!(
            OpenAiProvider::compatible("https://openrouter.ai/api/v1", None),
            Err(NetworkError::InvalidTarget(
                "an API key is required for remote services"
            ))
        ));
        let remote = OpenAiProvider::compatible(
            "https://openrouter.ai/api/v1/",
            Some(ApiKey::new("sk-or-secret").unwrap()),
        )
        .unwrap();
        assert_eq!(remote.base_url(), "https://openrouter.ai/api/v1");
        assert_eq!(remote.provider_name(), "openai_compatible");
        assert!(OpenAiProvider::compatible(
            "http://openrouter.ai/api/v1",
            Some(ApiKey::new("k").unwrap())
        )
        .is_err());
    }

    #[test]
    fn debug_output_redacts_the_key() {
        let provider = OpenAiProvider::openai(ApiKey::new("sk-proj-secret").unwrap()).unwrap();
        let debug = format!("{provider:?}");
        assert!(!debug.contains("sk-proj-secret"));
        assert_eq!(provider.base_url(), "https://api.openai.com/v1");
        assert_eq!(provider.provider_name(), "openai");
    }
}
