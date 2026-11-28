use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MemoryType {
    Profile,
    Episodic,
    Semantic,
    Project,
    Procedural,
    ShortTerm,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Sensitivity {
    Ordinary,
    Personal,
    Sensitive,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Persistence {
    Persistent,
    Temporary,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MemorySource {
    User,
    Inferred,
    System,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Memory {
    pub id: String,
    pub content: String,
    pub memory_type: MemoryType,
    pub category: String,
    pub tags: Vec<String>,
    pub source: MemorySource,
    pub confidence: f32,
    pub sensitivity: Sensitivity,
    pub persistence: Persistence,
    pub project_id: Option<String>,
    pub markdown_path: Option<String>,
    pub embedding_status: String,
    pub content_hash: String,
    pub markdown_hash: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_accessed_at: i64,
    pub expires_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingMemory {
    pub id: String,
    pub content: String,
    pub memory_type: MemoryType,
    pub category: String,
    pub tags: Vec<String>,
    pub source: MemorySource,
    pub confidence: f32,
    pub sensitivity: Sensitivity,
    pub persistence: Persistence,
    pub project_id: Option<String>,
    pub content_hash: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemorySearchQuery {
    pub query: String,
    pub project_id: Option<String>,
    pub memory_type: Option<MemoryType>,
    pub limit: Option<usize>,
    pub semantic: bool,
}

impl Default for MemorySearchQuery {
    fn default() -> Self {
        Self {
            query: String::new(),
            project_id: None,
            memory_type: None,
            limit: Some(20),
            semantic: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemorySearchResult {
    pub memory: Memory,
    pub score: f32,
    pub matched_by: String,
    /// Human-readable source reference, e.g. `memory:<id> (user, profile)`.
    pub source_reference: String,
    /// Whether the memory was explicitly stored, inferred, or manually imported.
    pub origin: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryStatus {
    pub directory: String,
    pub database_ok: bool,
    pub markdown_ok: bool,
    pub embedding_available: bool,
    pub embedding_model: String,
    pub memory_count: usize,
    pub pending_count: usize,
    pub conflicts: usize,
    pub auto_memory: bool,
    pub short_term_hours: u64,
    pub backup_retention: u32,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct MemorySettings {
    pub directory: String,
    pub embedding_model: String,
    pub auto_memory: bool,
    pub short_term_hours: u64,
    pub backup_retention: u32,
}

impl Default for MemorySettings {
    fn default() -> Self {
        Self {
            directory: String::new(),
            embedding_model: "nomic-embed-text".to_string(),
            auto_memory: true,
            short_term_hours: 24,
            backup_retention: 10,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryCandidate {
    pub content: String,
    pub memory_type: MemoryType,
    pub category: String,
    pub tags: Vec<String>,
    pub source: MemorySource,
    pub confidence: f32,
    pub sensitivity: Sensitivity,
    pub persistence: Persistence,
    pub requires_approval: bool,
    pub blocked: bool,
    pub block_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MemoryAnalysisResult {
    pub stored: usize,
    pub pending: usize,
    pub rejected: usize,
    pub blocked_sensitive: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupInfo {
    pub name: String,
    pub path: String,
    pub created_at: i64,
    pub size_bytes: u64,
}
