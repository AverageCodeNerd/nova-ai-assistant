use crate::errors::MemoryError;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::time::Duration;

const DEFAULT_MODEL: &str = "nomic-embed-text";

#[derive(Clone)]
pub struct EmbeddingClient {
    base_url: String,
    model: String,
    client: Client,
}

#[derive(Serialize)]
struct EmbedRequest<'a> {
    model: &'a str,
    prompt: &'a str,
}

#[derive(Deserialize)]
struct EmbedResponse {
    #[serde(default)]
    embedding: Vec<f32>,
}

impl EmbeddingClient {
    pub fn new(base_url: Option<String>, model: Option<String>) -> Self {
        let client = Client::builder().timeout(Duration::from_secs(120)).build().unwrap();
        Self {
            base_url: base_url.unwrap_or_else(|| "http://127.0.0.1:11434".to_string()),
            model: model.unwrap_or_else(|| DEFAULT_MODEL.to_string()),
            client,
        }
    }

    pub fn model_name(&self) -> &str {
        &self.model
    }

    pub async fn available(&self) -> bool {
        // Check if model exists in Ollama tags.
        let url = format!("{}/api/tags", self.base_url);
        match self.client.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(json) = resp.json::<serde_json::Value>().await {
                    if let Some(models) = json.get("models").and_then(|m| m.as_array()) {
                        return models.iter().any(|m| {
                            m.get("name")
                                .and_then(|n| n.as_str())
                                .map(|n| n == self.model || n.starts_with(&format!("{}:", self.model)))
                                .unwrap_or(false)
                        });
                    }
                }
                false
            }
            _ => false,
        }
    }

    pub async fn embed(&self, text: &str) -> Result<Vec<f32>, MemoryError> {
        let url = format!("{}/api/embeddings", self.base_url);
        let body = EmbedRequest { model: &self.model, prompt: text };
        let resp = self
            .client
            .post(&url)
            .json(&body)
            .send()
            .await
            .map_err(|e| MemoryError::Embedding(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(MemoryError::Embedding(format!("http {}", resp.status())));
        }
        let er: EmbedResponse = resp.json().await.map_err(|e| MemoryError::Embedding(e.to_string()))?;
        if er.embedding.is_empty() {
            return Err(MemoryError::Embedding("empty embedding".into()));
        }
        Ok(er.embedding)
    }
}

pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0;
    let mut na = 0.0;
    let mut nb = 0.0;
    for i in 0..a.len() {
        dot += a[i] * b[i];
        na += a[i] * a[i];
        nb += b[i] * b[i];
    }
    let denom = (na.sqrt() * nb.sqrt()).max(1e-8);
    dot / denom
}