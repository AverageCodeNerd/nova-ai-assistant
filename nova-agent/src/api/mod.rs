pub mod automation;
pub mod chat;
pub mod chat_agent;
pub mod conversations;
pub mod events;
pub mod health;
pub mod improvement;
pub mod intelligence;
pub mod memory;
pub mod model_guide;
pub mod models;
pub mod monitors;
pub mod notifications;
pub mod privacy;
pub mod providers;
pub mod scheduler;
pub mod service;
pub mod startup;
pub mod status;
pub mod tasks;

use crate::conversations::ConversationStore;
use crate::models::ModelManager;
use crate::restart::RestartController;
use crate::service::ServiceManager;
use crate::state::AgentRuntime;
use axum::Router;
use nova_automation::AutomationManager;
use nova_events::EventManager;
use nova_improvement::ImprovementManager;
use nova_intelligence::IntelligenceManager;
use nova_memory::MemoryManager;
use nova_notifications::NotificationManager;
use nova_privacy::PrivacyManager;
use nova_scheduler::SchedulerManager;
use nova_tasks::TaskManager;
use std::sync::Arc;
use tokio::sync::mpsc;

/// Shared application state passed to handlers.
#[derive(Clone)]
pub struct AppState {
    pub runtime: Arc<AgentRuntime>,
    pub events: crate::events::EventSender,
    pub token: String,
    /// Secret used only by in-process desktop dispatch. Never exposed to the
    /// frontend or accepted from a network listener.
    pub internal_secret: String,
    pub version: &'static str,
    pub models: Arc<ModelManager>,
    pub memory: Arc<MemoryManager>,
    pub tasks: Arc<TaskManager>,
    pub automation: Arc<AutomationManager>,
    pub scheduler: Arc<SchedulerManager>,
    pub monitors: Arc<EventManager>,
    pub notifications: Arc<NotificationManager>,
    pub improvement: Arc<ImprovementManager>,
    pub privacy: Arc<PrivacyManager>,
    pub intelligence: Arc<IntelligenceManager>,
    pub memory_auto_memory_baseline: bool,
    pub shutdown: mpsc::Sender<()>,
    pub restart: RestartController,
    pub service: Arc<ServiceManager>,
    /// Engine facts used by the desktop startup checklist.
    pub startup: Arc<startup::StartupInfo>,
    /// File-change approvals waiting for the user in chat.
    pub chat_approvals: Arc<chat_agent::ChatApprovals>,
    pub conversations: Arc<ConversationStore>,
    pub model_downloads: Arc<crate::model_guide::Downloads>,
    /// Read once: hardware doesn't change while NOVA runs.
    pub model_hardware: Arc<tokio::sync::OnceCell<crate::model_guide::hardware::Hardware>>,
}

impl AppState {
    pub fn new(
        runtime: Arc<AgentRuntime>,
        events: crate::events::EventSender,
        token: String,
        internal_secret: String,
        models: Arc<ModelManager>,
        memory: Arc<MemoryManager>,
        tasks: Arc<TaskManager>,
        automation: Arc<AutomationManager>,
        scheduler: Arc<SchedulerManager>,
        monitors: Arc<EventManager>,
        notifications: Arc<NotificationManager>,
        improvement: Arc<ImprovementManager>,
        privacy: Arc<PrivacyManager>,
        intelligence: Arc<IntelligenceManager>,
        memory_auto_memory_baseline: bool,
        shutdown: mpsc::Sender<()>,
        restart: RestartController,
        service: Arc<ServiceManager>,
        conversations: Arc<ConversationStore>,
    ) -> Self {
        Self {
            runtime,
            events,
            token,
            internal_secret,
            version: env!("CARGO_PKG_VERSION"),
            models,
            memory,
            tasks,
            automation,
            scheduler,
            monitors,
            notifications,
            improvement,
            privacy,
            intelligence,
            memory_auto_memory_baseline,
            shutdown,
            restart,
            service,
            startup: Arc::new(startup::StartupInfo::default()),
            chat_approvals: Arc::new(chat_agent::ChatApprovals::default()),
            conversations,
            model_downloads: Arc::default(),
            model_hardware: Arc::default(),
        }
    }

    /// Attach the facts the startup checklist reports on.
    pub fn with_startup_info(mut self, info: startup::StartupInfo) -> Self {
        self.startup = Arc::new(info);
        self
    }
}

/// Build the Axum router. Health is public; status and events require auth.
pub fn router(state: AppState) -> Router {
    use axum::routing::get;
    use axum::routing::post;
    Router::new()
        .route("/health", get(health::health))
        .route("/v1/status", get(status::status))
        .route("/v1/startup/checks", get(startup::checks))
        .route("/v1/events", get(events::events))
        .route("/v1/automation/status", get(automation::status))
        .route(
            "/v1/automation/mode",
            get(automation::get_mode).post(automation::set_mode),
        )
        .route(
            "/v1/automation/capabilities",
            get(automation::get_capabilities).put(automation::set_capabilities),
        )
        .route(
            "/v1/automation/capabilities/:name",
            post(automation::set_capability),
        )
        .route("/v1/automation/pause", post(automation::pause))
        .route("/v1/automation/resume", post(automation::resume))
        .route("/v1/scheduler/status", get(scheduler::status))
        .route(
            "/v1/scheduler/schedules",
            get(scheduler::list_schedules).post(scheduler::create_schedule),
        )
        .route(
            "/v1/scheduler/schedules/:id",
            get(scheduler::get_schedule)
                .put(scheduler::update_schedule)
                .delete(scheduler::delete_schedule),
        )
        .route(
            "/v1/scheduler/schedules/:id/enable",
            post(scheduler::enable_schedule),
        )
        .route(
            "/v1/scheduler/schedules/:id/disable",
            post(scheduler::disable_schedule),
        )
        .route(
            "/v1/scheduler/schedules/:id/run_now",
            post(scheduler::run_now),
        )
        .route("/v1/scheduler/runs", get(scheduler::list_runs))
        .route("/v1/events/monitors/status", get(monitors::status))
        .route(
            "/v1/events/monitors/rules",
            get(monitors::list_rules).post(monitors::create_rule),
        )
        .route(
            "/v1/events/monitors/rules/:id",
            get(monitors::get_rule)
                .put(monitors::update_rule)
                .delete(monitors::delete_rule),
        )
        .route(
            "/v1/events/monitors/rules/:id/enable",
            post(monitors::enable_rule),
        )
        .route(
            "/v1/events/monitors/rules/:id/disable",
            post(monitors::disable_rule),
        )
        .route("/v1/events/monitors/scan", post(monitors::scan))
        .route("/v1/events/monitors/triggers", get(monitors::list_triggers))
        .route(
            "/v1/notifications",
            get(notifications::list).post(notifications::create),
        )
        .route("/v1/notifications/status", get(notifications::status))
        .route(
            "/v1/notifications/read_all",
            post(notifications::mark_all_read),
        )
        .route("/v1/notifications/clear", post(notifications::clear))
        .route("/v1/notifications/:id/read", post(notifications::mark_read))
        .route(
            "/v1/notifications/:id/dismiss",
            post(notifications::dismiss),
        )
        .route("/v1/privacy/status", get(privacy::status))
        .route("/v1/privacy/setup", post(privacy::setup))
        .route("/v1/privacy/withdraw_all", post(privacy::withdraw_all))
        .route("/v1/privacy/:category", post(privacy::set_consent))
        .route("/v1/improvement/status", get(improvement::status))
        .route("/v1/improvement/targets", get(improvement::targets))
        .route("/v1/improvement/metrics", get(improvement::list_metrics))
        .route(
            "/v1/improvement/proposals",
            get(improvement::list_proposals).post(improvement::create_proposal),
        )
        .route("/v1/improvement/analyze", post(improvement::analyze))
        .route(
            "/v1/improvement/proposals/:id/review",
            post(improvement::review_proposal),
        )
        .route(
            "/v1/improvement/proposals/:id/apply",
            post(improvement::apply_proposal),
        )
        .route(
            "/v1/improvement/proposals/:id/rollback",
            post(improvement::rollback_proposal),
        )
        .route("/v1/intelligence/status", get(intelligence::status))
        .route(
            "/v1/intelligence/settings",
            get(intelligence::get_settings).put(intelligence::update_settings),
        )
        .route(
            "/v1/intelligence/decisions",
            get(intelligence::list_decisions).post(intelligence::create_decision),
        )
        .route(
            "/v1/intelligence/decisions/:id",
            get(intelligence::get_decision),
        )
        .route(
            "/v1/intelligence/decisions/:id/resolve",
            post(intelligence::resolve_decision),
        )
        .route("/v1/intelligence/routing", get(intelligence::list_routes))
        .route(
            "/v1/intelligence/routing/preferences",
            get(intelligence::get_routing_preferences)
                .put(intelligence::update_routing_preferences),
        )
        .route(
            "/v1/intelligence/routing/select",
            post(intelligence::select_model),
        )
        .route(
            "/v1/intelligence/context",
            post(intelligence::assemble_context),
        )
        .route(
            "/v1/intelligence/agents",
            get(intelligence::list_delegations),
        )
        .route(
            "/v1/intelligence/agents/:id",
            get(intelligence::get_delegation),
        )
        .route(
            "/v1/intelligence/agents/delegate",
            post(intelligence::delegate),
        )
        .route(
            "/v1/intelligence/agents/refresh",
            post(intelligence::refresh_delegations),
        )
        .route(
            "/v1/intelligence/verification",
            get(intelligence::list_verifications),
        )
        .route(
            "/v1/intelligence/verification/plan",
            post(intelligence::validate_plan),
        )
        .route(
            "/v1/intelligence/verification/record",
            post(intelligence::record_verification),
        )
        .route(
            "/v1/intelligence/experience",
            get(intelligence::list_experience),
        )
        .route(
            "/v1/intelligence/experience/feedback",
            post(intelligence::record_feedback),
        )
        .route("/v1/service/status", get(service::status))
        .route("/v1/service/install", post(service::install))
        .route("/v1/service/uninstall", post(service::uninstall))
        .route("/v1/service/enable", post(service::enable))
        .route("/v1/service/disable", post(service::disable))
        .route("/v1/service/start", post(service::start))
        .route("/v1/service/stop", post(service::stop))
        .route("/v1/service/restart", post(service::restart))
        .route("/v1/models/status", get(models::models_status))
        .route("/v1/models", get(models::list_models))
        .route("/v1/models/:name", get(models::get_model))
        .route("/v1/model-guide", get(model_guide::guide))
        .route(
            "/v1/model-guide/downloads",
            get(model_guide::downloads).post(model_guide::start_download),
        )
        .route(
            "/v1/model-guide/downloads/cancel",
            post(model_guide::cancel_download),
        )
        .route("/v1/providers", get(providers::list))
        .route(
            "/v1/providers/:id",
            axum::routing::put(providers::update).delete(providers::remove),
        )
        .route(
            "/v1/providers/:id/key",
            axum::routing::delete(providers::forget_key),
        )
        .route("/v1/providers/:id/test", post(providers::test))
        .route("/v1/chat", post(chat::chat))
        .route("/v1/chat/files", post(chat::chat_with_files))
        .route("/v1/chat/cancel", post(chat::cancel))
        .route("/v1/chat/approve", post(chat_agent::approve))
        .route(
            "/v1/conversations",
            get(conversations::list).delete(conversations::delete_all),
        )
        .route("/v1/conversations/search", post(conversations::search))
        .route(
            "/v1/conversations/settings",
            axum::routing::put(conversations::update_settings),
        )
        .route(
            "/v1/conversations/:id",
            get(conversations::get)
                .put(conversations::save)
                .delete(conversations::delete)
                .layer(axum::extract::DefaultBodyLimit::max(
                    conversations::MAX_SAVE_BYTES,
                )),
        )
        .route("/v1/memory/status", get(memory::status))
        .route("/v1/memory", get(memory::list))
        .route("/v1/memory", post(memory::create))
        .route("/v1/memory/:id", get(memory::get))
        .route("/v1/memory/:id", axum::routing::put(memory::update))
        .route("/v1/memory/:id", axum::routing::delete(memory::delete))
        .route("/v1/memory/search", post(memory::search))
        .route("/v1/memory/pending", get(memory::pending_list))
        .route("/v1/memory/pending", post(memory::create_pending))
        .route(
            "/v1/memory/pending/:id/approve",
            post(memory::approve_pending),
        )
        .route(
            "/v1/memory/pending/:id/reject",
            post(memory::reject_pending),
        )
        .route("/v1/memory/reindex", post(memory::reindex))
        .route("/v1/memory/backup", post(memory::backup))
        .route("/v1/memory/backups", get(memory::list_backups))
        .route(
            "/v1/memory/backups/:name",
            axum::routing::delete(memory::delete_backup),
        )
        .route("/v1/memory/restore", post(memory::restore_backup))
        .route("/v1/memory/config", get(memory::get_config))
        .route(
            "/v1/memory/config",
            axum::routing::put(memory::update_config),
        )
        .route("/v1/tasks", get(tasks::list).post(tasks::create))
        .route("/v1/tasks/approvals", get(tasks::pending_approvals))
        .route("/v1/tasks/approvals/:id/approve", post(tasks::approve))
        .route("/v1/tasks/approvals/:id/reject", post(tasks::reject))
        .route(
            "/v1/tasks/permissions",
            get(tasks::get_permissions).put(tasks::update_permissions),
        )
        .route(
            "/v1/tasks/permissions/trusted",
            post(tasks::add_trusted_directory).delete(tasks::remove_trusted_directory),
        )
        .route("/v1/tasks/tools", get(tasks::list_tools))
        .route("/v1/tasks/:id", get(tasks::get))
        .route("/v1/tasks/:id/plan", get(tasks::get_plan).post(tasks::plan))
        .route("/v1/tasks/:id/history", get(tasks::get_history))
        .route("/v1/tasks/:id/events", get(tasks::get_events))
        .route("/v1/tasks/:id/start", post(tasks::start))
        .route("/v1/tasks/:id/pause", post(tasks::pause))
        .route("/v1/tasks/:id/resume", post(tasks::resume))
        .route("/v1/tasks/:id/cancel", post(tasks::cancel))
        .with_state(state)
}
