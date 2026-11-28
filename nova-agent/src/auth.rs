use crate::config::AgentConfig;
use std::fs;
use std::path::PathBuf;

/// Ensure a token exists: use configured token, else generate and persist one.
/// Returns the effective token string.
pub fn ensure_token(config: &AgentConfig) -> Result<String, String> {
    let path = config.token_path()?;
    if let Some(t) = &config.auth.token {
        // Persist configured token too, so desktop can read it.
        let _ = persist_token(&path, t);
        return Ok(t.clone());
    }

    // Reuse existing persisted token if present.
    if let Ok(existing) = fs::read_to_string(&path) {
        let trimmed = existing.trim().to_string();
        if !trimmed.is_empty() {
            return Ok(trimmed);
        }
    }

    let token = uuid::Uuid::new_v4().to_string();
    let _ = persist_token(&path, &token);
    Ok(token)
}

fn persist_token(path: &PathBuf, token: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, token)
}
