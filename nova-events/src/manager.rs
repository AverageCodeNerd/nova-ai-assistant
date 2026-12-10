use async_trait::async_trait;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use serde::Serialize;
use serde_json::{json, Value};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::errors::EventError;
use crate::store::{EventRuleState, EventStore};
use crate::types::{
    CreateRuleRequest, EventRule, EventStatus, EventTrigger, MonitorKind, MonitoredLaunchRequest,
    TriggerStatus, UpdateRuleRequest,
};

#[async_trait]
pub trait MonitoredTaskLauncher: Send + Sync {
    async fn launch(&self, request: MonitoredLaunchRequest) -> Result<String, String>;
}

pub struct NoopMonitoredTaskLauncher;

#[async_trait]
impl MonitoredTaskLauncher for NoopMonitoredTaskLauncher {
    async fn launch(&self, _request: MonitoredLaunchRequest) -> Result<String, String> {
        Err("no monitored task launcher configured".to_string())
    }
}

/// Checks whether the task created by a rule is still active so a rule cannot
/// trigger itself by observing the files that its own task changes.
pub trait TaskActivityProbe: Send + Sync {
    fn has_active(&self, rule_id: &str) -> bool;
}

pub struct NoopTaskActivityProbe;
impl TaskActivityProbe for NoopTaskActivityProbe {
    fn has_active(&self, _rule_id: &str) -> bool {
        false
    }
}

pub trait MonitorGate: Send + Sync {
    fn is_open(&self) -> bool;

    /// Optional per-kind gate. The default keeps simple gates kind-agnostic.
    fn is_open_for(&self, _kind: MonitorKind) -> bool {
        self.is_open()
    }
}

impl MonitorGate for AlwaysOpenMonitorGate {
    fn is_open(&self) -> bool {
        true
    }
}

pub struct AlwaysOpenMonitorGate;

#[derive(Debug, Clone, Serialize)]
pub struct MonitorEvent {
    pub id: String,
    pub timestamp: i64,
    pub kind: String,
    pub message: String,
    pub payload: Value,
}

impl MonitorEvent {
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

pub trait MonitorEventSink: Send + Sync {
    fn emit(&self, event: MonitorEvent);
}

pub struct NoopMonitorEventSink;
impl MonitorEventSink for NoopMonitorEventSink {
    fn emit(&self, _event: MonitorEvent) {}
}

#[derive(Debug, Clone)]
pub struct EventConfig {
    pub db_path: PathBuf,
    pub owner_id: String,
    pub scan_interval_seconds: u64,
}

pub struct EventManager {
    store: EventStore,
    config: EventConfig,
    launcher: Arc<dyn MonitoredTaskLauncher>,
    probe: Arc<dyn TaskActivityProbe>,
    gate: Arc<dyn MonitorGate>,
    sink: Arc<dyn MonitorEventSink>,
    running: AtomicBool,
    last_scan_at: Mutex<Option<DateTime<Utc>>>,
    handle: Mutex<Option<JoinHandle<()>>>,
    shutdown_tx: watch::Sender<bool>,
}

impl EventManager {
    pub fn new(
        config: EventConfig,
        launcher: Arc<dyn MonitoredTaskLauncher>,
        probe: Arc<dyn TaskActivityProbe>,
        gate: Arc<dyn MonitorGate>,
        sink: Arc<dyn MonitorEventSink>,
    ) -> Result<Self, EventError> {
        Ok(Self {
            store: EventStore::open(&config.db_path)?,
            config,
            launcher,
            probe,
            gate,
            sink,
            running: AtomicBool::new(false),
            last_scan_at: Mutex::new(None),
            handle: Mutex::new(None),
            shutdown_tx: watch::channel(false).0,
        })
    }

    pub fn store(&self) -> &EventStore {
        &self.store
    }

    pub fn start(self: &Arc<Self>) {
        if self.running.swap(true, Ordering::SeqCst) {
            return;
        }
        self.shutdown_tx.send_replace(false);
        let mut shutdown = self.shutdown_tx.subscribe();
        let interval = self.config.scan_interval_seconds.max(1);
        let handle = tokio::spawn({
            let manager = Arc::clone(self);
            async move {
                loop {
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs(interval)) => {}
                        _ = shutdown.changed() => {
                            if *shutdown.borrow() {
                                break;
                            }
                        }
                    }
                    if !manager.running.load(Ordering::SeqCst) {
                        break;
                    }
                    if let Err(error) = manager.tick().await {
                        manager.emit(
                            "events.scan_failed",
                            "Event monitor scan failed",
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

    pub fn shutdown(&self) {
        self.running.store(false, Ordering::SeqCst);
        self.shutdown_tx.send_replace(true);
        if let Ok(mut guard) = self.handle.lock() {
            if let Some(handle) = guard.take() {
                handle.abort();
            }
        }
    }

    pub fn status(&self) -> Result<EventStatus, EventError> {
        let rules = self.store.list_rules()?;
        Ok(EventStatus {
            running: self.running.load(Ordering::SeqCst),
            gate_open: self.gate.is_open(),
            rule_count: rules.len(),
            enabled_count: rules.iter().filter(|rule| rule.enabled).count(),
            last_scan_at: self
                .last_scan_at
                .lock()
                .map_err(|_| EventError::LockPoisoned)?
                .clone(),
        })
    }

    pub fn list_rules(&self) -> Result<Vec<EventRule>, EventError> {
        self.store.list_rules()
    }

    pub fn get_rule(&self, id: &str) -> Result<EventRule, EventError> {
        self.store
            .get_rule(id)?
            .ok_or_else(|| EventError::NotFound(id.to_string()))
    }

    pub fn create_rule(&self, request: CreateRuleRequest) -> Result<EventRule, EventError> {
        let now = Utc::now();
        let rule = EventRule {
            id: Uuid::new_v4().to_string(),
            name: request.name,
            kind: request.kind,
            paths: request.paths,
            objective: request.objective,
            model: request.model,
            auto_start: request.auto_start,
            enabled: request.enabled,
            debounce_ms: request.debounce_ms.max(0),
            cooldown_ms: request.cooldown_ms.max(0),
            dedupe_window_ms: request.dedupe_window_ms.max(0),
            max_triggers_per_hour: request.max_triggers_per_hour.max(1),
            loop_prevention: request.loop_prevention,
            max_scan_depth: request.max_scan_depth.clamp(1, 8),
            created_at: now,
            updated_at: now,
            last_trigger_at: None,
            last_signature: None,
            trigger_count: 0,
        };
        rule.validate().map_err(EventError::Invalid)?;
        self.store.insert_rule(&rule)?;
        self.emit(
            "events.rule_created",
            format!("Monitor \"{}\" created", rule.name),
            json!({ "id": rule.id, "kind": rule.kind.as_str(), "paths": rule.paths }),
        );
        Ok(rule)
    }

    pub fn update_rule(
        &self,
        id: &str,
        request: UpdateRuleRequest,
    ) -> Result<EventRule, EventError> {
        let mut rule = self.get_rule(id)?;
        if let Some(name) = request.name {
            rule.name = name;
        }
        if let Some(kind) = request.kind {
            rule.kind = kind;
        }
        if let Some(paths) = request.paths {
            rule.paths = paths;
        }
        if let Some(objective) = request.objective {
            rule.objective = objective;
        }
        if let Some(model) = request.model {
            rule.model = Some(model);
        }
        if let Some(auto_start) = request.auto_start {
            rule.auto_start = auto_start;
        }
        if let Some(enabled) = request.enabled {
            rule.enabled = enabled;
        }
        if let Some(value) = request.debounce_ms {
            rule.debounce_ms = value.max(0);
        }
        if let Some(value) = request.cooldown_ms {
            rule.cooldown_ms = value.max(0);
        }
        if let Some(value) = request.dedupe_window_ms {
            rule.dedupe_window_ms = value.max(0);
        }
        if let Some(value) = request.max_triggers_per_hour {
            rule.max_triggers_per_hour = value.max(1);
        }
        if let Some(value) = request.loop_prevention {
            rule.loop_prevention = value;
        }
        if let Some(value) = request.max_scan_depth {
            rule.max_scan_depth = value.clamp(1, 8);
        }
        rule.updated_at = Utc::now();
        rule.validate().map_err(EventError::Invalid)?;
        self.store.update_rule(&rule)?;
        self.emit(
            "events.rule_updated",
            format!("Monitor \"{}\" updated", rule.name),
            json!({ "id": rule.id, "enabled": rule.enabled }),
        );
        Ok(rule)
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<EventRule, EventError> {
        let mut rule = self.get_rule(id)?;
        rule.enabled = enabled;
        rule.updated_at = Utc::now();
        self.store.update_rule(&rule)?;
        self.emit(
            "events.rule_updated",
            format!(
                "Monitor \"{}\" {}",
                rule.name,
                if enabled { "enabled" } else { "disabled" }
            ),
            json!({ "id": rule.id, "enabled": enabled }),
        );
        Ok(rule)
    }

    pub fn delete_rule(&self, id: &str) -> Result<bool, EventError> {
        let deleted = self.store.delete_rule(id)?;
        if deleted {
            self.emit(
                "events.rule_deleted",
                "Monitor deleted",
                json!({ "id": id }),
            );
        }
        Ok(deleted)
    }

    pub fn list_triggers(
        &self,
        rule_id: Option<&str>,
        limit: i64,
    ) -> Result<Vec<EventTrigger>, EventError> {
        self.store.list_triggers(rule_id, limit)
    }

    /// Scan all enabled rules once. Safe to call from the loop or an explicit API.
    pub async fn tick(self: &Arc<Self>) -> Result<Vec<EventTrigger>, EventError> {
        if !self.gate.is_open() {
            return Ok(Vec::new());
        }
        let now = Utc::now();
        if let Ok(mut guard) = self.last_scan_at.lock() {
            *guard = Some(now);
        }
        let rules = self.store.list_rules()?;
        let mut out = Vec::new();

        for rule in rules {
            if !rule.enabled || !self.gate.is_open_for(rule.kind) {
                continue;
            }
            let Some(signature) = signature_for_rule(&rule)? else {
                continue;
            };
            let mut state = self.store.get_state(&rule.id)?;
            if state.pending_signature.as_deref() != Some(signature.as_str()) {
                state.pending_signature = Some(signature.clone());
                state.pending_since = Some(now);
                self.store.set_state(&state)?;
            } else if state.last_signature.as_deref() == Some(signature.as_str()) {
                continue;
            }

            let stable_since = state.pending_since.unwrap_or(now);
            if now.signed_duration_since(stable_since).num_milliseconds() < rule.debounce_ms {
                continue;
            }

            let cooldown_active = state
                .last_trigger_at
                .map(|last| now.signed_duration_since(last).num_milliseconds() < rule.cooldown_ms)
                .unwrap_or(false);
            if cooldown_active {
                if state.suppressed_signature.as_deref() != Some(signature.as_str()) {
                    let trigger = self.record_suppressed(
                        &rule,
                        &signature,
                        now,
                        "cooldown active",
                        &mut state,
                    )?;
                    out.push(trigger);
                }
                continue;
            }
            if state.suppressed_signature.as_deref() == Some(signature.as_str()) {
                state.suppressed_signature = None;
                self.store.set_state(&state)?;
            }

            let window_elapsed = state
                .window_start
                .map(|start| now.signed_duration_since(start) >= ChronoDuration::hours(1))
                .unwrap_or(true);
            if window_elapsed {
                state.window_start = Some(now);
                state.window_count = 0;
            }

            let suppression = if state.window_count >= rule.max_triggers_per_hour {
                Some("hourly trigger limit reached")
            } else if rule.loop_prevention && self.probe.has_active(&rule.id) {
                Some("task from this monitor is still active")
            } else {
                None
            };
            if let Some(reason) = suppression {
                if state.suppressed_signature.as_deref() != Some(signature.as_str()) {
                    let trigger =
                        self.record_suppressed(&rule, &signature, now, reason, &mut state)?;
                    out.push(trigger);
                }
                continue;
            }

            let dedupe_since = now - ChronoDuration::milliseconds(rule.dedupe_window_ms);
            if self
                .store
                .has_recent_signature(&rule.id, &signature, dedupe_since)?
            {
                if state.suppressed_signature.as_deref() != Some(signature.as_str()) {
                    let trigger = self.record_suppressed(
                        &rule,
                        &signature,
                        now,
                        "duplicate signature inside dedupe window",
                        &mut state,
                    )?;
                    out.push(trigger);
                }
                continue;
            }

            let mut trigger = EventTrigger {
                id: Uuid::new_v4().to_string(),
                rule_id: rule.id.clone(),
                signature: signature.clone(),
                detected_at: now,
                status: TriggerStatus::Triggered,
                reason: None,
                task_id: None,
            };
            if !self.store.insert_trigger(&trigger)? {
                continue;
            }

            let request = MonitoredLaunchRequest {
                rule_id: rule.id.clone(),
                objective: rule.objective.clone(),
                model: rule.model.clone(),
                auto_start: rule.auto_start,
            };
            match self.launcher.launch(request).await {
                Ok(task_id) => {
                    trigger.task_id = Some(task_id.clone());
                    self.store.update_trigger(&trigger)?;
                    state.last_signature = Some(signature);
                    state.suppressed_signature = None;
                    state.last_trigger_at = Some(now);
                    state.pending_signature = None;
                    state.pending_since = None;
                    state.window_count += 1;
                    self.store.set_state(&state)?;
                    let mut stored = rule.clone();
                    stored.last_trigger_at = Some(now);
                    stored.last_signature = Some(trigger.signature.clone());
                    stored.trigger_count += 1;
                    self.store.update_rule(&stored)?;
                    self.emit(
                        "events.rule_triggered",
                        format!("Monitor \"{}\" triggered a task", rule.name),
                        json!({
                            "rule_id": rule.id,
                            "trigger_id": trigger.id,
                            "task_id": task_id
                        }),
                    );
                }
                Err(error) => {
                    trigger.status = TriggerStatus::Failed;
                    trigger.reason = Some(error.clone());
                    self.store.update_trigger(&trigger)?;
                    state.last_signature = Some(signature);
                    state.suppressed_signature = None;
                    state.last_trigger_at = Some(now);
                    state.pending_signature = None;
                    state.pending_since = None;
                    state.window_count += 1;
                    self.store.set_state(&state)?;
                    self.emit(
                        "events.trigger_failed",
                        format!("Monitor \"{}\" could not launch a task", rule.name),
                        json!({ "rule_id": rule.id, "trigger_id": trigger.id, "error": error }),
                    );
                }
            }
            out.push(trigger);
        }
        Ok(out)
    }

    fn record_suppressed(
        &self,
        rule: &EventRule,
        signature: &str,
        now: DateTime<Utc>,
        reason: &str,
        state: &mut EventRuleState,
    ) -> Result<EventTrigger, EventError> {
        let trigger = EventTrigger {
            id: Uuid::new_v4().to_string(),
            rule_id: rule.id.clone(),
            signature: signature.to_string(),
            detected_at: now,
            status: TriggerStatus::Suppressed,
            reason: Some(reason.to_string()),
            task_id: None,
        };
        if self.store.insert_trigger(&trigger)? {
            self.emit(
                "events.trigger_suppressed",
                format!("Monitor \"{}\" suppressed a trigger", rule.name),
                json!({ "rule_id": rule.id, "reason": reason }),
            );
        }
        state.suppressed_signature = Some(signature.to_string());
        state.pending_signature = Some(signature.to_string());
        state.pending_since = Some(now);
        self.store.set_state(state)?;
        Ok(trigger)
    }

    fn emit(&self, kind: impl Into<String>, message: impl Into<String>, payload: Value) {
        self.sink.emit(MonitorEvent::new(kind, message, payload));
    }
}

fn signature_for_rule(rule: &EventRule) -> Result<Option<String>, EventError> {
    let mut entries = Vec::new();
    for raw in &rule.paths {
        let path = Path::new(raw);
        if !path.exists() {
            continue;
        }
        match rule.kind {
            MonitorKind::FileChanged => {
                collect_path(path, rule.max_scan_depth, &mut entries)?;
            }
            MonitorKind::GitChanged => collect_git(path, rule.max_scan_depth, &mut entries)?,
        }
        if entries.len() > 5_000 {
            break;
        }
    }
    if entries.is_empty() {
        return Ok(None);
    }
    entries.sort_unstable();
    entries.dedup();
    Ok(Some(format!(
        "{:016x}",
        fnv1a64(entries.join("\n").as_bytes())
    )))
}

fn collect_path(path: &Path, depth: u32, entries: &mut Vec<String>) -> Result<(), EventError> {
    let metadata = fs::symlink_metadata(path)?;
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    if metadata.is_dir() {
        entries.push(format!("d|{}|{}", path.display(), modified));
        if depth == 0 {
            return Ok(());
        }
        let mut children = Vec::new();
        for entry in fs::read_dir(path)? {
            children.push(entry?.path());
        }
        children.sort();
        for child in children {
            collect_path(&child, depth.saturating_sub(1), entries)?;
            if entries.len() > 5_000 {
                break;
            }
        }
    } else {
        let content_hash = hash_file(path)?;
        entries.push(format!(
            "f|{}|{}|{:016x}",
            path.display(),
            metadata.len(),
            content_hash
        ));
    }
    Ok(())
}

fn collect_git(path: &Path, depth: u32, entries: &mut Vec<String>) -> Result<(), EventError> {
    let git = path.join(".git");
    if git.is_file() {
        let content = fs::read_to_string(&git)?;
        entries.push(format!(
            "g|{}|{}",
            git.display(),
            fnv1a64(content.as_bytes())
        ));
        return Ok(());
    }
    if git.is_dir() {
        for name in ["HEAD", "index", "packed-refs"] {
            let candidate = git.join(name);
            if candidate.exists() {
                collect_path(&candidate, 0, entries)?;
            }
        }
        let refs = git.join("refs");
        if refs.exists() {
            collect_path(&refs, depth.max(1), entries)?;
        }
        return Ok(());
    }
    if path.join("HEAD").exists() {
        collect_path(&path.join("HEAD"), 0, entries)?;
    }
    Ok(())
}

fn hash_file(path: &Path) -> Result<u64, EventError> {
    let mut reader = fs::File::open(path)?;
    let mut buffer = [0u8; 65_536];
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hash = fnv1a64_with(hash, &buffer[..read]);
    }
    Ok(hash)
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    fnv1a64_with(0xcbf2_9ce4_8422_2325u64, bytes)
}

fn fnv1a64_with(seed: u64, bytes: &[u8]) -> u64 {
    let mut hash = seed;
    for byte in bytes {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3u64);
    }
    hash
}
