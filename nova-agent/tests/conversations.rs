//! Saved chats through the engine's API, including a restart.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use nova_agent::{config::AgentConfig, engine};
use nova_platform::fs::ensure_private_dir;
use serde_json::{json, Value};
use std::path::Path;
use tower::ServiceExt;

fn config(root: &Path) -> AgentConfig {
    let dir = |name: &str| Some(root.join(name).to_string_lossy().to_string());
    let mut config = AgentConfig::default();
    config.auth.token_path = dir("agent.token");
    config.memory.directory = dir("memory");
    config.tasks.directory = dir("tasks");
    config.automation.directory = dir("automation");
    config
}

async fn send(
    engine: &engine::EngineHandle,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {}", engine.state().token))
        .header("content-type", "application/json")
        .body(body.map_or(Body::empty(), |b| Body::from(b.to_string())))
        .unwrap();
    let response = engine.router().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn chat(text: &str) -> Value {
    json!({
        "title": "Trip",
        "updated_at": 1000,
        "messages": [{ "id": "m1", "role": "user", "content": text, "createdAt": 1 }],
        "cloud_confirmed": ["anthropic"]
    })
}

#[tokio::test]
async fn chats_survive_a_restart_and_can_be_deleted() {
    let root = std::env::temp_dir().join(format!("nova-conv-{}", uuid::Uuid::new_v4()));
    ensure_private_dir(&root).unwrap();
    let engine = engine::start(config(&root)).await.expect("engine");

    // Larger than axum's default 2 MB request limit.
    let long = "lång text ".repeat(300_000);
    let (status, _) = send(&engine, "PUT", "/v1/conversations/c1", Some(chat(&long))).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    engine.shutdown_now().await;
    engine.release_instance_locks().await;
    drop(engine);

    let db = root.join("automation/conversations/conversations.sqlite3");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&db).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    let engine = engine::start(config(&root)).await.expect("restart");
    let (_, listed) = send(&engine, "GET", "/v1/conversations", None).await;
    assert_eq!(
        listed,
        json!({ "saving": true, "conversations": [{ "id": "c1", "title": "Trip", "updated_at": 1000 }] })
    );
    let (_, opened) = send(&engine, "GET", "/v1/conversations/c1", None).await;
    assert_eq!(opened, chat(&long));
    let (_, found) = send(
        &engine,
        "POST",
        "/v1/conversations/search",
        Some(json!({ "query": "LÅNG" })),
    )
    .await;
    assert_eq!(found, json!({ "ids": ["c1"] }));

    let (status, _) = send(&engine, "DELETE", "/v1/conversations/c1", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = send(&engine, "GET", "/v1/conversations/c1", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // Deleted text is overwritten, not left behind in the file.
    let raw = std::fs::read(&db).unwrap();
    let needle = "lång text lång text".as_bytes();
    assert!(!raw.windows(needle.len()).any(|w| w == needle));

    engine.shutdown_now().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn saving_can_be_turned_off_and_needs_a_token() {
    let root = std::env::temp_dir().join(format!("nova-conv-{}", uuid::Uuid::new_v4()));
    ensure_private_dir(&root).unwrap();
    let engine = engine::start(config(&root)).await.expect("engine");

    let request = Request::get("/v1/conversations")
        .body(Body::empty())
        .unwrap();
    let response = engine.router().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let (status, _) = send(
        &engine,
        "PUT",
        "/v1/conversations/settings",
        Some(json!({ "saving": false })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = send(&engine, "PUT", "/v1/conversations/c1", Some(chat("hi"))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (_, listed) = send(&engine, "GET", "/v1/conversations", None).await;
    assert_eq!(listed, json!({ "saving": false, "conversations": [] }));

    engine.shutdown_now().await;
    let _ = std::fs::remove_dir_all(root);
}
