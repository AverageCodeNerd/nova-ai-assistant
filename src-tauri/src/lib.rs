use axum::{
    body::{to_bytes, Body},
    http::{Method, Request, Uri},
};
use nova_agent::engine::EngineHandle;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tauri::{ipc::Channel, Manager, WindowEvent};
use tokio::sync::{oneshot, Mutex};
use tower::ServiceExt;

struct DesktopRuntime {
    engine: Arc<EngineHandle>,
    next_subscription: AtomicU64,
    subscriptions: Arc<Mutex<HashMap<u64, oneshot::Sender<()>>>>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DesktopResponse {
    status: u16,
    body: String,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            nova_agent::init_tracing();
            let explicit_config = std::env::var_os("NOVA_AGENT_CONFIG");
            if let Some(path) = explicit_config {
                let path = std::path::PathBuf::from(path);
                nova_agent::config::AgentConfig::validate_file(&path)
                    .map_err(|error| std::io::Error::other(format!("explicit config error: {error}")))?;
            } else {
                let data_dir = app.path().app_data_dir()?;
                std::fs::create_dir_all(&data_dir)?;
                std::env::set_var("NOVA_AGENT_CONFIG", data_dir.join("nova-agent.toml"));
            }
            let config = nova_agent::engine::load_config()
                .map_err(|error| std::io::Error::other(error))?;
            let engine = tauri::async_runtime::block_on(nova_agent::engine::start(config))
                .map_err(std::io::Error::other)?;
            app.manage(DesktopRuntime {
                engine,
                next_subscription: AtomicU64::new(1),
                subscriptions: Arc::new(Mutex::new(HashMap::new())),
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let app = window.app_handle().clone();
                tauri::async_runtime::spawn(async move {
                    if let Some(runtime) = app.try_state::<DesktopRuntime>() {
                        runtime.engine.shutdown_now().await;
                    }
                    // Window::close() emits CloseRequested again and would be
                    // prevented by this handler. Exit the app after the engine
                    // has stopped so no desktop or tray process is left behind.
                    app.exit(0);
                });
            }
        })
        .invoke_handler(tauri::generate_handler![
            nova_request,
            nova_stream,
            nova_events,
            nova_unsubscribe_events,
            pick_memory_directory
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

fn build_request(
    runtime: &DesktopRuntime,
    method: String,
    path: String,
    body: Option<String>,
) -> Result<Request<Body>, String> {
    let method = Method::from_bytes(method.as_bytes()).map_err(|error| error.to_string())?;
    let path = if path.starts_with('/') {
        path
    } else {
        format!("/{path}")
    };
    let uri = Uri::builder()
        .path_and_query(path)
        .build()
        .map_err(|error| error.to_string())?;
    let secret = &runtime.engine.state().internal_secret;
    let mut builder = Request::builder().method(method).uri(uri).header(
        "x-nova-internal",
        secret.as_str(),
    );
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    Ok(builder
        .body(body.map(Body::from).unwrap_or_else(Body::empty))
        .expect("valid in-process request"))
}

/// Dispatch a non-streaming API call through the in-process engine router.
#[tauri::command]
async fn nova_request(
    runtime: tauri::State<'_, DesktopRuntime>,
    method: String,
    path: String,
    body: Option<String>,
) -> Result<DesktopResponse, String> {
    let request = build_request(&runtime, method, path, body)?;
    let response = runtime
        .engine
        .router()
        .oneshot(request)
        .await
        .expect("in-process router is infallible");
    let status = response.status().as_u16();
    let bytes = to_bytes(response.into_body(), 64 * 1024 * 1024)
        .await
        .map_err(|error| error.to_string())?;
    Ok(DesktopResponse {
        status,
        body: String::from_utf8_lossy(&bytes).into_owned(),
    })
}

/// Dispatch a streaming API call and forward raw response chunks to the UI.
#[tauri::command]
async fn nova_stream(
    runtime: tauri::State<'_, DesktopRuntime>,
    channel: Channel<String>,
    method: String,
    path: String,
    body: Option<String>,
) -> Result<(), String> {
    use tokio_stream::StreamExt;

    let request = build_request(&runtime, method, path, body)?;
    let response = runtime
        .engine
        .router()
        .oneshot(request)
        .await
        .expect("in-process router is infallible");
    let status = response.status();
    if !status.is_success() {
        let bytes = to_bytes(response.into_body(), 1024 * 1024)
            .await
            .map_err(|error| error.to_string())?;
        return Err(format!(
            "stream request failed ({status}): {}",
            String::from_utf8_lossy(&bytes)
        ));
    }
    let mut chunks = response.into_body().into_data_stream();
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk.map_err(|error| error.to_string())?;
        if channel
            .send(String::from_utf8_lossy(chunk.as_ref()).into_owned())
            .is_err()
        {
            break;
        }
    }
    Ok(())
}

/// Subscribe the UI to the engine's existing event stream.
#[tauri::command]
async fn nova_events(
    runtime: tauri::State<'_, DesktopRuntime>,
    channel: Channel<String>,
) -> Result<u64, String> {
    let id = runtime.next_subscription.fetch_add(1, Ordering::Relaxed);
    let (cancel_tx, mut cancel_rx) = oneshot::channel::<()>();
    runtime.subscriptions.lock().await.insert(id, cancel_tx);
    let mut receiver = runtime.engine.events().subscribe();
    let subscriptions = runtime.subscriptions.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut cancel_rx => break,
                received = receiver.recv() => {
                    match received {
                        Ok(event) => match serde_json::to_string(&event) {
                            Ok(message) => {
                                if channel.send(message).is_err() {
                                    break;
                                }
                            }
                            Err(_) => break,
                        },
                        Err(_) => continue,
                    }
                }
            }
        }
        subscriptions.lock().await.remove(&id);
    });
    Ok(id)
}

#[tauri::command]
async fn nova_unsubscribe_events(
    runtime: tauri::State<'_, DesktopRuntime>,
    id: u64,
) -> Result<(), String> {
    if let Some(cancel) = runtime.subscriptions.lock().await.remove(&id) {
        let _ = cancel.send(());
    }
    Ok(())
}

/// Open the native folder picker so the user can choose where persistent
/// memory lives. Cancelling returns `None`; the frontend keeps the current path.
#[tauri::command]
fn pick_memory_directory() -> Result<Option<String>, String> {
    Ok(rfd::FileDialog::new()
        .pick_folder()
        .map(|path| path.to_string_lossy().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::config::AgentConfig;

    #[tokio::test]
    async fn in_process_requests_use_the_internal_secret() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("nova-desktop-ipc-{stamp}"));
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

        let engine = nova_agent::engine::start(config).await.unwrap();
        let runtime = DesktopRuntime {
            engine,
            next_subscription: AtomicU64::new(1),
            subscriptions: Arc::new(Mutex::new(HashMap::new())),
        };
        let request = build_request(
            &runtime,
            "GET".to_string(),
            "/v1/status".to_string(),
            None,
        )
        .unwrap();
        assert_eq!(
            request.headers()["x-nova-internal"],
            runtime.engine.state().internal_secret
        );
        let response = runtime.engine.router().oneshot(request).await.unwrap();
        assert_eq!(response.status(), 200);
        runtime.engine.shutdown_now().await;
        let _ = std::fs::remove_dir_all(root);
    }
}
