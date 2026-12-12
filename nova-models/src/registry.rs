use crate::errors::ProviderError;
use crate::model_id::{cloud_model_id, parse_model_id, ModelTarget};
use crate::ollama::OllamaProvider;
use crate::provider::ModelProvider;
use crate::types::{ModelInfo, ProviderStatus};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

/// Where a model runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelLocation {
    Local,
    Cloud,
}

/// A model as listed to clients: the provider's metadata plus where it runs.
/// For cloud models `info.name` is the prefixed NOVA id.
#[derive(Debug, Clone, Serialize)]
pub struct ListedModel {
    #[serde(flatten)]
    pub info: ModelInfo,
    pub provider: String,
    pub location: ModelLocation,
}

/// A model id resolved to the provider that serves it.
#[derive(Clone)]
pub struct ResolvedModel {
    pub provider: Arc<dyn ModelProvider>,
    /// The id of the provider (`ollama`, `anthropic`, `custom:…`).
    pub provider_id: String,
    /// The model name the provider itself expects.
    pub model: String,
    pub location: ModelLocation,
}

/// Holds the local provider and the currently active cloud providers.
///
/// The local provider (Ollama) is always present. Cloud providers are only
/// the ones the user enabled and configured; the caller is responsible for
/// checking privacy consent before resolving or listing cloud models.
pub struct ModelRegistry {
    provider: Arc<dyn ModelProvider>,
    cloud: RwLock<BTreeMap<String, Arc<dyn ModelProvider>>>,
}

impl ModelRegistry {
    pub fn new_ollama(base_url: Option<String>) -> Self {
        Self::with_local(Arc::new(OllamaProvider::new(base_url)))
    }

    /// Registry around any local provider (used by tests).
    pub fn with_local(provider: Arc<dyn ModelProvider>) -> Self {
        Self {
            provider,
            cloud: RwLock::new(BTreeMap::new()),
        }
    }

    /// The local provider.
    pub fn provider(&self) -> &dyn ModelProvider {
        &*self.provider
    }

    /// Shared handle to the LOCAL provider for long-running consumers such as
    /// the task planner and the intelligence core. Cloud models are never
    /// handed out here.
    pub fn shared_provider(&self) -> Arc<dyn ModelProvider> {
        Arc::clone(&self.provider)
    }

    /// Replace the set of active cloud providers, keyed by provider id.
    pub fn set_cloud_providers(&self, providers: BTreeMap<String, Arc<dyn ModelProvider>>) {
        *self.cloud.write().unwrap_or_else(|e| e.into_inner()) = providers;
    }

    /// Ids of the active cloud providers.
    pub fn cloud_provider_ids(&self) -> Vec<String> {
        self.cloud
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect()
    }

    pub fn cloud_provider(&self, id: &str) -> Option<Arc<dyn ModelProvider>> {
        self.cloud
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
    }

    /// Resolve a model id. A cloud id whose provider is not active is refused;
    /// there is never a fallback to a different provider.
    pub fn resolve(&self, model_id: &str) -> Result<ResolvedModel, ProviderError> {
        if model_id.trim().is_empty() {
            return Err(ProviderError::InvalidRequest("empty model name".into()));
        }
        match parse_model_id(model_id) {
            ModelTarget::Local(name) => Ok(ResolvedModel {
                provider: self.shared_provider(),
                provider_id: self.provider.provider_name().to_string(),
                model: name.to_string(),
                location: ModelLocation::Local,
            }),
            ModelTarget::Cloud { provider, model } => {
                let handle = self.cloud_provider(provider).ok_or_else(|| {
                    ProviderError::Unavailable(format!(
                        "cloud provider '{provider}' is not turned on"
                    ))
                })?;
                Ok(ResolvedModel {
                    provider: handle,
                    provider_id: provider.to_string(),
                    model: model.to_string(),
                    location: ModelLocation::Cloud,
                })
            }
        }
    }

    pub async fn status(&self) -> ProviderStatus {
        self.provider.status().await
    }

    pub async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        self.provider.list_models().await
    }

    pub async fn show_model(&self, name: &str) -> Result<ModelInfo, ProviderError> {
        self.provider.show_model(name).await
    }

    /// Models of every active cloud provider, with prefixed ids. A provider
    /// that fails is reported in the second value instead of failing the
    /// whole list.
    pub async fn list_cloud_models(&self) -> (Vec<ListedModel>, BTreeMap<String, String>) {
        let providers: Vec<(String, Arc<dyn ModelProvider>)> = self
            .cloud
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(id, p)| (id.clone(), Arc::clone(p)))
            .collect();
        let mut models = Vec::new();
        let mut errors = BTreeMap::new();
        for (id, provider) in providers {
            match provider.list_models().await {
                Ok(list) => models.extend(list.into_iter().map(|mut info| {
                    info.name = cloud_model_id(&id, &info.name);
                    ListedModel {
                        info,
                        provider: id.clone(),
                        location: ModelLocation::Cloud,
                    }
                })),
                Err(error) => {
                    errors.insert(id, error.to_string());
                }
            }
        }
        (models, errors)
    }
}
