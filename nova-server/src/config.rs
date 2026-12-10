use crate::security::split_authority;
use nova_platform::fs::{read_private_file, require_private_file};
#[cfg(not(windows))]
use nova_platform::paths::{PlatformPaths, APP_DIR};
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};

/// Dedicated configuration for the headless server runtime.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ServerConfig {
    pub server: ServerSection,
    pub security: SecuritySection,
    pub engine: EngineSection,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ServerSection {
    pub host: String,
    pub port: u16,
    /// Required for any non-loopback bind. No firewall or router changes are made.
    pub allow_remote: bool,
    /// Exact Host header values accepted by the server.
    pub allowed_hosts: Vec<String>,
    /// Exact Origin header values accepted for cross-origin dashboards.
    pub allowed_origins: Vec<String>,
    /// PEM certificate chain. Mandatory for non-loopback binds.
    pub tls_cert: String,
    /// PEM private key. Mandatory for non-loopback binds.
    pub tls_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SecuritySection {
    /// SQLite file holding per-client credentials and permissions.
    pub client_store: String,
    pub request_body_limit_bytes: usize,
    pub auth_failures_before_lockout: u32,
    pub auth_lockout_seconds: u64,
    /// Accept the legacy shared agent token on loopback only. Disabled by default.
    pub legacy_loopback_token: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EngineSection {
    /// Path to nova-agent.toml, relative to this config file when not absolute.
    pub config: String,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            server: ServerSection::default(),
            security: SecuritySection::default(),
            engine: EngineSection::default(),
        }
    }
}

impl Default for ServerSection {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 8765,
            allow_remote: false,
            allowed_hosts: vec!["127.0.0.1".to_string(), "localhost".to_string()],
            allowed_origins: Vec::new(),
            tls_cert: String::new(),
            tls_key: String::new(),
        }
    }
}

impl Default for SecuritySection {
    fn default() -> Self {
        Self {
            client_store: "clients.sqlite3".to_string(),
            request_body_limit_bytes: 1024 * 1024,
            auth_failures_before_lockout: 8,
            auth_lockout_seconds: 60,
            legacy_loopback_token: false,
        }
    }
}

impl Default for EngineSection {
    fn default() -> Self {
        Self {
            config: "nova-agent.toml".to_string(),
        }
    }
}

impl ServerConfig {
    /// Load from an explicit path. Unlike the agent config, invalid server
    /// configuration is a hard startup error: security defaults must never be
    /// silently restored from a file the operator meant to customize.
    pub fn load(path: &Path) -> Result<(Self, PathBuf), String> {
        let bytes = read_private_file(path)
            .map_err(|e| format!("cannot read server config safely {}: {e}", path.display()))?;
        let text = String::from_utf8(bytes)
            .map_err(|e| format!("server config {} is not valid UTF-8: {e}", path.display()))?;
        let config: Self = toml::from_str(&text)
            .map_err(|e| format!("invalid server config {}: {e}", path.display()))?;
        config.validate()?;
        config.validate_paths(path)?;
        Ok((config, path.to_path_buf()))
    }

    pub fn validate(&self) -> Result<(), String> {
        let host = self.server.host.trim();
        if host.is_empty() {
            return Err("server.host cannot be empty".to_string());
        }
        if self.server.port == 0 {
            return Err("server.port must be greater than zero".to_string());
        }
        let loopback = is_loopback_host(host);
        if !loopback && !self.server.allow_remote {
            return Err(format!(
                "server.host '{host}' is not loopback; set server.allow_remote = true only after configuring TLS and a trusted network"
            ));
        }
        let cert_set = !self.server.tls_cert.trim().is_empty();
        let key_set = !self.server.tls_key.trim().is_empty();
        if cert_set != key_set {
            return Err("server.tls_cert and server.tls_key must be set together".to_string());
        }
        if !loopback {
            if !cert_set || !key_set {
                return Err("remote binds require server.tls_cert and server.tls_key (no plaintext remote connections)".to_string());
            }
            let bind_name = split_authority(host)
                .map(|(name, _)| name.to_ascii_lowercase())
                .unwrap_or_else(|| host.trim().trim_matches(['[', ']']).to_ascii_lowercase());
            let expected_port = self.server.port.to_string();
            let host_allowed = self.server.allowed_hosts.iter().any(|allowed| {
                split_authority(allowed)
                    .map(|(name, port)| {
                        name.eq_ignore_ascii_case(&bind_name)
                            && port.as_deref().map_or(true, |value| value == expected_port)
                    })
                    .unwrap_or(false)
            });
            if !host_allowed {
                return Err(format!(
                    "server.allowed_hosts must include the bind host '{host}' for remote operation"
                ));
            }
        }
        if self.server.allowed_hosts.is_empty() {
            return Err("server.allowed_hosts cannot be empty".to_string());
        }
        if self.security.request_body_limit_bytes < 1024 {
            return Err("security.request_body_limit_bytes must be at least 1024".to_string());
        }
        if self.security.auth_failures_before_lockout == 0 {
            return Err(
                "security.auth_failures_before_lockout must be greater than zero".to_string(),
            );
        }
        if self.security.auth_lockout_seconds == 0 {
            return Err("security.auth_lockout_seconds must be greater than zero".to_string());
        }
        Ok(())
    }

    /// Paths are resolved relative to the config file, matching the engine and
    /// credential-store behavior. The working directory must not change TLS
    /// semantics.
    pub fn validate_paths(&self, config_path: &Path) -> Result<(), String> {
        if !self.server.tls_cert.trim().is_empty() {
            let path = self.tls_cert_path(config_path);
            require_private_file(&path).map_err(|e| {
                format!(
                    "server.tls_cert {} is not a private file: {e}; on Linux run chmod 600 {}",
                    path.display(),
                    path.display()
                )
            })?;
        }
        if !self.server.tls_key.trim().is_empty() {
            let path = self.tls_key_path(config_path);
            require_private_file(&path).map_err(|e| {
                format!(
                    "server.tls_key {} is not a private file: {e}; on Linux run chmod 600 {}",
                    path.display(),
                    path.display()
                )
            })?;
        }
        Ok(())
    }

    pub fn default_path() -> Result<PathBuf, String> {
        if let Some(value) = std::env::var_os("NOVA_SERVER_CONFIG") {
            return Ok(PathBuf::from(value));
        }
        #[cfg(windows)]
        {
            Ok(PathBuf::from("nova-server.toml"))
        }
        #[cfg(not(windows))]
        {
            PlatformPaths::from_env()
                .default_config_file(APP_DIR, "nova-server.toml")
                .map_err(|e| format!("cannot resolve default server config path: {e}"))
        }
    }

    pub fn engine_config_path(&self, config_path: &Path) -> PathBuf {
        resolve_path(&self.engine.config, config_path)
    }

    pub fn client_store_path(&self, config_path: &Path) -> PathBuf {
        resolve_path(&self.security.client_store, config_path)
    }

    pub fn tls_cert_path(&self, config_path: &Path) -> PathBuf {
        resolve_path(&self.server.tls_cert, config_path)
    }

    pub fn tls_key_path(&self, config_path: &Path) -> PathBuf {
        resolve_path(&self.server.tls_key, config_path)
    }

    /// Build a bind address without breaking IPv6 literals such as `[::1]`.
    pub fn bind_addr(&self) -> Result<SocketAddr, String> {
        let host = self.server.host.trim();
        let name = host.trim_matches(['[', ']']);
        let ip = if name.eq_ignore_ascii_case("localhost") {
            IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)
        } else if let Some(rest) = name.strip_prefix("::ffff:") {
            rest.parse::<std::net::Ipv4Addr>()
                .map(IpAddr::V4)
                .map_err(|e| format!("invalid server.host '{host}': {e}"))?
        } else if name.starts_with("::") {
            let address = name
                .parse::<Ipv6Addr>()
                .map_err(|e| format!("invalid server.host '{host}': {e}"))?;
            IpAddr::V6(address)
        } else {
            name.parse::<IpAddr>()
                .map_err(|e| format!("server.host must be an IP address or 'localhost': {e}"))?
        };
        Ok(SocketAddr::new(ip, self.server.port))
    }
}

fn resolve_path(value: &str, config_path: &Path) -> PathBuf {
    let path = PathBuf::from(value);
    if path.is_absolute() {
        path
    } else {
        config_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(path)
    }
}

pub fn is_loopback_host(host: &str) -> bool {
    matches!(host.trim(), "127.0.0.1" | "localhost" | "::1" | "[::1]")
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_platform::fs::{ensure_private_dir, write_private_file};

    #[test]
    fn default_bind_is_loopback_and_secure() {
        let config = ServerConfig::default();
        assert!(config.validate().is_ok());
        assert_eq!(config.server.host, "127.0.0.1");
        assert!(!config.server.allow_remote);
        assert!(!config.security.legacy_loopback_token);
    }

    #[test]
    fn remote_bind_requires_opt_in_and_tls() {
        let mut config = ServerConfig::default();
        config.server.host = "0.0.0.0".to_string();
        let error = config.validate().unwrap_err();
        assert!(error.contains("allow_remote"), "{error}");

        config.server.allow_remote = true;
        let error = config.validate().unwrap_err();
        assert!(error.contains("tls_cert"), "{error}");
    }

    #[test]
    fn invalid_limits_are_rejected() {
        let mut config = ServerConfig::default();
        config.security.request_body_limit_bytes = 16;
        assert!(config.validate().is_err());
    }

    #[test]
    fn unknown_config_keys_are_rejected() {
        let error = toml::from_str::<ServerConfig>("[security]\nunknown_key = true\n")
            .expect_err("unknown keys must fail instead of being silently ignored");
        assert!(error.to_string().contains("unknown field"), "{error}");
    }

    #[test]
    fn ipv6_loopback_binds_are_built_correctly() {
        let mut config = ServerConfig::default();
        config.server.host = "::1".to_string();
        assert_eq!(config.bind_addr().unwrap().to_string(), "[::1]:8765");
        config.server.host = "[::1]".to_string();
        assert_eq!(config.bind_addr().unwrap().to_string(), "[::1]:8765");
    }

    #[test]
    fn tls_pair_must_be_complete_even_on_loopback() {
        let mut config = ServerConfig::default();
        config.server.tls_cert = "cert.pem".to_string();
        assert!(config
            .validate()
            .unwrap_err()
            .contains("must be set together"));
        config.server.tls_cert.clear();
        config.server.tls_key = "key.pem".to_string();
        assert!(config
            .validate()
            .unwrap_err()
            .contains("must be set together"));
    }

    #[test]
    fn remote_bind_host_must_be_allowed() {
        let mut config = ServerConfig::default();
        config.server.host = "192.0.2.4".to_string();
        config.server.allow_remote = true;
        config.server.tls_cert = "cert.pem".to_string();
        config.server.tls_key = "key.pem".to_string();
        assert!(config
            .validate()
            .unwrap_err()
            .contains("allowed_hosts must include"));
        config.server.allowed_hosts = vec!["192.0.2.4:8765".to_string()];
        assert!(config.validate().is_ok());
    }

    #[test]
    fn relative_tls_paths_resolve_from_config_file() {
        let dir = std::env::temp_dir().join(format!("nova-tls-paths-{}", uuid::Uuid::new_v4()));
        ensure_private_dir(&dir).unwrap();
        write_private_file(&dir.join("cert.pem"), b"cert").unwrap();
        write_private_file(&dir.join("key.pem"), b"key").unwrap();
        let config_path = dir.join("nova-server.toml");
        let mut config = ServerConfig::default();
        config.server.tls_cert = "cert.pem".to_string();
        config.server.tls_key = "key.pem".to_string();
        assert!(config.validate_paths(&config_path).is_ok());
        assert_eq!(config.tls_cert_path(&config_path), dir.join("cert.pem"));
        assert_eq!(config.tls_key_path(&config_path), dir.join("key.pem"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn insecure_tls_key_is_rejected_with_actionable_error() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("nova-tls-insecure-{}", uuid::Uuid::new_v4()));
        ensure_private_dir(&dir).unwrap();
        write_private_file(&dir.join("cert.pem"), b"cert").unwrap();
        let key = dir.join("key.pem");
        write_private_file(&key, b"key").unwrap();
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o644)).unwrap();

        let mut config = ServerConfig::default();
        config.server.tls_cert = "cert.pem".to_string();
        config.server.tls_key = "key.pem".to_string();
        let error = config
            .validate_paths(&dir.join("nova-server.toml"))
            .unwrap_err();
        assert!(error.contains("tls_key"), "{error}");
        assert!(error.contains("chmod 600"), "{error}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
