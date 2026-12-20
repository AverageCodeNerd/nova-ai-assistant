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
                    };
                    let _ = tx.send(Ok(chunk)).await;
                }
            }
        });

        let stream = tokio_stream::wrappers::ReceiverStream::new(rx);
        Ok(Box::pin(stream))
    }
}
