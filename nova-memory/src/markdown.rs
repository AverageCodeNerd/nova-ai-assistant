use crate::errors::MemoryError;
use crate::types::{Memory, MemoryType};
use nova_platform::fs::{ensure_private_dir, read_private_file, write_private_file};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Component, Path, PathBuf};

const SUBDIRS: &[&str] = &[
    "database",
    "profile",
    "knowledge",
    "projects",
    "workflows",
    "conversations",
    "embeddings",
    "backups",
    "attachments",
];

#[derive(Debug, Clone)]
pub struct ParsedMarkdown {
    pub fields: HashMap<String, String>,
    pub body: String,
    pub hash: String,
}

pub fn initialize(root: &str) -> Result<(), MemoryError> {
    let base = Path::new(root);
    ensure_private_dir(base).map_err(|e| MemoryError::Io(e.to_string()))?;
    for sub in SUBDIRS {
        ensure_private_dir(&base.join(sub)).map_err(|e| MemoryError::Io(e.to_string()))?;
    }
    Ok(())
}

pub fn content_hash(content: &str) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    content.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Join a stored relative path to the memory root while rejecting traversal
/// and absolute paths. Stored paths use forward slashes for portability.
pub fn safe_join(root: &str, relative: &str) -> Result<PathBuf, MemoryError> {
    let root_path = Path::new(root);
    let rel = Path::new(relative);
    let mut out = root_path.to_path_buf();
    for component in rel.components() {
        match component {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(MemoryError::Invalid(format!(
                    "unsafe memory path rejected: {relative}"
                )));
            }
        }
    }
    Ok(out)
}

fn relative_path(memory: &Memory) -> String {
    if let Some(existing) = &memory.markdown_path {
        if !existing.trim().is_empty() {
            // Windows stores portable forward-slash relative paths. On Unix a
            // backslash is a legal filename byte, so rewriting it would point
            // at a different path instead of preserving the stored name.
            #[cfg(windows)]
            {
                return existing.replace('\\', "/");
            }
            #[cfg(not(windows))]
            {
                return existing.clone();
            }
        }
    }
    if !is_safe_id(&memory.id) {
        return format!("knowledge/unsafe-{}.md", content_hash(&memory.id));
    }
    let subdir = match memory.memory_type {
        MemoryType::Profile => "profile",
        MemoryType::Project => "projects",
        MemoryType::Procedural => "workflows",
        MemoryType::Episodic => "conversations",
        MemoryType::Semantic | MemoryType::ShortTerm => "knowledge",
    };
    format!("{subdir}/{}.md", memory.id)
}

fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Write the human-readable mirror. If the file exists and its content hash
/// differs from `expected_hash`, the call fails instead of clobbering a manual edit.
pub fn write_memory(
    root: &str,
    memory: &Memory,
    expected_hash: Option<&str>,
) -> Result<String, MemoryError> {
    let relative = relative_path(memory);
    let path = safe_join(root, &relative)?;
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent).map_err(|e| MemoryError::Io(e.to_string()))?;
    }
    if path.exists() {
        let current = read_memory_path(&path)?;
        if expected_hash.map(|h| h != current.hash).unwrap_or(true) {
            return Err(MemoryError::Conflict(format!(
                "markdown file {relative} was modified outside NOVA"
            )));
        }
    }

    let body = memory.content.trim_end().to_string();
    let tags =
        serde_json::to_string(&memory.tags).map_err(|e| MemoryError::Invalid(e.to_string()))?;
    let document = format!(
        "---\nid: {}\ntype: {}\ncategory: {}\ntags: {}\nsource: {}\nconfidence: {}\nsensitivity: {}\npersistence: {}\nproject: {}\ncontent_hash: {}\ncreated_at: {}\nupdated_at: {}\n---\n\n{}\n",
        memory.id,
        enum_string(memory.memory_type),
        escape_value(&memory.category),
        tags,
        enum_string(memory.source),
        memory.confidence,
        enum_string(memory.sensitivity),
        enum_string(memory.persistence),
        escape_value(memory.project_id.as_deref().unwrap_or("")),
        content_hash(&body),
        memory.created_at,
        memory.updated_at,
        body,
    );
    write_private_file(&path, document.as_bytes()).map_err(|e| MemoryError::Io(e.to_string()))?;
    Ok(relative)
}

pub fn read_memory(path: &str) -> Result<ParsedMarkdown, MemoryError> {
    read_memory_path(Path::new(path))
}

/// Path-based reader preserves valid non-UTF-8 Unix markdown paths instead of
/// round-tripping an already canonical `PathBuf` through a lossy string.
pub fn read_memory_path(path: &Path) -> Result<ParsedMarkdown, MemoryError> {
    let bytes = read_private_file(path).map_err(|e| MemoryError::Io(e.to_string()))?;
    let text = String::from_utf8(bytes).map_err(|e| MemoryError::Invalid(e.to_string()))?;
    let mut lines = text.lines();
    let first = lines.next().unwrap_or("").trim();
    if first != "---" {
        return Ok(ParsedMarkdown {
            fields: HashMap::new(),
            body: text.trim_end().to_string(),
            hash: content_hash(text.trim_end()),
        });
    }
    let mut fields = HashMap::new();
    let mut body = String::new();
    let mut in_frontmatter = true;
    for line in lines {
        if in_frontmatter {
            if line.trim() == "---" {
                in_frontmatter = false;
            } else if let Some((key, value)) = line.split_once(':') {
                fields.insert(key.trim().to_string(), unescape_value(value.trim()));
            }
        } else {
            body.push_str(line);
            body.push('\n');
        }
    }
    let body = body.trim_start_matches('\n').trim_end().to_string();
    let hash = content_hash(&body);
    Ok(ParsedMarkdown { fields, body, hash })
}

pub fn delete_memory_file(root: &str, relative: &str) -> Result<(), MemoryError> {
    let path = safe_join(root, relative)?;
    if path.exists() {
        fs::remove_file(path).map_err(|e| MemoryError::Io(e.to_string()))?;
    }
    Ok(())
}

pub fn write_embedding_file(
    root: &str,
    memory_id: &str,
    vector: &[f32],
    model: &str,
) -> Result<(), MemoryError> {
    if !is_safe_id(memory_id) {
        return Err(MemoryError::Invalid(
            "invalid memory id for embedding".into(),
        ));
    }
    let path = Path::new(root)
        .join("embeddings")
        .join(format!("{memory_id}.json"));
    ensure_private_dir(path.parent().unwrap()).map_err(|e| MemoryError::Io(e.to_string()))?;
    let payload = serde_json::json!({ "id": memory_id, "model": model, "vector": vector });
    write_private_file(
        &path,
        serde_json::to_string(&payload)
            .map_err(|e| MemoryError::Invalid(e.to_string()))?
            .as_bytes(),
    )
    .map_err(|e| MemoryError::Io(e.to_string()))
}

pub fn delete_embedding_file(root: &str, memory_id: &str) -> Result<(), MemoryError> {
    if !is_safe_id(memory_id) {
        return Ok(());
    }
    let path = Path::new(root)
        .join("embeddings")
        .join(format!("{memory_id}.json"));
    if path.exists() {
        fs::remove_file(path).map_err(|e| MemoryError::Io(e.to_string()))?;
    }
    Ok(())
}

pub fn parse_tags(value: &str) -> Vec<String> {
    match serde_json::from_str::<Value>(value) {
        Ok(Value::Array(items)) => items
            .into_iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        Ok(Value::String(s)) => s
            .trim_matches(['[', ']'].as_ref())
            .split(',')
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

fn enum_string<T: serde::Serialize>(value: T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

fn escape_value(value: &str) -> String {
    value.replace('\n', " ").replace('\r', " ")
}

fn unescape_value(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        serde_json::from_str::<String>(trimmed)
            .unwrap_or_else(|_| trimmed[1..trimmed.len() - 1].to_string())
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::{content_hash, relative_path, safe_join};
    use crate::types::{Memory, MemorySource, MemoryType, Persistence, Sensitivity};

    fn sample_memory(markdown_path: Option<String>) -> Memory {
        Memory {
            id: "m1".to_string(),
            content: "content".to_string(),
            memory_type: MemoryType::Semantic,
            category: "test".to_string(),
            tags: Vec::new(),
            source: MemorySource::User,
            confidence: 1.0,
            sensitivity: Sensitivity::Ordinary,
            persistence: Persistence::Persistent,
            project_id: None,
            markdown_path,
            embedding_status: "pending".to_string(),
            content_hash: "hash".to_string(),
            markdown_hash: "hash".to_string(),
            created_at: 1,
            updated_at: 2,
            last_accessed_at: 2,
            expires_at: None,
        }
    }

    #[test]
    fn rejects_unsafe_paths() {
        assert!(safe_join("C:/memory", "../../secret.md").is_err());
        assert!(safe_join("C:/memory", "profile/ok.md").is_ok());
    }

    #[test]
    fn hash_is_stable() {
        assert_eq!(content_hash("hello"), content_hash("hello"));
        assert_ne!(content_hash("hello"), content_hash("world"));
    }

    #[cfg(not(windows))]
    #[test]
    fn unix_stored_markdown_path_preserves_backslash() {
        let memory = sample_memory(Some("knowledge/weird\\name.md".to_string()));
        assert_eq!(relative_path(&memory), "knowledge/weird\\name.md");
    }

    #[cfg(windows)]
    #[test]
    fn windows_stored_markdown_path_keeps_forward_slash_shape() {
        let memory = sample_memory(Some("knowledge\\weird\\name.md".to_string()));
        assert_eq!(relative_path(&memory), "knowledge/weird/name.md");
    }
}
