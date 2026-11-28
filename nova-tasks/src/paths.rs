use crate::errors::TaskError;
use sha2_lite::hash_text;
use std::path::{Component, Path, PathBuf};

pub fn normalize_trusted_dir(path: &str) -> Result<PathBuf, TaskError> {
    let raw = PathBuf::from(path);
    if !raw.is_absolute() {
        return Err(TaskError::Invalid(
            "trusted directory must be an absolute path".to_string(),
        ));
    }
    reject_traversal(&raw)?;
    if !raw.is_dir() {
        return Err(TaskError::Invalid(format!(
            "trusted directory does not exist: {path}"
        )));
    }
    raw.canonicalize()
        .map(strip_verbatim_prefix)
        .map_err(|e| TaskError::Invalid(format!("cannot resolve trusted directory: {e}")))
}

pub fn reject_traversal(path: &Path) -> Result<(), TaskError> {
    if path.as_os_str().is_empty() {
        return Err(TaskError::Invalid("path must not be empty".to_string()));
    }
    for component in path.components() {
        if matches!(component, Component::ParentDir) {
            return Err(TaskError::Invalid(
                "path traversal is not allowed".to_string(),
            ));
        }
    }
    Ok(())
}

/// Resolves a path even when the final component does not exist, then verifies
/// it stays inside one of the canonical trusted directories.
pub fn authorize_path(path: &str, trusted: &[PathBuf]) -> Result<PathBuf, TaskError> {
    let raw = PathBuf::from(path);
    if !raw.is_absolute() {
        return Err(TaskError::Invalid(
            "path must be absolute and inside a trusted directory".to_string(),
        ));
    }
    reject_traversal(&raw)?;
    let resolved = strip_verbatim_prefix(resolve_existing_prefix(&raw)?);
    for root in trusted {
        if resolved.starts_with(root) {
            return Ok(resolved);
        }
    }
    Err(TaskError::PermissionDenied(format!(
        "path is outside authorized directories: {path}"
    )))
}

fn resolve_existing_prefix(path: &Path) -> Result<PathBuf, TaskError> {
    if let Ok(canonical) = path.canonicalize() {
        return Ok(canonical);
    }
    let mut suffix = Vec::new();
    let mut cursor = path;
    loop {
        if let Some(name) = cursor.file_name() {
            suffix.push(name.to_os_string());
        }
        let Some(parent) = cursor.parent() else {
            break;
        };
        if let Ok(canonical_parent) = parent.canonicalize() {
            let mut resolved = canonical_parent;
            for part in suffix.iter().rev() {
                resolved.push(part);
            }
            return Ok(resolved);
        }
        cursor = parent;
    }
    Err(TaskError::Invalid(format!(
        "cannot resolve path: {}",
        path.display()
    )))
}

/// Windows canonicalization returns verbatim paths (`\\?\C:\...`). Keep the
/// normal drive/UNC form internally because Rust file APIs can behave
/// inconsistently when checking existence on verbatim paths with a missing
/// final component.
fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    let Some(rest) = text.strip_prefix(r"\\?\") else {
        return path;
    };
    if let Some(unc) = rest.strip_prefix("UNC\\") {
        return PathBuf::from(format!("\\\\{unc}"));
    }
    PathBuf::from(rest)
}

pub fn path_strings(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect()
}

pub fn hash_action(parts: &[&str]) -> String {
    hash_text(&parts.join("\u{1f}"))
}

/// Tiny FNV-1a helper avoids adding a hashing dependency for action identity.
mod sha2_lite {
    pub fn hash_text(text: &str) -> String {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in text.as_bytes() {
            hash ^= *byte as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        format!("{hash:016x}")
    }
}
