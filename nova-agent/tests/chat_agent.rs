//! Engine-level tests for the chat agent (file access in chat). A scripted
//! fake model asks for tool calls; no network access is used.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use futures_util::stream::BoxStream;
use futures_util::StreamExt;
use nova_agent::{config::AgentConfig, engine};
use nova_models::{
    AgentRole, ChatRequest, ChatResponse, ModelInfo, ModelProvider, ProviderError,
    ProviderStatus, StreamChunk, ToolCall, ToolChatRequest, ToolChatResponse,
};
use nova_platform::fs::ensure_private_dir;
use nova_privacy::ConsentChoices;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

fn temp_config() -> (PathBuf, AgentConfig) {
    let root = std::env::temp_dir().join(format!("nova-agent-chat-{}", uuid::Uuid::new_v4()));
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

/// Answers each `chat_with_tools` call with the next scripted response and
/// records the requests it saw.
#[derive(Clone)]
struct ScriptedModel {
    script: Arc<Mutex<Vec<ToolChatResponse>>>,
    seen: Arc<Mutex<Vec<ToolChatRequest>>>,
}

impl ScriptedModel {
    fn new(mut script: Vec<ToolChatResponse>) -> Self {
        script.reverse();
        Self {
            script: Arc::new(Mutex::new(script)),
            seen: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

fn call(id: &str, name: &str, arguments: Value) -> ToolChatResponse {
    ToolChatResponse {
        content: String::new(),
        tool_calls: vec![ToolCall {
            id: id.into(),
            name: name.into(),
            arguments,
        }],
    }
}

fn say(text: &str) -> ToolChatResponse {
    ToolChatResponse {
        content: text.into(),
        tool_calls: vec![],
    }
}

#[async_trait::async_trait]
impl ModelProvider for ScriptedModel {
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
            capabilities: vec!["completion".into(), "tools".into()],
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
        _: ChatRequest,
    ) -> Result<BoxStream<'static, Result<StreamChunk, ProviderError>>, ProviderError> {
        Err(ProviderError::Unavailable("not used".into()))
    }
    async fn chat_with_tools(
        &self,
        request: ToolChatRequest,
    ) -> Result<ToolChatResponse, ProviderError> {
        self.seen.lock().unwrap().push(request);
        Ok(self.script.lock().unwrap().pop().unwrap_or_else(|| say("out of script")))
    }
}

async fn setup(model: &ScriptedModel, share: bool) -> (PathBuf, PathBuf, Arc<engine::EngineHandle>) {
    let (root, config) = temp_config();
    let engine = engine::start(config).await.expect("engine");
    engine
        .state()
        .privacy
        .complete_setup(&ConsentChoices {
            local_memory: Some(false),
            cloud_models: Some(true),
            cloud_memory_context: Some(false),
            ..ConsentChoices::default()
        })
        .unwrap();
    let mut providers: BTreeMap<String, Arc<dyn ModelProvider>> = BTreeMap::new();
    providers.insert("anthropic".into(), Arc::new(model.clone()));
    engine.state().models.registry.set_cloud_providers(providers);

    let shared = root.join("shared");
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::write(shared.join("notes.txt"), "buy milk\n").unwrap();
    let shared = shared.canonicalize().unwrap();
    if share {
        engine
            .state()
            .tasks
            .add_trusted_directory(&shared.to_string_lossy())
            .unwrap();
    }
    (root, shared, engine)
}

fn request(engine: &engine::EngineHandle, uri: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("authorization", format!("Bearer {}", engine.state().token))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

fn chat_body(text: &str) -> Value {
    json!({
        "model": "anthropic/fake-model",
        "messages": [{ "role": "user", "content": text }],
        "enable_memory": false,
    })
}

/// Run a chat, answering every approval card with `approve`. Returns all
/// SSE events in order.
async fn run_chat(engine: &engine::EngineHandle, text: &str, approve: bool) -> Vec<Value> {
    let response = engine
        .router()
        .oneshot(request(engine, "/v1/chat/files", chat_body(text)))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let mut stream = response.into_body().into_data_stream();
    let mut buffer = String::new();
    let mut events = Vec::new();
    while let Some(Ok(bytes)) = stream.next().await {
        buffer.push_str(&String::from_utf8_lossy(&bytes));
        while let Some(end) = buffer.find("\n\n") {
            let frame: String = buffer.drain(..end + 2).collect();
            for line in frame.lines() {
                let Some(data) = line.strip_prefix("data:") else { continue };
                let Ok(event) = serde_json::from_str::<Value>(data.trim()) else { continue };
                if event["type"] == "approval_required" {
                    let answer = engine
                        .router()
                        .oneshot(request(
                            engine,
                            "/v1/chat/approve",
                            json!({ "approval_id": event["approval_id"], "approve": approve }),
                        ))
                        .await
                        .unwrap();
                    assert_eq!(answer.status(), StatusCode::NO_CONTENT);
                }
                events.push(event);
            }
        }
    }
    events
}

fn of_type<'a>(events: &'a [Value], kind: &str) -> Vec<&'a Value> {
    events.iter().filter(|e| e["type"] == kind).collect()
}

#[tokio::test]
async fn reads_then_edits_a_file_after_approval() {
    let path = |shared: &PathBuf| shared.join("notes.txt").to_string_lossy().to_string();
    let placeholder = ScriptedModel::new(vec![]);
    let (_root, shared, engine) = setup(&placeholder, true).await;
    let notes = path(&shared);
    let model = ScriptedModel::new(vec![
        call("c1", "read_file", json!({ "path": notes })),
        call(
            "c2",
            "edit_file",
            json!({ "path": notes, "find": "buy milk", "replace": "buy oat milk" }),
        ),
        say("Changed milk to oat milk."),
    ]);
    let mut providers: BTreeMap<String, Arc<dyn ModelProvider>> = BTreeMap::new();
    providers.insert("anthropic".into(), Arc::new(model.clone()));
    engine.state().models.registry.set_cloud_providers(providers);

    let events = run_chat(&engine, "use oat milk", true).await;

    assert_eq!(std::fs::read_to_string(&notes).unwrap(), "buy oat milk\n");
    // Reading needs no approval; editing needs one.
    assert_eq!(of_type(&events, "approval_required").len(), 1);
    assert_eq!(of_type(&events, "approval_required")[0]["tool"], "edit_file");
    assert_eq!(of_type(&events, "approval_resolved")[0]["approved"], true);
    let results = of_type(&events, "tool_result");
    assert_eq!(results.len(), 2);
    assert!(results.iter().all(|r| r["ok"] == true));
    assert_eq!(of_type(&events, "cloud_notice")[0]["reason"], "files_shared");
    let text: String = of_type(&events, "chunk")
        .iter()
        .map(|c| c["content"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(text, "Changed milk to oat milk.");
    assert_eq!(of_type(&events, "chunk").last().unwrap()["done"], true);

    // The model saw the system prompt with the shared folder, the file
    // contents as a tool result, and the file tools.
    let seen = model.seen.lock().unwrap();
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[0].messages[0].role, AgentRole::System);
    assert!(seen[0].messages[0].content.contains(&shared.to_string_lossy().to_string()));
    assert_eq!(seen[0].tools.len(), 8);
    let tool_result = seen[1].messages.last().unwrap();
    assert_eq!(tool_result.role, AgentRole::Tool);
    assert!(tool_result.content.contains("buy milk"));
    assert_eq!(engine.state().chat_approvals.pending_count(), 0);
}

#[tokio::test]
async fn declined_changes_and_outside_paths_are_not_applied() {
    let placeholder = ScriptedModel::new(vec![]);
    let (root, shared, engine) = setup(&placeholder, true).await;
    let outside = root.join("outside.txt");
    std::fs::write(&outside, "secret").unwrap();
    let new_file = shared.join("new.txt");
    let model = ScriptedModel::new(vec![
        call("c1", "read_file", json!({ "path": outside.to_string_lossy() })),
        call(
            "c2",
            "create_file",
            json!({ "path": new_file.to_string_lossy(), "content": "hello" }),
        ),
        call("c3", "run_command", json!({ "command": "ls" })),
        say("Okay."),
    ]);
    let mut providers: BTreeMap<String, Arc<dyn ModelProvider>> = BTreeMap::new();
    providers.insert("anthropic".into(), Arc::new(model.clone()));
    engine.state().models.registry.set_cloud_providers(providers);

    let events = run_chat(&engine, "try things", false).await;

    assert!(!new_file.exists(), "a declined file must not be created");
    let results = of_type(&events, "tool_result");
    assert_eq!(results.len(), 2, "{events:#?}");
    assert!(results.iter().all(|r| r["ok"] == false));
    assert_eq!(of_type(&events, "approval_resolved")[0]["approved"], false);

    let seen = model.seen.lock().unwrap();
    let outside_result = &seen[1].messages.last().unwrap().content;
    assert!(outside_result.starts_with("Error:"), "{outside_result}");
    assert!(!outside_result.contains("secret"));
    assert!(seen[2].messages.last().unwrap().content.contains("declined"));
    assert!(seen[3]
        .messages
        .last()
        .unwrap()
        .content
        .contains("no tool called run_command"));
}

#[tokio::test]
async fn file_access_needs_a_shared_folder_and_approvals_need_a_known_id() {
    let model = ScriptedModel::new(vec![say("hi")]);
    let (_root, _shared, engine) = setup(&model, false).await;

    let response = engine
        .router()
        .oneshot(request(&engine, "/v1/chat/files", chat_body("hi")))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    assert!(String::from_utf8_lossy(&body).contains("Settings → Files"));

    let response = engine
        .router()
        .oneshot(request(
            &engine,
            "/v1/chat/approve",
            json!({ "approval_id": "nope", "approve": true }),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}
