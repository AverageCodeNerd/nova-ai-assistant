use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationSeverity {
    Info,
    Success,
    Warning,
    Error,
}

impl NotificationSeverity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Success => "success",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notification {
    pub id: String,
    pub title: String,
    pub message: String,
    pub severity: NotificationSeverity,
    pub source_kind: String,
    pub read: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NotificationStatus {
    pub total: usize,
    pub unread: usize,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct NotificationStartupConfig {
    pub directory: Option<String>,
    pub retention: usize,
}

impl Default for NotificationStartupConfig {
    fn default() -> Self {
        Self {
            directory: None,
            retention: 200,
        }
    }
}

/// Only meaningful lifecycle and automation events become notifications.
/// Routine generation events stay in the task history to avoid noise.
pub fn should_notify(kind: &str) -> bool {
    if kind.starts_with("automation.")
        || kind.starts_with("scheduler.")
        || kind.starts_with("events.")
        || kind.starts_with("improvement.")
        || kind.starts_with("service.")
    {
        return true;
    }
    matches!(
        kind,
        "task_failed" | "task_completed" | "task_cancelled" | "approval_requested"
    ) || kind.contains("approval")
        || kind.contains("failed")
        || kind.contains("error")
}

pub fn title_for(kind: &str) -> String {
    match kind {
        "automation.paused" => "Automation paused".to_string(),
        "automation.resumed" => "Automation resumed".to_string(),
        "scheduler.run_completed" => "Scheduled task completed".to_string(),
        "scheduler.run_failed" => "Scheduled task failed".to_string(),
        "events.rule_triggered" => "Monitor triggered a task".to_string(),
        "events.trigger_failed" => "Monitor could not launch a task".to_string(),
        "events.trigger_suppressed" => "Monitor trigger suppressed".to_string(),
        "events.scan_failed" => "Monitor scan failed".to_string(),
        "improvement.proposal_created" => "Improvement proposal created".to_string(),
        "improvement.proposal_approved" => "Improvement approved".to_string(),
        "improvement.proposal_rejected" => "Improvement rejected".to_string(),
        "improvement.proposal_applied" => "Improvement applied".to_string(),
        "improvement.proposal_rolled_back" => "Improvement rolled back".to_string(),
        "service.installed" => "Startup integration enabled".to_string(),
        "service.uninstalled" => "Startup integration disabled".to_string(),
        "task_failed" => "Task failed".to_string(),
        "task_completed" => "Task completed".to_string(),
        "task_cancelled" => "Task cancelled".to_string(),
        _ => kind
            .split('.')
            .next()
            .unwrap_or(kind)
            .replace('_', " ")
            .trim()
            .to_string(),
    }
}

pub fn severity_for(kind: &str) -> NotificationSeverity {
    if kind.contains("failed") || kind.contains("error") {
        NotificationSeverity::Error
    } else if kind.contains("suppressed")
        || kind.contains("paused")
        || kind.contains("uninstalled")
        || kind.contains("rolled_back")
    {
        NotificationSeverity::Warning
    } else if kind.contains("completed") || kind.contains("resumed") || kind.contains("installed") {
        NotificationSeverity::Success
    } else {
        NotificationSeverity::Info
    }
}
