use crate::ollama::OllamaProvider;
use crate::provider::ModelProvider;
use crate::types::{ModelInfo, ProviderStatus};
use std::sync::Arc;

/// Holds the active provider and cached model list.
pub struct ModelRegistry {
    provider: Arc<dyn ModelProvider>,
}

impl ModelRegistry {
    pub fn new_ollama(base_url: Option<String>) -> Self {
        Self {
            provider: Arc::new(OllamaProvider::new(base_url)),
        }
    }

    pub fn provider(&self) -> &dyn ModelProvider {
        &*self.provider
    }

    /// Shared provider handle for long-running consumers such as the task planner.
    pub fn shared_provider(&self) -> Arc<dyn ModelProvider> {
        Arc::clone(&self.provider)
    }

    pub async fn status(&self) -> ProviderStatus {
        self.provider.status().await
    }

    pub async fn list_models(&self) -> Result<Vec<ModelInfo>, crate::errors::ProviderError> {
        self.provider.list_models().await
    }

    pub async fn show_model(&self, name: &str) -> Result<ModelInfo, crate::errors::ProviderError> {
        self.provider.show_model(name).await
    }
}
