use nova_models::{ModelInfo, ModelRegistry, ProviderStatus};
use std::sync::Arc;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

/// Holds the model registry and tracks the active generation task for cancellation.
#[derive(Clone)]
pub struct ModelManager {
    pub registry: Arc<ModelRegistry>,
    pub active_task: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl ModelManager {
    pub fn new(base_url: Option<String>) -> Self {
        Self {
            registry: Arc::new(ModelRegistry::new_ollama(base_url)),
            active_task: Arc::new(Mutex::new(None)),
        }
    }

    pub async fn status(&self) -> ProviderStatus {
        self.registry.status().await
    }

    pub async fn list_models(&self) -> Result<Vec<ModelInfo>, nova_models::ProviderError> {
        self.registry.list_models().await
    }

    pub async fn show_model(&self, name: &str) -> Result<ModelInfo, nova_models::ProviderError> {
        self.registry.show_model(name).await
    }
}
