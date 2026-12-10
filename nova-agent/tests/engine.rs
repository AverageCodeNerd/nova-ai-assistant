use nova_agent::{config::AgentConfig, engine, service::InstanceGuard, state::AgentState};
use nova_platform::fs::ensure_private_dir;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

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
    config.notifications.directory = Some(root.join("notifications").to_string_lossy().to_string());
    config.improvement.directory = Some(root.join("improvement").to_string_lossy().to_string());
    config.privacy.directory = Some(root.join("privacy").to_string_lossy().to_string());
    config.intelligence.directory = Some(root.join("intelligence").to_string_lossy().to_string());
    (root, config)
}

#[tokio::test]
async fn failed_engine_start_releases_locks_and_does_not_initialize_managers() {
    let (root, mut config) = temp_config();
    // Point the token at the data root itself. Instance locks are acquired
    // first, then token validation fails before any manager or bridge starts.
    config.auth.token_path = Some(root.to_string_lossy().to_string());

    let error = match engine::start(config.clone()).await {
        Ok(_) => panic!("a token path that is a directory must fail startup"),
        Err(error) => error,
    };
    assert!(error.to_lowercase().contains("token"), "{error}");
    assert!(
        InstanceGuard::acquire(&config).is_ok(),
        "failed startup must release every instance lock"
    );
    assert!(
        !root.join("tasks").join("tasks.sqlite3").exists(),
        "no manager database should be created after an early startup failure"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn internal_shutdown_signal_drives_graceful_shutdown() {
    let (root, config) = temp_config();
    let engine = engine::start(config).await.expect("engine must start");
    let sender = engine.shutdown_sender();
    let watcher_engine = engine.clone();
    let watcher = tokio::spawn(async move {
        watcher_engine.graceful_shutdown().await;
    });

    sender
        .send(())
        .await
        .expect("shutdown receiver must still be live");
    tokio::time::timeout(std::time::Duration::from_secs(5), watcher)
        .await
        .expect("graceful shutdown must finish")
        .expect("shutdown watcher must not panic");

    assert_eq!(engine.runtime().state(), AgentState::Stopping);
    drop(engine);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn engine_is_single_instance_and_shuts_down_cleanly() {
    let (root, config) = temp_config();
    let engine = engine::start(config.clone())
        .await
        .expect("engine must start");
    assert_eq!(engine.runtime().state(), AgentState::Idle);

    #[cfg(unix)]
    {
        let mode = |path: &std::path::Path| std::fs::metadata(path).unwrap().mode() & 0o777;
        assert_eq!(mode(&root), 0o700);
        assert_eq!(mode(&root.join("agent.token")), 0o600);
        assert_eq!(mode(&root.join("automation")), 0o700);
        assert_eq!(mode(&root.join("automation/agent.lock")), 0o600);
        assert_eq!(mode(&root.join("automation/automation.sqlite3")), 0o600);
        assert_eq!(mode(&root.join("memory/database/memories.db")), 0o600);
        assert_eq!(mode(&root.join("tasks/tasks.sqlite3")), 0o600);
    }

    // The data-root lock now covers every configured directory, not just
    // automation, so a second runtime fails while the first is alive.
    assert!(InstanceGuard::acquire(&config).is_err());

    let mut events = engine.events().subscribe();
    engine.shutdown_now().await;
    assert_eq!(engine.runtime().state(), AgentState::Stopping);
    let saw_stopping = loop {
        match events.try_recv() {
            Ok(event) if event.kind == "agent.stopping" => break true,
            Ok(_) => continue,
            Err(tokio::sync::broadcast::error::TryRecvError::Empty) => break false,
            Err(tokio::sync::broadcast::error::TryRecvError::Closed) => break false,
            Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => continue,
        }
    };
    assert!(saw_stopping, "shutdown must publish agent.stopping");
    engine.shutdown_now().await; // idempotent

    drop(engine);
    assert!(InstanceGuard::acquire(&config).is_ok());
    let _ = std::fs::remove_dir_all(root);
}
