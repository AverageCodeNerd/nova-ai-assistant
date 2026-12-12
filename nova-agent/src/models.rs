use crate::providers::ProviderStore;
use nova_models::{ModelInfo, ModelRegistry, ProviderStatus};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

/// Holds the model registry and tracks the active generation task for cancellation.
#[derive(Clone)]
pub struct ModelManager {
    pub registry: Arc<ModelRegistry>,
    pub active_task: Arc<Mutex<Option<JoinHandle<()>>>>,
    /// True while the active generation streams from a cloud provider, so
    /// withdrawing cloud consent can stop it immediately.
    pub active_is_cloud: Arc<AtomicBool>,
    /// Optional cloud provider settings and keys. `None` when the engine was
    /// built without a providers directory (cloud models then stay off).
    pub providers: Option<Arc<ProviderStore>>,
    /// Last error per cloud provider (build or listing failures). Never
    /// contains keys.
    pub provider_errors: Arc<RwLock<BTreeMap<String, String>>>,
}

impl ModelManager {
    pub fn new(base_url: Option<String>) -> Self {
        Self {
            registry: Arc::new(ModelRegistry::new_ollama(base_url)),
            active_task: Arc::new(Mutex::new(None)),
            active_is_cloud: Arc::new(AtomicBool::new(false)),
            providers: None,
            provider_errors: Arc::new(RwLock::new(BTreeMap::new())),
        }
    }

    /// Attach provider storage and activate the enabled cloud providers.
    pub fn with_provider_store(mut self, store: Arc<ProviderStore>) -> Self {
        self.providers = Some(store);
        self.reload_cloud_providers();
        self
    }

    /// Rebuild the registry's cloud providers from the stored settings.
    pub fn reload_cloud_providers(&self) {
        let Some(store) = &self.providers else {
            return;
        };
        let (providers, errors) = store.build_enabled();
        self.registry.set_cloud_providers(providers);
        *self
            .provider_errors
            .write()
            .unwrap_or_else(|e| e.into_inner()) = errors;
    }

    pub fn record_provider_errors(&self, errors: BTreeMap<String, String>) {
        let mut current = self
            .provider_errors
            .write()
            .unwrap_or_else(|e| e.into_inner());
        for id in self.registry.cloud_provider_ids() {
            current.remove(&id);
        }
        current.extend(errors);
    }

    pub fn provider_error(&self, id: &str) -> Option<String> {
        self.provider_errors
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
    }

    /// Stop the active generation if it is streaming from a cloud provider.
    pub async fn abort_cloud_generation(&self) -> bool {
        if !self.active_is_cloud.load(Ordering::SeqCst) {
            return false;
        }
        let mut guard = self.active_task.lock().await;
        if let Some(handle) = guard.take() {
            handle.abort();
        }
        self.active_is_cloud.store(false, Ordering::SeqCst);
        true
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
