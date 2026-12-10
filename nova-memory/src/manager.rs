use crate::config::normalize_directory;
use crate::embeddings::{cosine_similarity, EmbeddingClient};
use crate::errors::MemoryError;
use crate::markdown::{self, content_hash};
use crate::security;
use crate::store::MemoryStore;
use crate::types::*;
use nova_platform::fs::{
    ensure_private_dir, ensure_private_file, require_private_file, secure_sqlite_sidecars,
    write_private_file,
};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::RwLock;

struct ManagerInner {
    settings: MemorySettings,
    store: Option<Arc<MemoryStore>>,
    embeddings: EmbeddingClient,
    error: Option<String>,
}

pub struct MemoryManager {
    inner: RwLock<ManagerInner>,
}

impl MemoryManager {
    /// Create a manager. A bad/unavailable directory does not crash the agent:
    /// the manager stays alive in a degraded state and reports the error.
    pub async fn new(requested: MemorySettings) -> Result<Self, MemoryError> {
        let normalized = match normalize_directory(&requested.directory) {
            Ok(dir) => dir,
            Err(e) => {
                let settings = MemorySettings {
                    directory: requested.directory.clone(),
                    ..requested.clone()
                };
                let embeddings = EmbeddingClient::new(None, Some(settings.embedding_model.clone()));
                return Ok(Self {
                    inner: RwLock::new(ManagerInner {
                        settings,
                        store: None,
                        embeddings,
                        error: Some(e.to_string()),
                    }),
                });
            }
        };

        let mut settings =
            MemorySettings::load(&normalized, Some(requested.embedding_model.clone()))
                .unwrap_or_else(|_| MemorySettings {
                    directory: normalized.clone(),
                    ..requested.clone()
                });
        settings.directory = normalized;
        settings.auto_memory = requested.auto_memory;
        settings.short_term_hours = requested.short_term_hours.max(1);
        settings.backup_retention = requested.backup_retention.max(1);

        let embeddings = EmbeddingClient::new(None, Some(settings.embedding_model.clone()));
        let (store, error) = match Self::initialize_store(&settings) {
            Ok(store) => (Some(Arc::new(store)), None),
            Err(e) => (None, Some(e.to_string())),
        };
        Ok(Self {
            inner: RwLock::new(ManagerInner {
                settings,
                store,
                embeddings,
                error,
            }),
        })
    }

    fn initialize_store(settings: &MemorySettings) -> Result<MemoryStore, MemoryError> {
        markdown::initialize(&settings.directory)?;
        settings.save()?;
        MemoryStore::open(&format!("{}/database/memories.db", settings.directory))
    }

    fn now() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }

    async fn snapshot(
        &self,
    ) -> (
        MemorySettings,
        Option<Arc<MemoryStore>>,
        EmbeddingClient,
        Option<String>,
    ) {
        let inner = self.inner.read().await;
        (
            inner.settings.clone(),
            inner.store.clone(),
            inner.embeddings.clone(),
            inner.error.clone(),
        )
    }

    async fn require_store(&self) -> Result<Arc<MemoryStore>, MemoryError> {
        let inner = self.inner.read().await;
        match inner.store.clone() {
            Some(store) => Ok(store),
            None => {
                Err(MemoryError::Directory(inner.error.clone().unwrap_or_else(
                    || "memory directory is unavailable".to_string(),
                )))
            }
        }
    }

    pub async fn settings(&self) -> MemorySettings {
        self.inner.read().await.settings.clone()
    }

    pub async fn status(&self) -> MemoryStatus {
        let (settings, store, embeddings, error) = self.snapshot().await;
        let mut conflicts = 0usize;
        let (memory_count, pending_count, database_ok) = match &store {
            Some(store) => {
                self.sync_markdown(store, &settings.directory);
                self.purge_expired(store, &settings.directory);
                (
                    store.count().unwrap_or(0),
                    store.pending_count().unwrap_or(0),
                    true,
                )
            }
            None => (0, 0, false),
        };
        if let Some(store) = &store {
            conflicts = store.conflict_count().unwrap_or(0);
        }
        let markdown_ok = Path::new(&settings.directory).is_dir()
            && Path::new(&settings.directory).join("database").is_dir();
        let embedding_available = embeddings.available().await;
        MemoryStatus {
            directory: settings.directory,
            database_ok,
            markdown_ok,
            embedding_available,
            embedding_model: settings.embedding_model,
            memory_count,
            pending_count,
            conflicts,
            auto_memory: settings.auto_memory,
            short_term_hours: settings.short_term_hours,
            backup_retention: settings.backup_retention,
            error,
        }
    }

    fn sync_markdown(&self, store: &MemoryStore, root: &str) {
        let now = Self::now();
        let memories = match store.list_memories(None, None) {
            Ok(m) => m,
            Err(_) => return,
        };
        for mut memory in memories {
            let Some(relative) = memory.markdown_path.clone() else {
                continue;
            };
            let path = match markdown::safe_join(root, &relative) {
                Ok(p) => p,
                Err(_) => {
                    let _ = store.record_conflict(
                        &memory.id,
                        "stored markdown path failed validation",
                        now,
                    );
                    continue;
                }
            };
            if !path.exists() {
                let _ = store.record_conflict(&memory.id, "markdown file is missing", now);
                continue;
            }
            let parsed = match markdown::read_memory_path(&path) {
                Ok(p) => p,
                Err(e) => {
                    let _ = store.record_conflict(
                        &memory.id,
                        &format!("cannot read markdown: {e}"),
                        now,
                    );
                    continue;
                }
            };
            if parsed.hash == memory.markdown_hash {
                let _ = store.clear_conflict(&memory.id);
                continue;
            }
            if let Some(id) = parsed.fields.get("id") {
                if id != &memory.id {
                    let _ = store.record_conflict(
                        &memory.id,
                        "markdown frontmatter id does not match database id",
                        now,
                    );
                    continue;
                }
            }
            if parsed.body.trim().is_empty() {
                let _ = store.record_conflict(&memory.id, "markdown body is empty", now);
                continue;
            }
            if security::contains_secret(&parsed.body) {
                let _ = store.record_conflict(
                    &memory.id,
                    "markdown edit contains credential-like content and was not imported",
                    now,
                );
                continue;
            }

            memory.content = parsed.body;
            memory.content_hash = Self::dedup_hash(&memory.content, memory.project_id.as_deref());
            memory.markdown_hash = parsed.hash;
            if let Some(v) = parsed.fields.get("type") {
                memory.memory_type = parse_enum(v, memory.memory_type);
            }
            if let Some(v) = parsed.fields.get("category") {
                memory.category = v.clone();
            }
            if let Some(v) = parsed.fields.get("tags") {
                memory.tags = markdown::parse_tags(v);
            }
            if let Some(v) = parsed.fields.get("source") {
                memory.source = parse_enum(v, memory.source);
            }
            if let Some(v) = parsed.fields.get("confidence") {
                if let Ok(c) = v.parse::<f32>() {
                    memory.confidence = c.clamp(0.0, 1.0);
                }
            }
            if let Some(v) = parsed.fields.get("sensitivity") {
                memory.sensitivity = parse_enum(v, memory.sensitivity);
            }
            if let Some(v) = parsed.fields.get("persistence") {
                memory.persistence = parse_enum(v, memory.persistence);
            }
            if let Some(v) = parsed.fields.get("project") {
                memory.project_id = if v.is_empty() { None } else { Some(v.clone()) };
            }
            if let Some(v) = parsed.fields.get("updated_at") {
                if let Ok(ts) = v.parse::<i64>() {
                    memory.updated_at = ts;
                }
            }
            let _ = store.update_memory(&memory);
            let _ = store.clear_conflict(&memory.id);
        }
    }

    fn purge_expired(&self, store: &MemoryStore, root: &str) {
        let Ok(expired) = store.delete_expired(Self::now()) else {
            return;
        };
        for (id, relative) in expired {
            if let Some(relative) = relative {
                let _ = markdown::delete_memory_file(root, &relative);
            }
            let _ = markdown::delete_embedding_file(root, &id);
        }
    }

    fn validate_memory(memory: &Memory) -> Result<(), MemoryError> {
        let content = memory.content.trim();
        if content.is_empty() {
            return Err(MemoryError::Invalid(
                "memory content cannot be empty".into(),
            ));
        }
        if content.len() > 20_000 {
            return Err(MemoryError::Invalid(
                "memory content exceeds 20,000 characters".into(),
            ));
        }
        if security::contains_secret(content) {
            return Err(MemoryError::Invalid(
                "credential-like content is never stored".into(),
            ));
        }
        if memory.sensitivity == Sensitivity::Sensitive {
            return Err(MemoryError::Invalid(
                "sensitive memories are never stored".into(),
            ));
        }
        if memory.category.trim().is_empty() || memory.category.len() > 64 {
            return Err(MemoryError::Invalid("invalid memory category".into()));
        }
        if memory.tags.len() > 32 {
            return Err(MemoryError::Invalid("too many memory tags".into()));
        }
        if !(0.0..=1.0).contains(&memory.confidence) {
            return Err(MemoryError::Invalid(
                "confidence must be between 0 and 1".into(),
            ));
        }
        Ok(())
    }

    fn dedup_hash(content: &str, project_id: Option<&str>) -> String {
        let normalized = content
            .trim()
            .to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        content_hash(&format!("{}|{}", normalized, project_id.unwrap_or("")))
    }

    pub async fn create_memory(&self, mut memory: Memory) -> Result<Memory, MemoryError> {
        let (settings, store, embeddings, _) = self.snapshot().await;
        let store = store
            .ok_or_else(|| MemoryError::Directory("memory directory is unavailable".into()))?;
        Self::validate_memory(&memory)?;
        self.sync_markdown(&store, &settings.directory);

        let now = Self::now();
        if memory.id.trim().is_empty() {
            memory.id = uuid::Uuid::new_v4().to_string();
        }
        memory.content = memory.content.trim().to_string();
        if memory.created_at == 0 {
            memory.created_at = now;
        }
        memory.updated_at = now;
        memory.last_accessed_at = now;
        memory.content_hash = Self::dedup_hash(&memory.content, memory.project_id.as_deref());
        memory.markdown_hash = content_hash(&memory.content);
        if memory.persistence == Persistence::Temporary && memory.expires_at.is_none() {
            memory.expires_at = Some(now + settings.short_term_hours as i64 * 3600);
        }
        memory.embedding_status = "pending".to_string();

        if store.has_duplicate(&memory.content_hash, memory.project_id.as_deref())? {
            return Err(MemoryError::Conflict(
                "duplicate memory already stored".into(),
            ));
        }
        memory.markdown_path = None;
        let relative = markdown::write_memory(&settings.directory, &memory, None)?;
        memory.markdown_path = Some(relative.clone());

        let embedding = if embeddings.available().await {
            match embeddings.embed(&memory.content).await {
                Ok(vector) => {
                    store.insert_embedding(&memory.id, &vector, embeddings.model_name())?;
                    let _ = markdown::write_embedding_file(
                        &settings.directory,
                        &memory.id,
                        &vector,
                        embeddings.model_name(),
                    );
                    memory.embedding_status = "done".to_string();
                    Some(vector)
                }
                Err(e) => {
                    memory.embedding_status = "failed".to_string();
                    tracing::warn!("embedding failed for memory {}: {}", memory.id, e);
                    None
                }
            }
        } else {
            memory.embedding_status = "none".to_string();
            None
        };
        let _ = embedding;

        if let Err(e) = store.insert_memory(&memory) {
            let _ = markdown::delete_memory_file(&settings.directory, &relative);
            let _ = markdown::delete_embedding_file(&settings.directory, &memory.id);
            return Err(e);
        }
        Ok(memory)
    }

    pub async fn get_memory(&self, id: &str) -> Result<Memory, MemoryError> {
        let (settings, store, _, _) = self.snapshot().await;
        let store = store
            .ok_or_else(|| MemoryError::Directory("memory directory is unavailable".into()))?;
        self.sync_markdown(&store, &settings.directory);
        let mut memory = store.get_memory(id)?;
        memory.last_accessed_at = Self::now();
        let _ = store.touch(id, memory.last_accessed_at);
        Ok(memory)
    }

    pub async fn list_memories(
        &self,
        project_id: Option<String>,
        memory_type: Option<MemoryType>,
    ) -> Result<Vec<Memory>, MemoryError> {
        let (settings, store, _, _) = self.snapshot().await;
        let store = store
            .ok_or_else(|| MemoryError::Directory("memory directory is unavailable".into()))?;
        self.sync_markdown(&store, &settings.directory);
        self.purge_expired(&store, &settings.directory);
        store.list_memories(project_id.as_deref(), memory_type)
    }

    pub async fn update_memory(&self, mut memory: Memory) -> Result<Memory, MemoryError> {
        let (settings, store, embeddings, _) = self.snapshot().await;
        let store = store
            .ok_or_else(|| MemoryError::Directory("memory directory is unavailable".into()))?;
        Self::validate_memory(&memory)?;
        self.sync_markdown(&store, &settings.directory);
        let existing = store.get_memory(&memory.id)?;

        let now = Self::now();
        memory.content = memory.content.trim().to_string();
        memory.created_at = existing.created_at;
        memory.updated_at = now;
        memory.last_accessed_at = now;
        if memory.expires_at.is_none() && existing.persistence == Persistence::Temporary {
            memory.expires_at = existing.expires_at;
        }
        memory.content_hash = Self::dedup_hash(&memory.content, memory.project_id.as_deref());
        memory.markdown_hash = content_hash(&memory.content);

        let relative = markdown::write_memory(
            &settings.directory,
            &memory,
            Some(existing.markdown_hash.as_str()),
        )?;
        memory.markdown_path = Some(relative);

        if embeddings.available().await {
            match embeddings.embed(&memory.content).await {
                Ok(vector) => {
                    store.insert_embedding(&memory.id, &vector, embeddings.model_name())?;
                    let _ = markdown::write_embedding_file(
                        &settings.directory,
                        &memory.id,
                        &vector,
                        embeddings.model_name(),
                    );
                    memory.embedding_status = "done".to_string();
                }
                Err(e) => {
                    memory.embedding_status = "failed".to_string();
                    tracing::warn!("embedding failed for memory {}: {}", memory.id, e);
                }
            }
        } else {
            memory.embedding_status = "none".to_string();
            store.delete_embedding(&memory.id)?;
            let _ = markdown::delete_embedding_file(&settings.directory, &memory.id);
        }
        store.update_memory(&memory)?;
        Ok(memory)
    }

    pub async fn delete_memory(&self, id: &str) -> Result<(), MemoryError> {
        let (settings, store, _, _) = self.snapshot().await;
        let store = store
            .ok_or_else(|| MemoryError::Directory("memory directory is unavailable".into()))?;
        self.sync_markdown(&store, &settings.directory);
        let memory = store.get_memory(id)?;
        if let Some(relative) = &memory.markdown_path {
            let _ = markdown::delete_memory_file(&settings.directory, relative);
        }
        let _ = markdown::delete_embedding_file(&settings.directory, id);
        store.delete_memory(id)
    }

    pub async fn search(
        &self,
        query: MemorySearchQuery,
    ) -> Result<Vec<MemorySearchResult>, MemoryError> {
        let (settings, store, embeddings, _) = self.snapshot().await;
        let store = store
            .ok_or_else(|| MemoryError::Directory("memory directory is unavailable".into()))?;
        self.sync_markdown(&store, &settings.directory);
        self.purge_expired(&store, &settings.directory);
        let mut memories = store.list_memories(query.project_id.as_deref(), query.memory_type)?;
        let limit = query.limit.unwrap_or(20).clamp(1, 100);
        let lower = query.query.trim().to_lowercase();
        let tokens: Vec<&str> = lower.split_whitespace().filter(|t| t.len() >= 3).collect();

        let mut query_vector = None;
        if query.semantic && !lower.is_empty() && embeddings.available().await {
            query_vector = embeddings.embed(&query.query).await.ok();
        }
        let embedding_map: HashMap<String, Vec<f32>> = if query_vector.is_some() {
            store
                .all_embeddings()
                .unwrap_or_default()
                .into_iter()
                .collect()
        } else {
            HashMap::new()
        };

        let now = Self::now();
        let mut results = Vec::new();
        for memory in memories.drain(..) {
            let content = memory.content.to_lowercase();
            let haystack = format!(
                "{} {} {}",
                content,
                memory.category.to_lowercase(),
                memory.tags.iter().fold(String::new(), |mut acc, t| {
                    acc.push(' ');
                    acc.push_str(&t.to_lowercase());
                    acc
                })
            );
            let token_hits = tokens
                .iter()
                .filter(|token| haystack.contains(**token))
                .count();
            let exact_bonus = if !lower.is_empty() && haystack.contains(&lower) {
                0.25
            } else {
                0.0
            };
            let keyword = if tokens.is_empty() {
                0.0
            } else {
                (token_hits as f32 / tokens.len() as f32) * 0.75 + exact_bonus
            };

            let semantic = match (&query_vector, embedding_map.get(&memory.id)) {
                (Some(qv), Some(mv)) => cosine_similarity(qv, mv).max(0.0),
                _ => 0.0,
            };
            if keyword <= 0.0 && semantic <= 0.05 {
                continue;
            }
            let age_days = (now - memory.updated_at).max(0) as f32 / 86_400.0;
            let recency = 1.0 / (1.0 + age_days / 30.0);
            let type_weight = match memory.memory_type {
                MemoryType::Profile | MemoryType::Project => 1.0,
                MemoryType::Semantic | MemoryType::Procedural => 0.8,
                MemoryType::Episodic => 0.6,
                MemoryType::ShortTerm => 0.4,
            };
            let project_boost = if query.project_id.is_some() && memory.project_id.is_some() {
                1.0
            } else {
                0.0
            };
            let score = keyword * 0.45
                + semantic * 0.35
                + recency * 0.08
                + memory.confidence.clamp(0.0, 1.0) * 0.07
                + type_weight * 0.03
                + project_boost * 0.02;
            let matched_by = if keyword > 0.0 && semantic > 0.05 {
                "hybrid"
            } else if semantic > 0.05 {
                "semantic"
            } else {
                "keyword"
            };
            results.push(MemorySearchResult {
                source_reference: format!(
                    "memory:{} [{} {}] {}",
                    memory.id,
                    memory.source_as_str(),
                    memory.memory_type_as_str(),
                    memory.markdown_path.as_deref().unwrap_or("no-file")
                ),
                origin: memory.source_as_str().to_string(),
                memory,
                score,
                matched_by: matched_by.to_string(),
            });
        }
        results.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        results.truncate(limit);
        Ok(results)
    }

    pub async fn create_pending(
        &self,
        pending: PendingMemory,
    ) -> Result<PendingMemory, MemoryError> {
        let (settings, store, _, _) = self.snapshot().await;
        let store = store
            .ok_or_else(|| MemoryError::Directory("memory directory is unavailable".into()))?;
        Self::validate_pending(&pending)?;
        self.sync_markdown(&store, &settings.directory);
        let mut pending = pending;
        if pending.id.trim().is_empty() {
            pending.id = uuid::Uuid::new_v4().to_string();
        }
        pending.content = pending.content.trim().to_string();
        pending.content_hash = Self::dedup_hash(&pending.content, pending.project_id.as_deref());
        if pending.created_at == 0 {
            pending.created_at = Self::now();
        }
        if store.has_duplicate(&pending.content_hash, pending.project_id.as_deref())? {
            return Err(MemoryError::Conflict(
                "duplicate memory already stored".into(),
            ));
        }
        store.insert_pending(&pending)?;
        Ok(pending)
    }

    fn validate_pending(pending: &PendingMemory) -> Result<(), MemoryError> {
        let content = pending.content.trim();
        if content.is_empty() {
            return Err(MemoryError::Invalid(
                "pending memory content cannot be empty".into(),
            ));
        }
        if security::contains_secret(content) || pending.sensitivity == Sensitivity::Sensitive {
            return Err(MemoryError::Invalid(
                "sensitive memories are never retained".into(),
            ));
        }
        Ok(())
    }

    pub async fn list_pending(&self) -> Result<Vec<PendingMemory>, MemoryError> {
        let store = self.require_store().await?;
        store.list_pending()
    }

    pub async fn approve_pending(
        &self,
        id: &str,
        edited: Option<Memory>,
    ) -> Result<Memory, MemoryError> {
        let pending = self.require_store().await?.get_pending(id)?;
        let mut memory = edited.unwrap_or_else(|| Memory {
            id: String::new(),
            content: pending.content.clone(),
            memory_type: pending.memory_type,
            category: pending.category.clone(),
            tags: pending.tags.clone(),
            source: pending.source,
            confidence: pending.confidence,
            sensitivity: pending.sensitivity,
            persistence: pending.persistence,
            project_id: pending.project_id.clone(),
            markdown_path: None,
            embedding_status: String::new(),
            content_hash: pending.content_hash.clone(),
            markdown_hash: String::new(),
            created_at: 0,
            updated_at: 0,
            last_accessed_at: 0,
            expires_at: None,
        });
        memory.project_id = memory.project_id.or_else(|| pending.project_id.clone());
        let created = self.create_memory(memory).await?;
        let store = self.require_store().await?;
        store.delete_pending(id)?;
        Ok(created)
    }

    pub async fn reject_pending(&self, id: &str) -> Result<(), MemoryError> {
        let store = self.require_store().await?;
        store.delete_pending(id)
    }

    pub async fn reindex(&self) -> Result<usize, MemoryError> {
        let (settings, store, embeddings, _) = self.snapshot().await;
        let store = store
            .ok_or_else(|| MemoryError::Directory("memory directory is unavailable".into()))?;
        if !embeddings.available().await {
            return Err(MemoryError::Embedding(format!(
                "embedding model '{}' is not installed in Ollama",
                settings.embedding_model
            )));
        }
        store.clear_embeddings()?;
        let memories = store.list_memories(None, None)?;
        let mut count = 0usize;
        for memory in memories {
            match embeddings.embed(&memory.content).await {
                Ok(vector) => {
                    store.insert_embedding(&memory.id, &vector, embeddings.model_name())?;
                    let _ = markdown::write_embedding_file(
                        &settings.directory,
                        &memory.id,
                        &vector,
                        embeddings.model_name(),
                    );
                    let _ = store.set_embedding_status(&memory.id, "done");
                    count += 1;
                }
                Err(e) => {
                    tracing::warn!("reindex failed for {}: {}", memory.id, e);
                    let _ = store.set_embedding_status(&memory.id, "failed");
                }
            }
        }
        Ok(count)
    }

    /// Analyze a conversation, then store or propose memories. Called after the
    /// streaming response finishes so chat latency is not affected.
    pub async fn analyze_and_store(
        &self,
        messages: &[(String, String)],
        project_id: Option<&str>,
    ) -> Result<MemoryAnalysisResult, MemoryError> {
        let mut result = MemoryAnalysisResult::default();
        let settings = self.settings().await;
        if !settings.auto_memory {
            return Ok(result);
        }
        let analysis = security::analyze_conversation(messages);
        result.blocked_sensitive = analysis.blocked_sensitive;
        for candidate in analysis.candidates {
            if candidate.blocked {
                result.rejected += 1;
                continue;
            }
            if candidate.requires_approval || candidate.sensitivity != Sensitivity::Ordinary {
                let pending = PendingMemory {
                    id: uuid::Uuid::new_v4().to_string(),
                    content: candidate.content,
                    memory_type: candidate.memory_type,
                    category: candidate.category,
                    tags: candidate.tags,
                    source: candidate.source,
                    confidence: candidate.confidence,
                    sensitivity: candidate.sensitivity,
                    persistence: candidate.persistence,
                    project_id: project_id.map(str::to_string),
                    content_hash: String::new(),
                    created_at: Self::now(),
                };
                match self.create_pending(pending).await {
                    Ok(_) => result.pending += 1,
                    Err(_) => result.rejected += 1,
                }
            } else {
                let memory = Memory {
                    id: uuid::Uuid::new_v4().to_string(),
                    content: candidate.content,
                    memory_type: candidate.memory_type,
                    category: candidate.category,
                    tags: candidate.tags,
                    source: candidate.source,
                    confidence: candidate.confidence,
                    sensitivity: candidate.sensitivity,
                    persistence: candidate.persistence,
                    project_id: project_id.map(str::to_string),
                    markdown_path: None,
                    embedding_status: String::new(),
                    content_hash: String::new(),
                    markdown_hash: String::new(),
                    created_at: 0,
                    updated_at: 0,
                    last_accessed_at: 0,
                    expires_at: None,
                };
                match self.create_memory(memory).await {
                    Ok(_) => result.stored += 1,
                    Err(_) => result.rejected += 1,
                }
            }
        }
        Ok(result)
    }

    pub async fn backup(&self) -> Result<String, MemoryError> {
        let (settings, store, _, _) = self.snapshot().await;
        let store = store
            .ok_or_else(|| MemoryError::Directory("memory directory is unavailable".into()))?;
        store.checkpoint()?;
        let backup_dir = Path::new(&settings.directory).join("backups");
        ensure_private_dir(&backup_dir).map_err(|e| MemoryError::Io(e.to_string()))?;
        let name = format!(
            "memories-{}-{}.db",
            Self::now(),
            uuid::Uuid::new_v4().simple()
        );
        let destination = backup_dir.join(&name);
        ensure_private_file(&destination).map_err(|e| MemoryError::Io(e.to_string()))?;
        std::fs::copy(
            Path::new(&settings.directory)
                .join("database")
                .join("memories.db"),
            &destination,
        )
        .map_err(|e| MemoryError::Io(e.to_string()))?;
        require_private_file(&destination).map_err(|e| MemoryError::Io(e.to_string()))?;
        let manifest = serde_json::json!({
            "created_at": Self::now(),
            "memory_count": store.count().unwrap_or(0),
        });
        write_private_file(
            &backup_dir.join(format!("{name}.json")),
            serde_json::to_string(&manifest)
                .map_err(|e| MemoryError::Invalid(e.to_string()))?
                .as_bytes(),
        )
        .map_err(|e| MemoryError::Io(e.to_string()))?;
        self.prune_backups(&backup_dir, settings.backup_retention)?;
        Ok(destination.to_string_lossy().to_string())
    }

    fn prune_backups(&self, backup_dir: &Path, retention: u32) -> Result<(), MemoryError> {
        let mut files: Vec<_> = std::fs::read_dir(backup_dir)
            .map_err(|e| MemoryError::Io(e.to_string()))?
            .filter_map(Result::ok)
            .filter(|e| {
                e.path()
                    .extension()
                    .and_then(|x| x.to_str())
                    .map(|x| x == "db")
                    .unwrap_or(false)
            })
            .collect();
        files.sort_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
        let keep = retention.max(1) as usize;
        let excess = files.len().saturating_sub(keep);
        if excess == 0 {
            return Ok(());
        }
        for entry in files.into_iter().take(excess) {
            let path = entry.path();
            let mut manifest = path.clone().into_os_string();
            manifest.push(".json");
            let _ = std::fs::remove_file(path);
            let _ = std::fs::remove_file(PathBuf::from(manifest));
        }
        Ok(())
    }

    pub async fn list_backups(&self) -> Result<Vec<BackupInfo>, MemoryError> {
        let settings = self.settings().await;
        let backup_dir = Path::new(&settings.directory).join("backups");
        if !backup_dir.exists() {
            return Ok(Vec::new());
        }
        let mut result = Vec::new();
        for entry in std::fs::read_dir(&backup_dir)
            .map_err(|e| MemoryError::Io(e.to_string()))?
            .filter_map(Result::ok)
        {
            let path = entry.path();
            if path.extension().and_then(|x| x.to_str()) != Some("db") {
                continue;
            }
            let meta = entry
                .metadata()
                .map_err(|e| MemoryError::Io(e.to_string()))?;
            let created_at = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            result.push(BackupInfo {
                name: entry.file_name().to_string_lossy().to_string(),
                path: path.to_string_lossy().to_string(),
                created_at,
                size_bytes: meta.len(),
            });
        }
        result.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        Ok(result)
    }

    fn validate_backup_path(
        &self,
        settings: &MemorySettings,
        value: &str,
    ) -> Result<PathBuf, MemoryError> {
        let backup_dir = Path::new(&settings.directory).join("backups");
        let candidate = if Path::new(value).is_absolute() {
            PathBuf::from(value)
        } else {
            backup_dir.join(value)
        };
        for component in candidate.components() {
            if matches!(component, Component::ParentDir) {
                return Err(MemoryError::Invalid(
                    "backup path traversal rejected".into(),
                ));
            }
        }
        let canonical_dir =
            std::fs::canonicalize(&backup_dir).map_err(|e| MemoryError::Io(e.to_string()))?;
        let canonical = std::fs::canonicalize(&candidate)
            .map_err(|_| MemoryError::NotFound("backup not found".into()))?;
        if !canonical.starts_with(canonical_dir) {
            return Err(MemoryError::Invalid(
                "backup path escapes backup directory".into(),
            ));
        }
        Ok(canonical)
    }

    pub async fn restore_backup(&self, value: &str) -> Result<(), MemoryError> {
        let settings = self.settings().await;
        let backup = self.validate_backup_path(&settings, value)?;
        let db_path = Path::new(&settings.directory)
            .join("database")
            .join("memories.db");
        let temp = Path::new(&settings.directory)
            .join("database")
            .join(format!(
                "memories-restore-{}.db",
                uuid::Uuid::new_v4().simple()
            ));

        let mut inner = self.inner.write().await;
        let old_store = inner.store.take();
        // Release the SQLite connection before replacing its files. On Windows
        // an open WAL connection keeps the database locked and rename fails.
        drop(old_store);
        let result = (|| -> Result<(), MemoryError> {
            require_private_file(&backup).map_err(|e| MemoryError::Io(e.to_string()))?;
            ensure_private_file(&temp).map_err(|e| MemoryError::Io(e.to_string()))?;
            std::fs::copy(&backup, &temp).map_err(|e| MemoryError::Io(e.to_string()))?;
            for suffix in ["", "-wal", "-shm"] {
                let path = PathBuf::from(format!("{}{}", db_path.to_string_lossy(), suffix));
                if path.exists() {
                    std::fs::remove_file(&path).map_err(|e| MemoryError::Io(e.to_string()))?;
                }
            }
            std::fs::rename(&temp, &db_path).map_err(|e| MemoryError::Io(e.to_string()))?;
            secure_sqlite_sidecars(&db_path).map_err(|e| MemoryError::Io(e.to_string()))?;
            Ok(())
        })();
        if let Err(e) = result {
            let _ = std::fs::remove_file(&temp);
            inner.store = MemoryStore::open(&db_path.to_string_lossy())
                .ok()
                .map(Arc::new);
            return Err(e);
        }
        match MemoryStore::open(&db_path.to_string_lossy()) {
            Ok(store) => {
                inner.store = Some(Arc::new(store));
                inner.error = None;
                Ok(())
            }
            Err(e) => {
                inner.store = None;
                inner.error = Some(e.to_string());
                Err(e)
            }
        }
    }

    pub async fn delete_backup(&self, value: &str) -> Result<(), MemoryError> {
        let settings = self.settings().await;
        let path = self.validate_backup_path(&settings, value)?;
        std::fs::remove_file(&path).map_err(|e| MemoryError::Io(e.to_string()))?;
        let mut manifest = path.clone().into_os_string();
        manifest.push(".json");
        let _ = std::fs::remove_file(PathBuf::from(manifest));
        Ok(())
    }

    pub async fn update_settings(
        &self,
        requested: MemorySettings,
    ) -> Result<MemorySettings, MemoryError> {
        let directory = normalize_directory(&requested.directory)?;
        let mut settings = MemorySettings {
            directory,
            embedding_model: requested.embedding_model.trim().to_string(),
            auto_memory: requested.auto_memory,
            short_term_hours: requested.short_term_hours.max(1),
            backup_retention: requested.backup_retention.max(1),
        };
        if settings.embedding_model.is_empty() {
            settings.embedding_model = "nomic-embed-text".to_string();
        }
        let store = Self::initialize_store(&settings)?;
        let embeddings = EmbeddingClient::new(None, Some(settings.embedding_model.clone()));

        let mut inner = self.inner.write().await;
        let old_model = inner.settings.embedding_model.clone();
        let old_dir = inner.settings.directory.clone();
        if old_model != settings.embedding_model || old_dir != settings.directory {
            let _ = store.clear_embeddings();
        }
        inner.settings = settings.clone();
        inner.store = Some(Arc::new(store));
        inner.embeddings = embeddings;
        inner.error = None;
        Ok(settings)
    }
}

impl Memory {
    fn source_as_str(&self) -> &'static str {
        match self.source {
            MemorySource::User => "user",
            MemorySource::Inferred => "inferred",
            MemorySource::System => "system",
        }
    }

    fn memory_type_as_str(&self) -> &'static str {
        match self.memory_type {
            MemoryType::Profile => "profile",
            MemoryType::Episodic => "episodic",
            MemoryType::Semantic => "semantic",
            MemoryType::Project => "project",
            MemoryType::Procedural => "procedural",
            MemoryType::ShortTerm => "short_term",
        }
    }
}

fn parse_enum<T: serde::de::DeserializeOwned>(value: &str, fallback: T) -> T {
    serde_json::from_value(serde_json::Value::String(value.to_string())).unwrap_or(fallback)
}
