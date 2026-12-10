use crate::config::AgentConfig;
use nova_platform::fs::{read_private_file, write_private_file};
use std::io;
use std::path::PathBuf;

/// Ensure a token exists: use configured token, else generate and persist one.
/// Returns the effective token string.
pub fn ensure_token(config: &AgentConfig) -> Result<String, String> {
    let path = config.token_path()?;
    if let Some(t) = &config.auth.token {
        // Persist configured token too, so desktop can read it.
        persist_token(&path, t)
            .map_err(|e| format!("cannot persist configured agent token: {e}"))?;
        return Ok(t.clone());
    }

    // Reuse existing persisted token if present. An unsafe existing token file
    // is an explicit failure; NOVA never rewrites or reads through it silently.
    match read_private_file(&path) {
        Ok(existing) => {
            let existing = String::from_utf8(existing)
                .map_err(|_| format!("agent token {} is not valid UTF-8", path.display()))?;
            let trimmed = existing.trim().to_string();
            if !trimmed.is_empty() {
                return Ok(trimmed);
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("cannot read agent token safely: {error}")),
    }

    let token = uuid::Uuid::new_v4().to_string();
    persist_token(&path, &token)
        .map_err(|e| format!("cannot persist generated agent token: {e}"))?;
    Ok(token)
}

fn persist_token(path: &PathBuf, token: &str) -> io::Result<()> {
    write_private_file(path, token.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_platform::fs::ensure_private_dir;
    #[cfg(unix)]
    use nova_platform::fs::write_private_file;
    use std::path::Path;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn private_root(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("nova-auth-{label}-{nanos}"));
        ensure_private_dir(&path).unwrap();
        path
    }

    fn config_for(path: &Path) -> AgentConfig {
        let mut config = AgentConfig::default();
        config.auth.token_path = Some(path.to_string_lossy().to_string());
        config
    }

    #[test]
    fn generated_token_is_persisted_and_reused() {
        let root = private_root("generated");
        let path = root.join("agent.token");
        let config = config_for(&path);

        let first = ensure_token(&config).unwrap();
        let second = ensure_token(&config).unwrap();
        assert_eq!(first, second);
        assert_eq!(std::fs::read(&path).unwrap(), first.as_bytes());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn configured_token_is_persisted() {
        let root = private_root("configured");
        let path = root.join("agent.token");
        let mut config = config_for(&path);
        config.auth.token = Some("configured-token".to_string());

        assert_eq!(ensure_token(&config).unwrap(), "configured-token");
        assert_eq!(std::fs::read(&path).unwrap(), b"configured-token");
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn insecure_existing_token_is_rejected() {
        use std::os::unix::fs::PermissionsExt;

        let root = private_root("insecure");
        let path = root.join("agent.token");
        write_private_file(&path, b"existing-token").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();

        let error = ensure_token(&config_for(&path)).unwrap_err();
        assert!(error.contains("0600"), "{error}");
        assert!(error.contains("0644"), "{error}");
        assert_eq!(std::fs::read(&path).unwrap(), b"existing-token");
        let _ = std::fs::remove_dir_all(root);
    }
}
