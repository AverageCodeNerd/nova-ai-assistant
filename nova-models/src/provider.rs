use crate::errors::ProviderError;
use crate::types::{
    ChatRequest, ChatResponse, ModelInfo, ProviderStatus, PullProgress, StreamChunk,
    ToolChatRequest, ToolChatResponse,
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

    /// Check the stored credentials with the provider. Only needed where
    /// listing models does not already prove the key works.
    async fn check_key(&self) -> Result<(), ProviderError> {
        Ok(())
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError>;

    async fn show_model(&self, name: &str) -> Result<ModelInfo, ProviderError>;

    /// Version of the inference server, when it reports one.
    async fn version(&self) -> Option<String> {
        None
    }

    /// Download a model. Dropping the stream stops the download.
    async fn pull_model(
        &self,
        name: &str,
    ) -> Result<BoxStream<'static, Result<PullProgress, ProviderError>>, ProviderError> {
        let _ = name;
        Err(ProviderError::InvalidRequest(
            "this provider can't download models".to_string(),
        ))
    }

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
