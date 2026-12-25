pub mod api;
pub mod auth;
pub mod config;
pub mod conversations;
pub mod engine;
pub mod events;
pub mod model_guide;
pub mod models;
pub mod providers;
pub mod restart;
pub mod service;
pub mod state;
pub mod task_runtime;

use nova_platform::startup::RestartPolicy;
use std::net::SocketAddr;
use std::sync::Arc;
use tracing::{info, warn};

/// Shared HTTP runtime for the console and headless agent binaries.
/// Product behavior lives in `engine`; this function only binds a listener.
pub async fn run() -> Result<(), String> {
    init_tracing();
    let config = engine::load_config()?;
    let addr: SocketAddr = format!("{}:{}", config.server.host, config.server.port)
        .parse()
        .map_err(|e| format!("invalid bind address: {e}"))?;
    let engine = engine::start(config).await?;

    info!("NOVA agent listening on http://{}", addr);

    // Transport-only layer. Security middleware is added by the dedicated
    // server runtime; standalone desktop does not create this listener.
    let app = engine.router().layer(cors_layer());
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(error) => {
            // The engine already owns locks and background loops. Never leave
            // them running when the transport cannot be started.
            engine.shutdown_now().await;
            return Err(format!("failed to bind {addr}: {error}"));
        }
    };

    let result = axum::serve(listener, app)
        .with_graceful_shutdown(engine.clone().graceful_shutdown())
        .await
        .map_err(|e| format!("server error: {e}"));

    let restart = engine.state().restart.clone();
    let service = engine.state().service.clone();
    finalize_engine_run(
        engine,
        result,
        &restart,
        move || restart::ChildSpawner::spawn(service.as_ref()),
        RestartPolicy::default(),
    )
    .await
}

/// Browser origins allowed to call the legacy agent listener cross-origin:
/// the Tauri webview origins and the Vite dev server (`vite.config.ts`).
/// Exact literals only; never `*` or `null` (see docs/security.md).
pub const ALLOWED_CORS_ORIGINS: &[&str] = &[
    "tauri://localhost",
    "http://tauri.localhost",
    "https://tauri.localhost",
    "http://localhost:1420",
    "http://127.0.0.1:1420",
];

/// CORS for the agent listener. Any other website gets no CORS headers, so
/// the browser blocks it from reading responses even if it holds a token.
pub fn cors_layer() -> tower_http::cors::CorsLayer {
    use axum::http::{header, HeaderName, HeaderValue, Method};
    let origins = ALLOWED_CORS_ORIGINS
        .iter()
        .map(|origin| HeaderValue::from_static(origin))
        .collect::<Vec<_>>();
    tower_http::cors::CorsLayer::new()
        .allow_origin(origins)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            header::ACCEPT,
            HeaderName::from_static("sec-websocket-protocol"),
        ])
}

/// Common finalization for every transport. A post-bind serve error must run
/// the same explicit engine cleanup as a graceful stop; dropping the handle is
/// not a lifecycle guarantee.
pub async fn finish_engine_run(
    engine: Arc<engine::EngineHandle>,
    result: Result<(), String>,
) -> Result<(), String> {
    match result {
        Ok(()) => {
            info!("NOVA agent stopped");
            Ok(())
        }
        Err(error) => {
            engine.shutdown_now().await;
            Err(error)
        }
    }
}

/// Runtime-owned restart finalization. Cleanup and lock release happen before
/// the bounded restart is awaited, so the restart cannot be cancelled by the
/// shutdown it requested and cannot race the old instance's locks.
pub async fn finalize_engine_run<S: restart::ChildSpawner>(
    engine: Arc<engine::EngineHandle>,
    result: Result<(), String>,
    restart_controller: &restart::RestartController,
    spawner: S,
    policy: RestartPolicy,
) -> Result<(), String> {
    let serve_result = match result {
        Ok(()) => Ok(()),
        Err(error) => {
            engine.shutdown_now().await;
            Err(error)
        }
    };

    if restart_controller.take() {
        let event_sender = engine.events().clone();
        // A graceful transport stop may have already cleaned up; this call is
        // idempotent and guarantees completion before locks are handed off.
        engine.shutdown_now().await;
        // Do not rely on dropping this Arc to release locks: TLS watchers and
        // the Tauri-managed handle can outlive the transport future.
        engine.release_instance_locks().await;
        drop(engine);

        match restart::RestartRunner::new(spawner, policy).run().await {
            restart::RestartOutcome::Started { attempts } => {
                let message = format!("NOVA agent restarted on attempt {attempts}");
                info!(message);
                let _ = event_sender.send(events::AgentEvent::new("agent.restarted", message));
            }
            restart::RestartOutcome::Failed { attempts, error } => {
                let message =
                    format!("NOVA agent restart failed after {attempts} bounded attempts: {error}");
                warn!(message);
                let _ = event_sender.send(events::AgentEvent::new("agent.restart_failed", message));
            }
        }
    }

    serve_result
}

pub fn init_tracing() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "nova_agent=info,tower_http=info".into()),
        )
        .try_init()
        .ok();
}
