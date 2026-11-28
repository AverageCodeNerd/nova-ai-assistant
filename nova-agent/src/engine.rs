//! Shared NOVA engine.
//!
//! This module owns all product managers, lifecycle state, recovery, and the
//! in-process API router. Runtime adapters (HTTP server, Tauri desktop shell,
//! dashboard) must not duplicate logic that lives here.

use crate::{
    api::{self, AppState},
    auth, config::AgentConfig, events, service::{InstanceGuard, ServiceManager}, state::{AgentRuntime, AgentState}, task_runtime,
};
use axum::Router;
use nova_automation::{AutomationComponent, AutomationManager};
use nova_events::{EventConfig, EventManager};
use nova_improvement::ImprovementManager;
use nova_intelligence::IntelligenceManager;
use nova_notifications::NotificationManager;
use nova_privacy::{PrivacyManager, LOCAL_MEMORY};
use nova_scheduler::{SchedulerConfig, SchedulerManager};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::signal;
use tokio::sync::{mpsc, Mutex};
use tracing::info;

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
    _instance_guard: InstanceGuard,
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
        self.state.scheduler.shutdown();
        self.state.monitors.shutdown();
        self.notification_bridge.abort();
        self.improvement_metrics_bridge.abort();
        self.intelligence_bridge.abort();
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
}

/// Load config using the shared `--config` override.
pub fn load_config() -> Result<AgentConfig, String> {
    apply_config_override();
    let mut config = AgentConfig::load();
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
pub async fn start(config: AgentConfig) -> Result<Arc<EngineHandle>, String> {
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

    let automation_dir = config.automation_dir()?;
    std::fs::create_dir_all(&automation_dir)
        .map_err(|e| format!("automation directory init failed: {e}"))?;
    let automation = Arc::new(
        AutomationManager::new(
            &automation_dir.join("automation.sqlite3"),
            config.automation.clone(),
            Arc::new(task_runtime::AgentAutomationEventSink { events: tx.clone() }),
        )
        .map_err(|e| format!("automation manager init failed: {e}"))?,
    );

    let privacy_dir = config.privacy_dir()?;
    std::fs::create_dir_all(&privacy_dir)
        .map_err(|e| format!("privacy directory init failed: {e}"))?;
    let privacy = Arc::new(
        PrivacyManager::new(&privacy_dir.join("privacy.sqlite3"))
            .map_err(|e| format!("privacy manager init failed: {e}"))?,
    );
    let memory_auto_memory_baseline = config.memory.auto_memory;
    let memory_consent = privacy
        .can(LOCAL_MEMORY)
        .map_err(|e| format!("local memory consent check failed: {e}"))?;

    let model_manager = Arc::new(crate::models::ModelManager::new(None));
    let memory_dir = config.memory_dir()?;
    let memory_directory = memory_dir
        .to_str()
        .ok_or_else(|| format!("memory directory is not valid UTF-8: {}", memory_dir.display()))?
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

    let task_dir = config.tasks_dir()?;
    std::fs::create_dir_all(&task_dir).map_err(|e| format!("task directory init failed: {e}"))?;
    let task_config = nova_tasks::TaskManagerConfig {
        db_path: task_dir.join("tasks.sqlite3"),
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

    if automation.can_run(AutomationComponent::BackgroundOperation) {
        task_manager
            .start_recovered_tasks()
            .await
            .map_err(|e| format!("task recovery failed: {e}"))?;
    }

    let intelligence_dir = config.intelligence_dir()?;
    std::fs::create_dir_all(&intelligence_dir)
        .map_err(|e| format!("intelligence directory init failed: {e}"))?;
    let intelligence = Arc::new(
        IntelligenceManager::new(
            &intelligence_dir,
            config.intelligence.clone(),
            model_manager.registry.shared_provider(),
            Arc::new(task_runtime::AgentIntelligenceEventSink {
                events: tx.clone(),
            }),
            Some(Arc::new(task_runtime::AgentDelegationLauncher {
                tasks: task_manager.clone(),
                models: model_manager.clone(),
                default_model: config.tasks.default_model.clone(),
            })),
        )
        .map_err(|e| format!("intelligence manager init failed: {e}"))?,
    );
    intelligence.set_allowed_permissions(task_runtime::intelligence_permissions(&task_manager));
    let intelligence_bridge =
        task_runtime::spawn_intelligence_refresh_bridge(runtime.clone(), intelligence.clone());

    let scheduler_dir = config.scheduler_dir()?;
    std::fs::create_dir_all(&scheduler_dir)
        .map_err(|e| format!("scheduler directory init failed: {e}"))?;
    let scheduler = Arc::new(
        SchedulerManager::new(
            SchedulerConfig {
                db_path: scheduler_dir.join("scheduler.sqlite3"),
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
    scheduler.start();

    let events_dir = config.events_dir()?;
    std::fs::create_dir_all(&events_dir)
        .map_err(|e| format!("event monitor directory init failed: {e}"))?;
    let monitor_registry = task_runtime::MonitorTaskRegistry::default();
    let event_manager = Arc::new(
        EventManager::new(
            EventConfig {
                db_path: events_dir.join("events.sqlite3"),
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
    event_manager.start();

    let notification_dir = config.notifications_dir()?;
    std::fs::create_dir_all(&notification_dir)
        .map_err(|e| format!("notification directory init failed: {e}"))?;
    let notifications = Arc::new(
        NotificationManager::new(
            &notification_dir.join("notifications.sqlite3"),
            config.notifications.retention,
        )
        .map_err(|e| format!("notification center init failed: {e}"))?,
    );
    let notification_bridge = task_runtime::spawn_notification_bridge(
        tx.subscribe(),
        automation.clone(),
        notifications.clone(),
    );

    let improvement_dir = config.improvement_dir()?;
    std::fs::create_dir_all(&improvement_dir)
        .map_err(|e| format!("improvement directory init failed: {e}"))?;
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
        service,
    ));
    let router = api::router(app_state.as_ref().clone());

    let _ = tx.send(events::AgentEvent::new("agent.started", "NOVA engine started"));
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
        _instance_guard: instance_guard,
    }))
}
