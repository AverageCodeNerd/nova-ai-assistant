use chrono::{DateTime, Duration, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Recurrence {
    OneTime {
        run_at: DateTime<Utc>,
    },
    Delayed {
        delay_ms: i64,
    },
    Interval {
        interval_seconds: i64,
        start_at: Option<DateTime<Utc>>,
    },
    Daily {
        hour: u8,
        minute: u8,
        start_at: Option<DateTime<Utc>>,
    },
}

impl Recurrence {
    pub fn initial_next_run(&self, created_at: DateTime<Utc>) -> Option<DateTime<Utc>> {
        match self {
            Self::OneTime { run_at } => Some(*run_at),
            Self::Delayed { delay_ms } => {
                Some(created_at + Duration::milliseconds((*delay_ms).max(0)))
            }
            Self::Interval { start_at, .. } => Some(start_at.unwrap_or(created_at)),
            Self::Daily {
                hour,
                minute,
                start_at,
            } => match start_at {
                Some(at) => Some(*at),
                None => next_daily_occurrence(created_at, "UTC", *hour, *minute),
            },
        }
    }

    pub fn is_repeating(&self) -> bool {
        matches!(self, Self::Interval { .. } | Self::Daily { .. })
    }

    /// First occurrence strictly after `previous`, without applying a cutoff.
    pub fn next_after_any(&self, previous: DateTime<Utc>, timezone: &str) -> Option<DateTime<Utc>> {
        match self {
            Self::OneTime { .. } | Self::Delayed { .. } => None,
            Self::Interval {
                interval_seconds, ..
            } => Some(previous + Duration::seconds((*interval_seconds).max(1))),
            Self::Daily { hour, minute, .. } => {
                next_daily_occurrence(previous, timezone, *hour, *minute)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MissedRunPolicy {
    Skip,
    RunOnce,
    RunAllCapped,
}

impl Default for MissedRunPolicy {
    fn default() -> Self {
        Self::RunOnce
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    pub id: String,
    pub name: String,
    pub objective: String,
    pub project_id: Option<String>,
    pub model: Option<String>,
    pub recurrence: Recurrence,
    pub timezone: String,
    pub enabled: bool,
    pub missed_run_policy: MissedRunPolicy,
    pub max_missed_runs: u32,
    pub max_retries: u32,
    pub retry_delay_seconds: i64,
    pub auto_start: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub last_run_at: Option<DateTime<Utc>>,
    pub next_run_at: Option<DateTime<Utc>>,
    pub run_count: u64,
    pub failure_count: u64,
    pub claim_owner: Option<String>,
    pub claim_expires_at: Option<DateTime<Utc>>,
}

impl Schedule {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("schedule name is required".to_string());
        }
        if self.objective.trim().is_empty() {
            return Err("objective is required".to_string());
        }
        if self.timezone.parse::<Tz>().is_err() {
            return Err(format!("unknown timezone: {}", self.timezone));
        }
        match &self.recurrence {
            Recurrence::Interval {
                interval_seconds, ..
            } => {
                if *interval_seconds < 1 {
                    return Err("interval_seconds must be at least 1".to_string());
                }
            }
            Recurrence::Delayed { delay_ms } => {
                if *delay_ms < 0 {
                    return Err("delay_ms cannot be negative".to_string());
                }
            }
            Recurrence::Daily { hour, minute, .. } => {
                if *hour > 23 || *minute > 59 {
                    return Err("invalid daily time".to_string());
                }
            }
            Recurrence::OneTime { .. } => {}
        }
        Ok(())
    }

    /// Compute the next occurrence strictly after `previous` and later than `now`.
    pub fn next_after(&self, previous: DateTime<Utc>, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let mut next = self.recurrence.next_after_any(previous, &self.timezone)?;
        let mut guard = 0;
        while next <= now && guard < 100_000 {
            next = self.recurrence.next_after_any(next, &self.timezone)?;
            guard += 1;
        }
        (guard < 100_000).then_some(next)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Pending,
    Running,
    Completed,
    Failed,
    Missed,
}

impl RunStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Missed => "missed",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "running" => Self::Running,
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            "missed" => Self::Missed,
            _ => Self::Pending,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleRun {
    pub id: String,
    pub schedule_id: String,
    pub scheduled_for: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub completed_at: Option<DateTime<Utc>>,
    pub status: RunStatus,
    pub task_id: Option<String>,
    pub error: Option<String>,
    pub attempt: u32,
    pub claimed_by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledLaunchRequest {
    pub schedule_id: String,
    pub objective: String,
    pub model: Option<String>,
    pub project_id: Option<String>,
    pub auto_start: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchedulerStatus {
    pub running: bool,
    pub gate_open: bool,
    pub schedule_count: usize,
    pub enabled_count: usize,
    pub next_run_at: Option<DateTime<Utc>>,
    pub last_tick_at: Option<DateTime<Utc>>,
}

pub fn next_daily_occurrence(
    after: DateTime<Utc>,
    timezone: &str,
    hour: u8,
    minute: u8,
) -> Option<DateTime<Utc>> {
    let tz: Tz = timezone.parse().ok()?;
    let local = after.with_timezone(&tz);
    let candidate = local
        .date_naive()
        .and_hms_opt(hour as u32, minute as u32, 0)?;
    let candidate = tz
        .from_local_datetime(&candidate)
        .single()
        .or_else(|| tz.from_local_datetime(&candidate).earliest())?;
    let candidate_utc = candidate.with_timezone(&Utc);
    if candidate_utc > after {
        Some(candidate_utc)
    } else {
        let next_date = local.date_naive().succ_opt()?;
        let next = next_date.and_hms_opt(hour as u32, minute as u32, 0)?;
        let next = tz
            .from_local_datetime(&next)
            .single()
            .or_else(|| tz.from_local_datetime(&next).earliest())?;
        Some(next.with_timezone(&Utc))
    }
}

fn default_true() -> bool {
    true
}

fn default_timezone() -> String {
    "UTC".to_string()
}

fn default_max_missed_runs() -> u32 {
    3
}

fn default_retry_delay_seconds() -> i64 {
    60
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateScheduleRequest {
    pub name: String,
    pub objective: String,
    pub recurrence: Recurrence,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default = "default_timezone")]
    pub timezone: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub missed_run_policy: MissedRunPolicy,
    #[serde(default = "default_max_missed_runs")]
    pub max_missed_runs: u32,
    #[serde(default)]
    pub max_retries: u32,
    #[serde(default = "default_retry_delay_seconds")]
    pub retry_delay_seconds: i64,
    #[serde(default = "default_true")]
    pub auto_start: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct UpdateScheduleRequest {
    pub name: Option<String>,
    pub objective: Option<String>,
    pub recurrence: Option<Recurrence>,
    pub project_id: Option<String>,
    pub model: Option<String>,
    pub timezone: Option<String>,
    pub enabled: Option<bool>,
    pub missed_run_policy: Option<MissedRunPolicy>,
    pub max_missed_runs: Option<u32>,
    pub max_retries: Option<u32>,
    pub retry_delay_seconds: Option<i64>,
    pub auto_start: Option<bool>,
}

/// Startup defaults loaded from TOML. Runtime schedules live in SQLite.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct SchedulerStartupConfig {
    pub directory: Option<String>,
    pub tick_seconds: u64,
}

impl Default for SchedulerStartupConfig {
    fn default() -> Self {
        Self {
            directory: None,
            tick_seconds: 15,
        }
    }
}
