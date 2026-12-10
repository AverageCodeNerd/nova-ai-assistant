use nova_automation::{
    AutomationEvent, AutomationEventSink, AutomationManager, AutomationStartupConfig, Capabilities,
    OperatingMode,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_db() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let id = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("nova-automation-{nanos}-{id}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("automation.sqlite3")
}

#[derive(Default)]
struct RecordingSink {
    events: Mutex<Vec<AutomationEvent>>,
}

impl AutomationEventSink for RecordingSink {
    fn emit(&self, event: AutomationEvent) {
        self.events.lock().unwrap().push(event);
    }
}

fn manager(
    db: &PathBuf,
    defaults: AutomationStartupConfig,
) -> (AutomationManager, Arc<RecordingSink>) {
    let sink = Arc::new(RecordingSink::default());
    let manager = AutomationManager::new(db, defaults, sink.clone()).unwrap();
    (manager, sink)
}

#[test]
fn defaults_are_local_and_automation_is_off() {
    let (manager, _) = manager(&temp_db(), AutomationStartupConfig::default());
    let status = manager.status();

    assert_eq!(status.mode, OperatingMode::OnDemand);
    assert!(status.paused == false);
    assert!(!status.capabilities.background_operation);
    assert!(!status.capabilities.scheduled_tasks);
    assert!(!status.capabilities.file_monitoring);
    assert!(!status.capabilities.git_monitoring);
    assert!(!status.capabilities.autonomous_suggestions);
    assert!(!status.capabilities.automatic_workflow_execution);
    assert!(!status.capabilities.improvement_analysis);
    assert!(status.capabilities.notifications);
    assert!(status
        .active_components
        .contains(&"notifications".to_string()));
}

#[test]
fn mode_transitions_do_not_mutate_capabilities() {
    let db = temp_db();
    let defaults = AutomationStartupConfig {
        capabilities: Capabilities {
            scheduled_tasks: true,
            notifications: false,
            ..Capabilities::default()
        },
        ..AutomationStartupConfig::default()
    };
    let (manager, sink) = manager(&db, defaults);

    let before = manager.capabilities();
    manager.set_mode(OperatingMode::Autonomous).unwrap();
    let after = manager.capabilities();

    assert_eq!(before, after);
    assert_eq!(manager.mode(), OperatingMode::Autonomous);
    let events = sink.events.lock().unwrap();
    assert!(events.iter().any(|e| e.kind == "automation.mode_changed"));
}

#[test]
fn capability_independence_respects_mode_gates() {
    let db = temp_db();
    let (manager, _) = manager(&db, AutomationStartupConfig::default());

    manager.set_mode(OperatingMode::Background).unwrap();
    manager.set_capability("scheduled_tasks", true).unwrap();

    let status = manager.status();
    assert!(status.effective_capabilities.scheduled_tasks);
    assert!(!status.effective_capabilities.file_monitoring);
    assert!(!status.effective_capabilities.autonomous_suggestions);
    assert!(!status.effective_capabilities.automatic_workflow_execution);

    manager.set_mode(OperatingMode::Autonomous).unwrap();
    let status = manager.status();
    assert!(status.effective_capabilities.scheduled_tasks);
    assert!(!status.effective_capabilities.autonomous_suggestions);

    manager
        .set_capability("autonomous_suggestions", true)
        .unwrap();
    assert!(
        manager
            .status()
            .effective_capabilities
            .autonomous_suggestions
    );

    manager.set_mode(OperatingMode::OnDemand).unwrap();
    assert!(!manager.status().effective_capabilities.scheduled_tasks);
    assert!(manager.status().capabilities.scheduled_tasks);
}

#[test]
fn pause_and_resume_preserve_persistent_settings() {
    let db = temp_db();
    let (manager, sink) = manager(&db, AutomationStartupConfig::default());
    manager.set_mode(OperatingMode::Autonomous).unwrap();
    manager
        .set_capability("background_operation", true)
        .unwrap();

    manager.pause_all().unwrap();
    assert!(manager.is_paused());
    assert!(!manager.can_run(nova_automation::AutomationComponent::BackgroundOperation));
    assert_eq!(manager.mode(), OperatingMode::Autonomous);
    assert!(manager.capabilities().background_operation);

    manager.resume_all().unwrap();
    assert!(!manager.is_paused());
    assert!(manager.can_run(nova_automation::AutomationComponent::BackgroundOperation));

    let events = sink.events.lock().unwrap();
    assert!(events.iter().any(|e| e.kind == "automation.paused"));
    assert!(events.iter().any(|e| e.kind == "automation.resumed"));
}

#[test]
fn notifications_are_independent_of_global_pause() {
    let (manager, _) = manager(&temp_db(), AutomationStartupConfig::default());
    manager.pause_all().unwrap();

    assert!(manager.can_run(nova_automation::AutomationComponent::Notifications));
}

#[test]
fn settings_persist_across_restart() {
    let db = temp_db();
    let defaults = AutomationStartupConfig::default();
    let (first, _) = manager(&db, defaults.clone());
    first.set_mode(OperatingMode::Autonomous).unwrap();
    first.set_capability("git_monitoring", true).unwrap();
    first.pause_all().unwrap();

    let (second, _) = manager(&db, defaults);
    let status = second.status();
    assert_eq!(status.mode, OperatingMode::Autonomous);
    assert!(status.capabilities.git_monitoring);
    assert!(status.paused);
    assert!(status.effective_capabilities.git_monitoring);
}

#[test]
fn invalid_capability_is_rejected() {
    let (manager, _) = manager(&temp_db(), AutomationStartupConfig::default());
    let result = manager.set_capability("delete_everything", true);
    assert!(result.is_err());
}
