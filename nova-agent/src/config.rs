use nova_automation::AutomationStartupConfig;
use nova_events::EventStartupConfig;
use nova_improvement::{validate_target_value, ALLOWED_TARGETS};
use nova_intelligence::IntelligenceStartupConfig;
use nova_notifications::NotificationStartupConfig;
use nova_platform::paths::{PathKind, PlatformPaths, AGENT_CONFIG_FILE, APP_DIR};
use nova_privacy::PrivacyStartupConfig;
use nova_scheduler::SchedulerStartupConfig;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Runtime configuration for the agent.
/// Loaded from a TOML file outside source code. Missing fields fall back to defaults.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentConfig {
    pub server: ServerConfig,
    pub auth: AuthConfig,
    pub memory: MemoryConfig,
    pub tasks: TaskConfig,
    /// Startup defaults for automation. Runtime changes are persisted in SQLite.
    pub automation: AutomationStartupConfig,
    /// Startup defaults for persistent schedules.
    pub scheduler: SchedulerStartupConfig,
    /// Startup defaults for explicit file and Git monitors.
    pub events: EventStartupConfig,
    /// Startup defaults for the local notification center.
    pub notifications: NotificationStartupConfig,
    /// Startup defaults for local-only improvement proposals.
    pub improvement: nova_improvement::ImprovementStartupConfig,
    /// Startup defaults for first-launch consent. Consent is persisted in SQLite.
    pub privacy: PrivacyStartupConfig,
    /// Startup defaults for the local intelligence core. Runtime settings and
    /// structured records are persisted in a separate SQLite database.
    pub intelligence: IntelligenceStartupConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AuthConfig {
    /// Optional explicit token. If absent, a token is generated and written to token_path.
    pub token: Option<String>,
    /// Where the (generated or configured) token is persisted for the desktop to read.
    pub token_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryConfig {
    /// Directory where persistent memory is stored. Defaults to ~/.nova/memory.
    pub directory: Option<String>,
    /// Embedding model name (Ollama). Defaults to nomic-embed-text.
    pub embedding_model: Option<String>,
    /// Whether useful conversation details may be remembered automatically.
    pub auto_memory: bool,
    /// Expiration window for short-term memories, in hours.
    pub short_term_hours: u64,
    /// Number of local database backups to retain.
    pub backup_retention: u32,
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            directory: None,
            embedding_model: None,
            auto_memory: true,
            short_term_hours: 24,
            backup_retention: 10,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskConfig {
    /// Directory for the persistent SQLite task database. Defaults to ~/.nova/tasks.
    pub directory: Option<String>,
    /// Absolute directories NOVA may access with task tools.
    pub trusted_directories: Vec<String>,
    /// Timeout for command execution in milliseconds.
    pub command_timeout_ms: u64,
    /// Maximum number of automatic plan revisions after a failed step.
    pub max_plan_revisions: u32,
    /// Optional default model used when the client does not choose one.
    pub default_model: Option<String>,
}

impl Default for TaskConfig {
    fn default() -> Self {
        Self {
            directory: None,
            trusted_directories: Vec::new(),
            command_timeout_ms: 30_000,
            max_plan_revisions: 3,
            default_model: None,
        }
    }
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            server: ServerConfig::default(),
            auth: AuthConfig::default(),
            memory: MemoryConfig::default(),
            tasks: TaskConfig::default(),
            automation: AutomationStartupConfig::default(),
            scheduler: SchedulerStartupConfig::default(),
            events: EventStartupConfig::default(),
            notifications: NotificationStartupConfig::default(),
            improvement: nova_improvement::ImprovementStartupConfig::default(),
            privacy: PrivacyStartupConfig::default(),
            intelligence: IntelligenceStartupConfig::default(),
        }
    }
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 8765,
        }
    }
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            token: None,
            token_path: None,
        }
    }
}

impl AgentConfig {
    /// Config path used by `load` and `save`.
    ///
    /// Windows keeps the historical current-directory default. Linux uses the
    /// XDG config directory and never falls back to the current directory.
    pub fn config_path() -> Result<PathBuf, String> {
        if let Some(path) = std::env::var_os("NOVA_AGENT_CONFIG") {
            return Ok(PathBuf::from(path));
        }
        PlatformPaths::from_env()
            .default_config_file(APP_DIR, AGENT_CONFIG_FILE)
            .map_err(|error| error.to_string())
    }

    /// Validate an explicitly supplied config file without applying defaults.
    /// Desktop startup uses this so a bad override fails clearly instead of
    /// silently falling back to per-user data directories.
    pub fn validate_file(path: &Path) -> Result<(), String> {
        if !path.exists() {
            return Err(format!("config file {} does not exist", path.display()));
        }
        let contents = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read config {}: {}", path.display(), e))?;
        toml::from_str::<AgentConfig>(&contents)
            .map_err(|e| format!("invalid config {}: {}", path.display(), e))?;
        Ok(())
    }

    /// Persist the agent configuration to the same file used by `load`.
    pub fn save(&self) -> Result<(), String> {
        let path = Self::config_path()?;
        let text = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&path, text).map_err(|e| e.to_string())
    }

    /// Load config from `NOVA_AGENT_CONFIG` or the platform default. Falls back to defaults.
    pub fn load() -> Self {
        let path = match Self::config_path() {
            Ok(path) => path,
            Err(error) => {
                tracing::warn!("cannot resolve agent config path: {error}");
                return Self::default();
            }
        };

        if path.exists() {
            match std::fs::read_to_string(&path) {
                Ok(contents) => match toml::from_str(&contents) {
                    Ok(cfg) => return cfg,
                    Err(e) => tracing::warn!("invalid config {}: {}", path.display(), e),
                },
                Err(e) => tracing::warn!("cannot read config {}: {}", path.display(), e),
            }
        }
        Self::default()
    }

    fn default_data_dir(name: &str) -> Result<PathBuf, String> {
        PlatformPaths::from_env()
            .app_dir(PathKind::Data)
            .map(|root| root.join(name))
            .map_err(|error| error.to_string())
    }

    pub fn memory_dir(&self) -> Result<PathBuf, String> {
        if let Some(d) = &self.memory.directory {
            Ok(PathBuf::from(d))
        } else {
            Self::default_data_dir("memory")
        }
    }

    pub fn tasks_dir(&self) -> Result<PathBuf, String> {
        if let Some(d) = &self.tasks.directory {
            Ok(PathBuf::from(d))
        } else {
            Self::default_data_dir("tasks")
        }
    }

    pub fn automation_dir(&self) -> Result<PathBuf, String> {
        if let Some(d) = &self.automation.directory {
            Ok(PathBuf::from(d))
        } else {
            Self::default_data_dir("automation")
        }
    }

    pub fn scheduler_dir(&self) -> Result<PathBuf, String> {
        if let Some(d) = &self.scheduler.directory {
            Ok(PathBuf::from(d))
        } else {
            Ok(self.automation_dir()?.join("scheduler"))
        }
    }

    pub fn events_dir(&self) -> Result<PathBuf, String> {
        if let Some(d) = &self.events.directory {
            Ok(PathBuf::from(d))
        } else {
            Ok(self.automation_dir()?.join("events"))
        }
    }

    pub fn notifications_dir(&self) -> Result<PathBuf, String> {
        if let Some(d) = &self.notifications.directory {
            Ok(PathBuf::from(d))
        } else {
            Ok(self.automation_dir()?.join("notifications"))
        }
    }

    pub fn improvement_dir(&self) -> Result<PathBuf, String> {
        if let Some(d) = &self.improvement.directory {
            Ok(PathBuf::from(d))
        } else {
            Ok(self.automation_dir()?.join("improvement"))
        }
    }

    pub fn privacy_dir(&self) -> Result<PathBuf, String> {
        if let Some(d) = &self.privacy.directory {
            Ok(PathBuf::from(d))
        } else {
            Ok(self.automation_dir()?.join("privacy"))
        }
    }

    pub fn intelligence_dir(&self) -> Result<PathBuf, String> {
        if let Some(d) = &self.intelligence.directory {
            Ok(PathBuf::from(d))
        } else {
            Ok(self.automation_dir()?.join("intelligence"))
        }
    }

    /// Stable identity string used for Windows scheduled-task naming.
    ///
    /// Preserves the exact legacy string on Windows so existing task names do
    /// not change. Linux uses the resolved path as UTF-8.
    pub fn tasks_dir_identity(&self) -> Result<String, String> {
        if let Some(d) = &self.tasks.directory {
            return Ok(d.clone());
        }

        #[cfg(windows)]
        {
            Ok(format!(
                "{}/.nova/tasks",
                nova_platform::paths::windows_legacy_home_string()
            ))
        }

        #[cfg(not(windows))]
        {
            let path = self.tasks_dir()?;
            path.to_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("task directory is not valid UTF-8: {}", path.display()))
        }
    }

    /// Applies only explicit, reviewed improvement overrides from the local
    /// override file. The file is written solely by the improvement API after
    /// approval; invalid or protected values are ignored with a warning.
    pub fn apply_improvement_overrides(&mut self) -> Result<(), String> {
        let path = self.improvement_dir()?.join("overrides.toml");
        if !path.exists() {
            return Ok(());
        }
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read improvement overrides: {e}"))?;
        let doc: toml::Value =
            toml::from_str(&text).map_err(|e| format!("invalid improvement overrides: {e}"))?;
        for target in ALLOWED_TARGETS {
            let Some((section, key)) = target.split_once('.') else {
                continue;
            };
            let Some(value) = doc
                .get(section)
                .and_then(|table| table.get(key))
                .and_then(toml::Value::as_integer)
            else {
                continue;
            };
            validate_target_value(target, value)
                .map_err(|e| format!("invalid override for {target}: {e}"))?;
            match target {
                "tasks.command_timeout_ms" => self.tasks.command_timeout_ms = value as u64,
                "tasks.max_plan_revisions" => self.tasks.max_plan_revisions = value as u32,
                "scheduler.tick_seconds" => self.scheduler.tick_seconds = value as u64,
                "events.scan_interval_seconds" => {
                    self.events.scan_interval_seconds = value as u64
                }
                "notifications.retention" => self.notifications.retention = value as usize,
                _ => {}
            }
        }
        Ok(())
    }

    pub fn token_path(&self) -> Result<PathBuf, String> {
        if let Some(p) = &self.auth.token_path {
            Ok(PathBuf::from(p))
        } else {
            PlatformPaths::from_env()
                .app_dir(PathKind::Secrets)
                .map(|root| root.join("agent.token"))
                .map_err(|error| error.to_string())
        }
    }
}