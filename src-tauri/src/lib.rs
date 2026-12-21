use axum::{
    body::{to_bytes, Body},
    http::{Method, Request, Uri},
};
use nova_agent::{engine::EngineHandle, restart::ChildSpawner};
use nova_platform::startup::RestartPolicy;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tauri::{ipc::Channel, Manager, WindowEvent};
use tokio::sync::{oneshot, Mutex};
use tower::ServiceExt;

mod app_icon;
mod updates;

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

/// Structured result of the native folder picker. Cancellation is distinct
/// from failure so the UI can keep the current path without hiding a real
/// desktop-integration error.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "snake_case")]
enum FolderPickerOutcome {
    Selected { path: String },
    Cancelled,
    Failed { kind: &'static str, message: String },
}

/// Structured result of the native clipboard fallback. Messages are fixed
/// strings; clipboard contents are never returned or logged.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "snake_case")]
enum ClipboardOutcome {
    Copied,
    Failed { kind: &'static str, message: String },
}

const MAX_CLIPBOARD_TEXT_BYTES: usize = 4096;

fn folder_picker_outcome(path: Option<&std::path::Path>) -> FolderPickerOutcome {
    match path {
        None => FolderPickerOutcome::Cancelled,
        Some(path) => match path.to_str() {
            Some(value) if !value.is_empty() => FolderPickerOutcome::Selected {
                path: value.to_owned(),
            },
            _ => FolderPickerOutcome::Failed {
                kind: "invalid_path",
                message: "The selected directory path could not be represented as UTF-8."
                    .to_string(),
            },
        },
    }
}

fn validate_clipboard_text(text: &str) -> Result<(), ClipboardOutcome> {
    if text.is_empty() {
        return Err(ClipboardOutcome::Failed {
            kind: "empty_text",
            message: "There is no text to copy.".to_string(),
        });
    }
    if text.len() > MAX_CLIPBOARD_TEXT_BYTES {
        return Err(ClipboardOutcome::Failed {
            kind: "text_too_long",
            message: "The text is too long to copy to the clipboard.".to_string(),
        });
    }
    Ok(())
}

/// Shared desktop finalization. Only the single desktop lifecycle task calls
/// this, and `finalize_engine_run()` consumes the pending request so repeated
/// shutdown paths cannot spawn a second restart.
async fn finalize_desktop_engine<S: ChildSpawner>(
    engine: Arc<EngineHandle>,
    spawner: S,
    policy: RestartPolicy,
) -> Result<(), String> {
    let restart = engine.state().restart.clone();
    nova_agent::finalize_engine_run(engine, Ok(()), &restart, spawner, policy).await
}

/// Outcome of starting the embedded engine. A launcher-started app has no
/// terminal, so a failed start must reach the window instead of aborting
/// before it opens.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "snake_case")]
enum EngineStartup {
    Running,
    Failed {
        message: String,
        config_path: Option<String>,
    },
}

/// Last engine start result. `DesktopRuntime` is only managed once a start
/// succeeds, so commands that need the engine fail cleanly until then.
struct StartupState {
    status: std::sync::Mutex<EngineStartup>,
    attempt: Mutex<()>,
}

/// Start the in-process engine and register it with the app. Safe to call
/// again after a failure (the Retry button); a running engine is left alone.
async fn start_engine(app: &tauri::AppHandle) -> Result<(), String> {
    if app.try_state::<DesktopRuntime>().is_some() {
        return Ok(());
    }
    let data_dir = app
        .path()
        .app_data_dir()
        .map_err(|error| format!("cannot locate the app data folder: {error}"))?;
    let explicit_config = std::env::var_os("NOVA_AGENT_CONFIG");
    if let Some(path) = user_config_override(explicit_config.as_deref(), &data_dir) {
        nova_agent::config::AgentConfig::validate_file(&path)
            .map_err(|error| format!("explicit config error: {error}"))?;
    } else {
        tighten_webview_data_dir(&data_dir);
        nova_platform::fs::ensure_private_dir(&data_dir)
            .map_err(|error| format!("cannot prepare {}: {error}", data_dir.display()))?;
        std::env::set_var("NOVA_AGENT_CONFIG", data_dir.join("nova-agent.toml"));
    }
    let config = nova_agent::engine::load_config()?;
    let engine = nova_agent::engine::start(config).await?;
    // Desktop has no HTTP server future to drive graceful shutdown, so
    // one lifecycle task owns OS/internal shutdown finalization. The
    // restart route, window close and OS signals all feed this task;
    // it exits the app only after cleanup and any bounded restart.
    let lifecycle_engine = engine.clone();
    let service = engine.state().service.clone();
    let lifecycle_app = app.clone();
    tauri::async_runtime::spawn(async move {
        lifecycle_engine.clone().graceful_shutdown().await;
        let spawner = move || ChildSpawner::spawn(service.as_ref());
        if let Err(error) =
            finalize_desktop_engine(lifecycle_engine, spawner, RestartPolicy::default()).await
        {
            eprintln!("nova-desktop restart finalization failed: {error}");
        }
        lifecycle_app.exit(0);
    });
    app.manage(DesktopRuntime {
        engine,
        next_subscription: AtomicU64::new(1),
        subscriptions: Arc::new(Mutex::new(HashMap::new())),
    });
    Ok(())
}

/// The config path the user chose with `NOVA_AGENT_CONFIG`, if any.
///
/// The desktop app sets that variable itself to the default file in its data
/// folder, and it is inherited by a Retry in the same process and by the
/// child NOVA starts when it restarts (after an update or a settings change).
/// That default may not exist yet, since it is written on the first settings
/// change, so it is not treated as a user override: only an override must
/// already exist.
fn user_config_override(
    env_value: Option<&std::ffi::OsStr>,
    data_dir: &std::path::Path,
) -> Option<std::path::PathBuf> {
    let path = std::path::PathBuf::from(env_value?);
    (path != data_dir.join("nova-agent.toml")).then_some(path)
}

/// On Linux, WebKitGTK creates the app data folder (for its own cache and
/// storage) with the default umask, often before the engine starts. The
/// engine then rejects the 0755 folder as insecure, failing every first
/// launch. Tighten that one folder to 0700 first. This only ever removes
/// access, skips symlinks, and chmod fails for a folder owned by someone
/// else, so `ensure_private_dir` still rejects anything not ours.
fn tighten_webview_data_dir(dir: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = std::fs::symlink_metadata(dir) {
            if metadata.is_dir() && metadata.permissions().mode() & 0o077 != 0 {
                let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
            }
        }
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// Bring the existing main window to the front for a repeated launch.
fn focus_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn startup_outcome(result: Result<(), String>) -> EngineStartup {
    match result {
        Ok(()) => EngineStartup::Running,
        Err(message) => EngineStartup::Failed {
            message,
            config_path: std::env::var_os("NOVA_AGENT_CONFIG")
                .map(|path| std::path::PathBuf::from(path).display().to_string()),
        },
    }
}

async fn attempt_engine_start(app: &tauri::AppHandle) -> EngineStartup {
    let state = app.state::<StartupState>();
    // Serialize attempts so a double-clicked Retry cannot start two engines.
    let _guard = state.attempt.lock().await;
    let outcome = startup_outcome(start_engine(app).await);
    if let EngineStartup::Failed { message, .. } = &outcome {
        eprintln!("nova-desktop: engine failed to start: {message}");
    }
    *state.status.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = outcome.clone();
    outcome
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Must be the first plugin: a second launch (for example clicking NOVA
        // in the app launcher again) exits here before it can start a second
        // engine, and the running copy brings its window forward instead.
        // Without it, GTK's app-ID activation made Tauri recreate the `main`
        // window in the running process and abort.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            focus_main_window(app);
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            nova_agent::init_tracing();
            app.manage(StartupState {
                status: std::sync::Mutex::new(EngineStartup::Running),
                attempt: Mutex::new(()),
            });
            // Never abort setup on an engine error: the window must still
            // open so the startup screen can show what went wrong.
            let handle = app.handle().clone();
            tauri::async_runtime::block_on(attempt_engine_start(&handle));
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let app = window.app_handle().clone();
                tauri::async_runtime::spawn(async move {
                    // Signal the single lifecycle task instead of finalizing
                    // here. It performs cleanup and any bounded restart before
                    // calling `exit(0)`, so a restart request cannot be lost.
                    if let Some(runtime) = app.try_state::<DesktopRuntime>() {
                        let _ = runtime.engine.shutdown_sender().try_send(());
                    } else {
                        app.exit(0);
                    }
                });
            }
        })
        .invoke_handler(tauri::generate_handler![
            nova_request,
            nova_stream,
            nova_events,
            nova_unsubscribe_events,
            nova_engine_startup,
            nova_retry_engine_startup,
            pick_memory_directory,
            copy_text_to_clipboard,
            updates::nova_update_check,
            updates::nova_update_install,
            app_icon::nova_set_app_icon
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
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("x-nova-internal", secret.as_str());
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

/// Report whether the embedded engine started, for the startup screen.
#[tauri::command]
fn nova_engine_startup(startup: tauri::State<'_, StartupState>) -> EngineStartup {
    startup
        .status
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// Try to start the engine again after a failed start.
#[tauri::command]
async fn nova_retry_engine_startup(app: tauri::AppHandle) -> Result<EngineStartup, String> {
    Ok(attempt_engine_start(&app).await)
}

/// Open the native folder picker with the main window as its parent so KDE and
/// Wayland can associate the dialog correctly. The result is structured so the
/// frontend can distinguish cancellation from a real integration failure.
#[tauri::command]
fn pick_memory_directory(window: tauri::Window) -> FolderPickerOutcome {
    let picked = rfd::FileDialog::new().set_parent(&window).pick_folder();
    folder_picker_outcome(picked.as_deref())
}

/// Native clipboard fallback for WebViews where `navigator.clipboard` is not
/// available or is rejected (for example under a custom Tauri origin).
#[tauri::command]
fn copy_text_to_clipboard(text: String) -> ClipboardOutcome {
    if let Err(outcome) = validate_clipboard_text(&text) {
        return outcome;
    }
    let mut clipboard = match arboard::Clipboard::new() {
        Ok(clipboard) => clipboard,
        Err(_) => {
            return ClipboardOutcome::Failed {
                kind: "clipboard_unavailable",
                message: "The system clipboard could not be opened.".to_string(),
            }
        }
    };
    match clipboard.set_text(text) {
        Ok(()) => ClipboardOutcome::Copied,
        Err(_) => ClipboardOutcome::Failed {
            kind: "clipboard_write_failed",
            message: "The system clipboard rejected the copy.".to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::{
        config::AgentConfig,
        restart::{RestartError, RestartProcess},
        service::InstanceGuard,
    };
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

    struct AliveProcess;

    impl RestartProcess for AliveProcess {
        fn is_running(&mut self) -> Result<bool, String> {
            Ok(true)
        }
    }

    struct CountingSpawner {
        attempts: Arc<AtomicUsize>,
    }

    impl ChildSpawner for CountingSpawner {
        fn spawn(&self) -> Result<Box<dyn RestartProcess>, RestartError> {
            self.attempts.fetch_add(1, AtomicOrdering::SeqCst);
            Ok(Box::new(AliveProcess))
        }
    }

    #[test]
    fn own_default_config_path_is_not_a_user_override() {
        let data_dir = std::path::Path::new("/home/ada/.local/share/com.nova.app");
        let default = data_dir.join("nova-agent.toml");
        // Inherited after a restart or seen again on Retry: not an override,
        // so a missing default file is fine.
        assert_eq!(
            user_config_override(Some(default.as_os_str()), data_dir),
            None
        );
        assert_eq!(user_config_override(None, data_dir), None);
        // A path the user chose stays an override and must exist.
        let custom = std::path::Path::new("/srv/nova/agent.toml");
        assert_eq!(
            user_config_override(Some(custom.as_os_str()), data_dir),
            Some(custom.to_path_buf())
        );
    }

    fn isolated_config(root: &std::path::Path) -> AgentConfig {
        let mut config = AgentConfig::default();
        config.auth.token_path = Some(root.join("agent.token").to_string_lossy().to_string());
        config.memory.directory = Some(root.join("memory").to_string_lossy().to_string());
        config.tasks.directory = Some(root.join("tasks").to_string_lossy().to_string());
        config.automation.directory = Some(root.join("automation").to_string_lossy().to_string());
        config.scheduler.directory = Some(root.join("scheduler").to_string_lossy().to_string());
        config.events.directory = Some(root.join("events").to_string_lossy().to_string());
        config.notifications.directory =
            Some(root.join("notifications").to_string_lossy().to_string());
        config.improvement.directory = Some(root.join("improvement").to_string_lossy().to_string());
        config.privacy.directory = Some(root.join("privacy").to_string_lossy().to_string());
        config.intelligence.directory =
            Some(root.join("intelligence").to_string_lossy().to_string());
        config
    }

    #[tokio::test]
    async fn in_process_requests_use_the_internal_secret() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("nova-desktop-ipc-{stamp}"));
        nova_platform::fs::ensure_private_dir(&root).unwrap();

        let config = isolated_config(&root);

        let engine = nova_agent::engine::start(config).await.unwrap();
        let runtime = DesktopRuntime {
            engine,
            next_subscription: AtomicU64::new(1),
            subscriptions: Arc::new(Mutex::new(HashMap::new())),
        };
        let request =
            build_request(&runtime, "GET".to_string(), "/v1/status".to_string(), None).unwrap();
        assert_eq!(
            request.headers()["x-nova-internal"],
            runtime.engine.state().internal_secret
        );
        let response = runtime.engine.router().oneshot(request).await.unwrap();
        assert_eq!(response.status(), 200);
        runtime.engine.shutdown_now().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn desktop_finalization_runs_one_bounded_restart_per_request() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("nova-desktop-restart-{stamp}"));
        nova_platform::fs::ensure_private_dir(&root).unwrap();
        let config = isolated_config(&root);
        let engine = nova_agent::engine::start(config.clone()).await.unwrap();
        // The desktop shell keeps a managed Arc alive while finalization runs.
        let managed = engine.clone();
        let restart = engine.state().restart.clone();
        restart.request();
        let attempts = Arc::new(AtomicUsize::new(0));
        let policy = RestartPolicy::bounded(1, 0).unwrap();

        finalize_desktop_engine(
            engine,
            CountingSpawner {
                attempts: attempts.clone(),
            },
            policy,
        )
        .await
        .unwrap();
        finalize_desktop_engine(
            managed.clone(),
            CountingSpawner {
                attempts: attempts.clone(),
            },
            policy,
        )
        .await
        .unwrap();

        assert_eq!(attempts.load(AtomicOrdering::SeqCst), 1);
        assert!(
            InstanceGuard::acquire(&config).is_ok(),
            "desktop finalization must hand off locks before restart"
        );
        managed.shutdown_now().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn engine_startup_serializes_for_the_startup_screen() {
        assert_eq!(startup_outcome(Ok(())), EngineStartup::Running);
        assert_eq!(
            serde_json::to_value(EngineStartup::Running).unwrap(),
            serde_json::json!({ "status": "running" })
        );
        match startup_outcome(Err("lock held by another NOVA".to_string())) {
            EngineStartup::Failed { message, .. } => {
                assert_eq!(message, "lock held by another NOVA")
            }
            other => panic!("expected failure, got {other:?}"),
        }
        let failed = EngineStartup::Failed {
            message: "boom".to_string(),
            config_path: Some("/tmp/nova-agent.toml".to_string()),
        };
        assert_eq!(
            serde_json::to_value(failed).unwrap(),
            serde_json::json!({
                "status": "failed",
                "message": "boom",
                "config_path": "/tmp/nova-agent.toml"
            })
        );
    }

    #[cfg(unix)]
    #[test]
    fn webview_data_dir_is_tightened_but_symlinks_are_not_followed() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &std::path::Path| {
            std::fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
        };
        let root = std::env::temp_dir().join(format!(
            "nova-desktop-perm-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let dir = root.join("com.nova.app");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        tighten_webview_data_dir(&dir);
        assert_eq!(mode(&dir), 0o700);
        nova_platform::fs::ensure_private_dir(&dir).expect("tightened dir is accepted");

        let target = root.join("elsewhere");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755)).unwrap();
        let link = root.join("linked");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        tighten_webview_data_dir(&link);
        assert_eq!(mode(&target), 0o755, "symlink target must not be changed");

        tighten_webview_data_dir(&root.join("missing"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn folder_picker_distinguishes_selection_cancellation_and_failure() {
        assert_eq!(
            folder_picker_outcome(Some(std::path::Path::new("/tmp/nova-memory"))),
            FolderPickerOutcome::Selected {
                path: "/tmp/nova-memory".to_string(),
            }
        );
        assert_eq!(folder_picker_outcome(None), FolderPickerOutcome::Cancelled);

        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let invalid = std::ffi::OsStr::from_bytes(&[0xff]);
            assert_eq!(
                folder_picker_outcome(Some(std::path::Path::new(invalid))),
                FolderPickerOutcome::Failed {
                    kind: "invalid_path",
                    message: "The selected directory path could not be represented as UTF-8."
                        .to_string(),
                }
            );
        }
    }

    #[test]
    fn clipboard_validation_never_accepts_empty_or_oversized_text() {
        assert!(validate_clipboard_text("token").is_ok());
        assert_eq!(
            validate_clipboard_text(""),
            Err(ClipboardOutcome::Failed {
                kind: "empty_text",
                message: "There is no text to copy.".to_string(),
            })
        );
        assert_eq!(
            validate_clipboard_text(&"x".repeat(MAX_CLIPBOARD_TEXT_BYTES + 1)),
            Err(ClipboardOutcome::Failed {
                kind: "text_too_long",
                message: "The text is too long to copy to the clipboard.".to_string(),
            })
        );
    }

    #[test]
    fn desktop_integration_outcomes_serialize_with_explicit_status() {
        let selected = serde_json::to_value(folder_picker_outcome(Some(std::path::Path::new(
            "/tmp/nova-memory",
        ))))
        .unwrap();
        assert_eq!(selected["status"], "selected");
        assert_eq!(selected["path"], "/tmp/nova-memory");

        let copied = serde_json::to_value(ClipboardOutcome::Copied).unwrap();
        assert_eq!(copied["status"], "copied");
    }
}
