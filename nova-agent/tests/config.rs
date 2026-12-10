use nova_agent::config::AgentConfig;
use nova_platform::fs::{ensure_private_dir, write_private_file};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

fn temp_config(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nova-config-{}-{}-{}",
        std::process::id(),
        name,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    ensure_private_dir(&dir).unwrap();
    dir.join("nova-agent.toml")
}

fn cleanup(path: &PathBuf) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::remove_dir_all(parent);
    }
}

#[test]
fn validate_file_accepts_a_parseable_config() {
    let path = temp_config("valid");
    write_private_file(&path, b"[server]\nport = 18768\n").unwrap();
    let result = AgentConfig::validate_file(&path);
    cleanup(&path);
    assert!(result.is_ok());
}

#[test]
fn validate_file_rejects_malformed_config() {
    let path = temp_config("invalid");
    write_private_file(&path, b"not valid toml = [").unwrap();
    let result = AgentConfig::validate_file(&path);
    cleanup(&path);
    let error = result.expect_err("malformed config must fail");
    assert!(error.contains("invalid config"), "{error}");
}

#[test]
fn validate_file_rejects_missing_config() {
    let path = temp_config("missing");
    let result = AgentConfig::validate_file(&path);
    cleanup(&path);
    assert!(result.is_err());
}

#[cfg(unix)]
#[test]
fn validate_file_rejects_insecure_existing_config() {
    let path = temp_config("insecure");
    std::fs::write(&path, "[server]\nport = 18768\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();

    let error = AgentConfig::validate_file(&path).expect_err("insecure config must fail");
    cleanup(&path);
    assert!(error.contains("0600"), "{error}");
    assert!(error.contains("0644"), "{error}");
}

fn explicit_config() -> AgentConfig {
    let mut config = AgentConfig::default();
    config.memory.directory = Some("D:/nova/memory".to_string());
    config.tasks.directory = Some("D:/nova/tasks".to_string());
    config.automation.directory = Some("D:/nova/automation".to_string());
    config.scheduler.directory = Some("D:/nova/scheduler".to_string());
    config.events.directory = Some("D:/nova/events".to_string());
    config.notifications.directory = Some("D:/nova/notifications".to_string());
    config.improvement.directory = Some("D:/nova/improvement".to_string());
    config.privacy.directory = Some("D:/nova/privacy".to_string());
    config.intelligence.directory = Some("D:/nova/intelligence".to_string());
    config.auth.token_path = Some("D:/nova/agent.token".to_string());
    config
}

#[test]
fn explicit_directories_take_precedence_over_platform_defaults() {
    let config = explicit_config();

    assert_eq!(
        config.memory_dir().unwrap(),
        PathBuf::from("D:/nova/memory")
    );
    assert_eq!(config.tasks_dir().unwrap(), PathBuf::from("D:/nova/tasks"));
    assert_eq!(
        config.automation_dir().unwrap(),
        PathBuf::from("D:/nova/automation")
    );
    assert_eq!(
        config.scheduler_dir().unwrap(),
        PathBuf::from("D:/nova/scheduler")
    );
    assert_eq!(
        config.events_dir().unwrap(),
        PathBuf::from("D:/nova/events")
    );
    assert_eq!(
        config.notifications_dir().unwrap(),
        PathBuf::from("D:/nova/notifications")
    );
    assert_eq!(
        config.improvement_dir().unwrap(),
        PathBuf::from("D:/nova/improvement")
    );
    assert_eq!(
        config.privacy_dir().unwrap(),
        PathBuf::from("D:/nova/privacy")
    );
    assert_eq!(
        config.intelligence_dir().unwrap(),
        PathBuf::from("D:/nova/intelligence")
    );
    assert_eq!(
        config.token_path().unwrap(),
        PathBuf::from("D:/nova/agent.token")
    );
    assert_eq!(
        config.tasks_dir_identity().unwrap(),
        "D:/nova/tasks".to_string()
    );
}

#[test]
fn derived_directories_follow_explicit_automation_directory() {
    let mut config = AgentConfig::default();
    config.automation.directory = Some("D:/nova/automation".to_string());

    assert_eq!(
        config.scheduler_dir().unwrap(),
        PathBuf::from("D:/nova/automation/scheduler")
    );
    assert_eq!(
        config.events_dir().unwrap(),
        PathBuf::from("D:/nova/automation/events")
    );
    assert_eq!(
        config.notifications_dir().unwrap(),
        PathBuf::from("D:/nova/automation/notifications")
    );
    assert_eq!(
        config.improvement_dir().unwrap(),
        PathBuf::from("D:/nova/automation/improvement")
    );
    assert_eq!(
        config.privacy_dir().unwrap(),
        PathBuf::from("D:/nova/automation/privacy")
    );
    assert_eq!(
        config.intelligence_dir().unwrap(),
        PathBuf::from("D:/nova/automation/intelligence")
    );
}

#[cfg(windows)]
#[test]
fn windows_default_task_identity_keeps_legacy_string_shape() {
    let config = AgentConfig::default();
    let expected = format!(
        "{}/.nova/tasks",
        nova_platform::paths::windows_legacy_home_string()
    );
    assert_eq!(config.tasks_dir_identity().unwrap(), expected);
}
