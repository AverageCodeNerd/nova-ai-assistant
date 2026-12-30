use crate::errors::ProviderError;
use crate::provider::ModelProvider;
use crate::types::*;
use futures_util::stream::BoxStream;
use futures_util::StreamExt;
use nova_platform::outbound::{validate_provider_base_url, NetworkError, OutboundPolicy};
use reqwest::Client;
use serde::Deserialize;
use std::time::Duration;

const DEFAULT_BASE: &str = "http://127.0.0.1:11434";

#[derive(Clone)]
pub struct OllamaProvider {
    base_url: String,
    client: Client,
}

impl OllamaProvider {
    pub fn new(base_url: Option<String>) -> Self {
        let base_url = Some(base_url.unwrap_or_else(|| DEFAULT_BASE.to_string()));
        Self::try_new(base_url).expect("invalid provider base URL or outbound client policy")
    }

    /// Validate the provider target and build a client under NOVA's shared
    /// rustls policy. Loopback HTTP is retained for local Ollama; remote
    /// targets must use HTTPS.
    pub fn try_new(base_url: Option<String>) -> Result<Self, NetworkError> {
        let base_url = validate_provider_base_url(base_url.as_deref())?;
        let client = OutboundPolicy::default()
            .with_request_timeout(Duration::from_secs(300))
            .build_client()?;
        Ok(Self { base_url, client })
    }
}

const PULL_TIMEOUT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Ollama reports a failed download as a line with an `error` field.
fn parse_pull_line(line: &[u8]) -> Result<PullProgress, ProviderError> {
    let value: serde_json::Value = serde_json::from_slice(line)
        .map_err(|e| ProviderError::Stream(format!("parse error: {e}")))?;
    if let Some(error) = value["error"].as_str() {
        return Err(ProviderError::Stream(error.to_string()));
    }
    serde_json::from_value(value).map_err(|e| ProviderError::Stream(format!("parse error: {e}")))
}

fn transport_error(error: reqwest::Error, base_url: &str) -> ProviderError {
    ProviderError::Unavailable(NetworkError::from_reqwest(&error, base_url).to_string())
}

// ---- Ollama API response shapes ----

#[derive(Deserialize)]
struct TagsResponse {
    #[serde(default)]
    models: Vec<OllamaTagModel>,
}

#[derive(Deserialize)]
#[allow(dead_code)]
struct OllamaTagModel {
    name: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    modified_at: Option<String>,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    digest: Option<String>,
    #[serde(default)]
    details: Option<OllamaDetails>,
    #[serde(default)]
    capabilities: Vec<String>,
}

#[derive(Deserialize, Default)]
struct OllamaDetails {
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    family: Option<String>,
    #[serde(default)]
    parameter_size: Option<String>,
    #[serde(default)]
    quantization_level: Option<String>,
}

#[derive(Deserialize)]
struct ShowResponse {
    #[serde(default)]
    details: Option<OllamaDetails>,
    #[serde(default)]
    capabilities: Vec<String>,
}

#[derive(Deserialize)]
#[allow(dead_code)]
struct ChatResponseLine {
    #[serde(default)]
    model: String,
    #[serde(default)]
    message: Option<OllamaMessage>,
    #[serde(default)]
    done: bool,
    #[serde(default)]
    prompt_eval_count: Option<u64>,
    #[serde(default)]
    eval_count: Option<u64>,
}

impl ChatResponseLine {
    /// Token counts from the last line of a reply.
    fn usage(&self) -> Option<TokenUsage> {
        Some(TokenUsage {
            input_tokens: self.prompt_eval_count?,
            output_tokens: self.eval_count?,
            context_length: None,
        })
    }
}

#[derive(Deserialize)]
struct RunningModels {
    #[serde(default)]
    models: Vec<RunningModel>,
}

#[derive(Deserialize)]
struct RunningModel {
    #[serde(default)]
    name: String,
    #[serde(default)]
    context_length: Option<u64>,
}

/// The context size a loaded model runs with. It depends on Ollama's settings
/// and the free memory, so the model's own maximum would be misleading.
async fn running_context(client: &Client, base_url: &str, model: &str) -> Option<u64> {
    let running: RunningModels = client
        .get(format!("{base_url}/api/ps"))
        .timeout(Duration::from_secs(2))
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    running
        .models
        .into_iter()
        .find(|m| m.name == model || m.name.strip_suffix(":latest") == Some(model))?
        .context_length
        .filter(|length| *length > 0)
}

#[derive(Deserialize, Clone)]
#[allow(dead_code)]
struct OllamaMessage {
    #[serde(default)]
    role: String,
    #[serde(default)]
    content: String,
}

#[async_trait::async_trait]
impl ModelProvider for OllamaProvider {
    fn provider_name(&self) -> &'static str {
        "ollama"
    }

    fn base_url(&self) -> &str {
        &self.base_url
    }

    async fn status(&self) -> ProviderStatus {
        match self
            .client
            .get(format!("{}/api/tags", self.base_url))
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => ProviderStatus {
                available: true,
                provider: "ollama".to_string(),
                base_url: self.base_url.clone(),
                error: None,
            },
            Ok(resp) => ProviderStatus {
                available: false,
                provider: "ollama".to_string(),
                base_url: self.base_url.clone(),
                error: Some(format!("http {}", resp.status())),
            },
            Err(e) => ProviderStatus {
                available: false,
                provider: "ollama".to_string(),
                base_url: self.base_url.clone(),
                error: Some(transport_error(e, &self.base_url).to_string()),
            },
        }
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        let resp = self
            .client
            .get(format!("{}/api/tags", self.base_url))
            .send()
            .await
            .map_err(|e| transport_error(e, &self.base_url))?;

        if !resp.status().is_success() {
            return Err(ProviderError::Unavailable(format!(
                "http {}",
                resp.status()
            )));
        }

        let tags: TagsResponse = resp
            .json()
            .await
            .map_err(|_| ProviderError::Http(NetworkError::Body.to_string()))?;

        Ok(tags
            .models
            .into_iter()
            .map(|m| ModelInfo {
                name: m.name,
                size: m.size,
                digest: m.digest,
                modified_at: m.modified_at,
                details: m.details.map(|d| ModelDetails {
                    format: d.format,
                    family: d.family,
                    parameter_size: d.parameter_size,
                    quantization_level: d.quantization_level,
                    context_length: None,
                }),
                capabilities: m.capabilities,
            })
            .collect())
    }

    async fn show_model(&self, name: &str) -> Result<ModelInfo, ProviderError> {
        // Validate name non-empty.
        if name.trim().is_empty() {
            return Err(ProviderError::InvalidRequest("empty model name".into()));
        }
        let resp = self
            .client
            .post(format!("{}/api/show", self.base_url))
            .json(&serde_json::json!({ "name": name }))
            .send()
            .await
            .map_err(|e| transport_error(e, &self.base_url))?;

        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(ProviderError::ModelNotFound(name.to_string()));
        }
        if !resp.status().is_success() {
            return Err(ProviderError::Http(format!("http {}", resp.status())));
        }

        let show: ShowResponse = resp
            .json()
            .await
            .map_err(|_| ProviderError::Http(NetworkError::Body.to_string()))?;

        // Merge with tags info for size etc. (best-effort; fall back to name only).
        Ok(ModelInfo {
            name: name.to_string(),
            size: None,
            digest: None,
            modified_at: None,
            details: show.details.map(|d| ModelDetails {
                format: d.format,
                family: d.family,
                parameter_size: d.parameter_size,
                quantization_level: d.quantization_level,
                context_length: None,
            }),
            capabilities: show.capabilities,
        })
    }

    async fn version(&self) -> Option<String> {
        let resp = self
            .client
            .get(format!("{}/api/version", self.base_url))
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .ok()?;
        let value: serde_json::Value = resp.json().await.ok()?;
        value["version"].as_str().map(str::to_string)
    }

    async fn pull_model(
        &self,
        name: &str,
    ) -> Result<BoxStream<'static, Result<PullProgress, ProviderError>>, ProviderError> {
        let resp = self
            .client
            .post(format!("{}/api/pull", self.base_url))
            .json(&serde_json::json!({ "model": name, "stream": true }))
            // Large models take hours on a slow connection. The caller decides
            // when a silent download has stalled.
            .timeout(PULL_TIMEOUT)
            .send()
            .await
            .map_err(|e| transport_error(e, &self.base_url))?;
        if !resp.status().is_success() {
            return Err(ProviderError::Http(format!("http {}", resp.status())));
        }
        let base_url = self.base_url.clone();
        let stream = futures_util::stream::try_unfold(
            (resp, Vec::<u8>::new()),
            move |(mut resp, mut buffer)| {
                let base_url = base_url.clone();
                async move {
                    loop {
                        if let Some(end) = buffer.iter().position(|b| *b == b'\n') {
                            let line: Vec<u8> = buffer.drain(..=end).collect();
                            if line.iter().all(u8::is_ascii_whitespace) {
                                continue;
                            }
                            let progress = parse_pull_line(&line)?;
                            return Ok(Some((progress, (resp, buffer))));
                        }
                        match resp
                            .chunk()
                            .await
                            .map_err(|e| transport_error(e, &base_url))?
                        {
                            Some(bytes) => buffer.extend_from_slice(&bytes),
                            None => return Ok(None),
                        }
                    }
                }
            },
        );
        Ok(Box::pin(stream))
    }

    async fn chat(&self, request: ChatRequest) -> Result<ChatResponse, ProviderError> {
        // Collect streaming into a single response.
        let mut stream = self.chat_stream(request).await?;
        let mut content = String::new();
        let mut model = String::new();
        while let Some(chunk) = stream.next().await {
            let c = chunk?;
            if model.is_empty() {
                model = c.model.clone();
            }
            content.push_str(&c.content);
            if c.done {
                break;
            }
        }
        Ok(ChatResponse {
            model,
            message: ChatMessage {
                role: Role::Assistant,
                content,
            },
            done: true,
        })
    }

    async fn chat_with_tools(
        &self,
        request: ToolChatRequest,
    ) -> Result<ToolChatResponse, ProviderError> {
        let body = crate::tools::ollama_body(&request)?;
        let resp = self
            .client
            .post(format!("{}/api/chat", self.base_url))
            .json(&body)
            .send()
            .await
            .map_err(|e| transport_error(e, &self.base_url))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|_| ProviderError::Http(NetworkError::Body.to_string()))?;
        let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        if status == reqwest::StatusCode::NOT_FOUND {
            return Err(ProviderError::ModelNotFound(request.model));
        }
        if !status.is_success() {
            let message = value
                .get("error")
                .and_then(|e| e.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| format!("http {status}"));
            if message.contains("does not support tools") {
                return Err(ProviderError::InvalidRequest(format!(
                    "{} can't use tools. Pick a model with tool support, such as llama3.1, qwen2.5 or mistral.",
                    request.model
                )));
            }
            return Err(ProviderError::Http(message));
        }
        if value.is_null() {
            return Err(ProviderError::Http(NetworkError::Body.to_string()));
        }
        crate::tools::parse_ollama(&value)
    }

    async fn chat_stream(
        &self,
        request: ChatRequest,
    ) -> Result<BoxStream<'static, Result<StreamChunk, ProviderError>>, ProviderError> {
        let url = format!("{}/api/chat", self.base_url);
        let body = serde_json::json!({
            "model": request.model,
            "messages": request.messages,
            "stream": true,
        });

        let resp = self
            .client
            .post(&url)
            .json(&body)
            .send()
            .await
            .map_err(|e| transport_error(e, &self.base_url))?;

        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(ProviderError::ModelNotFound(request.model));
        }
        if !resp.status().is_success() {
            return Err(ProviderError::Http(format!("http {}", resp.status())));
        }

        let (tx, rx) = tokio::sync::mpsc::channel::<Result<StreamChunk, ProviderError>>(64);
        let model_name = request.model.clone();
        let base_url = self.base_url.clone();
        let client = self.client.clone();

        tokio::spawn(async move {
            let mut bytes_stream = resp.bytes_stream();
            let mut buffer = String::new();
            while let Some(item) = bytes_stream.next().await {
                match item {
                    Ok(bytes) => {
                        buffer.push_str(&String::from_utf8_lossy(&bytes));
                        // Process complete lines.
                        while let Some(idx) = buffer.find('\n') {
                            let line = buffer[..idx].trim().to_string();
                            buffer = buffer[idx + 1..].to_string();
                            if line.is_empty() {
                                continue;
                            }
                            match serde_json::from_str::<ChatResponseLine>(&line) {
                                Ok(parsed) => {
                                    let mut usage = parsed.usage().filter(|_| parsed.done);
                                    if let Some(usage) = usage.as_mut() {
                                        usage.context_length =
                                            running_context(&client, &base_url, &model_name).await;
                                    }
                                    let chunk = StreamChunk {
                                        model: if parsed.model.is_empty() {
                                            model_name.clone()
                                        } else {
                                            parsed.model
                                        },
                                        content: parsed
                                            .message
                                            .as_ref()
                                            .map(|m| m.content.clone())
                                            .unwrap_or_default(),
                                        done: parsed.done,
                                        usage,
                                    };
                                    if tx.send(Ok(chunk)).await.is_err() {
                                        return; // consumer dropped
                                    }
                                }
                                Err(e) => {
                                    let _ = tx
                                        .send(Err(ProviderError::Stream(format!(
                                            "parse error: {}",
                                            e
                                        ))))
                                        .await;
                                }
                            }
                        }
                    }
                    Err(e) => {
                        let failure = NetworkError::from_reqwest(&e, &base_url);
                        let _ = tx
                            .send(Err(ProviderError::Stream(failure.to_string())))
                            .await;
                        return;
                    }
                }
            }
            // Flush any remaining.
            if !buffer.trim().is_empty() {
                if let Ok(parsed) = serde_json::from_str::<ChatResponseLine>(buffer.trim()) {
                    let usage = parsed.usage().filter(|_| parsed.done);
                    let chunk = StreamChunk {
                        model: if parsed.model.is_empty() {
                            model_name.clone()
                        } else {
                            parsed.model
                        },
                        content: parsed
                            .message
                            .as_ref()
                            .map(|m| m.content.clone())
                            .unwrap_or_default(),
                        done: parsed.done,
                        usage,
                    };
                    let _ = tx.send(Ok(chunk)).await;
                }
            }
        });

        let stream = tokio_stream::wrappers::ReceiverStream::new(rx);
        Ok(Box::pin(stream))
    }
}
