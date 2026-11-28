pub mod api;
pub mod auth;
pub mod config;
pub mod engine;
pub mod events;
pub mod models;
pub mod service;
pub mod state;
pub mod task_runtime;

use std::net::SocketAddr;
use tracing::info;

/// Shared HTTP runtime for the console and headless agent binaries.
/// Product behavior lives in `engine`; this function only binds a listener.
pub async fn run() -> Result<(), String> {
    init_tracing();
    let config = engine::load_config()?;
    let engine = engine::start(config).await?;

    let addr: SocketAddr = format!(
        "{}:{}",
        engine.config().server.host,
        engine.config().server.port
    )
    .parse()
    .map_err(|e| format!("invalid bind address: {e}"))?;
    info!("NOVA agent listening on http://{}", addr);

    // Transport-only layer. Security middleware is added by the dedicated
    // server runtime; standalone desktop does not create this listener.
    let cors = tower_http::cors::CorsLayer::new()
        .allow_origin(tower_http::cors::Any)
        .allow_methods(tower_http::cors::Any)
        .allow_headers(tower_http::cors::Any);
    let app = engine.router().layer(cors);
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| format!("failed to bind {addr}: {e}"))?;

    axum::serve(listener, app)
        .with_graceful_shutdown(engine.clone().graceful_shutdown())
        .await
        .map_err(|e| format!("server error: {e}"))?;

    info!("NOVA agent stopped");
    Ok(())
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
