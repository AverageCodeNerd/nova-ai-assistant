use async_trait::async_trait;
use nova_events::{
    CreateRuleRequest, EventConfig, EventManager, MonitorGate, MonitorKind, MonitoredLaunchRequest,
    MonitoredTaskLauncher, TaskActivityProbe, TriggerStatus, UpdateRuleRequest,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::time::{sleep, Duration};

fn temp_dir(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("nova-events-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("temp dir");
    path
}

#[derive(Default)]
struct RecordingLauncher {
    requests: Mutex<Vec<MonitoredLaunchRequest>>,
    counter: AtomicUsize,
}

#[async_trait]
impl MonitoredTaskLauncher for RecordingLauncher {
    async fn launch(&self, request: MonitoredLaunchRequest) -> Result<String, String> {
        let count = self.counter.fetch_add(1, Ordering::SeqCst) + 1;
        self.requests.lock().expect("requests").push(request);
        Ok(format!("task-{count}"))
    }
}

#[derive(Default)]
struct ToggleGate {
    open: AtomicBool,
}

impl ToggleGate {
    fn new(open: bool) -> Self {
        Self {
            open: AtomicBool::new(open),
        }
    }

    fn set(&self, open: bool) {
        self.open.store(open, Ordering::SeqCst);
    }
}

impl MonitorGate for ToggleGate {
    fn is_open(&self) -> bool {
        self.open.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
struct ToggleProbe {
    active: AtomicBool,
}

impl ToggleProbe {
    fn set(&self, active: bool) {
        self.active.store(active, Ordering::SeqCst);
    }
}

impl TaskActivityProbe for ToggleProbe {
    fn has_active(&self, _rule_id: &str) -> bool {
        self.active.load(Ordering::SeqCst)
    }
}

fn config(root: &PathBuf) -> EventConfig {
    EventConfig {
        db_path: root.join("events.sqlite3"),
        owner_id: "owner-a".to_string(),
        scan_interval_seconds: 3_600,
    }
}

#[allow(clippy::too_many_arguments)]
fn request(
    name: &str,
    paths: Vec<String>,
    kind: MonitorKind,
    debounce_ms: i64,
    cooldown_ms: i64,
    dedupe_window_ms: i64,
    max_triggers_per_hour: u32,
    loop_prevention: bool,
) -> CreateRuleRequest {
    CreateRuleRequest {
        name: name.to_string(),
        kind,
        paths,
        objective: "Review the explicit monitored changes locally".to_string(),
        model: Some("local-model".to_string()),
        auto_start: false,
        enabled: true,
        debounce_ms,
        cooldown_ms,
        dedupe_window_ms,
        max_triggers_per_hour,
        loop_prevention,
        max_scan_depth: 3,
    }
}

async fn manager_with(
    root: &PathBuf,
    launcher: Arc<RecordingLauncher>,
    gate: Arc<ToggleGate>,
    probe: Arc<ToggleProbe>,
) -> Arc<EventManager> {
    Arc::new(
        EventManager::new(
            config(root),
            launcher,
            probe,
            gate,
            Arc::new(nova_events::NoopMonitorEventSink),
        )
        .expect("manager"),
    )
}

#[tokio::test]
async fn rules_persist_and_validate_explicit_absolute_paths() {
    let root = temp_dir("persist");
    let manager = manager_with(
        &root,
        Arc::new(RecordingLauncher::default()),
        Arc::new(ToggleGate::new(true)),
        Arc::new(ToggleProbe::default()),
    )
    .await;

    let relative = manager.create_rule(request(
        "Relative target",
        vec!["relative/path".to_string()],
        MonitorKind::FileChanged,
        0,
        0,
        0,
        12,
        true,
    ));
    assert!(relative.is_err());

    let path = root.join("watched.txt");
    std::fs::write(&path, "one").expect("write");
    let rule = manager
        .create_rule(request(
            "Watched file",
            vec![path.to_string_lossy().to_string()],
            MonitorKind::FileChanged,
            0,
            0,
            0,
            12,
            true,
        ))
        .expect("create");
    assert_eq!(
        manager.get_rule(&rule.id).expect("get").name,
        "Watched file"
    );
    assert_eq!(manager.list_rules().expect("list").len(), 1);

    let updated = manager
        .update_rule(
            &rule.id,
            UpdateRuleRequest {
                name: Some("Renamed file watch".to_string()),
                enabled: Some(false),
                ..Default::default()
            },
        )
        .expect("update");
    assert_eq!(updated.name, "Renamed file watch");
    assert!(!updated.enabled);
    assert!(manager.delete_rule(&rule.id).expect("delete"));
    assert!(manager.get_rule(&rule.id).is_err());
}

#[tokio::test]
async fn debounce_requires_a_stable_change_and_dedupes_repeat_scans() {
    let root = temp_dir("debounce");
    let path = root.join("watched.txt");
    std::fs::write(&path, "one").expect("write");
    let launcher = Arc::new(RecordingLauncher::default());
    let manager = manager_with(
        &root,
        launcher.clone(),
        Arc::new(ToggleGate::new(true)),
        Arc::new(ToggleProbe::default()),
    )
    .await;
    manager
        .create_rule(request(
            "Debounced file",
            vec![path.to_string_lossy().to_string()],
            MonitorKind::FileChanged,
            100,
            0,
            0,
            12,
            true,
        ))
        .expect("create");

    assert!(manager.tick().await.expect("tick").is_empty());
    sleep(Duration::from_millis(160)).await;
    let triggers = manager.tick().await.expect("tick");
    assert_eq!(triggers.len(), 1);
    assert_eq!(triggers[0].status, TriggerStatus::Triggered);
    assert!(manager.tick().await.expect("tick").is_empty());

    let requests = launcher.requests.lock().expect("requests");
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].objective,
        "Review the explicit monitored changes locally"
    );
    assert_eq!(requests[0].model.as_deref(), Some("local-model"));
    assert!(!requests[0].auto_start);
}

#[tokio::test]
async fn cooldown_suppresses_then_allows_a_change_after_it_expires() {
    let root = temp_dir("cooldown");
    let path = root.join("watched.txt");
    std::fs::write(&path, "one").expect("write");
    let launcher = Arc::new(RecordingLauncher::default());
    let manager = manager_with(
        &root,
        launcher.clone(),
        Arc::new(ToggleGate::new(true)),
        Arc::new(ToggleProbe::default()),
    )
    .await;
    let rule = manager
        .create_rule(request(
            "Cooldown file",
            vec![path.to_string_lossy().to_string()],
            MonitorKind::FileChanged,
            0,
            60_000,
            0,
            12,
            true,
        ))
        .expect("create");

    assert_eq!(manager.tick().await.expect("tick").len(), 1);
    std::fs::write(&path, "two").expect("write");
    let suppressed = manager.tick().await.expect("tick");
    assert_eq!(suppressed.len(), 1);
    assert_eq!(suppressed[0].status, TriggerStatus::Suppressed);
    assert_eq!(suppressed[0].reason.as_deref(), Some("cooldown active"));
    assert!(manager.tick().await.expect("tick").is_empty());
    assert_eq!(launcher.requests.lock().expect("requests").len(), 1);

    manager
        .update_rule(
            &rule.id,
            UpdateRuleRequest {
                cooldown_ms: Some(0),
                ..Default::default()
            },
        )
        .expect("update");
    assert_eq!(manager.tick().await.expect("tick").len(), 1);
    assert_eq!(launcher.requests.lock().expect("requests").len(), 2);
}

#[tokio::test]
async fn dedupe_window_blocks_a_previously_seen_signature() {
    let root = temp_dir("dedupe");
    let path = root.join("watched.txt");
    std::fs::write(&path, "A").expect("write");
    let launcher = Arc::new(RecordingLauncher::default());
    let manager = manager_with(
        &root,
        launcher.clone(),
        Arc::new(ToggleGate::new(true)),
        Arc::new(ToggleProbe::default()),
    )
    .await;
    manager
        .create_rule(request(
            "Dedupe file",
            vec![path.to_string_lossy().to_string()],
            MonitorKind::FileChanged,
            0,
            0,
            600_000,
            12,
            true,
        ))
        .expect("create");

    assert_eq!(manager.tick().await.expect("tick").len(), 1);
    std::fs::write(&path, "B").expect("write");
    assert_eq!(manager.tick().await.expect("tick").len(), 1);
    std::fs::write(&path, "A").expect("write");
    let duplicate = manager.tick().await.expect("tick");
    assert_eq!(duplicate.len(), 1);
    assert_eq!(duplicate[0].status, TriggerStatus::Suppressed);
    assert!(duplicate[0]
        .reason
        .as_deref()
        .unwrap_or_default()
        .contains("dedupe"));
    assert_eq!(launcher.requests.lock().expect("requests").len(), 2);
}

#[tokio::test]
async fn hourly_limit_and_loop_prevention_suppress_without_launching() {
    let root = temp_dir("limits");
    let path = root.join("watched.txt");
    std::fs::write(&path, "one").expect("write");
    let launcher = Arc::new(RecordingLauncher::default());
    let probe = Arc::new(ToggleProbe::default());
    probe.set(true);
    let manager = manager_with(
        &root,
        launcher.clone(),
        Arc::new(ToggleGate::new(true)),
        probe.clone(),
    )
    .await;
    let rule = manager
        .create_rule(request(
            "Guarded file",
            vec![path.to_string_lossy().to_string()],
            MonitorKind::FileChanged,
            0,
            0,
            0,
            12,
            true,
        ))
        .expect("create");

    let loop_blocked = manager.tick().await.expect("tick");
    assert_eq!(loop_blocked.len(), 1);
    assert_eq!(loop_blocked[0].status, TriggerStatus::Suppressed);
    assert!(launcher.requests.lock().expect("requests").is_empty());

    probe.set(false);
    assert_eq!(manager.tick().await.expect("tick").len(), 1);
    assert_eq!(launcher.requests.lock().expect("requests").len(), 1);

    manager
        .update_rule(
            &rule.id,
            UpdateRuleRequest {
                max_triggers_per_hour: Some(1),
                ..Default::default()
            },
        )
        .expect("update");
    std::fs::write(&path, "two").expect("write");
    let limited = manager.tick().await.expect("tick");
    assert_eq!(limited.len(), 1);
    assert_eq!(limited[0].status, TriggerStatus::Suppressed);
    assert_eq!(
        limited[0].reason.as_deref(),
        Some("hourly trigger limit reached")
    );
    assert_eq!(launcher.requests.lock().expect("requests").len(), 1);
}

#[tokio::test]
async fn gate_closure_blocks_even_explicit_monitors() {
    let root = temp_dir("gate");
    let path = root.join("watched.txt");
    std::fs::write(&path, "one").expect("write");
    let launcher = Arc::new(RecordingLauncher::default());
    let gate = Arc::new(ToggleGate::new(false));
    let manager = manager_with(
        &root,
        launcher.clone(),
        gate.clone(),
        Arc::new(ToggleProbe::default()),
    )
    .await;
    manager
        .create_rule(request(
            "Gated file",
            vec![path.to_string_lossy().to_string()],
            MonitorKind::FileChanged,
            0,
            0,
            0,
            12,
            true,
        ))
        .expect("create");

    assert!(!manager.status().expect("status").gate_open);
    assert!(manager.tick().await.expect("tick").is_empty());
    assert!(launcher.requests.lock().expect("requests").is_empty());

    gate.set(true);
    assert_eq!(manager.tick().await.expect("tick").len(), 1);
    assert_eq!(launcher.requests.lock().expect("requests").len(), 1);
}

#[tokio::test]
async fn git_monitor_uses_explicit_repository_only() {
    let root = temp_dir("git");
    let repo = root.join("repo");
    let git = repo.join(".git");
    std::fs::create_dir_all(git.join("refs/heads")).expect("git dirs");
    std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").expect("head");
    std::fs::write(git.join("refs/heads/main"), "commit-a\n").expect("ref");
    let launcher = Arc::new(RecordingLauncher::default());
    let manager = manager_with(
        &root,
        launcher.clone(),
        Arc::new(ToggleGate::new(true)),
        Arc::new(ToggleProbe::default()),
    )
    .await;
    manager
        .create_rule(request(
            "Repository monitor",
            vec![repo.to_string_lossy().to_string()],
            MonitorKind::GitChanged,
            0,
            0,
            0,
            12,
            true,
        ))
        .expect("create");

    assert_eq!(manager.tick().await.expect("tick").len(), 1);
    std::fs::write(git.join("refs/heads/main"), "commit-b\n").expect("ref update");
    assert_eq!(manager.tick().await.expect("tick").len(), 1);
    assert_eq!(launcher.requests.lock().expect("requests").len(), 2);
}
