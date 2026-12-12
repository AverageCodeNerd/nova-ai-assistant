use futures_util::stream::BoxStream;
use nova_models::{
    ChatRequest, ChatResponse, ModelInfo, ModelLocation, ModelProvider, ModelRegistry,
    ProviderError, ProviderStatus, StreamChunk,
};
use std::collections::BTreeMap;
use std::sync::Arc;

struct Fake {
    name: &'static str,
    models: Result<Vec<&'static str>, &'static str>,
}

fn info(name: &str) -> ModelInfo {
    ModelInfo {
        name: name.to_string(),
        size: None,
        digest: None,
        modified_at: None,
        details: None,
        capabilities: Vec::new(),
    }
}

#[async_trait::async_trait]
impl ModelProvider for Fake {
    fn provider_name(&self) -> &'static str {
        self.name
    }
    fn base_url(&self) -> &str {
        "http://127.0.0.1:1"
    }
    async fn status(&self) -> ProviderStatus {
        ProviderStatus {
            available: true,
            provider: self.name.into(),
            base_url: self.base_url().into(),
            error: None,
        }
    }
    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        match &self.models {
            Ok(names) => Ok(names.iter().map(|n| info(n)).collect()),
            Err(message) => Err(ProviderError::Unavailable(message.to_string())),
        }
    }
    async fn show_model(&self, name: &str) -> Result<ModelInfo, ProviderError> {
        Ok(info(name))
    }
    async fn chat(&self, _: ChatRequest) -> Result<ChatResponse, ProviderError> {
        Err(ProviderError::Unavailable("not used".into()))
    }
    async fn chat_stream(
        &self,
        _: ChatRequest,
    ) -> Result<BoxStream<'static, Result<StreamChunk, ProviderError>>, ProviderError> {
        Err(ProviderError::Unavailable("not used".into()))
    }
}

fn registry() -> ModelRegistry {
    ModelRegistry::with_local(Arc::new(Fake {
        name: "ollama",
        models: Ok(vec!["qwen2.5:7b"]),
    }))
}

fn cloud(
    entries: Vec<(&str, Result<Vec<&'static str>, &'static str>)>,
) -> BTreeMap<String, Arc<dyn ModelProvider>> {
    entries
        .into_iter()
        .map(|(id, models)| {
            let provider: Arc<dyn ModelProvider> = Arc::new(Fake {
                name: "cloud",
                models,
            });
            (id.to_string(), provider)
        })
        .collect()
}

#[test]
fn plain_names_resolve_to_the_local_provider() {
    let registry = registry();
    let resolved = registry.resolve("qwen2.5:7b").unwrap();
    assert_eq!(resolved.location, ModelLocation::Local);
    assert_eq!(resolved.provider_id, "ollama");
    assert_eq!(resolved.model, "qwen2.5:7b");
    assert!(registry.resolve("  ").is_err());
}

#[test]
fn cloud_ids_need_an_active_provider_and_never_fall_back() {
    let registry = registry();
    assert!(matches!(
        registry.resolve("anthropic/claude-test"),
        Err(ProviderError::Unavailable(m)) if m.contains("not turned on")
    ));

    registry.set_cloud_providers(cloud(vec![("anthropic", Ok(vec!["claude-test"]))]));
    let resolved = registry.resolve("anthropic/claude-test").unwrap();
    assert_eq!(resolved.location, ModelLocation::Cloud);
    assert_eq!(resolved.provider_id, "anthropic");
    assert_eq!(resolved.model, "claude-test");
    assert!(registry.resolve("openai/gpt-test").is_err());

    registry.set_cloud_providers(BTreeMap::new());
    assert!(registry.resolve("anthropic/claude-test").is_err());
    // The task planner and intelligence core always get the local provider.
    assert_eq!(registry.shared_provider().provider_name(), "ollama");
}

#[tokio::test]
async fn cloud_listing_prefixes_ids_and_reports_failures_per_provider() {
    let registry = registry();
    registry.set_cloud_providers(cloud(vec![
        ("anthropic", Ok(vec!["claude-a"])),
        ("custom:router", Ok(vec!["meta/llama"])),
        ("openai", Err("bad key")),
    ]));
    let (models, errors) = registry.list_cloud_models().await;
    let names: Vec<&str> = models.iter().map(|m| m.info.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["anthropic/claude-a", "custom:router/meta/llama"]
    );
    assert!(models.iter().all(|m| m.location == ModelLocation::Cloud));
    assert_eq!(models[1].provider, "custom:router");
    assert_eq!(errors.len(), 1);
    assert!(errors["openai"].contains("bad key"));

    let json = serde_json::to_value(&models[0]).unwrap();
    assert_eq!(json["name"], "anthropic/claude-a");
    assert_eq!(json["location"], "cloud");
    assert_eq!(json["provider"], "anthropic");
}
