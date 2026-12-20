use crate::errors::ProviderError;
use crate::types::{
    ChatRequest, ChatResponse, ModelInfo, ProviderStatus, StreamChunk, ToolChatRequest,
    ToolChatResponse,
};
use futures_util::stream::BoxStream;

/// Abstraction over a local inference provider.
/// Implemented by Ollama and future engines.
use async_trait::async_trait;

#[async_trait]
pub trait ModelProvider: Send + Sync {
    fn provider_name(&self) -> &'static str;
    fn base_url(&self) -> &str;

    async fn status(&self) -> ProviderStatus;

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError>;

    async fn show_model(&self, name: &str) -> Result<ModelInfo, ProviderError>;

    /// Non-streaming chat completion.
    async fn chat(&self, request: ChatRequest) -> Result<ChatResponse, ProviderError>;

    /// Streaming chat completion. Caller drives the stream.
    async fn chat_stream(
        &self,
        request: ChatRequest,
    ) -> Result<BoxStream<'static, Result<StreamChunk, ProviderError>>, ProviderError>;

    /// Non-streaming chat where the model may call the offered tools. Providers
    /// without tool support keep this default.
    async fn chat_with_tools(
        &self,
        request: ToolChatRequest,
    ) -> Result<ToolChatResponse, ProviderError> {
        let _ = request;
        Err(ProviderError::InvalidRequest(
            "this provider does not support tool calling".to_string(),
        ))
    }
}
