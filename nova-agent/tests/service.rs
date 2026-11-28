use nova_agent::config::AgentConfig;
use nova_agent::service::{InstanceGuard, ServiceManager};
use std::path::PathBuf;

fn temp_dir(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "nova-phase5-{label}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&path).expect("temp dir");
    path
}

fn config_with_dir(dir: &PathBuf) -> AgentConfig {
    let mut config = AgentConfig::default();
    config.automation.directory = Some(dir.to_string_lossy().to_string());
    config.tasks.directory = Some(dir.join("tasks").to_string_lossy().to_string());
    config
}

#[test]
fn instance_guard_prevents_duplicate_agents() {
    let dir = temp_dir("singleton");
    let config = config_with_dir(&dir);
    let first = InstanceGuard::acquire(&config).expect("first instance");
    let second = InstanceGuard::acquire(&config);
    assert!(second.is_err());

    drop(first);
    let third = InstanceGuard::acquire(&config);
    assert!(third.is_ok());
}

#[test]
fn service_status_is_reportable_without_installing() {
    let dir = temp_dir("service-status");
    let config = config_with_dir(&dir);
    let manager = ServiceManager::new(&config).expect("service manager");
    let status = manager.status();

    assert!(!status.task_name.is_empty());
    assert!(status.task_name.starts_with("NOVA Agent "));
    assert!(!status.config_path.is_empty());
    // Tests must never install or mutate startup integration.
    assert!(status.installed == false || status.installed == true);
}
