use nova_agent::{config::AgentConfig, engine, service::InstanceGuard, state::AgentState};
use std::path::PathBuf;

fn temp_config() -> (PathBuf, AgentConfig) {
    let root = std::env::temp_dir().join(format!("nova-engine-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let mut config = AgentConfig::default();
    config.auth.token_path = Some(root.join("agent.token").to_string_lossy().to_string());
    config.memory.directory = Some(root.join("memory").to_string_lossy().to_string());
    config.tasks.directory = Some(root.join("tasks").to_string_lossy().to_string());
    config.automation.directory = Some(root.join("automation").to_string_lossy().to_string());
    config.scheduler.directory = Some(root.join("scheduler").to_string_lossy().to_string());
    config.events.directory = Some(root.join("events").to_string_lossy().to_string());
    config.notifications.directory = Some(root.join("notifications").to_string_lossy().to_string());
    config.improvement.directory = Some(root.join("improvement").to_string_lossy().to_string());
    config.privacy.directory = Some(root.join("privacy").to_string_lossy().to_string());
    config.intelligence.directory = Some(root.join("intelligence").to_string_lossy().to_string());
    (root, config)
}

#[tokio::test]
async fn engine_is_single_instance_and_shuts_down_cleanly() {
    let (root, config) = temp_config();
    let engine = engine::start(config.clone()).await.expect("engine must start");
    assert_eq!(engine.runtime().state(), AgentState::Idle);

    // The data-root lock now covers every configured directory, not just
    // automation, so a second runtime fails while the first is alive.
    assert!(InstanceGuard::acquire(&config).is_err());

    engine.shutdown_now().await;
    assert_eq!(engine.runtime().state(), AgentState::Stopping);
    engine.shutdown_now().await; // idempotent

    drop(engine);
    assert!(InstanceGuard::acquire(&config).is_ok());
    let _ = std::fs::remove_dir_all(root);
}
