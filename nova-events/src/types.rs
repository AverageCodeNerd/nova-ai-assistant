use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MonitorKind {
    FileChanged,
    GitChanged,
}

impl MonitorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FileChanged => "file_changed",
            Self::GitChanged => "git_changed",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::FileChanged => "File changes",
            Self::GitChanged => "Git changes",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventRule {
    pub id: String,
    pub name: String,
    pub kind: MonitorKind,
    /// Absolute paths the user explicitly opted into. No implicit scanning.
    pub paths: Vec<String>,
    pub objective: String,
    pub model: Option<String>,
    pub auto_start: bool,
    pub enabled: bool,
    pub debounce_ms: i64,
    pub cooldown_ms: i64,
    pub dedupe_window_ms: i64,
    pub max_triggers_per_hour: u32,
    pub loop_prevention: bool,
    pub max_scan_depth: u32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub last_trigger_at: Option<DateTime<Utc>>,
    pub last_signature: Option<String>,
    pub trigger_count: u64,
}

impl EventRule {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("rule name is required".to_string());
        }
        if self.objective.trim().is_empty() {
            return Err("objective is required".to_string());
        }
        if self.paths.is_empty() {
            return Err("at least one explicit target path is required".to_string());
        }
        for path in &self.paths {
            if path.trim().is_empty() {
                return Err("target paths cannot be empty".to_string());
            }
            if !std::path::Path::new(path).is_absolute() {
                return Err(format!("target path must be absolute: {path}"));
            }
        }
        if self.debounce_ms < 0 || self.cooldown_ms < 0 || self.dedupe_window_ms < 0 {
            return Err("timing values cannot be negative".to_string());
        }
        if self.max_triggers_per_hour == 0 {
            return Err("max_triggers_per_hour must be at least 1".to_string());
        }
        if self.max_scan_depth == 0 || self.max_scan_depth > 8 {
            return Err("max_scan_depth must be between 1 and 8".to_string());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerStatus {
    Triggered,
    Suppressed,
    Failed,
}

impl TriggerStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Triggered => "triggered",
            Self::Suppressed => "suppressed",
            Self::Failed => "failed",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "triggered" => Self::Triggered,
            "failed" => Self::Failed,
            _ => Self::Suppressed,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventTrigger {
    pub id: String,
    pub rule_id: String,
    pub signature: String,
    pub detected_at: DateTime<Utc>,
    pub status: TriggerStatus,
    pub reason: Option<String>,
    pub task_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitoredLaunchRequest {
    pub rule_id: String,
    pub objective: String,
    pub model: Option<String>,
    pub auto_start: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventStatus {
    pub running: bool,
    pub gate_open: bool,
    pub rule_count: usize,
    pub enabled_count: usize,
    pub last_scan_at: Option<DateTime<Utc>>,
}

fn default_true() -> bool {
    true
}

fn default_debounce_ms() -> i64 {
    1_500
}

fn default_cooldown_ms() -> i64 {
    60_000
}

fn default_dedupe_window_ms() -> i64 {
    300_000
}

fn default_max_triggers() -> u32 {
    12
}

fn default_max_depth() -> u32 {
    3
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateRuleRequest {
    pub name: String,
    pub kind: MonitorKind,
    pub paths: Vec<String>,
    pub objective: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default = "default_true")]
    pub auto_start: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_debounce_ms")]
    pub debounce_ms: i64,
    #[serde(default = "default_cooldown_ms")]
    pub cooldown_ms: i64,
    #[serde(default = "default_dedupe_window_ms")]
    pub dedupe_window_ms: i64,
    #[serde(default = "default_max_triggers")]
    pub max_triggers_per_hour: u32,
    #[serde(default = "default_true")]
    pub loop_prevention: bool,
    #[serde(default = "default_max_depth")]
    pub max_scan_depth: u32,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct UpdateRuleRequest {
    pub name: Option<String>,
    pub kind: Option<MonitorKind>,
    pub paths: Option<Vec<String>>,
    pub objective: Option<String>,
    pub model: Option<String>,
    pub auto_start: Option<bool>,
    pub enabled: Option<bool>,
    pub debounce_ms: Option<i64>,
    pub cooldown_ms: Option<i64>,
    pub dedupe_window_ms: Option<i64>,
    pub max_triggers_per_hour: Option<u32>,
    pub loop_prevention: Option<bool>,
    pub max_scan_depth: Option<u32>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct EventStartupConfig {
    pub directory: Option<String>,
    pub scan_interval_seconds: u64,
}

impl Default for EventStartupConfig {
    fn default() -> Self {
        Self {
            directory: None,
            scan_interval_seconds: 5,
        }
    }
}
