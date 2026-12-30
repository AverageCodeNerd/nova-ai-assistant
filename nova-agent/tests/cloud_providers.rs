//! Engine-level tests for optional cloud providers: the /v1/providers API,
//! consent gating, memory withholding, and cancellation on withdrawal.
//! A fake provider stands in for Anthropic; no network access is used.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use futures_util::stream::BoxStream;
use futures_util::StreamExt;
use nova_agent::{config::AgentConfig, engine};
use nova_models::{
    ChatRequest, ChatResponse, ModelInfo, ModelProvider, ProviderError, ProviderStatus, Role,
    StreamChunk,
};
use nova_platform::fs::ensure_private_dir;
use nova_privacy::{ConsentChoices, CLOUD_MEMORY_CONTEXT, CLOUD_MODELS};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tower::ServiceExt;

const SECRET_KEY: &str = "sk-ant-test-secret-9z9z";

fn temp_config() -> (PathBuf, AgentConfig) {
    let root = std::env::temp_dir().join(format!("nova-cloud-{}", uuid::Uuid::new_v4()));
    ensure_private_dir(&root).unwrap();
    let dir = |name: &str| Some(root.join(name).to_string_lossy().to_string());
    let mut config = AgentConfig::default();
    config.auth.token_path = dir("agent.token");
    config.memory.directory = dir("memory");
    config.tasks.directory = dir("tasks");
    config.automation.directory = dir("automation");
    config.scheduler.directory = dir("scheduler");
    config.events.directory = dir("events");
    config.notifications.directory = dir("notifications");
    config.improvement.directory = dir("improvement");
    config.privacy.directory = dir("privacy");
    config.intelligence.directory = dir("intelligence");
    config.providers.directory = dir("providers");
    (root, config)
}

/// Stands in for a cloud provider and records every chat request.
#[derive(Clone)]
struct FakeCloud {
    requests: Arc<Mutex<Vec<ChatRequest>>>,
    /// Keep the stream open after the first chunk (for cancellation tests).
    hang: bool,
}

impl FakeCloud {
    fn new(hang: bool) -> Self {
        Self {
            requests: Arc::new(Mutex::new(Vec::new())),
            hang,
        }
    }
    fn requests(&self) -> Vec<ChatRequest> {
        self.requests.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl ModelProvider for FakeCloud {
    fn provider_name(&self) -> &'static str {
        "anthropic"
    }
    fn base_url(&self) -> &str {
        "https://api.anthropic.com"
    }
    async fn status(&self) -> ProviderStatus {
        ProviderStatus {
            available: true,
            provider: "anthropic".into(),
            base_url: self.base_url().into(),
            error: None,
        }
    }
    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(vec![ModelInfo {
            name: "fake-model".into(),
            size: None,
            digest: None,
            modified_at: None,
            details: None,
            capabilities: vec!["completion".into()],
        }])
    }
    async fn show_model(&self, name: &str) -> Result<ModelInfo, ProviderError> {
        Err(ProviderError::ModelNotFound(name.into()))
    }
    async fn chat(&self, _: ChatRequest) -> Result<ChatResponse, ProviderError> {
        Err(ProviderError::Unavailable("not used".into()))
    }
    async fn chat_stream(
        &self,
        request: ChatRequest,
    ) -> Result<BoxStream<'static, Result<StreamChunk, ProviderError>>, ProviderError> {
        let model = request.model.clone();
        self.requests.lock().unwrap().push(request);
        let chunk = |content: &str, done: bool| {
            Ok(StreamChunk {
                model: model.clone(),
                content: content.into(),
                done,
                usage: None,
            })
        };
        if self.hang {
            let first = futures_util::stream::iter(vec![chunk("thinking", false)]);
            return Ok(Box::pin(first.chain(futures_util::stream::pending())));
        }
        Ok(Box::pin(futures_util::stream::iter(vec![
            chunk("Hello", false),
            chunk(" from the cloud", false),
            chunk("", true),
        ])))
    }
}

fn install_fake(engine: &engine::EngineHandle, fake: &FakeCloud) {
    let mut providers: BTreeMap<String, Arc<dyn ModelProvider>> = BTreeMap::new();
    providers.insert("anthropic".into(), Arc::new(fake.clone()));
    engine
        .state()
        .models
        .registry
        .set_cloud_providers(providers);
}

fn consent(engine: &engine::EngineHandle, cloud: bool, memory: bool) {
    engine
        .state()
        .privacy
        .complete_setup(&ConsentChoices {
            local_memory: Some(true),
            cloud_models: Some(cloud),
            cloud_memory_context: Some(memory),
            ..ConsentChoices::default()
        })
        .unwrap();
}

fn request(
    engine: &engine::EngineHandle,
    method: &str,
    uri: &str,
    body: serde_json::Value,
) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {}", engine.state().token))
        .header("content-type", "application/json")
        .body(if body.is_null() {
            Body::empty()
        } else {
            Body::from(body.to_string())
        })
        .unwrap()
}

async fn call(
    engine: &engine::EngineHandle,
    method: &str,
    uri: &str,
    body: serde_json::Value,
) -> (StatusCode, String) {
    let response = engine
        .router()
        .oneshot(request(engine, method, uri, body))
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, String::from_utf8_lossy(&bytes).to_string())
}

fn chat_body(model: &str, text: &str) -> serde_json::Value {
    serde_json::json!({ "model": model, "messages": [{ "role": "user", "content": text }] })
}

/// Parse the `data:` payloads of an SSE body.
fn sse_events(body: &str) -> Vec<serde_json::Value> {
    body.lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .filter_map(|data| serde_json::from_str(data.trim()).ok())
        .collect()
}

#[tokio::test]
async fn provider_api_keeps_keys_write_only() {
    let (_root, config) = temp_config();
    let engine = engine::start(config).await.expect("engine");

    let (status, body) = call(&engine, "GET", "/v1/providers", serde_json::Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    let list: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(list["cloud_models_allowed"], false);
    assert_eq!(list["providers"].as_array().unwrap().len(), 3);
    assert!(list["providers"]
        .as_array()
        .unwrap()
        .iter()
        .all(|p| p["enabled"] == false));

    let (status, body) = call(
        &engine,
        "PUT",
        "/v1/providers/anthropic",
        serde_json::json!({ "api_key": SECRET_KEY, "enabled": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(!body.contains(SECRET_KEY), "the key must never be echoed");
    let view: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(view["key_set"], true);
    assert_eq!(view["key_hint"], "…9z9z");
    assert_eq!(view["active"], true);

    let (_, listed) = call(&engine, "GET", "/v1/providers", serde_json::Value::Null).await;
    assert!(!listed.contains(SECRET_KEY));

    // Contacting a provider needs cloud consent.
    let (status, _) = call(
        &engine,
        "POST",
        "/v1/providers/anthropic/test",
        serde_json::json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _) = call(
        &engine,
        "PUT",
        "/v1/providers/not-a-provider",
        serde_json::json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, body) = call(
        &engine,
        "DELETE",
        "/v1/providers/anthropic/key",
        serde_json::Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let view: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(view["enabled"], false);
    assert_eq!(view["active"], false);
    assert!(engine
        .state()
        .models
        .registry
        .cloud_provider_ids()
        .is_empty());

    engine.shutdown_now().await;
}

#[tokio::test]
async fn cloud_chat_requires_consent_and_reports_where_the_reply_came_from() {
    let (_root, config) = temp_config();
    let engine = engine::start(config).await.expect("engine");
    let fake = FakeCloud::new(false);
    install_fake(&engine, &fake);

    let (status, body) = call(
        &engine,
        "POST",
        "/v1/chat",
        chat_body("anthropic/fake-model", "hi"),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body.contains("Cloud AI providers"));
    assert!(
        fake.requests().is_empty(),
        "nothing may reach the provider without consent"
    );

    consent(&engine, true, false);
    let (status, body) = call(
        &engine,
        "POST",
        "/v1/chat",
        chat_body("anthropic/fake-model", "hi"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let chunks: Vec<serde_json::Value> = sse_events(&body)
        .into_iter()
        .filter(|e| e["type"] == "chunk")
        .collect();
    let text: String = chunks
        .iter()
        .map(|c| c["content"].as_str().unwrap())
        .collect();
    assert_eq!(text, "Hello from the cloud");
    assert!(chunks.iter().all(|c| c["location"] == "cloud"
        && c["provider"] == "anthropic"
        && c["model"] == "anthropic/fake-model"));
    // The provider receives its own model name, without NOVA's prefix.
    assert_eq!(fake.requests()[0].model, "fake-model");

    // An unknown cloud provider is refused, never sent somewhere else.
    let (status, _) = call(
        &engine,
        "POST",
        "/v1/chat",
        chat_body("openai/gpt-test", "hi"),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    // A plain name stays local and never reaches the cloud provider.
    let before = fake.requests().len();
    let _ = call(
        &engine,
        "POST",
        "/v1/chat",
        chat_body("nova-test-missing-local-model", "hi"),
    )
    .await;
    assert_eq!(fake.requests().len(), before);

    engine.shutdown_now().await;
}

#[tokio::test]
async fn memories_stay_local_unless_their_own_consent_is_on() {
    let (_root, config) = temp_config();
    let engine = engine::start(config).await.expect("engine");
    let fake = FakeCloud::new(false);
    install_fake(&engine, &fake);
    consent(&engine, true, false);

    engine
        .state()
        .memory
        .create_memory(nova_memory::Memory {
            id: String::new(),
            content: "The user's favourite programming language is Rust".into(),
            memory_type: nova_memory::MemoryType::Profile,
            category: "preferences".into(),
            tags: Vec::new(),
            source: nova_memory::MemorySource::User,
            confidence: 0.9,
            sensitivity: nova_memory::Sensitivity::Ordinary,
            persistence: nova_memory::Persistence::Persistent,
            project_id: None,
            markdown_path: None,
            embedding_status: String::new(),
            content_hash: String::new(),
            markdown_hash: String::new(),
            created_at: 0,
            updated_at: 0,
            last_accessed_at: 0,
            expires_at: None,
        })
        .await
        .expect("memory");
    let question = chat_body(
        "anthropic/fake-model",
        "Which programming language is my favourite?",
    );

    let (status, body) = call(&engine, "POST", "/v1/chat", question.clone()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let sent = fake.requests().pop().unwrap();
    assert!(
        sent.messages.iter().all(|m| m.role != Role::System),
        "memories must not be sent"
    );
    assert!(sent.messages.iter().all(|m| !m.content.contains("Rust")));
    let events = sse_events(&body);
    let notice = events
        .iter()
        .find(|e| e["type"] == "cloud_notice")
        .expect("notice");
    assert_eq!(notice["reason"], "memories_withheld");
    let context = events
        .iter()
        .find(|e| e["type"] == "memory_context")
        .unwrap();
    assert!(context["memories"].as_array().unwrap().is_empty());

    engine
        .state()
        .privacy
        .set(CLOUD_MEMORY_CONTEXT, true)
        .unwrap();
    let (status, body) = call(&engine, "POST", "/v1/chat", question).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let sent = fake.requests().pop().unwrap();
    assert!(sent
        .messages
        .iter()
        .any(|m| m.role == Role::System && m.content.contains("Rust")));
    assert!(!sse_events(&body)
        .iter()
        .any(|e| e["type"] == "cloud_notice"));

    engine.shutdown_now().await;
}

#[tokio::test]
async fn withdrawing_consent_stops_a_streaming_cloud_reply() {
    let (_root, config) = temp_config();
    let engine = engine::start(config).await.expect("engine");
    let fake = FakeCloud::new(true);
    install_fake(&engine, &fake);
    consent(&engine, true, false);

    let response = engine
        .router()
        .oneshot(request(
            &engine,
            "POST",
            "/v1/chat",
            chat_body("anthropic/fake-model", "hi"),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body().into_data_stream();
    let mut seen = String::new();
    while !seen.contains("thinking") {
        let frame = tokio::time::timeout(Duration::from_secs(10), body.next())
            .await
            .expect("first chunk")
            .expect("stream open")
            .unwrap();
        seen.push_str(&String::from_utf8_lossy(&frame));
    }

    let (status, _) = call(
        &engine,
        "POST",
        &format!("/v1/privacy/{CLOUD_MODELS}"),
        serde_json::json!({ "enabled": false }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // The reply ends instead of waiting on the provider forever.
    let ended = tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(frame) = body.next().await {
            if frame.is_err() {
                break;
            }
        }
    })
    .await;
    assert!(
        ended.is_ok(),
        "cloud reply kept streaming after consent was withdrawn"
    );
    assert!(!engine
        .state()
        .models
        .active_is_cloud
        .load(std::sync::atomic::Ordering::SeqCst));

    engine.shutdown_now().await;
}

#[tokio::test]
async fn model_list_includes_cloud_models_only_when_asked_and_allowed() {
    let (_root, config) = temp_config();
    let engine = engine::start(config).await.expect("engine");
    let fake = FakeCloud::new(false);
    install_fake(&engine, &fake);

    let has_cloud = |body: &str| body.contains("anthropic/fake-model");
    let (_, body) = call(
        &engine,
        "GET",
        "/v1/models?scope=all",
        serde_json::Value::Null,
    )
    .await;
    assert!(!has_cloud(&body), "no cloud models without consent");

    consent(&engine, true, false);
    let (status, body) = call(
        &engine,
        "GET",
        "/v1/models?scope=all",
        serde_json::Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let models: Vec<serde_json::Value> = serde_json::from_str(&body).unwrap();
    let cloud = models
        .iter()
        .find(|m| m["name"] == "anthropic/fake-model")
        .expect("cloud model");
    assert_eq!(cloud["location"], "cloud");
    assert_eq!(cloud["provider"], "anthropic");

    // Without scope=all the list stays local-only, exactly as before.
    let (_, body) = call(&engine, "GET", "/v1/models", serde_json::Value::Null).await;
    assert!(!has_cloud(&body));

    engine.shutdown_now().await;
}
