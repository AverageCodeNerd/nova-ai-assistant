use async_trait::async_trait;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::errors::SchedulerError;
use crate::store::SchedulerStore;
use crate::types::{
    CreateScheduleRequest, MissedRunPolicy, RunStatus, Schedule, ScheduleRun, SchedulerStatus,
    ScheduledLaunchRequest, UpdateScheduleRequest,
};

/// Bridge from a schedule to the existing NOVA task executor.
#[async_trait]
pub trait TaskLauncher: Send + Sync {
    async fn launch(&self, request: ScheduledLaunchRequest) -> Result<String, String>;
}

pub struct NoopTaskLauncher;

#[async_trait]
impl TaskLauncher for NoopTaskLauncher {
    async fn launch(&self, _request: ScheduledLaunchRequest) -> Result<String, String> {
        Err("no task launcher configured".to_string())
    }
}

/// Runtime gate backed by the automation mode/capability manager.
pub trait ScheduleGate: Send + Sync {
    fn is_open(&self) -> bool;
}

pub struct AlwaysOpenGate;
impl ScheduleGate for AlwaysOpenGate {
    fn is_open(&self) -> bool {
        true
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SchedulerEvent {
    pub id: String,
    pub timestamp: i64,
    pub kind: String,
    pub message: String,
    pub payload: Value,
}

impl SchedulerEvent {
    pub fn new(kind: impl Into<String>, message: impl Into<String>, payload: Value) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            timestamp: Utc::now().timestamp(),
            kind: kind.into(),
            message: message.into(),
            payload,
        }
    }
}

pub trait SchedulerEventSink: Send + Sync {
    fn emit(&self, event: SchedulerEvent);
}

pub struct NoopSchedulerEventSink;
impl SchedulerEventSink for NoopSchedulerEventSink {
    fn emit(&self, _event: SchedulerEvent) {}
}

#[derive(Debug, Clone)]
pub struct SchedulerConfig {
    pub db_path: PathBuf,
    pub owner_id: String,
    pub tick_seconds: u64,
    pub claim_lease_seconds: i64,
    pub default_model: Option<String>,
}

struct RunOutcome {
    run: ScheduleRun,
    success: bool,
}

/// Persistent scheduler. Every launch goes through `TaskLauncher`; schedules
/// never manipulate files, permissions, or approvals directly.
pub struct SchedulerManager {
    store: SchedulerStore,
    config: SchedulerConfig,
    launcher: Arc<dyn TaskLauncher>,
    gate: Arc<dyn ScheduleGate>,
    sink: Arc<dyn SchedulerEventSink>,
    running: AtomicBool,
    last_tick_at: Mutex<Option<DateTime<Utc>>>,
    handle: Mutex<Option<JoinHandle<()>>>,
    shutdown_tx: watch::Sender<bool>,
}

impl SchedulerManager {
    pub fn new(
        config: SchedulerConfig,
        launcher: Arc<dyn TaskLauncher>,
        gate: Arc<dyn ScheduleGate>,
        sink: Arc<dyn SchedulerEventSink>,
    ) -> Result<Self, SchedulerError> {
        let store = SchedulerStore::open(&config.db_path)?;
        let (shutdown_tx, _) = watch::channel(false);
        Ok(Self {
            store,
            config,
            launcher,
            gate,
            sink,
            running: AtomicBool::new(false),
            last_tick_at: Mutex::new(None),
            handle: Mutex::new(None),
            shutdown_tx,
        })
    }

    pub fn store(&self) -> &SchedulerStore {
        &self.store
    }

    pub fn start(self: &Arc<Self>) {
        if self.running.swap(true, Ordering::SeqCst) {
            return;
        }
        self.shutdown_tx.send_replace(false);
        let mut shutdown = self.shutdown_tx.subscribe();
        let tick_seconds = self.config.tick_seconds.max(1);
        let handle = tokio::spawn({
            let manager = Arc::clone(self);
            async move {
                if let Err(error) = manager.recover_interrupted().await {
                    manager.emit(
                        "scheduler.recovery_failed",
                        "Could not recover interrupted schedule runs",
                        json!({ "error": error.to_string() }),
                    );
                }
                loop {
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs(tick_seconds)) => {}
                        _ = shutdown.changed() => {
                            if *shutdown.borrow() {
                                break;
                            }
                        }
                    }
                    if !manager.running.load(Ordering::SeqCst) {
                        break;
                    }
                    if let Err(error) = manager.run_due().await {
                        manager.emit(
                            "scheduler.tick_failed",
                            "Scheduler tick failed",
                            json!({ "error": error.to_string() }),
                        );
                    }
                }
                manager.running.store(false, Ordering::SeqCst);
            }
        });
        if let Ok(mut guard) = self.handle.lock() {
            *guard = Some(handle);
        }
    }

    /// Stop the loop without cancelling tasks already launched by the scheduler.
    pub fn shutdown(&self) {
        self.running.store(false, Ordering::SeqCst);
        self.shutdown_tx.send_replace(true);
        if let Ok(mut guard) = self.handle.lock() {
            if let Some(handle) = guard.take() {
                handle.abort();
            }
        }
        let _ = self.store.release_claims_for_owner(&self.config.owner_id);
    }

    pub fn status(&self) -> Result<SchedulerStatus, SchedulerError> {
        let schedules = self.store.list_schedules()?;
        let enabled_count = schedules.iter().filter(|s| s.enabled).count();
        let last_tick_at = self
            .last_tick_at
            .lock()
            .map_err(|_| SchedulerError::LockPoisoned)?
            .clone();
        Ok(SchedulerStatus {
            running: self.running.load(Ordering::SeqCst),
            gate_open: self.gate.is_open(),
            schedule_count: schedules.len(),
            enabled_count,
            next_run_at: self.store.next_run_at()?,
            last_tick_at,
        })
    }

    pub fn list_schedules(&self) -> Result<Vec<Schedule>, SchedulerError> {
        self.store.list_schedules()
    }

    pub fn get_schedule(&self, id: &str) -> Result<Schedule, SchedulerError> {
        self.store
            .get_schedule(id)?
            .ok_or_else(|| SchedulerError::NotFound(id.to_string()))
    }

    pub fn create_schedule(&self, request: CreateScheduleRequest) -> Result<Schedule, SchedulerError> {
        let now = Utc::now();
        let next_run_at = request.recurrence.initial_next_run(now);
        let schedule = Schedule {
            id: Uuid::new_v4().to_string(),
            name: request.name,
            objective: request.objective,
            project_id: request.project_id,
            model: request.model,
            recurrence: request.recurrence,
            timezone: request.timezone,
            enabled: request.enabled,
            missed_run_policy: request.missed_run_policy,
            max_missed_runs: request.max_missed_runs.max(1),
            max_retries: request.max_retries,
            retry_delay_seconds: request.retry_delay_seconds.max(0),
            auto_start: request.auto_start,
            created_at: now,
            updated_at: now,
            last_run_at: None,
            next_run_at,
            run_count: 0,
            failure_count: 0,
            claim_owner: None,
            claim_expires_at: None,
        };
        schedule.validate().map_err(SchedulerError::Invalid)?;
        self.store.insert_schedule(&schedule)?;
        self.emit(
            "scheduler.schedule_created",
            format!("Schedule \"{}\" created", schedule.name),
            json!({ "id": schedule.id, "next_run_at": schedule.next_run_at }),
        );
        Ok(schedule)
    }

    pub fn update_schedule(
        &self,
        id: &str,
        request: UpdateScheduleRequest,
    ) -> Result<Schedule, SchedulerError> {
        let mut schedule = self.get_schedule(id)?;
        if let Some(name) = request.name {
            schedule.name = name;
        }
        if let Some(objective) = request.objective {
            schedule.objective = objective;
        }
        if let Some(recurrence) = request.recurrence {
            schedule.next_run_at = recurrence.initial_next_run(Utc::now());
            schedule.recurrence = recurrence;
        }
        if let Some(project_id) = request.project_id {
            schedule.project_id = Some(project_id);
        }
        if let Some(model) = request.model {
            schedule.model = Some(model);
        }
        if let Some(timezone) = request.timezone {
            schedule.timezone = timezone;
        }
        if let Some(enabled) = request.enabled {
            schedule.enabled = enabled;
        }
        if let Some(policy) = request.missed_run_policy {
            schedule.missed_run_policy = policy;
        }
        if let Some(max) = request.max_missed_runs {
            schedule.max_missed_runs = max.max(1);
        }
        if let Some(max) = request.max_retries {
            schedule.max_retries = max;
        }
        if let Some(delay) = request.retry_delay_seconds {
            schedule.retry_delay_seconds = delay.max(0);
        }
        if let Some(auto_start) = request.auto_start {
            schedule.auto_start = auto_start;
        }
        schedule.updated_at = Utc::now();
        schedule.validate().map_err(SchedulerError::Invalid)?;
        self.store.update_schedule(&schedule)?;
        self.emit(
            "scheduler.schedule_updated",
            format!("Schedule \"{}\" updated", schedule.name),
            json!({ "id": schedule.id, "enabled": schedule.enabled }),
        );
        Ok(schedule)
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<Schedule, SchedulerError> {
        let mut schedule = self.get_schedule(id)?;
        schedule.enabled = enabled;
        schedule.updated_at = Utc::now();
        self.store.update_schedule(&schedule)?;
        self.emit(
            "scheduler.schedule_updated",
            format!(
                "Schedule \"{}\" {}",
                schedule.name,
                if enabled { "enabled" } else { "disabled" }
            ),
            json!({ "id": schedule.id, "enabled": enabled }),
        );
        Ok(schedule)
    }

    pub fn delete_schedule(&self, id: &str) -> Result<bool, SchedulerError> {
        let deleted = self.store.delete_schedule(id)?;
        if deleted {
            self.emit(
                "scheduler.schedule_deleted",
                "Schedule deleted",
                json!({ "id": id }),
            );
        }
        Ok(deleted)
    }

    /// Explicitly set the next occurrence. Used by manual rescheduling and tests.
    pub fn set_next_run_at(
        &self,
        id: &str,
        at: DateTime<Utc>,
    ) -> Result<Schedule, SchedulerError> {
        let mut schedule = self.get_schedule(id)?;
        schedule.next_run_at = Some(at);
        schedule.enabled = true;
        schedule.updated_at = Utc::now();
        self.store.update_schedule(&schedule)?;
        Ok(schedule)
    }

    pub fn list_runs(
        &self,
        schedule_id: Option<&str>,
        limit: i64,
    ) -> Result<Vec<ScheduleRun>, SchedulerError> {
        self.store.list_runs(schedule_id, limit)
    }

    /// Recover runs that were active when the previous agent stopped.
    pub async fn recover_interrupted(&self) -> Result<usize, SchedulerError> {
        let now = Utc::now();
        self.store.clear_expired_claims(now)?;
        let interrupted = self.store.list_runs_by_status(RunStatus::Running)?;
        let mut recovered = 0usize;
        for mut run in interrupted {
            run.status = RunStatus::Failed;
            run.error = Some("interrupted by agent restart".to_string());
            run.completed_at = Some(now);
            self.store.update_run(&run)?;
            if let Some(mut schedule) = self.store.get_schedule(&run.schedule_id)? {
                schedule.claim_owner = None;
                schedule.claim_expires_at = None;
                self.store.update_schedule(&schedule)?;
            }
            recovered += 1;
        }
        if recovered > 0 {
            self.emit(
                "scheduler.recovery_completed",
                format!("Recovered {recovered} interrupted schedule run(s)"),
                json!({ "recovered": recovered }),
            );
        }
        Ok(recovered)
    }

    /// Process all due schedules. Safe to call repeatedly; claims prevent
    /// duplicate launches across concurrent callers or processes.
    pub async fn run_due(self: &Arc<Self>) -> Result<Vec<ScheduleRun>, SchedulerError> {
        if !self.gate.is_open() {
            return Ok(Vec::new());
        }
        let now = Utc::now();
        if let Ok(mut guard) = self.last_tick_at.lock() {
            *guard = Some(now);
        }
        self.store.clear_expired_claims(now)?;
        let due = self.store.list_due_schedules(now, &self.config.owner_id)?;
        let mut all_runs = Vec::new();

        for original in due {
            if !self.gate.is_open() {
                break;
            }
            if !self.claim(&original, now)? {
                continue;
            }
            let mut schedule = original;
            let occurrences = self.due_occurrences(&schedule, now);
            if occurrences.is_empty() {
                self.release_claim(&schedule.id)?;
                continue;
            }

            let (to_launch, to_mark_missed) = match schedule.missed_run_policy {
                MissedRunPolicy::Skip => (Vec::new(), occurrences.clone()),
                MissedRunPolicy::RunOnce => (
                    occurrences.iter().take(1).copied().collect(),
                    occurrences.iter().skip(1).copied().collect(),
                ),
                MissedRunPolicy::RunAllCapped => (occurrences.clone(), Vec::new()),
            };

            let mut launched_here = 0usize;
            let mut failures = 0usize;
            let mut last_occurrence = None;

            for at in to_mark_missed {
                self.insert_missed_run(&schedule, at)?;
                last_occurrence = Some(at);
            }

            for at in to_launch {
                match self.execute_occurrence(&schedule, at).await {
                    Ok(outcome) => {
                        if !outcome.success {
                            failures += 1;
                        }
                        all_runs.push(outcome.run);
                        launched_here += 1;
                    }
                    Err(error) => {
                        failures += 1;
                        self.emit(
                            "scheduler.run_failed",
                            "Scheduled run could not be recorded",
                            json!({ "schedule_id": schedule.id, "error": error.to_string() }),
                        );
                        self.release_claim(&schedule.id)?;
                        schedule.next_run_at = schedule
                            .next_after(at, now)
                            .or_else(|| Some(now + ChronoDuration::seconds(1)));
                        schedule.claim_owner = None;
                        schedule.claim_expires_at = None;
                        let _ = self.store.update_schedule(&schedule);
                        break;
                    }
                }
                last_occurrence = Some(at);
            }

            if schedule.recurrence.is_repeating() {
                let previous = last_occurrence.unwrap_or(now);
                schedule.next_run_at = schedule.next_after(previous, now);
            } else {
                schedule.next_run_at = None;
                schedule.enabled = false;
            }
            schedule.run_count += launched_here as u64;
            schedule.failure_count += failures as u64;
            schedule.last_run_at = Some(now);
            schedule.claim_owner = None;
            schedule.claim_expires_at = None;
            self.store.update_schedule(&schedule)?;
        }
        Ok(all_runs)
    }

    /// Run one schedule immediately. The automation gate still applies, so this
    /// cannot be used to bypass mode, capability flags, or global pause.
    pub async fn run_now(self: &Arc<Self>, id: &str) -> Result<ScheduleRun, SchedulerError> {
        if !self.gate.is_open() {
            return Err(SchedulerError::Invalid(
                "scheduled tasks are unavailable in the current mode".to_string(),
            ));
        }
        let schedule = self.get_schedule(id)?;
        let now = Utc::now();
        if !self.claim(&schedule, now)? {
            return Err(SchedulerError::Conflict(
                "schedule is already claimed by another owner".to_string(),
            ));
        }
        let outcome = match self.execute_occurrence(&schedule, now).await {
            Ok(outcome) => outcome,
            Err(error) => {
                self.release_claim(id)?;
                return Err(error);
            }
        };
        let mut schedule = schedule;
        schedule.run_count += 1;
        if !outcome.success {
            schedule.failure_count += 1;
        }
        schedule.last_run_at = Some(now);
        if !schedule.recurrence.is_repeating() {
            schedule.next_run_at = None;
            schedule.enabled = false;
        }
        schedule.claim_owner = None;
        schedule.claim_expires_at = None;
        self.store.update_schedule(&schedule)?;
        Ok(outcome.run)
    }

    pub fn claim(&self, schedule: &Schedule, now: DateTime<Utc>) -> Result<bool, SchedulerError> {
        let expires_at = now + ChronoDuration::seconds(self.config.claim_lease_seconds.max(1));
        if self
            .store
            .claim_schedule(&schedule.id, &self.config.owner_id, expires_at)?
        {
            let mut claimed = schedule.clone();
            claimed.claim_owner = Some(self.config.owner_id.clone());
            claimed.claim_expires_at = Some(expires_at);
            self.store.update_schedule(&claimed)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn release_claim(&self, id: &str) -> Result<(), SchedulerError> {
        self.store.release_claim(id, &self.config.owner_id)
    }

    fn due_occurrences(&self, schedule: &Schedule, now: DateTime<Utc>) -> Vec<DateTime<Utc>> {
        let mut times = Vec::new();
        let cap = schedule.max_missed_runs.max(1) as usize;
        let mut cursor = schedule.next_run_at;
        let mut guard = 0usize;
        while let Some(at) = cursor {
            if at > now || times.len() >= cap || guard > cap + 2 {
                break;
            }
            times.push(at);
            cursor = schedule.recurrence.next_after_any(at, &schedule.timezone);
            guard += 1;
        }
        times
    }

    fn insert_missed_run(
        &self,
        schedule: &Schedule,
        scheduled_for: DateTime<Utc>,
    ) -> Result<(), SchedulerError> {
        let run = ScheduleRun {
            id: Uuid::new_v4().to_string(),
            schedule_id: schedule.id.clone(),
            scheduled_for,
            started_at: None,
            completed_at: Some(Utc::now()),
            status: RunStatus::Missed,
            task_id: None,
            error: Some("missed run skipped by recovery policy".to_string()),
            attempt: 1,
            claimed_by: Some(self.config.owner_id.clone()),
        };
        if self.store.insert_run(&run)? {
            self.store.update_run(&run)?;
            self.emit(
                "scheduler.run_missed",
                format!("Missed run for \"{}\" recorded", schedule.name),
                json!({ "schedule_id": schedule.id, "scheduled_for": scheduled_for }),
            );
        }
        Ok(())
    }

    async fn execute_occurrence(
        &self,
        schedule: &Schedule,
        scheduled_for: DateTime<Utc>,
    ) -> Result<RunOutcome, SchedulerError> {
        let mut run = ScheduleRun {
            id: Uuid::new_v4().to_string(),
            schedule_id: schedule.id.clone(),
            scheduled_for,
            started_at: Some(Utc::now()),
            completed_at: None,
            status: RunStatus::Running,
            task_id: None,
            error: None,
            attempt: 1,
            claimed_by: Some(self.config.owner_id.clone()),
        };
        if !self.store.insert_run(&run)? {
            return Err(SchedulerError::Conflict(format!(
                "duplicate run for {} at {}",
                schedule.id,
                scheduled_for.to_rfc3339()
            )));
        }
        self.store.update_run(&run)?;
        self.emit(
            "scheduler.run_started",
            format!("Scheduled run for \"{}\" started", schedule.name),
            json!({ "schedule_id": schedule.id, "run_id": run.id }),
        );

        let request = ScheduledLaunchRequest {
            schedule_id: schedule.id.clone(),
            objective: schedule.objective.clone(),
            model: schedule
                .model
                .clone()
                .or_else(|| self.config.default_model.clone()),
            project_id: schedule.project_id.clone(),
            auto_start: schedule.auto_start,
        };

        let success = match self.launcher.launch(request).await {
            Ok(task_id) => {
                run.task_id = Some(task_id.clone());
                run.status = RunStatus::Completed;
                self.emit(
                    "scheduler.run_completed",
                    format!("Scheduled run for \"{}\" launched a task", schedule.name),
                    json!({ "schedule_id": schedule.id, "run_id": run.id, "task_id": task_id }),
                );
                true
            }
            Err(error) => {
                run.status = RunStatus::Failed;
                run.error = Some(error.clone());
                self.emit(
                    "scheduler.run_failed",
                    format!("Scheduled run for \"{}\" failed", schedule.name),
                    json!({ "schedule_id": schedule.id, "run_id": run.id, "error": error }),
                );
                false
            }
        };
        run.completed_at = Some(Utc::now());
        self.store.update_run(&run)?;
        Ok(RunOutcome { run, success })
    }

    fn emit(&self, kind: impl Into<String>, message: impl Into<String>, payload: Value) {
        self.sink
            .emit(SchedulerEvent::new(kind, message, payload));
    }
}
