use nova_agent::config::AgentConfig;
use nova_agent::service::{InstanceGuard, ServiceManager};
use nova_platform::fs::ensure_private_dir;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

fn temp_dir(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "nova-phase5-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    ensure_private_dir(&path).expect("private temp dir");
    path
}

fn config_with_dir(dir: &PathBuf) -> AgentConfig {
    let mut config = AgentConfig::default();
    // Isolate every mutable directory so the test cannot collide with a
    // developer's default NOVA data directory or with another test binary.
    config.memory.directory = Some(dir.join("memory").to_string_lossy().to_string());
    config.automation.directory = Some(dir.to_string_lossy().to_string());
    config.tasks.directory = Some(dir.join("tasks").to_string_lossy().to_string());
    config.scheduler.directory = Some(dir.join("scheduler").to_string_lossy().to_string());
    config.events.directory = Some(dir.join("events").to_string_lossy().to_string());
    config.notifications.directory = Some(dir.join("notifications").to_string_lossy().to_string());
    config.improvement.directory = Some(dir.join("improvement").to_string_lossy().to_string());
    config.privacy.directory = Some(dir.join("privacy").to_string_lossy().to_string());
    config.intelligence.directory = Some(dir.join("intelligence").to_string_lossy().to_string());
    config
}

#[test]
fn instance_guard_prevents_duplicate_agents() {
    let dir = temp_dir("singleton");
    let config = config_with_dir(&dir);
    let first = InstanceGuard::acquire(&config).expect("first instance");
    #[cfg(unix)]
    {
        let mode = |path: &std::path::Path| std::fs::metadata(path).unwrap().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&dir.join("agent.lock")), 0o600);
        assert_eq!(mode(&dir.join("tasks")), 0o700);
        assert_eq!(mode(&dir.join("tasks/agent.lock")), 0o600);
    }
    let second = InstanceGuard::acquire(&config);
    assert!(second.is_err());

    drop(first);
    InstanceGuard::acquire(&config)
        .unwrap_or_else(|error| panic!("third instance must acquire after release: {error}"));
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
    assert!(status.headless_executable.contains("nova-agent-headless"));
    assert!(status
        .message
        .as_deref()
        .map(|message| !message.is_empty())
        .unwrap_or(true));

    // Status is a read-only query: repeating it must not install, enable or
    // otherwise mutate the host's startup configuration.
    let repeated = manager.status();
    assert_eq!(status, repeated);
}
