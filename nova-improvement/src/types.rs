use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalStatus {
    Proposed,
    Approved,
    Rejected,
    Applied,
    RolledBack,
}

impl ProposalStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
            Self::Applied => "applied",
            Self::RolledBack => "rolled_back",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "approved" => Self::Approved,
            "rejected" => Self::Rejected,
            "applied" => Self::Applied,
            "rolled_back" => Self::RolledBack,
            _ => Self::Proposed,
        }
    }

    pub fn is_open(self) -> bool {
        matches!(self, Self::Proposed | Self::Approved)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImprovementProposal {
    pub id: String,
    pub title: String,
    pub rationale: String,
    /// Must always be one of ALLOWED_TARGETS. Protected targets are rejected.
    pub target: String,
    pub proposed_value: i64,
    pub current_value: Option<i64>,
    pub status: ProposalStatus,
    pub snapshot_before: Option<String>,
    pub snapshot_after: Option<String>,
    pub created_at: DateTime<Utc>,
    pub reviewed_at: Option<DateTime<Utc>>,
    pub applied_at: Option<DateTime<Utc>>,
    pub rolled_back_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Metric {
    pub name: String,
    pub value: i64,
}

impl Metric {
    pub fn new(name: impl Into<String>, value: i64) -> Self {
        Self {
            name: name.into(),
            value,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ImprovementStartupConfig {
    pub directory: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImprovementStatus {
    pub total: usize,
    pub proposed: usize,
    pub approved: usize,
    pub applied: usize,
}

/// Only non-security runtime tuning values may be proposed.
pub const ALLOWED_TARGETS: [&str; 5] = [
    "tasks.command_timeout_ms",
    "tasks.max_plan_revisions",
    "scheduler.tick_seconds",
    "events.scan_interval_seconds",
    "notifications.retention",
];

/// Explicitly forbidden surface, even if an allowlist is changed by mistake.
pub const PROTECTED_TARGET_PREFIXES: [&str; 8] = [
    "server.",
    "auth.",
    "tasks.trusted_directories",
    "tasks.permissions",
    "permissions",
    "security",
    "prompt",
    "executable",
];

pub fn is_allowed_target(target: &str) -> bool {
    if PROTECTED_TARGET_PREFIXES
        .iter()
        .any(|prefix| target.starts_with(prefix))
    {
        return false;
    }
    ALLOWED_TARGETS.contains(&target)
}

pub fn target_bounds(target: &str) -> Option<(i64, i64)> {
    match target {
        "tasks.command_timeout_ms" => Some((1_000, 600_000)),
        "tasks.max_plan_revisions" => Some((1, 10)),
        "scheduler.tick_seconds" => Some((5, 3_600)),
        "events.scan_interval_seconds" => Some((1, 3_600)),
        "notifications.retention" => Some((10, 5_000)),
        _ => None,
    }
}

pub fn validate_target_value(target: &str, value: i64) -> Result<(), String> {
    if !is_allowed_target(target) {
        return Err(format!(
            "target is not allowed for local improvement: {target}"
        ));
    }
    let (min, max) = target_bounds(target).ok_or_else(|| format!("unknown target: {target}"))?;
    if !(min..=max).contains(&value) {
        return Err(format!(
            "value for {target} must be between {min} and {max}"
        ));
    }
    Ok(())
}
