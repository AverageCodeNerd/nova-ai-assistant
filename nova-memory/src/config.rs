use crate::errors::MemoryError;
use crate::types::MemorySettings;
use nova_platform::fs::{ensure_private_dir, read_private_file, write_private_file};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

const SETTINGS_FILE: &str = "memory.toml";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SettingsFile {
    #[serde(default)]
    version: u32,
    #[serde(flatten)]
    settings: MemorySettings,
}

impl MemorySettings {
    /// Load settings from `<memory-dir>/memory.toml`, falling back to defaults.
    /// Does not create the directory; that is an explicit user action.
    pub fn load(directory: &str, embedding_model: Option<String>) -> Result<Self, MemoryError> {
        let path = Path::new(directory).join(SETTINGS_FILE);
        let mut settings = if path.exists() {
            let bytes = read_private_file(&path).map_err(|e| MemoryError::Io(e.to_string()))?;
            let text = String::from_utf8(bytes).map_err(|e| MemoryError::Invalid(e.to_string()))?;
            match toml::from_str::<SettingsFile>(&text) {
                Ok(file) => file.settings,
                Err(e) => return Err(MemoryError::Invalid(format!("invalid memory.toml: {e}"))),
            }
        } else {
            Self::default()
        };
        settings.directory = normalize_directory(directory)?;
        if let Some(model) = embedding_model {
            if !model.trim().is_empty() {
                settings.embedding_model = model.trim().to_string();
            }
        }
        if settings.embedding_model.trim().is_empty() {
            settings.embedding_model = "nomic-embed-text".to_string();
        }
        if settings.short_term_hours == 0 {
            settings.short_term_hours = 24;
        }
        if settings.backup_retention == 0 {
            settings.backup_retention = 10;
        }
        Ok(settings)
    }

    /// Persist settings into the portable memory directory.
    pub fn save(&self) -> Result<(), MemoryError> {
        let root = normalize_directory(&self.directory)?;
        ensure_private_dir(Path::new(&root)).map_err(|e| MemoryError::Io(e.to_string()))?;
        let file = SettingsFile {
            version: 1,
            settings: self.clone(),
        };
        let text =
            toml::to_string_pretty(&file).map_err(|e| MemoryError::Invalid(e.to_string()))?;
        write_private_file(&PathBuf::from(root).join(SETTINGS_FILE), text.as_bytes())
            .map_err(|e| MemoryError::Io(e.to_string()))
    }

    pub fn root(&self) -> PathBuf {
        PathBuf::from(&self.directory)
    }
}

/// Validate and normalize a user-selected memory directory.
/// Relative paths are resolved against the current working directory. Parent
/// traversal is rejected so one memory directory can never escape into another.
pub fn normalize_directory(value: &str) -> Result<String, MemoryError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(MemoryError::Invalid(
            "memory directory cannot be empty".into(),
        ));
    }
    if trimmed.contains('\0') {
        return Err(MemoryError::Invalid(
            "memory directory contains an invalid character".into(),
        ));
    }
    let input = Path::new(trimmed);
    let absolute = if input.is_absolute() {
        input.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| MemoryError::Io(e.to_string()))?
            .join(input)
    };

    let mut normalized = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::RootDir => normalized.push(std::path::MAIN_SEPARATOR.to_string()),
            Component::CurDir => {}
            Component::Normal(part) => normalized.push(part),
            Component::ParentDir => {
                return Err(MemoryError::Invalid(
                    "memory directory cannot contain '..' path traversal".into(),
                ));
            }
        }
    }

    if normalized.as_os_str().is_empty() {
        return Err(MemoryError::Invalid("memory directory is invalid".into()));
    }
    if normalized.is_file() {
        return Err(MemoryError::Directory(
            "memory directory path points to a file".into(),
        ));
    }
    Ok(normalized.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::normalize_directory;

    #[test]
    fn rejects_parent_traversal() {
        assert!(normalize_directory("../memory").is_err());
    }

    #[test]
    fn rejects_empty_directory() {
        assert!(normalize_directory("   ").is_err());
    }
}
