use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use nova_agent::{
    config::AgentConfig,
    engine, finalize_engine_run,
    restart::{RestartError, RestartProcess},
    service::InstanceGuard,
};
use nova_platform::{fs::ensure_private_dir, startup::RestartPolicy};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

struct AliveProcess;

impl RestartProcess for AliveProcess {
    fn is_running(&mut self) -> Result<bool, String> {
        Ok(true)
    }
}

fn isolated_config(root: &PathBuf) -> AgentConfig {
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

fn test_root(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("nova-restart-{label}-{}", uuid::Uuid::new_v4()));
    ensure_private_dir(&root).expect("private test root");
    root
}

async fn request_restart(engine: &engine::EngineHandle) -> serde_json::Value {
    let token = engine.state().token.clone();
    let response = engine
        .router()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/service/restart")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from("{}"))
                .expect("restart request"),
        )
        .await
        .expect("router must answer");
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("response body");
    serde_json::from_slice(&body).expect("JSON response")
}

fn has_event(
    receiver: &mut tokio::sync::broadcast::Receiver<nova_agent::events::AgentEvent>,
    kind: &str,
) -> bool {
    loop {
        match receiver.try_recv() {
            Ok(event) if event.kind == kind => return true,
            Ok(_) => continue,
            Err(tokio::sync::broadcast::error::TryRecvError::Empty) => return false,
            Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::TryRecvError::Closed) => return false,
        }
    }
}

#[tokio::test]
async fn restart_endpoint_requests_runtime_owned_restart_after_lock_handoff() {
    let root = test_root("handoff");
    let config = isolated_config(&root);
    let engine = engine::start(config.clone())
        .await
        .expect("engine must start");
    let restart = engine.state().restart.clone();
    let mut events = engine.events().subscribe();

    let body = request_restart(&engine).await;
    assert_eq!(body["accepted"], true);
    assert!(body["message"]
        .as_str()
        .is_some_and(|message| message.contains("requested")));
    assert!(restart.is_requested());

    let spawn_config = config.clone();
    finalize_engine_run(
        engine,
        Ok(()),
        &restart,
        move || {
            assert!(
                InstanceGuard::acquire(&spawn_config).is_ok(),
                "restart must spawn only after the old engine releases locks"
            );
            Ok(Box::new(AliveProcess) as Box<dyn RestartProcess>)
        },
        RestartPolicy::bounded(1, 0).expect("bounded policy"),
    )
    .await
    .expect("serve result must be preserved");

    assert!(!restart.is_requested());
    assert!(has_event(&mut events, "agent.restarted"));
    assert!(
        InstanceGuard::acquire(&config).is_ok(),
        "finalized engine must release every instance lock"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn restart_endpoint_requires_authentication_before_recording_a_request() {
    let root = test_root("auth");
    let config = isolated_config(&root);
    let engine = engine::start(config).await.expect("engine must start");
    let restart = engine.state().restart.clone();

    let response = engine
        .router()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/service/restart")
                .header("content-type", "application/json")
                .body(Body::from("{}"))
                .expect("unauthenticated restart request"),
        )
        .await
        .expect("router must answer");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(!restart.is_requested());
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn failed_restart_is_reported_without_success_claim() {
    let root = test_root("failure");
    let config = isolated_config(&root);
    let engine = engine::start(config.clone())
        .await
        .expect("engine must start");
    let restart = engine.state().restart.clone();
    let mut events = engine.events().subscribe();
    let attempts = Arc::new(Mutex::new(0));

    let body = request_restart(&engine).await;
    assert_eq!(body["accepted"], true);

    let observed = attempts.clone();
    finalize_engine_run(
        engine,
        Ok(()),
        &restart,
        move || {
            *observed.lock().expect("attempt counter") += 1;
            Err(RestartError::Spawn("mock spawn failure".to_string()))
        },
        RestartPolicy::bounded(2, 0).expect("bounded policy"),
    )
    .await
    .expect("restart failure must not change the transport result");

    assert_eq!(*attempts.lock().expect("attempt counter"), 2);
    assert!(has_event(&mut events, "agent.restart_failed"));
    assert!(!has_event(&mut events, "agent.restarted"));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn finalizer_hands_off_locks_with_other_engine_clones_alive() {
    let root = test_root("shared-handle");
    let config = isolated_config(&root);
    let engine = engine::start(config.clone())
        .await
        .expect("engine must start");
    // Simulates the Tauri-managed handle or TLS watcher that can outlive the
    // transport future. Dropping the finalizer's Arc must not be the handoff.
    let retained = engine.clone();
    let restart = engine.state().restart.clone();
    restart.request();

    let spawn_config = config.clone();
    finalize_engine_run(
        engine,
        Ok(()),
        &restart,
        move || {
            assert!(
                InstanceGuard::acquire(&spawn_config).is_ok(),
                "restart must run after explicit lock release"
            );
            Ok(Box::new(AliveProcess) as Box<dyn RestartProcess>)
        },
        RestartPolicy::bounded(1, 0).expect("bounded policy"),
    )
    .await
    .expect("serve result must be preserved");

    assert!(
        InstanceGuard::acquire(&config).is_ok(),
        "all instance locks must be released"
    );
    retained.shutdown_now().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn finalizer_consumes_one_restart_request_across_repeated_calls() {
    let root = test_root("single-spawn");
    let config = isolated_config(&root);
    let engine = engine::start(config).await.expect("engine must start");
    let restart = engine.state().restart.clone();
    restart.request();
    let attempts = Arc::new(Mutex::new(0));

    let first = attempts.clone();
    finalize_engine_run(
        engine.clone(),
        Ok(()),
        &restart,
        move || {
            *first.lock().expect("attempt counter") += 1;
            Ok(Box::new(AliveProcess) as Box<dyn RestartProcess>)
        },
        RestartPolicy::bounded(1, 0).expect("bounded policy"),
    )
    .await
    .expect("first finalization");

    let second = attempts.clone();
    finalize_engine_run(
        engine,
        Ok(()),
        &restart,
        move || {
            *second.lock().expect("attempt counter") += 1;
            Ok(Box::new(AliveProcess) as Box<dyn RestartProcess>)
        },
        RestartPolicy::bounded(1, 0).expect("bounded policy"),
    )
    .await
    .expect("second finalization");

    assert_eq!(*attempts.lock().expect("attempt counter"), 1);
    let _ = std::fs::remove_dir_all(root);
}
