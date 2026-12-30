//! Calls to the NOVA engine running in this process. Requests go through the
//! same router as the desktop app's, so the same checks apply. No network
//! port is opened.

use axum::body::{to_bytes, Body};
use axum::http::Request;
use futures_util::StreamExt;
use nova_agent::engine::EngineHandle;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use tower::ServiceExt;

use nova_models::TokenUsage;

#[derive(Clone)]
pub struct Client {
    engine: Arc<EngineHandle>,
}

/// A model that can be picked.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    /// NOVA's id: a plain name for Ollama, prefixed for cloud providers.
    pub id: String,
    /// The provider's own name for it.
    pub name: String,
    pub provider: String,
    pub provider_label: String,
    pub cloud: bool,
    pub context_length: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ChatSummary {
    pub id: String,
    pub title: String,
    pub updated_at: i64,
}

/// A saved memory, or one that waits for approval.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Memory {
    pub id: String,
    pub content: String,
    pub category: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedChat {
    pub title: String,
    pub updated_at: i64,
    #[serde(default)]
    pub messages: Vec<Value>,
    #[serde(default)]
    pub cloud_confirmed: Vec<String>,
}

/// One step of a reply.
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Text(String),
    Done(Option<TokenUsage>),
    Notice(String),
    /// Memories suggested from this chat that wait for approval.
    MemoriesPending(u64),
    Error(String),
    /// Nothing more will come.
    End,
}

impl Client {
    pub fn new(engine: Arc<EngineHandle>) -> Self {
        Self { engine }
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<axum::response::Response, String> {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("x-nova-internal", &self.engine.state().internal_secret)
            .header("content-type", "application/json")
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .map_err(|e| e.to_string())?;
        let response = match self.engine.router().oneshot(request).await {
            Ok(response) => response,
            Err(never) => match never {},
        };
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1024 * 1024)
            .await
            .unwrap_or_default();
        Err(serde_json::from_slice::<Value>(&bytes)
            .ok()
            .and_then(|v| v["error"].as_str().map(str::to_string))
            .unwrap_or_else(|| format!("request failed ({status})")))
    }

    async fn json(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
        let response = self.send(method, path, body).await?;
        let bytes = to_bytes(response.into_body(), 64 * 1024 * 1024)
            .await
            .map_err(|e| e.to_string())?;
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&bytes).map_err(|e| e.to_string())
    }

    /// Local models first, then each cloud provider's, sorted by name.
    pub async fn models(&self) -> Result<Vec<Model>, String> {
        let listed = self.json("GET", "/v1/models?scope=all", None).await?;
        let providers = self.json("GET", "/v1/providers", None).await?;
        let labels: BTreeMap<&str, &str> = providers["providers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| Some((p["id"].as_str()?, p["label"].as_str()?)))
            .collect();
        let mut models: Vec<Model> = listed
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| can_chat(m))
            .filter_map(|m| {
                let id = m["name"].as_str()?.to_string();
                let provider = m["provider"].as_str()?.to_string();
                let cloud = m["location"] == "cloud";
                let name = if cloud {
                    id.strip_prefix(&format!("{provider}/")).unwrap_or(&id)
                } else {
                    &id
                }
                .to_string();
                let provider_label = if cloud {
                    labels
                        .get(provider.as_str())
                        .unwrap_or(&provider.as_str())
                        .to_string()
                } else {
                    "Ollama".to_string()
                };
                Some(Model {
                    context_length: m["details"]["context_length"].as_u64(),
                    id,
                    name,
                    provider,
                    provider_label,
                    cloud,
                })
            })
            .collect();
        models.sort_by(|a, b| {
            (a.cloud, &a.provider, a.name.to_lowercase()).cmp(&(
                b.cloud,
                &b.provider,
                b.name.to_lowercase(),
            ))
        });
        Ok(models)
    }

    /// Whether chats are saved, and the saved ones, newest first.
    pub async fn chats(&self) -> Result<(bool, Vec<ChatSummary>), String> {
        let value = self.json("GET", "/v1/conversations", None).await?;
        let chats =
            serde_json::from_value(value["conversations"].clone()).map_err(|e| e.to_string())?;
        Ok((value["saving"] == true, chats))
    }

    pub async fn open(&self, id: &str) -> Result<SavedChat, String> {
        let value = self
            .json("GET", &format!("/v1/conversations/{id}"), None)
            .await?;
        serde_json::from_value(value).map_err(|e| e.to_string())
    }

    pub async fn save(&self, id: &str, chat: &SavedChat) -> Result<(), String> {
        let body = serde_json::to_value(chat).map_err(|e| e.to_string())?;
        self.json("PUT", &format!("/v1/conversations/{id}"), Some(body))
            .await
            .map(|_| ())
    }

    pub async fn delete(&self, id: &str) -> Result<(), String> {
        self.json("DELETE", &format!("/v1/conversations/{id}"), None)
            .await
            .map(|_| ())
    }

    /// Saved chats whose title or messages contain `query`, newest first.
    pub async fn search(&self, query: &str) -> Result<Vec<ChatSummary>, String> {
        let found = self
            .json(
                "POST",
                "/v1/conversations/search",
                Some(json!({ "query": query })),
            )
            .await?;
        let (_, mut chats) = self.chats().await?;
        let ids: Vec<&str> = found["ids"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        chats.retain(|c| ids.contains(&c.id.as_str()));
        Ok(chats)
    }

    pub async fn memories(&self) -> Result<Vec<Memory>, String> {
        let value = self.json("GET", "/v1/memory", None).await?;
        serde_json::from_value(value).map_err(|e| e.to_string())
    }

    /// Save a memory the user wrote, with the desktop app's defaults.
    pub async fn remember(&self, content: &str) -> Result<(), String> {
        let memory = json!({
            "content": content,
            "memory_type": "semantic",
            "category": "notes",
            "source": "user",
        });
        self.json("POST", "/v1/memory", Some(json!({ "memory": memory })))
            .await
            .map(|_| ())
    }

    pub async fn forget(&self, id: &str) -> Result<(), String> {
        self.json("DELETE", &format!("/v1/memory/{id}"), None)
            .await
            .map(|_| ())
    }

    /// Suggested memories that wait for approval.
    pub async fn suggestions(&self) -> Result<Vec<Memory>, String> {
        let value = self.json("GET", "/v1/memory/pending", None).await?;
        serde_json::from_value(value).map_err(|e| e.to_string())
    }

    pub async fn review(&self, id: &str, keep: bool) -> Result<(), String> {
        let verdict = if keep { "approve" } else { "reject" };
        let path = format!("/v1/memory/pending/{id}/{verdict}");
        self.json("POST", &path, Some(json!({}))).await.map(|_| ())
    }

    /// Whether the first-run privacy choices were made.
    pub async fn privacy_chosen(&self) -> bool {
        self.json("GET", "/v1/privacy/status", None)
            .await
            .is_ok_and(|v| v["setup_complete"] == true)
    }

    /// Stop the reply being written.
    pub async fn cancel(&self) {
        let _ = self.send("POST", "/v1/chat/cancel", Some(json!({}))).await;
    }

    /// Ask for a reply and hand each part to `on_reply`.
    pub async fn chat(
        &self,
        model: &str,
        messages: Value,
        use_memory: bool,
        mut on_reply: impl FnMut(Reply),
    ) {
        let body = json!({
            "model": model,
            "messages": messages,
            "enable_memory": use_memory,
        });
        let response = match self.send("POST", "/v1/chat", Some(body)).await {
            Ok(response) => response,
            Err(error) => {
                on_reply(Reply::Error(error));
                on_reply(Reply::End);
                return;
            }
        };
        let mut stream = response.into_body().into_data_stream();
        let mut buffer = Vec::new();
        while let Some(chunk) = stream.next().await {
            match chunk {
                Ok(bytes) => buffer.extend_from_slice(&bytes),
                Err(error) => {
                    on_reply(Reply::Error(error.to_string()));
                    break;
                }
            }
            while let Some(end) = buffer.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = buffer.drain(..=end).collect();
                parse_line(&String::from_utf8_lossy(&line), &mut on_reply);
            }
        }
        on_reply(Reply::End);
    }
}

/// Embedding models can't chat. Models that don't say are kept.
fn can_chat(model: &Value) -> bool {
    model["capabilities"]
        .as_array()
        .is_none_or(|c| c.is_empty() || c.iter().any(|name| name == "completion"))
}

fn parse_line(line: &str, on_reply: &mut impl FnMut(Reply)) {
    let Some(data) = line.strip_prefix("data:") else {
        return;
    };
    let Ok(event) = serde_json::from_str::<Value>(data.trim()) else {
        return;
    };
    match event["type"].as_str() {
        Some("chunk") => {
            if let Some(text) = event["content"].as_str().filter(|t| !t.is_empty()) {
                on_reply(Reply::Text(text.to_string()));
            }
            if event["done"] == true {
                on_reply(Reply::Done(
                    serde_json::from_value(event["usage"].clone()).ok(),
                ));
            }
        }
        Some("error") => on_reply(Reply::Error(
            event["error"]
                .as_str()
                .unwrap_or("the reply failed")
                .to_string(),
        )),
        Some("cloud_notice") => {
            if let Some(message) = event["message"].as_str() {
                on_reply(Reply::Notice(message.to_string()));
            }
        }
        Some("memory_proposals") => {
            if let Some(pending) = event["result"]["pending"].as_u64().filter(|n| *n > 0) {
                on_reply(Reply::MemoriesPending(pending));
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_engine_stream() {
        let mut got = Vec::new();
        for line in [
            ": ping",
            r#"data: {"type":"memory_context","memories":[]}"#,
            r#"data: {"type":"chunk","content":"Hi","done":false}"#,
            r#"data: {"type":"chunk","content":"","done":true,"usage":{"input_tokens":3,"output_tokens":1,"context_length":4096}}"#,
            r#"data: {"type":"memory_proposals","result":{"stored":0,"pending":2}}"#,
            r#"data: {"type":"chunk","content":"","done":true}"#,
            "data: broken",
        ] {
            parse_line(line, &mut |r| got.push(r));
        }
        assert_eq!(
            got,
            [
                Reply::Text("Hi".into()),
                Reply::Done(Some(TokenUsage {
                    input_tokens: 3,
                    output_tokens: 1,
                    context_length: Some(4096)
                })),
                Reply::MemoriesPending(2),
                Reply::Done(None),
            ]
        );
    }

    #[test]
    fn embedding_models_are_left_out() {
        assert!(!can_chat(&json!({ "capabilities": ["embedding"] })));
        assert!(can_chat(
            &json!({ "capabilities": ["completion", "tools"] })
        ));
        assert!(can_chat(&json!({ "capabilities": [] })));
        assert!(can_chat(&json!({})));
    }

    #[tokio::test]
    async fn talks_to_a_real_engine_and_keeps_unknown_message_fields() {
        let root = std::env::temp_dir().join(format!(
            "nova-cli-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        nova_platform::fs::ensure_private_dir(&root).unwrap();
        let dir = |name: &str| Some(root.join(name).to_string_lossy().to_string());
        let mut config = nova_agent::config::AgentConfig::default();
        config.auth.token_path = dir("agent.token");
        config.memory.directory = dir("memory");
        config.tasks.directory = dir("tasks");
        config.automation.directory = dir("automation");
        let engine = nova_agent::engine::start(config.clone()).await.unwrap();
        let client = Client::new(engine.clone());

        // A second NOVA on the same data is refused, and recognised as such.
        let Err(error) = nova_agent::engine::start(config).await else {
            panic!("two engines on one data folder");
        };
        assert!(crate::startup::already_running(&error), "{error}");

        assert!(!client.privacy_chosen().await);
        assert_eq!(client.chats().await.unwrap(), (true, vec![]));
        let chat = SavedChat {
            title: "Test".into(),
            updated_at: 5,
            messages: vec![
                json!({ "id": "m1", "role": "user", "content": "hi", "toolSteps": [1] }),
            ],
            cloud_confirmed: vec!["openai".into()],
        };
        client.save("c1", &chat).await.unwrap();
        assert_eq!(client.open("c1").await.unwrap(), chat);
        assert_eq!(client.chats().await.unwrap().1[0].title, "Test");
        assert_eq!(client.search("HI").await.unwrap().len(), 1);
        assert!(client.search("nowhere").await.unwrap().is_empty());
        client.delete("c1").await.unwrap();
        assert!(client.open("c1").await.is_err());

        // Memories the user writes don't need the automatic-memory choice.
        client.remember("I like tea").await.unwrap();
        let memories = client.memories().await.unwrap();
        assert_eq!(memories[0].content, "I like tea");
        client.forget(&memories[0].id).await.unwrap();
        assert!(client.memories().await.unwrap().is_empty());
        for keep in [true, false] {
            let memory = json!({ "content": format!("Likes {keep}"), "memory_type": "semantic" });
            client
                .json(
                    "POST",
                    "/v1/memory/pending",
                    Some(json!({ "memory": memory })),
                )
                .await
                .unwrap();
            let suggested = client.suggestions().await.unwrap();
            assert_eq!(suggested.len(), 1);
            client.review(&suggested[0].id, keep).await.unwrap();
        }
        assert!(client.suggestions().await.unwrap().is_empty());
        assert_eq!(client.memories().await.unwrap().len(), 1);

        // Cloud models stay behind the privacy choice.
        let mut got = Vec::new();
        client
            .chat(
                "openai/gpt-test",
                json!([{ "role": "user", "content": "hi" }]),
                true,
                |r| got.push(r),
            )
            .await;
        assert!(
            matches!(&got[0], Reply::Error(e) if e.contains("turned off")),
            "{got:?}"
        );
        assert_eq!(got.last(), Some(&Reply::End));

        engine.shutdown_now().await;
        engine.release_instance_locks().await;
        let _ = std::fs::remove_dir_all(root);
    }
}
