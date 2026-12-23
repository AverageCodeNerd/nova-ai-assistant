//! Shared NOVA engine.
//!
//! This module owns all product managers, lifecycle state, recovery, and the
//! in-process API router. Runtime adapters (HTTP server, Tauri desktop shell,
//! dashboard) must not duplicate logic that lives here.

use crate::{
    api::{self, AppState},
    auth,
    config::AgentConfig,
    events,
    restart::RestartController,
    service::{InstanceGuard, ServiceManager},
    state::{AgentRuntime, AgentState},
    task_runtime,
};
use axum::Router;
use nova_automation::{AutomationComponent, AutomationManager};
use nova_events::{EventConfig, EventManager};
use nova_improvement::ImprovementManager;
use nova_intelligence::IntelligenceManager;
use nova_notifications::NotificationManager;
use nova_platform::fs::{
    ensure_private_dir, prepare_private_database, require_private_file, secure_sqlite_sidecars,
};
use nova_privacy::{PrivacyManager, LOCAL_MEMORY};
use nova_scheduler::{SchedulerConfig, SchedulerManager};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::signal;
use tokio::sync::{mpsc, Mutex};
use tokio::task::JoinHandle;
use tracing::{info, warn};

/// Maximum time shutdown waits for an aborted background bridge before
/// reporting that it did not stop cleanly.
const BRIDGE_STOP_TIMEOUT: Duration = Duration::from_secs(2);

/// Injected failure used by in-crate startup-cleanup regression tests.
/// Production startup never supplies a failure point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartupFailurePoint {
    AfterRecoveredTasks,
}

fn secure_data_dir(dir: &PathBuf, label: &str) -> Result<(), String> {
    ensure_private_dir(dir).map_err(|e| format!("{label} directory init failed: {e}"))
}

fn secure_database(path: &PathBuf, label: &str) -> Result<(), String> {
    prepare_private_database(path).map_err(|e| format!("{label} database init failed: {e}"))
}

fn verify_sqlite_sidecars(path: &PathBuf, label: &str) -> Result<(), String> {
    secure_sqlite_sidecars(path).map_err(|e| format!("{label} SQLite sidecar check failed: {e}"))
}

async fn wait_for_bridge(label: &'static str, handle: &JoinHandle<()>) {
    let wait = async {
        while !handle.is_finished() {
            tokio::task::yield_now().await;
        }
    };
    if tokio::time::timeout(BRIDGE_STOP_TIMEOUT, wait)
        .await
        .is_err()
    {
        warn!(
            "{label} bridge did not stop within {}s",
            BRIDGE_STOP_TIMEOUT.as_secs()
        );
    }
}

/// Cleanup for a startup that failed after background work was activated.
/// Instance locks must remain held by the caller until this future completes.
async fn rollback_failed_startup(
    task_manager: &nova_tasks::TaskManager,
    automation: &AutomationManager,
    scheduler: &SchedulerManager,
    monitors: &EventManager,
    runtime: &AgentRuntime,
    events: &events::EventSender,
    bridges: Vec<(&'static str, JoinHandle<()>)>,
    recovered_task_ids: &[String],
) {
    scheduler.shutdown();
    monitors.shutdown();
    for (_, handle) in &bridges {
        handle.abort();
    }
    for (label, handle) in &bridges {
        wait_for_bridge(label, handle).await;
    }
    let _ = automation.shutdown();
    // Await every aborted task before reporting that partial startup was
    // cleaned up. Dropping an Arc is not a lifecycle guarantee.
    task_manager.shutdown().await;
    // Recovery may have been aborted before a task claimed itself. Pause the
    // selected ids explicitly so a failed startup never leaves queued work
    // eligible for a different engine to pick up.
    for id in recovered_task_ids {
        let _ = task_manager.pause_task(id).await;
    }
    runtime.set_state(AgentState::Stopping);
    let _ = events.send(events::AgentEvent::new(
        "agent.stopping",
        "NOVA engine startup rolled back",
    ));
}

/// A started engine. Dropping it releases the data-root instance lock.
pub struct EngineHandle {
    config: AgentConfig,
    state: Arc<AppState>,
    router: Router,
    events: events::EventSender,
    runtime: Arc<AgentRuntime>,
    shutdown_tx: mpsc::Sender<()>,
    shutdown_rx: Mutex<Option<mpsc::Receiver<()>>>,
    stopped: AtomicBool,
    notification_bridge: tokio::task::JoinHandle<()>,
    improvement_metrics_bridge: tokio::task::JoinHandle<()>,
    intelligence_bridge: tokio::task::JoinHandle<()>,
    instance_guard: Mutex<Option<InstanceGuard>>,
}

impl EngineHandle {
    pub fn config(&self) -> &AgentConfig {
        &self.config
    }

    pub fn state(&self) -> &Arc<AppState> {
        &self.state
    }

    /// Router for in-process dispatch. HTTP adapters may add transport layers,
    /// but must not add product behavior here.
    pub fn router(&self) -> Router {
        self.router.clone()
    }

    pub fn events(&self) -> &events::EventSender {
        &self.events
    }

    pub fn runtime(&self) -> &Arc<AgentRuntime> {
        &self.runtime
    }

    pub fn shutdown_sender(&self) -> mpsc::Sender<()> {
        self.shutdown_tx.clone()
    }

    /// Wait for the first OS/internal shutdown signal, then run full cleanup.
    pub async fn graceful_shutdown(self: Arc<Self>) {
        let mut receiver_guard = self.shutdown_rx.lock().await;
        let receiver = receiver_guard.take();
        drop(receiver_guard);

        let ctrl_c = async {
            if let Err(error) = signal::ctrl_c().await {
                tracing::warn!("failed to install Ctrl+C handler: {error}");
            }
        };
        #[cfg(unix)]
        let terminate = async {
            match signal::unix::signal(signal::unix::SignalKind::terminate()) {
                Ok(mut signal) => {
                    signal.recv().await;
                }
                Err(error) => tracing::warn!("failed to install SIGTERM handler: {error}"),
            }
        };
        #[cfg(not(unix))]
        let terminate = std::future::pending::<()>();

        // tokio::signal::ctrl_c() only listens for Ctrl+C on Windows. Headless
        // operators also use Ctrl+Break to stop a console server, so handle it
        // explicitly instead of letting the default handler terminate us.
        #[cfg(windows)]
        let ctrl_break = async {
            match signal::windows::ctrl_break() {
                Ok(mut signal) => {
                    signal.recv().await;
                }
                Err(error) => tracing::warn!("failed to install Ctrl+Break handler: {error}"),
            }
        };
        #[cfg(not(windows))]
        let ctrl_break = std::future::pending::<()>();

        tokio::select! {
            _ = ctrl_c => {},
            _ = ctrl_break => {},
            _ = terminate => {},
            _ = async {
                if let Some(mut receiver) = receiver {
                    let _ = receiver.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {},
        }

        self.shutdown_now().await;
    }

    /// Idempotent engine cleanup. Safe to call from a desktop window close or
    /// from an HTTP graceful-shutdown handler.
    pub async fn shutdown_now(&self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        // Defined stop order: input producers first, then background bridges,
        // then automation/tasks that may consume their events. Instance locks
        // are handed off explicitly by finalization, not by an Arc drop race.
        self.state.scheduler.shutdown();
        self.state.monitors.shutdown();
        self.notification_bridge.abort();
        self.improvement_metrics_bridge.abort();
        self.intelligence_bridge.abort();
        wait_for_bridge("notification", &self.notification_bridge).await;
        wait_for_bridge("improvement metrics", &self.improvement_metrics_bridge).await;
        wait_for_bridge("intelligence refresh", &self.intelligence_bridge).await;
        let _ = self.state.automation.shutdown();
        self.state.tasks.shutdown().await;
        // Task shutdown refreshes runtime state from active work; set the final
        // lifecycle state afterwards so Stopping is authoritative.
        self.runtime.set_state(AgentState::Stopping);
        let _ = self.events.send(events::AgentEvent::new(
            "agent.stopping",
            "NOVA engine stopping",
        ));
        info!("NOVA engine stopped");
    }

    /// Release data-directory locks after shutdown. Runtime-owned restarts call
    /// this explicitly because other `Arc<EngineHandle>` clones (for example the
    /// desktop-managed handle or a TLS shutdown watcher) may still exist when a
    /// new process is spawned.
    pub async fn release_instance_locks(&self) {
        if let Some(guard) = self.instance_guard.lock().await.take() {
            drop(guard);
        }
    }
}

/// Load config using the shared `--config` override.
pub fn load_config() -> Result<AgentConfig, String> {
    apply_config_override();
    let mut config = AgentConfig::load_strict()?;
    config
        .apply_improvement_overrides()
        .map_err(|e| format!("improvement override failed: {e}"))?;
    Ok(config)
}

fn apply_config_override() {
    let args: Vec<String> = std::env::args().collect();
    for (index, arg) in args.iter().enumerate() {
        if arg == "--config" {
            if let Some(path) = args.get(index + 1) {
                std::env::set_var("NOVA_AGENT_CONFIG", path);
                return;
            }
        }
        if let Some(path) = arg.strip_prefix("--config=") {
            std::env::set_var("NOVA_AGENT_CONFIG", path);
            return;
        }
    }
}

/// Start the shared engine without binding any network interface.
///
/// Startup order is deliberate: acquire all data-directory locks first, then
/// resolve startup identity and token/config, initialize runtime state and the
/// event channel, construct product managers, spawn background bridges, and
/// finally expose the router. A failure at any step releases the locks when
/// the partially constructed values are dropped.
pub async fn start(config: AgentConfig) -> Result<Arc<EngineHandle>, String> {
    start_with_failure_point(config, None).await
}

/// Internal startup entry point used by in-crate lifecycle regression tests.
async fn start_with_failure_point(
    config: AgentConfig,
    failure_point: Option<StartupFailurePoint>,
) -> Result<Arc<EngineHandle>, String> {
    // Acquire before token persistence, task recovery, or any listener bind so
    // a second runtime cannot mutate shared state before discovering conflict.
    let instance_guard = InstanceGuard::acquire(&config)?;
    let service = Arc::new(ServiceManager::new(&config)?);

    let token_path = config.token_path()?;
    let token = auth::ensure_token(&config)?;
    info!("agent token persisted to {}", token_path.display());
    // In-process IPC secret. It is injected by the Tauri adapter only and never
    // leaves the application process or appears in a URL.
    let internal_secret = uuid::Uuid::new_v4().to_string();

    let runtime = Arc::new(AgentRuntime::new());
    runtime.set_state(AgentState::Starting);

    let (tx, _rx) = events::create_channel(256);
    let (shutdown_tx, shutdown_rx) = mpsc::channel::<()>(1);
    let restart = RestartController::default();

    let automation_dir = config.automation_dir()?;
    secure_data_dir(&automation_dir, "automation")?;
    let automation_db = automation_dir.join("automation.sqlite3");
    secure_database(&automation_db, "automation")?;
    let automation = Arc::new(
        AutomationManager::new(
            &automation_db,
            config.automation.clone(),
            Arc::new(task_runtime::AgentAutomationEventSink { events: tx.clone() }),
        )
        .map_err(|e| format!("automation manager init failed: {e}"))?,
    );
    verify_sqlite_sidecars(&automation_db, "automation")?;

    let privacy_dir = config.privacy_dir()?;
    secure_data_dir(&privacy_dir, "privacy")?;
    let privacy_db = privacy_dir.join("privacy.sqlite3");
    secure_database(&privacy_db, "privacy")?;
    let privacy = Arc::new(
        PrivacyManager::new(&privacy_db)
            .map_err(|e| format!("privacy manager init failed: {e}"))?,
    );
    verify_sqlite_sidecars(&privacy_db, "privacy")?;

    let memory_auto_memory_baseline = config.memory.auto_memory;
    let memory_consent = privacy
        .can(LOCAL_MEMORY)
        .map_err(|e| format!("local memory consent check failed: {e}"))?;

    let providers_dir = config.providers_dir()?;
    secure_data_dir(&providers_dir, "providers")?;
    let provider_store = Arc::new(
        crate::providers::ProviderStore::open(&providers_dir)
            .map_err(|e| format!("cloud provider settings could not be loaded: {e}"))?,
    );
    let model_manager =
        Arc::new(crate::models::ModelManager::new(None).with_provider_store(provider_store));
    let memory_dir = config.memory_dir()?;
    secure_data_dir(&memory_dir, "memory")?;
    let memory_settings_file = memory_dir.join("memory.toml");
    if memory_settings_file.exists() {
        require_private_file(&memory_settings_file)
            .map_err(|e| format!("memory settings init failed: {e}"))?;
    }
    let memory_db = memory_dir.join("database").join("memories.db");
    secure_database(&memory_db, "memory")?;
    let memory_directory = memory_dir
        .to_str()
        .ok_or_else(|| {
            format!(
                "memory directory is not valid UTF-8: {}",
                memory_dir.display()
            )
        })?
        .to_string();
    let memory_settings = nova_memory::MemorySettings {
        directory: memory_directory,
        embedding_model: config
            .memory
            .embedding_model
            .clone()
            .unwrap_or_else(|| "nomic-embed-text".to_string()),
        auto_memory: memory_auto_memory_baseline && memory_consent,
        short_term_hours: config.memory.short_term_hours,
        backup_retention: config.memory.backup_retention,
    };
    let memory_manager = Arc::new(
        nova_memory::MemoryManager::new(memory_settings)
            .await
            .map_err(|e| format!("memory init failed: {e}"))?,
    );
    verify_sqlite_sidecars(&memory_db, "memory")?;

    let task_dir = config.tasks_dir()?;
    secure_data_dir(&task_dir, "task")?;
    let task_db = task_dir.join("tasks.sqlite3");
    secure_database(&task_db, "task")?;
    let task_config = nova_tasks::TaskManagerConfig {
        db_path: task_db.clone(),
        owner_id: uuid::Uuid::new_v4().to_string(),
        command_timeout_ms: config.tasks.command_timeout_ms,
        max_plan_revisions: config.tasks.max_plan_revisions,
        trusted_directories: config
            .tasks
            .trusted_directories
            .iter()
            .map(PathBuf::from)
            .collect(),
        default_model: config.tasks.default_model.clone(),
    };
    let task_manager = Arc::new(
        nova_tasks::TaskManager::new(
            task_config,
            model_manager.registry.shared_provider(),
            Arc::new(task_runtime::AgentTaskEventSink { events: tx.clone() }),
            Arc::new(task_runtime::AgentRuntimeStateSink {
                runtime: runtime.clone(),
            }),
        )
        .await
        .map_err(|e| format!("task manager init failed: {e}"))?,
    );
    verify_sqlite_sidecars(&task_db, "task")?;

    let intelligence_dir = config.intelligence_dir()?;
    secure_data_dir(&intelligence_dir, "intelligence")?;
    let intelligence_db = intelligence_dir.join("intelligence.sqlite3");
    secure_database(&intelligence_db, "intelligence")?;
    let intelligence = Arc::new(
        IntelligenceManager::new(
            &intelligence_dir,
            config.intelligence.clone(),
            model_manager.registry.shared_provider(),
            Arc::new(task_runtime::AgentIntelligenceEventSink { events: tx.clone() }),
            Some(Arc::new(task_runtime::AgentDelegationLauncher {
                tasks: task_manager.clone(),
                models: model_manager.clone(),
                default_model: config.tasks.default_model.clone(),
            })),
        )
        .map_err(|e| format!("intelligence manager init failed: {e}"))?,
    );
    verify_sqlite_sidecars(&intelligence_db, "intelligence")?;
    intelligence.set_allowed_permissions(task_runtime::intelligence_permissions(&task_manager));

    let scheduler_dir = config.scheduler_dir()?;
    secure_data_dir(&scheduler_dir, "scheduler")?;
    let scheduler_db = scheduler_dir.join("scheduler.sqlite3");
    secure_database(&scheduler_db, "scheduler")?;
    let scheduler = Arc::new(
        SchedulerManager::new(
            SchedulerConfig {
                db_path: scheduler_db.clone(),
                owner_id: uuid::Uuid::new_v4().to_string(),
                tick_seconds: config.scheduler.tick_seconds,
                claim_lease_seconds: 120,
                default_model: config.tasks.default_model.clone(),
            },
            Arc::new(task_runtime::AgentTaskLauncher {
                tasks: task_manager.clone(),
                models: model_manager.clone(),
                default_model: config.tasks.default_model.clone(),
            }),
            Arc::new(task_runtime::AgentScheduleGate {
                automation: automation.clone(),
            }),
            Arc::new(task_runtime::AgentSchedulerEventSink { events: tx.clone() }),
        )
        .map_err(|e| format!("scheduler init failed: {e}"))?,
    );
    verify_sqlite_sidecars(&scheduler_db, "scheduler")?;

    let events_dir = config.events_dir()?;
    secure_data_dir(&events_dir, "event monitor")?;
    let events_db = events_dir.join("events.sqlite3");
    secure_database(&events_db, "event monitor")?;
    let monitor_registry = task_runtime::MonitorTaskRegistry::default();
    let event_manager = Arc::new(
        EventManager::new(
            EventConfig {
                db_path: events_db.clone(),
                owner_id: uuid::Uuid::new_v4().to_string(),
                scan_interval_seconds: config.events.scan_interval_seconds,
            },
            Arc::new(task_runtime::AgentMonitorTaskLauncher {
                tasks: task_manager.clone(),
                models: model_manager.clone(),
                default_model: config.tasks.default_model.clone(),
                registry: monitor_registry.clone(),
            }),
            Arc::new(task_runtime::AgentTaskActivityProbe {
                tasks: task_manager.clone(),
                registry: monitor_registry,
            }),
            Arc::new(task_runtime::AgentMonitorGate {
                automation: automation.clone(),
            }),
            Arc::new(task_runtime::AgentMonitorEventSink { events: tx.clone() }),
        )
        .map_err(|e| format!("event monitor init failed: {e}"))?,
    );
    verify_sqlite_sidecars(&events_db, "event monitor")?;

    let notification_dir = config.notifications_dir()?;
    secure_data_dir(&notification_dir, "notification")?;
    let notifications_db = notification_dir.join("notifications.sqlite3");
    secure_database(&notifications_db, "notification")?;
    let notifications = Arc::new(
        NotificationManager::new(&notifications_db, config.notifications.retention)
            .map_err(|e| format!("notification center init failed: {e}"))?,
    );
    verify_sqlite_sidecars(&notifications_db, "notification")?;

    let conversations_dir = config.conversations_dir()?;
    secure_data_dir(&conversations_dir, "conversation")?;
    let conversations_db = conversations_dir.join("conversations.sqlite3");
    secure_database(&conversations_db, "conversation")?;
    let conversations = Arc::new(
        crate::conversations::ConversationStore::open(&conversations_db)
            .map_err(|e| format!("conversation store init failed: {e}"))?,
    );
    verify_sqlite_sidecars(&conversations_db, "conversation")?;

    let improvement_dir = config.improvement_dir()?;
    secure_data_dir(&improvement_dir, "improvement")?;
    let improvement_db = improvement_dir.join("improvement.sqlite3");
    secure_database(&improvement_db, "improvement")?;
    let mut improvement_values = HashMap::new();
    improvement_values.insert(
        "tasks.command_timeout_ms".to_string(),
        config.tasks.command_timeout_ms as i64,
    );
    improvement_values.insert(
        "tasks.max_plan_revisions".to_string(),
        config.tasks.max_plan_revisions as i64,
    );
    improvement_values.insert(
        "scheduler.tick_seconds".to_string(),
        config.scheduler.tick_seconds as i64,
    );
    improvement_values.insert(
        "events.scan_interval_seconds".to_string(),
        config.events.scan_interval_seconds as i64,
    );
    improvement_values.insert(
        "notifications.retention".to_string(),
        config.notifications.retention as i64,
    );
    let improvement = Arc::new(
        ImprovementManager::new(&improvement_dir, improvement_values)
            .map_err(|e| format!("improvement manager init failed: {e}"))?,
    );
    verify_sqlite_sidecars(&improvement_db, "improvement")?;

    // Start background work only after every fallible initialization step has
    // succeeded. If activation fails, cleanup is awaited while the instance
    // guard is still held so no work can outlive partial startup.
    let mut recovered_task_ids = Vec::new();
    if automation.can_run(AutomationComponent::BackgroundOperation) {
        match task_manager.start_recovered_tasks().await {
            Ok(ids) => recovered_task_ids = ids,
            Err(error) => {
                rollback_failed_startup(
                    task_manager.as_ref(),
                    &automation,
                    &scheduler,
                    &event_manager,
                    &runtime,
                    &tx,
                    Vec::new(),
                    &recovered_task_ids,
                )
                .await;
                drop(instance_guard);
                return Err(format!("task recovery failed: {error}"));
            }
        }
    }

    if failure_point == Some(StartupFailurePoint::AfterRecoveredTasks) {
        rollback_failed_startup(
            task_manager.as_ref(),
            &automation,
            &scheduler,
            &event_manager,
            &runtime,
            &tx,
            Vec::new(),
            &recovered_task_ids,
        )
        .await;
        drop(instance_guard);
        return Err("injected startup failure after task recovery".to_string());
    }

    let intelligence_bridge =
        task_runtime::spawn_intelligence_refresh_bridge(runtime.clone(), intelligence.clone());
    scheduler.start();
    event_manager.start();
    let notification_bridge = task_runtime::spawn_notification_bridge(
        tx.subscribe(),
        automation.clone(),
        notifications.clone(),
    );
    let improvement_metrics_bridge = task_runtime::spawn_improvement_metrics_bridge(
        tx.subscribe(),
        automation.clone(),
        privacy.clone(),
        improvement.clone(),
    );

    let app_state = Arc::new(AppState::new(
        runtime.clone(),
        tx.clone(),
        token,
        internal_secret,
        model_manager,
        memory_manager,
        task_manager.clone(),
        automation.clone(),
        scheduler.clone(),
        event_manager.clone(),
        notifications.clone(),
        improvement.clone(),
        privacy.clone(),
        intelligence.clone(),
        memory_auto_memory_baseline,
        shutdown_tx.clone(),
        restart,
        service,
        conversations,
    )
    .with_startup_info(api::startup::StartupInfo {
        data_dirs: vec![
            ("memory".to_string(), config.memory_dir()?),
            ("tasks".to_string(), config.tasks_dir()?),
            ("automation".to_string(), config.automation_dir()?),
            ("privacy".to_string(), config.privacy_dir()?),
            ("intelligence".to_string(), config.intelligence_dir()?),
            ("scheduler".to_string(), config.scheduler_dir()?),
            ("events".to_string(), config.events_dir()?),
            ("notifications".to_string(), config.notifications_dir()?),
            ("conversations".to_string(), config.conversations_dir()?),
            ("improvement".to_string(), config.improvement_dir()?),
            ("providers".to_string(), config.providers_dir()?),
        ],
        default_model: config.tasks.default_model.clone(),
    }));
    let router = api::router(app_state.as_ref().clone());

    let _ = tx.send(events::AgentEvent::new(
        "agent.started",
        "NOVA engine started",
    ));
    runtime.set_state(AgentState::Idle);

    Ok(Arc::new(EngineHandle {
        config,
        state: app_state,
        router,
        events: tx,
        runtime,
        shutdown_tx,
        shutdown_rx: Mutex::new(Some(shutdown_rx)),
        stopped: AtomicBool::new(false),
        notification_bridge,
        improvement_metrics_bridge,
        intelligence_bridge,
        instance_guard: Mutex::new(Some(instance_guard)),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_automation::OperatingMode;
    use nova_platform::fs::ensure_private_file;
    use nova_tasks::store::TaskStore;
    use nova_tasks::types::{now_seconds, TaskStatus};
    use nova_tasks::Task;

    fn temp_config() -> (PathBuf, AgentConfig) {
        let root = std::env::temp_dir().join(format!("nova-engine-{}", uuid::Uuid::new_v4()));
        ensure_private_dir(&root).unwrap();
        let mut config = AgentConfig::default();
        config.auth.token_path = Some(root.join("agent.token").to_string_lossy().to_string());
        config.memory.directory = Some(root.join("memory").to_string_lossy().to_string());
        config.tasks.directory = Some(root.join("tasks").to_string_lossy().to_string());
        config.automation.directory = Some(root.join("automation").to_string_lossy().to_string());
        config.scheduler.directory = Some(root.join("scheduler").to_string_lossy().to_string());
        config.events.directory = Some(root.join("events").to_string_lossy().to_string());
        config.notifications.directory =
            Some(root.join("notifications").to_string_lossy().to_string());
        config.improvement.directory = Some(root.join("improvement").to_string_lossy().to_string());
        config.privacy.directory = Some(root.join("privacy").to_string_lossy().to_string());
        config.intelligence.directory =
            Some(root.join("intelligence").to_string_lossy().to_string());
        (root, config)
    }

    #[tokio::test]
    async fn failed_startup_after_recovered_tasks_stops_recovered_work() {
        let (root, mut config) = temp_config();
        config.automation.mode = OperatingMode::Background;
        config.automation.capabilities.background_operation = true;

        let task_db = root.join("tasks").join("tasks.sqlite3");
        ensure_private_file(&task_db).expect("private task database");
        let now = now_seconds();
        let store = TaskStore::open(&task_db).expect("seed task store");
        store
            .insert_task(&Task {
                id: "recovered".to_string(),
                objective: "Recovered work".to_string(),
                plan: None,
                status: TaskStatus::Queued,
                created_at: now,
                updated_at: now,
                started_at: None,
                completed_at: None,
                steps: Vec::new(),
                results: Vec::new(),
                errors: Vec::new(),
                cancel_requested: false,
                project_id: None,
                current_step_id: None,
                approval: None,
                model: "test".to_string(),
                revision_count: 0,
                execution_owner: None,
                execution_claimed_at: None,
            })
            .expect("seed queued task");
        drop(store);

        let error = match start_with_failure_point(
            config.clone(),
            Some(StartupFailurePoint::AfterRecoveredTasks),
        )
        .await
        {
            Ok(_) => panic!("injected startup failure must fail"),
            Err(error) => error,
        };
        assert!(error.contains("injected startup failure"), "{error}");

        let store = TaskStore::open(&task_db).expect("reopen task store");
        let task = store
            .get_task("recovered")
            .expect("read recovered task")
            .expect("recovered task must exist");
        assert_eq!(task.status, TaskStatus::Paused);
        assert!(task.execution_owner.is_none());
        assert!(store
            .claim_task("recovered", "next-owner", 300)
            .expect("claim must be released before startup returns"));
        drop(store);

        assert!(
            InstanceGuard::acquire(&config).is_ok(),
            "locks must be released only after recovered work is stopped"
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
