mod api_ext;
mod client_store;
mod config;
mod permissions;
mod security;
#[cfg(test)]
mod test_support;

use api_ext::ServerState;
use axum::{middleware, routing::get, Router};
use client_store::ClientStore;
use config::ServerConfig;
use nova_platform::fs::write_private_file;
use security::{security_middleware, SecurityContext};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tracing::{error, info};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "nova_server=info,nova_agent=info".into()),
        )
        .try_init()
        .ok();

    if let Err(error) = run().await {
        error!(error = %error, "nova-server failed");
        eprintln!("nova-server: {error}");
        std::process::exit(1);
    }
}

struct Args {
    config_path: PathBuf,
    command: Vec<String>,
}

fn parse_args() -> Result<Args, String> {
    let mut config_path = ServerConfig::default_path()?;
    let mut command = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--config" {
            if let Some(path) = args.next() {
                config_path = PathBuf::from(path);
            }
        } else if let Some(path) = arg.strip_prefix("--config=") {
            config_path = PathBuf::from(path);
        } else {
            command.push(arg);
        }
    }
    Ok(Args {
        config_path,
        command,
    })
}

async fn run() -> Result<(), String> {
    let args = parse_args()?;
    #[cfg(not(windows))]
    if args.config_path.is_relative() {
        return Err(format!(
            "server config {} must be an absolute path on Linux; refusing a current-directory fallback",
            args.config_path.display()
        ));
    }
    if args.command.first().map(String::as_str) == Some("init") {
        return init_config(&args.config_path);
    }
    let (config, config_path) = ServerConfig::load(&args.config_path)?;

    let client_store = Arc::new(ClientStore::new(&config.client_store_path(&config_path))?);
    if args.command.first().map(String::as_str) == Some("clients") {
        return manage_clients(&client_store, &args.command[1..]);
    }

    let bind = config.bind_addr()?;
    let tls = !config.server.tls_cert.trim().is_empty();

    let engine_config_path = config.engine_config_path(&config_path);
    if !engine_config_path.is_file() {
        return Err(format!(
            "engine config {} not found; create it or run 'nova-server init'",
            engine_config_path.display()
        ));
    }
    std::env::set_var("NOVA_AGENT_CONFIG", &engine_config_path);
    let mut engine_config = nova_agent::config::AgentConfig::load_strict()
        .map_err(|e| format!("cannot load engine config: {e}"))?;
    engine_config
        .apply_improvement_overrides()
        .map_err(|e| format!("improvement override failed: {e}"))?;
    // A random legacy token is generated for compatibility but is never
    // accepted by the server transport unless explicitly enabled on loopback.
    // Keep that file beside the server config so a remote server never writes
    // engine credentials into the operator profile's default ~/.nova root.
    engine_config.auth.token = None;
    let engine_token_path = config_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("engine.token");
    engine_config.auth.token_path =
        Some(nova_platform::paths::to_config_string(&engine_token_path)?);

    let engine = nova_agent::engine::start(engine_config).await?;
    let state = ServerState {
        engine: engine.clone(),
        clients: client_store.clone(),
        started_at: std::time::Instant::now(),
    };
    let security = Arc::new(SecurityContext::new(
        config.clone(),
        client_store,
        engine.state().internal_secret.clone(),
        engine.state().token.clone(),
        tls,
    ));

    let server_routes = Router::new()
        .route("/v1/runtime/health", get(api_ext::runtime_health))
        .route("/v1/runtime/ready", get(api_ext::runtime_ready))
        .route("/v1/runtime/dashboard", get(api_ext::runtime_dashboard))
        .route(
            "/v1/clients",
            get(api_ext::list_clients).post(api_ext::create_client),
        )
        .route(
            "/v1/clients/:id/permissions",
            axum::routing::put(api_ext::update_client_permissions),
        )
        .route(
            "/v1/clients/:id/rotate",
            axum::routing::post(api_ext::rotate_client),
        )
        .route(
            "/v1/clients/:id/revoke",
            axum::routing::post(api_ext::revoke_client),
        )
        .route(
            "/v1/clients/:id",
            axum::routing::delete(api_ext::delete_client),
        )
        .route("/v1/developers/manifest", get(api_ext::developer_manifest))
        .with_state(state);

    let app = Router::new()
        .merge(engine.router())
        .merge(server_routes)
        .layer(middleware::from_fn_with_state(
            security,
            security_middleware,
        ));

    info!(
        host = %config.server.host,
        port = config.server.port,
        tls = tls,
        "nova-server listening"
    );

    let result = if tls {
        use axum_server::tls_rustls::RustlsConfig;
        let rustls = match RustlsConfig::from_pem_file(
            config.tls_cert_path(&config_path),
            config.tls_key_path(&config_path),
        )
        .await
        {
            Ok(rustls) => rustls,
            Err(error) => {
                engine.shutdown_now().await;
                return Err(format!("failed to load TLS certificate: {error}"));
            }
        };
        let handle = axum_server::Handle::new();
        let shutdown_handle = handle.clone();
        let shutdown_engine = engine.clone();
        tokio::spawn(async move {
            shutdown_engine.graceful_shutdown().await;
            shutdown_handle.graceful_shutdown(None);
        });
        axum_server::bind_rustls(bind, rustls)
            .handle(handle)
            .serve(app.into_make_service_with_connect_info::<SocketAddr>())
            .await
            .map_err(|e| format!("server error: {e}"))
    } else {
        let listener = match tokio::net::TcpListener::bind(bind).await {
            Ok(listener) => listener,
            Err(error) => {
                engine.shutdown_now().await;
                return Err(format!("failed to bind {bind}: {error}"));
            }
        };
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(engine.clone().graceful_shutdown())
        .await
        .map_err(|e| format!("server error: {e}"))
    };

    let restart = engine.state().restart.clone();
    let service = engine.state().service.clone();
    nova_agent::finalize_engine_run(
        engine,
        result,
        &restart,
        move || nova_agent::restart::ChildSpawner::spawn(service.as_ref()),
        nova_platform::startup::RestartPolicy::default(),
    )
    .await
}

fn init_config(path: &PathBuf) -> Result<(), String> {
    if path.exists() {
        return Err(format!("{} already exists", path.display()));
    }
    let config = ServerConfig::default();
    let text = toml::to_string_pretty(&config)
        .map_err(|e| format!("cannot serialize server config: {e}"))?;
    write_private_file(path, text.as_bytes()).map_err(|e| {
        format!(
            "cannot write server config securely {}: {e}",
            path.display()
        )
    })?;

    let root = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    let agent_path = root.join("nova-agent.toml");
    if !agent_path.exists() {
        let dir = |name: &str| nova_platform::paths::to_config_string(&root.join(name));
        let agent_body = format!(
            "# NOVA engine configuration generated by nova-server init.\n\
             # All persistent data is kept beside this config, never in the user's default ~/.nova.\n\
             [server]\nhost = \"127.0.0.1\"\nport = 8765\n\n\
             [memory]\ndirectory = \"{}\"\n\n\
             [tasks]\ndirectory = \"{}\"\ntrusted_directories = []\n\n\
             [automation]\ndirectory = \"{}\"\n\n\
             [scheduler]\ndirectory = \"{}\"\n\n\
             [events]\ndirectory = \"{}\"\n\n\
             [notifications]\ndirectory = \"{}\"\n\n\
             [improvement]\ndirectory = \"{}\"\n\n\
             [privacy]\ndirectory = \"{}\"\n\n\
             [intelligence]\ndirectory = \"{}\"\n",
            dir("memory")?,
            dir("tasks")?,
            dir("automation")?,
            dir("automation/scheduler")?,
            dir("automation/events")?,
            dir("automation/notifications")?,
            dir("automation/improvement")?,
            dir("automation/privacy")?,
            dir("automation/intelligence")?
        );
        write_private_file(&agent_path, agent_body.as_bytes()).map_err(|e| {
            format!(
                "cannot write generated engine config securely {}: {e}",
                agent_path.display()
            )
        })?;
    }
    info!(path = %path.display(), "wrote server configuration");
    println!("Created {} and {}.", path.display(), agent_path.display());
    println!(
        "Next: nova-server --config {} clients add --name dashboard --permissions status,models,chat,tasks,dashboard,clients",
        path.display()
    );
    Ok(())
}

fn manage_clients(store: &ClientStore, args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("list") => {
            for client in store.list()? {
                println!(
                    "{}\t{}\tpermissions=[{}]\trevoked={}\texpires={:?}",
                    client.id,
                    client.name,
                    client.permissions.names().join(","),
                    client.revoked,
                    client.expires_at
                );
            }
            Ok(())
        }
        Some("add") => {
            let mut name: Option<String> = None;
            let mut permission_names = Vec::new();
            let mut ttl_seconds = None;
            let mut index = 1;
            while index < args.len() {
                match args[index].as_str() {
                    "--name" => {
                        name = args.get(index + 1).cloned();
                        index += 2;
                    }
                    "--permissions" => {
                        let value = args
                            .get(index + 1)
                            .ok_or("clients add --permissions requires a value")?;
                        permission_names = value.split(',').map(str::to_string).collect();
                        index += 2;
                    }
                    "--ttl" => {
                        let value = args
                            .get(index + 1)
                            .ok_or("clients add --ttl requires a value")?;
                        ttl_seconds =
                            Some(value.parse::<i64>().map_err(|e| {
                                format!("invalid clients add --ttl '{value}': {e}")
                            })?);
                        index += 2;
                    }
                    other => return Err(format!("unknown clients add option '{other}'")),
                }
            }
            let name = name.ok_or("clients add requires --name")?;
            if permission_names.is_empty() {
                return Err(
                    "clients add requires --permissions with at least one permission".to_string(),
                );
            }
            let permissions = permissions::ClientPermissions::from_names(&permission_names)?;
            let created = store.create(&name, &permissions, ttl_seconds)?;
            println!("id={}", created.record.id);
            println!("token={}", created.token);
            println!("Store this token now: it is shown once and never written in plaintext.");
            Ok(())
        }
        Some("rotate") => {
            let id = args.get(1).ok_or("clients rotate requires an id")?;
            println!("token={}", store.rotate(id)?);
            println!("Store this token now: the previous token is invalid.");
            Ok(())
        }
        Some("revoke") => {
            let id = args.get(1).ok_or("clients revoke requires an id")?;
            store.revoke(id)?;
            println!("revoked {id}");
            Ok(())
        }
        Some("delete") => {
            let id = args.get(1).ok_or("clients delete requires an id")?;
            store.delete(id)?;
            println!("deleted {id}");
            Ok(())
        }
        Some(other) => Err(format!(
            "unknown clients command '{other}'; expected list|add|rotate|revoke|delete"
        )),
        None => Err("clients requires a subcommand".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempPrivateDir;
    use axum::{
        http::StatusCode,
        middleware,
        routing::{any, get},
    };
    use tower::ServiceExt;

    fn test_context() -> (Arc<SecurityContext>, String, TempPrivateDir) {
        let dir = TempPrivateDir::new("security-store");
        let store = Arc::new(ClientStore::new(&dir.file("clients.sqlite3")).unwrap());
        let permissions = permissions::ClientPermissions {
            status: true,
            ..permissions::ClientPermissions::default()
        };
        let created = store.create("test", &permissions, None).unwrap();
        let context = Arc::new(SecurityContext::new(
            ServerConfig::default(),
            store,
            "engine-secret".to_string(),
            "legacy".to_string(),
            false,
        ));
        (context, created.token, dir)
    }

    fn test_app(context: Arc<SecurityContext>) -> Router {
        Router::new()
            .route("/health", get(|| async { "ok" }))
            .route("/v1/status", get(|| async { "ok" }))
            .route("/v1/events", get(|| async { "ok" }))
            .layer(middleware::from_fn_with_state(context, security_middleware))
    }

    fn request(path: &str, token: Option<&str>) -> axum::http::Request<axum::body::Body> {
        let mut builder = axum::http::Request::builder()
            .uri(path)
            .header("host", "127.0.0.1:8765");
        if let Some(token) = token {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        builder.body(axum::body::Body::empty()).unwrap()
    }

    #[tokio::test]
    async fn public_health_is_available_without_credentials() {
        let (context, _, path) = test_context();
        let response = test_app(context)
            .oneshot(request("/health", None))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        drop(path);
    }

    #[tokio::test]
    async fn protected_routes_require_client_credentials() {
        let (context, _, path) = test_context();
        let response = test_app(context)
            .oneshot(request("/v1/status", None))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        drop(path);
    }

    #[tokio::test]
    async fn valid_client_is_accepted() {
        let (context, token, path) = test_context();
        let response = test_app(context)
            .oneshot(request("/v1/status", Some(&token)))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        drop(path);
    }

    #[tokio::test]
    async fn query_and_body_tokens_are_rejected() {
        let (context, token, path) = test_context();
        let response = test_app(context.clone())
            .oneshot(request(&format!("/v1/status?token={token}"), Some(&token)))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        let mut body_request = request("/v1/status", Some(&token));
        *body_request.body_mut() = axum::body::Body::from(format!("{{\"token\":\"{token}\"}}"));
        let response = test_app(context).oneshot(body_request).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        drop(path);
    }

    #[tokio::test]
    async fn websocket_subprotocol_token_is_accepted() {
        let (context, token, path) = test_context();
        let encoded = hex::encode(token.as_bytes());
        let mut request = request("/v1/events", None);
        request.headers_mut().insert(
            "sec-websocket-protocol",
            axum::http::HeaderValue::from_str(&format!("nova-auth.{encoded}")).unwrap(),
        );
        let response = test_app(context).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        drop(path);
    }

    #[tokio::test]
    async fn host_port_must_match_configured_port() {
        let (context, token, path) = test_context();
        let mut request = request("/v1/status", Some(&token));
        request.headers_mut().insert(
            axum::http::header::HOST,
            axum::http::HeaderValue::from_static("127.0.0.1:9999"),
        );
        let response = test_app(context).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        drop(path);
    }

    #[tokio::test]
    async fn cors_preflight_is_allowed_only_for_accepted_origins() {
        let dir = TempPrivateDir::new("cors-store");
        let store = Arc::new(ClientStore::new(&dir.file("clients.sqlite3")).unwrap());
        let mut config = ServerConfig::default();
        config.server.allowed_origins = vec!["http://dashboard.test".to_string()];
        let context = Arc::new(SecurityContext::new(
            config,
            store,
            "engine-secret".to_string(),
            "legacy".to_string(),
            false,
        ));
        let request = axum::http::Request::builder()
            .method("OPTIONS")
            .uri("/v1/status")
            .header("host", "127.0.0.1:8765")
            .header("origin", "http://dashboard.test")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = test_app(context).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert_eq!(
            response
                .headers()
                .get("access-control-allow-origin")
                .unwrap(),
            "http://dashboard.test"
        );
        drop(dir);
    }

    #[tokio::test]
    async fn unmapped_routes_are_denied() {
        let (context, token, path) = test_context();
        let response = test_app(context)
            .oneshot(request("/v1/new-endpoint", Some(&token)))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        drop(path);
    }

    #[tokio::test]
    async fn host_and_origin_are_validated() {
        let (context, token, path) = test_context();
        let mut bad_host = request("/v1/status", Some(&token));
        bad_host.headers_mut().insert(
            axum::http::header::HOST,
            axum::http::HeaderValue::from_static("evil.example"),
        );
        let response = test_app(context.clone()).oneshot(bad_host).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        let mut bad_origin = request("/v1/status", Some(&token));
        bad_origin.headers_mut().insert(
            axum::http::header::ORIGIN,
            axum::http::HeaderValue::from_static("https://evil.example"),
        );
        let response = test_app(context).oneshot(bad_origin).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        drop(path);
    }

    #[tokio::test]
    async fn missing_client_permission_is_denied() {
        let dir = TempPrivateDir::new("security-permission");
        let store = Arc::new(ClientStore::new(&dir.file("clients.sqlite3")).unwrap());
        let permissions = permissions::ClientPermissions {
            models: true,
            ..permissions::ClientPermissions::default()
        };
        let created = store.create("models-only", &permissions, None).unwrap();
        let context = Arc::new(SecurityContext::new(
            ServerConfig::default(),
            store,
            "engine-secret".to_string(),
            "legacy".to_string(),
            false,
        ));
        let response = test_app(context)
            .oneshot(request("/v1/status", Some(&created.token)))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        drop(dir);
    }

    #[tokio::test]
    async fn oversized_request_body_is_rejected() {
        let dir = TempPrivateDir::new("security-body");
        let store = Arc::new(ClientStore::new(&dir.file("clients.sqlite3")).unwrap());
        let permissions = permissions::ClientPermissions {
            status: true,
            ..permissions::ClientPermissions::default()
        };
        let created = store.create("test", &permissions, None).unwrap();
        let mut config = ServerConfig::default();
        config.security.request_body_limit_bytes = 1024;
        let context = Arc::new(SecurityContext::new(
            config,
            store,
            "engine-secret".to_string(),
            "legacy".to_string(),
            false,
        ));
        let mut body_request = request("/v1/status", Some(&created.token));
        *body_request.body_mut() = axum::body::Body::from("x".repeat(2048));
        let response = test_app(context).oneshot(body_request).await.unwrap();
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
        drop(dir);
    }

    #[tokio::test]
    async fn every_service_control_route_is_denied_before_auth() {
        let dir = TempPrivateDir::new("security-service");
        let store = Arc::new(ClientStore::new(&dir.file("clients.sqlite3")).unwrap());
        let permissions = permissions::ClientPermissions {
            engine_control: true,
            ..permissions::ClientPermissions::default()
        };
        let created = store.create("admin", &permissions, None).unwrap();
        let context = Arc::new(SecurityContext::new(
            ServerConfig::default(),
            store,
            "engine-secret".to_string(),
            "legacy".to_string(),
            false,
        ));
        let paths = [
            "/v1/service/status",
            "/v1/service/install",
            "/v1/service/uninstall",
            "/v1/service/enable",
            "/v1/service/disable",
            "/v1/service/start",
            "/v1/service/stop",
            "/v1/service/restart",
        ];

        for path in paths {
            let app = Router::new()
                .route(path, any(|| async { "service" }))
                .layer(middleware::from_fn_with_state(
                    context.clone(),
                    security_middleware,
                ));
            for token in [None, Some(created.token.as_str())] {
                let response = app.clone().oneshot(request(path, token)).await.unwrap();
                assert_eq!(
                    response.status(),
                    StatusCode::FORBIDDEN,
                    "{path} must be denied before authentication"
                );
            }
        }
        drop(dir);
    }

    #[tokio::test]
    async fn authentication_failures_are_rate_limited() {
        let (context, _, path) = test_context();
        let mut last = StatusCode::OK;
        for _ in 0..12 {
            let response = test_app(context.clone())
                .oneshot(request("/v1/status", Some("wrong-token")))
                .await
                .unwrap();
            last = response.status();
        }
        assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
        drop(path);
    }
}
