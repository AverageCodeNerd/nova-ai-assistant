use nova_agent::{
    config::AgentConfig, engine, finish_engine_run, run, service::InstanceGuard, state::AgentState,
};
use nova_platform::fs::{ensure_private_dir, write_private_file};

#[tokio::test]
async fn listener_bind_failure_stops_the_engine_and_releases_locks() {
    let root = std::env::temp_dir().join(format!("nova-runtime-{}", uuid::Uuid::new_v4()));
    ensure_private_dir(&root).unwrap();

    // Hold a real port so the engine's transport bind is guaranteed to fail
    // after the engine has acquired locks and started background bridges.
    let occupied = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = occupied.local_addr().unwrap().port();

    let mut config = AgentConfig::default();
    config.server.host = "127.0.0.1".to_string();
    config.server.port = port;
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

    let config_path = root.join("nova-agent.toml");
    let text = toml::to_string_pretty(&config).unwrap();
    write_private_file(&config_path, text.as_bytes()).unwrap();

    std::env::set_var("NOVA_AGENT_CONFIG", &config_path);
    let error = run().await.unwrap_err();
    std::env::remove_var("NOVA_AGENT_CONFIG");

    assert!(error.contains("failed to bind"), "{error}");
    assert!(
        InstanceGuard::acquire(&config).is_ok(),
        "bind failure must release every instance lock"
    );

    drop(occupied);
    let _ = std::fs::remove_dir_all(root);
}

fn isolated_config(root: &std::path::Path) -> AgentConfig {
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
    config
}

#[tokio::test]
async fn serve_error_calls_explicit_shutdown_before_handle_drop() {
    let root = std::env::temp_dir().join(format!("nova-runtime-serve-{}", uuid::Uuid::new_v4()));
    ensure_private_dir(&root).unwrap();
    let config = isolated_config(&root);

    let engine = engine::start(config.clone())
        .await
        .expect("engine must start");
    let error = finish_engine_run(engine.clone(), Err("server error".to_string()))
        .await
        .unwrap_err();

    assert!(error.contains("server error"), "{error}");
    assert_eq!(
        engine.runtime().state(),
        AgentState::Stopping,
        "serve failure must explicitly shut down the running engine"
    );
    drop(engine);
    assert!(InstanceGuard::acquire(&config).is_ok());
    let _ = std::fs::remove_dir_all(root);
}
