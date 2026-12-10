use async_trait::async_trait;
use chrono::{Duration, Utc};
use nova_scheduler::{
    AlwaysOpenGate, CreateScheduleRequest, MissedRunPolicy, Recurrence, RunStatus, ScheduleGate,
    ScheduleRun, ScheduledLaunchRequest, SchedulerConfig, SchedulerManager, TaskLauncher,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

fn temp_dir(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("nova-scheduler-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("temp dir");
    path
}

#[derive(Default)]
struct RecordingLauncher {
    requests: Mutex<Vec<ScheduledLaunchRequest>>,
    counter: AtomicUsize,
}

#[async_trait]
impl TaskLauncher for RecordingLauncher {
    async fn launch(&self, request: ScheduledLaunchRequest) -> Result<String, String> {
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
    fn set(&self, open: bool) {
        self.open.store(open, Ordering::SeqCst);
    }
}

impl ScheduleGate for ToggleGate {
    fn is_open(&self) -> bool {
        self.open.load(Ordering::SeqCst)
    }
}

fn config(root: &PathBuf, owner: &str) -> SchedulerConfig {
    SchedulerConfig {
        db_path: root.join("scheduler.sqlite3"),
        owner_id: owner.to_string(),
        tick_seconds: 60,
        claim_lease_seconds: 60,
        default_model: Some("local-model".to_string()),
    }
}

fn create_request(
    recurrence: Recurrence,
    policy: MissedRunPolicy,
    max_missed_runs: u32,
) -> CreateScheduleRequest {
    CreateScheduleRequest {
        name: "Nightly review".to_string(),
        objective: "Review the local project state and summarize changes".to_string(),
        recurrence,
        project_id: Some("project-a".to_string()),
        model: Some("local-model".to_string()),
        timezone: "UTC".to_string(),
        enabled: true,
        missed_run_policy: policy,
        max_missed_runs,
        max_retries: 0,
        retry_delay_seconds: 60,
        auto_start: false,
    }
}

#[tokio::test]
async fn schedules_persist_and_update() {
    let root = temp_dir("persist");
    let launcher = Arc::new(RecordingLauncher::default());
    let manager = Arc::new(
        SchedulerManager::new(
            config(&root, "owner-a"),
            launcher,
            Arc::new(AlwaysOpenGate),
            Arc::new(nova_scheduler::NoopSchedulerEventSink),
        )
        .expect("manager"),
    );

    let schedule = manager
        .create_schedule(create_request(
            Recurrence::Daily {
                hour: 9,
                minute: 30,
                start_at: None,
            },
            MissedRunPolicy::RunOnce,
            3,
        ))
        .expect("create");
    assert!(schedule.next_run_at.is_some());

    let stored = manager.get_schedule(&schedule.id).expect("stored");
    assert_eq!(stored.name, "Nightly review");
    assert_eq!(stored.timezone, "UTC");
    assert_eq!(manager.list_schedules().expect("list").len(), 1);

    let updated = manager
        .update_schedule(
            &schedule.id,
            nova_scheduler::UpdateScheduleRequest {
                name: Some("Morning review".to_string()),
                enabled: Some(false),
                ..Default::default()
            },
        )
        .expect("update");
    assert_eq!(updated.name, "Morning review");
    assert!(!updated.enabled);

    assert!(manager.delete_schedule(&schedule.id).expect("delete"));
    assert!(manager.get_schedule(&schedule.id).is_err());
}

#[tokio::test]
async fn missed_run_policy_run_once_launches_one_run() {
    let root = temp_dir("run-once");
    let launcher = Arc::new(RecordingLauncher::default());
    let manager = Arc::new(
        SchedulerManager::new(
            config(&root, "owner-a"),
            launcher.clone(),
            Arc::new(AlwaysOpenGate),
            Arc::new(nova_scheduler::NoopSchedulerEventSink),
        )
        .expect("manager"),
    );
    let past = Utc::now() - Duration::hours(5);
    let schedule = manager
        .create_schedule(create_request(
            Recurrence::Interval {
                interval_seconds: 3_600,
                start_at: Some(past),
            },
            MissedRunPolicy::RunOnce,
            3,
        ))
        .expect("create");

    let runs = manager.run_due().await.expect("run_due");
    assert_eq!(runs.len(), 1);
    assert_eq!(launcher.requests.lock().expect("requests").len(), 1);
    let stored = manager.get_schedule(&schedule.id).expect("stored");
    assert_eq!(stored.run_count, 1);
    assert!(stored
        .next_run_at
        .map(|at| at > Utc::now())
        .unwrap_or(false));

    let history = manager.list_runs(Some(&schedule.id), 20).expect("history");
    assert_eq!(
        history
            .iter()
            .filter(|r| r.status == RunStatus::Missed)
            .count(),
        2
    );
}

#[tokio::test]
async fn missed_run_policy_skip_never_launches() {
    let root = temp_dir("skip");
    let launcher = Arc::new(RecordingLauncher::default());
    let manager = Arc::new(
        SchedulerManager::new(
            config(&root, "owner-a"),
            launcher.clone(),
            Arc::new(AlwaysOpenGate),
            Arc::new(nova_scheduler::NoopSchedulerEventSink),
        )
        .expect("manager"),
    );
    let past = Utc::now() - Duration::hours(5);
    let schedule = manager
        .create_schedule(create_request(
            Recurrence::Interval {
                interval_seconds: 3_600,
                start_at: Some(past),
            },
            MissedRunPolicy::Skip,
            3,
        ))
        .expect("create");

    let runs = manager.run_due().await.expect("run_due");
    assert!(runs.is_empty());
    assert!(launcher.requests.lock().expect("requests").is_empty());
    let history = manager.list_runs(Some(&schedule.id), 20).expect("history");
    assert_eq!(
        history
            .iter()
            .filter(|r| r.status == RunStatus::Missed)
            .count(),
        3
    );
}

#[tokio::test]
async fn missed_run_policy_run_all_capped_respects_cap() {
    let root = temp_dir("capped");
    let launcher = Arc::new(RecordingLauncher::default());
    let manager = Arc::new(
        SchedulerManager::new(
            config(&root, "owner-a"),
            launcher.clone(),
            Arc::new(AlwaysOpenGate),
            Arc::new(nova_scheduler::NoopSchedulerEventSink),
        )
        .expect("manager"),
    );
    let past = Utc::now() - Duration::hours(5);
    let schedule = manager
        .create_schedule(create_request(
            Recurrence::Interval {
                interval_seconds: 3_600,
                start_at: Some(past),
            },
            MissedRunPolicy::RunAllCapped,
            2,
        ))
        .expect("create");

    let runs = manager.run_due().await.expect("run_due");
    assert_eq!(runs.len(), 2);
    assert_eq!(launcher.requests.lock().expect("requests").len(), 2);
    let stored = manager.get_schedule(&schedule.id).expect("stored");
    assert_eq!(stored.run_count, 2);
}

#[tokio::test]
async fn automation_gate_blocks_scheduling_and_run_now() {
    let root = temp_dir("gate");
    let launcher = Arc::new(RecordingLauncher::default());
    let gate = Arc::new(ToggleGate::default());
    let manager = Arc::new(
        SchedulerManager::new(
            config(&root, "owner-a"),
            launcher.clone(),
            gate.clone(),
            Arc::new(nova_scheduler::NoopSchedulerEventSink),
        )
        .expect("manager"),
    );
    let past = Utc::now() - Duration::minutes(10);
    let schedule = manager
        .create_schedule(create_request(
            Recurrence::Interval {
                interval_seconds: 3_600,
                start_at: Some(past),
            },
            MissedRunPolicy::RunOnce,
            3,
        ))
        .expect("create");
    gate.set(false);

    assert!(!manager.status().expect("status").gate_open);
    assert!(manager.run_due().await.expect("run_due").is_empty());
    assert!(manager.run_now(&schedule.id).await.is_err());
    assert!(launcher.requests.lock().expect("requests").is_empty());

    gate.set(true);
    assert_eq!(manager.run_due().await.expect("run_due").len(), 1);
    assert_eq!(launcher.requests.lock().expect("requests").len(), 1);
}

#[tokio::test]
async fn duplicate_claims_prevent_concurrent_launches() {
    let root = temp_dir("claims");
    let launcher = Arc::new(RecordingLauncher::default());
    let first = Arc::new(
        SchedulerManager::new(
            config(&root, "owner-a"),
            launcher.clone(),
            Arc::new(AlwaysOpenGate),
            Arc::new(nova_scheduler::NoopSchedulerEventSink),
        )
        .expect("first manager"),
    );
    let second = Arc::new(
        SchedulerManager::new(
            config(&root, "owner-b"),
            launcher.clone(),
            Arc::new(AlwaysOpenGate),
            Arc::new(nova_scheduler::NoopSchedulerEventSink),
        )
        .expect("second manager"),
    );
    let past = Utc::now() - Duration::minutes(10);
    let schedule = first
        .create_schedule(create_request(
            Recurrence::Interval {
                interval_seconds: 3_600,
                start_at: Some(past),
            },
            MissedRunPolicy::RunOnce,
            3,
        ))
        .expect("create");

    assert!(first.claim(&schedule, Utc::now()).expect("first claim"));
    assert!(second.run_due().await.expect("second run_due").is_empty());
    assert!(launcher.requests.lock().expect("requests").is_empty());

    first.release_claim(&schedule.id).expect("release");
    assert_eq!(second.run_due().await.expect("second run_due").len(), 1);
    assert_eq!(launcher.requests.lock().expect("requests").len(), 1);
}

#[tokio::test]
async fn interrupted_runs_are_recovered_as_failed() {
    let root = temp_dir("recovery");
    let launcher = Arc::new(RecordingLauncher::default());
    let manager = Arc::new(
        SchedulerManager::new(
            config(&root, "owner-a"),
            launcher,
            Arc::new(AlwaysOpenGate),
            Arc::new(nova_scheduler::NoopSchedulerEventSink),
        )
        .expect("manager"),
    );
    let schedule = manager
        .create_schedule(create_request(
            Recurrence::Interval {
                interval_seconds: 3_600,
                start_at: None,
            },
            MissedRunPolicy::RunOnce,
            3,
        ))
        .expect("create");
    let now = Utc::now();
    let mut run = ScheduleRun {
        id: "interrupted-run".to_string(),
        schedule_id: schedule.id.clone(),
        scheduled_for: now,
        started_at: Some(now),
        completed_at: None,
        status: RunStatus::Running,
        task_id: None,
        error: None,
        attempt: 1,
        claimed_by: Some("owner-a".to_string()),
    };
    manager.store().insert_run(&run).expect("insert run");

    let recovered = manager.recover_interrupted().await.expect("recover");
    assert_eq!(recovered, 1);
    run = manager
        .store()
        .get_run(&run.id)
        .expect("get run")
        .expect("run exists");
    assert_eq!(run.status, RunStatus::Failed);
    assert!(run.error.unwrap_or_default().contains("interrupted"));
    let stored = manager.get_schedule(&schedule.id).expect("schedule");
    assert!(stored.claim_owner.is_none());
}

#[tokio::test]
async fn launch_request_preserves_explicit_task_settings() {
    let root = temp_dir("launch");
    let launcher = Arc::new(RecordingLauncher::default());
    let manager = Arc::new(
        SchedulerManager::new(
            config(&root, "owner-a"),
            launcher.clone(),
            Arc::new(AlwaysOpenGate),
            Arc::new(nova_scheduler::NoopSchedulerEventSink),
        )
        .expect("manager"),
    );
    let past = Utc::now() - Duration::minutes(5);
    manager
        .create_schedule(create_request(
            Recurrence::Interval {
                interval_seconds: 3_600,
                start_at: Some(past),
            },
            MissedRunPolicy::RunOnce,
            3,
        ))
        .expect("create");

    manager.run_due().await.expect("run_due");
    let requests = launcher.requests.lock().expect("requests");
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].objective,
        "Review the local project state and summarize changes"
    );
    assert_eq!(requests[0].model.as_deref(), Some("local-model"));
    assert_eq!(requests[0].project_id.as_deref(), Some("project-a"));
    assert!(!requests[0].auto_start);
}
