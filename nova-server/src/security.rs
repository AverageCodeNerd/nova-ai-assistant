use crate::client_store::{AuthError, ClientStore};
use crate::config::{is_loopback_host, ServerConfig};
use crate::permissions::{has_permission, required_permission};
use axum::{
    body::{to_bytes, Body},
    extract::{Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use nova_agent::api::events::EventAuthGuard;
use serde_json::Value;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;

pub struct SecurityContext {
    pub config: ServerConfig,
    pub clients: Arc<ClientStore>,
    pub engine_secret: String,
    pub legacy_token: String,
    pub tls: bool,
    rate: Mutex<HashMap<IpAddr, RateState>>,
}

#[derive(Clone, Copy)]
struct RateState {
    failures: u32,
    locked_until: Option<Instant>,
}

impl SecurityContext {
    pub fn new(
        config: ServerConfig,
        clients: Arc<ClientStore>,
        engine_secret: String,
        legacy_token: String,
        tls: bool,
    ) -> Self {
        Self {
            config,
            clients,
            engine_secret,
            legacy_token,
            tls,
            rate: Mutex::new(HashMap::new()),
        }
    }

    fn peer(&self, request: &Request) -> IpAddr {
        request
            .extensions()
            .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
            .map(|info| info.0.ip())
            .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
    }

    /// Returns remaining lockout time and clears expired state so a single
    /// later failure cannot immediately re-arm the same lockout.
    fn check_lockout(&self, peer: IpAddr) -> Option<Duration> {
        let mut rate = match self.rate.lock() {
            Ok(rate) => rate,
            Err(_) => return None,
        };
        let state = rate.get_mut(&peer)?;
        let until = state.locked_until?;
        match until.checked_duration_since(Instant::now()) {
            Some(remaining) => Some(remaining),
            None => {
                state.failures = 0;
                state.locked_until = None;
                None
            }
        }
    }

    fn record_failure(&self, peer: IpAddr) {
        let mut rate = match self.rate.lock() {
            Ok(rate) => rate,
            Err(_) => return,
        };
        let state = rate.entry(peer).or_insert(RateState {
            failures: 0,
            locked_until: None,
        });
        if let Some(until) = state.locked_until {
            if until <= Instant::now() {
                state.failures = 0;
                state.locked_until = None;
            }
        }
        state.failures = state.failures.saturating_add(1);
        if state.failures >= self.config.security.auth_failures_before_lockout {
            state.locked_until = Some(
                Instant::now() + Duration::from_secs(self.config.security.auth_lockout_seconds),
            );
        }
    }

    fn record_success(&self, peer: IpAddr) {
        if let Ok(mut rate) = self.rate.lock() {
            rate.remove(&peer);
        }
    }
}

/// Transport security for every HTTP request: size and payload validation,
/// Host/Origin checks, per-client authentication, permission enforcement, and
/// injection of the in-process engine secret only after authorization.
pub async fn security_middleware(
    State(context): State<Arc<SecurityContext>>,
    request: Request,
    next: Next,
) -> Response {
    let peer = context.peer(&request);
    let method = request.method().to_string();
    let path = request.uri().path().to_string();
    let query = request.uri().query().unwrap_or_default().to_string();

    // A dashboard must never own or stop an independent server. This check is
    // deliberately ahead of authentication and lockout.
    if path.starts_with("/v1/service/") {
        return (
            StatusCode::FORBIDDEN,
            "service control is not available through the server API; manage the server process explicitly",
        )
            .into_response();
    }

    if !valid_host(&context.config, &request) {
        return (StatusCode::BAD_REQUEST, "unaccepted Host header").into_response();
    }
    let cors_origin = match request
        .headers()
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
    {
        Some(origin) => {
            let origin = normalize_origin(origin);
            if !origin_is_allowed(&context.config, &request, context.tls, &origin) {
                return (StatusCode::FORBIDDEN, "unaccepted Origin header").into_response();
            }
            Some(origin)
        }
        None => None,
    };

    if has_token_query(&query) {
        return (StatusCode::BAD_REQUEST, "tokens must not be placed in URLs").into_response();
    }

    let (mut parts, body) = request.into_parts();
    let limit = context.config.security.request_body_limit_bytes;
    let bytes = match to_bytes(body, limit.saturating_add(1)).await {
        Ok(bytes) => bytes,
        Err(_) => return (StatusCode::PAYLOAD_TOO_LARGE, "request body too large").into_response(),
    };
    if bytes.len() > limit {
        return (StatusCode::PAYLOAD_TOO_LARGE, "request body too large").into_response();
    }
    if !bytes.is_empty() {
        match serde_json::from_slice::<Value>(&bytes) {
            Ok(value) if body_has_token_key(&value) => {
                return (
                    StatusCode::BAD_REQUEST,
                    "tokens must not be placed in request bodies",
                )
                    .into_response();
            }
            _ => {}
        }
    }

    // Preflight is unauthenticated, but only for an explicitly accepted Origin.
    if method == "OPTIONS" {
        if let Some(origin) = cors_origin {
            let mut response = StatusCode::NO_CONTENT.into_response();
            apply_cors(&mut response, &origin);
            response.headers_mut().insert(
                "access-control-allow-methods",
                HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE, OPTIONS"),
            );
            response.headers_mut().insert(
                "access-control-allow-headers",
                HeaderValue::from_static("authorization, content-type, x-nova-internal"),
            );
            response
                .headers_mut()
                .insert("access-control-max-age", HeaderValue::from_static("600"));
            return response;
        }
        return StatusCode::NO_CONTENT.into_response();
    }

    let public = required_permission(&method, &path).is_none();
    if !public {
        if let Some(remaining) = context.check_lockout(peer) {
            let mut response = (
                StatusCode::TOO_MANY_REQUESTS,
                "authentication temporarily locked",
            )
                .into_response();
            let seconds = remaining.as_secs().max(1);
            if let Ok(value) = HeaderValue::from_str(&seconds.to_string()) {
                response.headers_mut().insert("retry-after", value);
            }
            if let Some(origin) = &cors_origin {
                apply_cors(&mut response, origin);
            }
            return response;
        }

        let bearer = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);

        // Browsers cannot set Authorization on a WebSocket handshake; the
        // dashboard sends the credential as a nova-auth.<hex-token> protocol.
        let websocket = websocket_token(&parts.headers, &path);
        let token = match bearer.or(websocket) {
            Some(token) => token,
            None => {
                context.record_failure(peer);
                let response =
                    (StatusCode::UNAUTHORIZED, "missing bearer credential").into_response();
                return with_cors(response, cors_origin.as_deref());
            }
        };

        let host_is_loopback = parts
            .headers
            .get(header::HOST)
            .and_then(|value| value.to_str().ok())
            .and_then(split_authority)
            .map(|(name, _)| is_loopback_host(&name))
            .unwrap_or(false);
        let legacy_valid = context.config.security.legacy_loopback_token
            && peer.is_loopback()
            && !context.tls
            && host_is_loopback
            && bool::from(token.as_bytes().ct_eq(context.legacy_token.as_bytes()));

        let mut authenticated_client: Option<(String, String)> = None;
        let permissions = if legacy_valid {
            // Explicit opt-in only, never for remote binds.
            crate::permissions::ClientPermissions {
                status: true,
                models: true,
                chat: true,
                memory_read: true,
                memory_write: true,
                tasks: true,
                execute: true,
                approvals: true,
                config: true,
                clients: true,
                dashboard: true,
                engine_control: true,
                providers: true,
            }
        } else {
            match context.clients.authenticate(&token) {
                Ok((record, permissions)) => {
                    authenticated_client = Some((record.id, token.clone()));
                    permissions
                }
                Err(AuthError::Invalid) => {
                    context.record_failure(peer);
                    let response = (StatusCode::UNAUTHORIZED, "invalid credential").into_response();
                    return with_cors(response, cors_origin.as_deref());
                }
                Err(AuthError::Revoked) => {
                    context.record_failure(peer);
                    let response = (StatusCode::UNAUTHORIZED, "credential revoked").into_response();
                    return with_cors(response, cors_origin.as_deref());
                }
                Err(AuthError::Expired) => {
                    context.record_failure(peer);
                    let response = (StatusCode::UNAUTHORIZED, "credential expired").into_response();
                    return with_cors(response, cors_origin.as_deref());
                }
            }
        };

        if let Some(required) = required_permission(&method, &path) {
            if !has_permission(&permissions, required) {
                let response = (
                    StatusCode::FORBIDDEN,
                    format!("client permission '{required}' required"),
                )
                    .into_response();
                return with_cors(response, cors_origin.as_deref());
            }
        }
        context.record_success(peer);
        parts.extensions.insert(permissions);
        if path == "/v1/events" {
            if let Some((id, credential)) = authenticated_client {
                let clients = context.clients.clone();
                parts
                    .extensions
                    .insert(EventAuthGuard::new(Arc::new(move || {
                        clients.is_credential_current(&id, &credential)
                    })));
            }
        }
    }

    if let Ok(value) = HeaderValue::from_str(&context.engine_secret) {
        parts.headers.insert("x-nova-internal", value);
    }
    parts.headers.remove(header::AUTHORIZATION);
    // Keep Sec-WebSocket-Protocol intact: the WebSocket upgrade must echo the
    // dashboard's chosen subprotocol or browsers reject the handshake. The
    // credential was already validated above and is never logged here.

    let request = Request::from_parts(parts, Body::from(bytes));
    let mut response = next.run(request).await;
    if let Some(origin) = &cors_origin {
        apply_cors(&mut response, origin);
    }
    response
}

fn with_cors(mut response: Response, origin: Option<&str>) -> Response {
    if let Some(origin) = origin {
        apply_cors(&mut response, origin);
    }
    response
}

fn apply_cors(response: &mut Response, origin: &str) {
    if let Ok(value) = HeaderValue::from_str(origin) {
        response
            .headers_mut()
            .insert("access-control-allow-origin", value);
    }
    response
        .headers_mut()
        .insert("vary", HeaderValue::from_static("Origin"));
    response.headers_mut().insert(
        "access-control-allow-credentials",
        HeaderValue::from_static("true"),
    );
}

fn websocket_token(headers: &HeaderMap, path: &str) -> Option<String> {
    if path != "/v1/events" {
        return None;
    }
    let value = headers.get("sec-websocket-protocol")?.to_str().ok()?;
    value
        .split(',')
        .filter_map(|protocol| protocol.trim().strip_prefix("nova-auth."))
        .find_map(|encoded| {
            let bytes = hex::decode(encoded).ok()?;
            String::from_utf8(bytes).ok()
        })
}

fn has_token_query(query: &str) -> bool {
    query.split('&').any(|part| {
        let key = part.split_once('=').map(|(key, _)| key).unwrap_or(part);
        key.eq_ignore_ascii_case("token")
    })
}

fn body_has_token_key(value: &Value) -> bool {
    match value {
        Value::Object(map) => map
            .iter()
            .any(|(key, value)| key.eq_ignore_ascii_case("token") || body_has_token_key(value)),
        Value::Array(values) => values.iter().any(body_has_token_key),
        _ => false,
    }
}

pub(crate) fn split_authority(value: &str) -> Option<(String, Option<String>)> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if let Some(rest) = value.strip_prefix('[') {
        let end = rest.find(']')?;
        let name = rest[..end].to_string();
        let suffix = &rest[end + 1..];
        if suffix.is_empty() {
            return Some((name, None));
        }
        let port = suffix.strip_prefix(':')?;
        if port.is_empty() || !port.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        return Some((name, Some(port.to_string())));
    }
    if let Some((name, port)) = value.rsplit_once(':') {
        if name.contains(':') {
            // Unbracketed IPv6 literal; treat as a name with no port.
            return Some((value.to_string(), None));
        }
        if port.is_empty() || !port.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        return Some((name.to_string(), Some(port.to_string())));
    }
    Some((value.to_string(), None))
}

// HTTP/1.1 sends the authority in Host. HTTP/2 carries the same value in the
// :authority pseudo-header, which hyper exposes through the request URI. Accept
// either form, but apply the same exact allowlist and port checks to both.
fn request_authority(request: &Request) -> Option<(String, Option<String>)> {
    if let Some(host) = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .and_then(split_authority)
    {
        return Some(host);
    }
    request
        .uri()
        .authority()
        .and_then(|authority| split_authority(&authority.to_string()))
}

fn valid_host(config: &ServerConfig, request: &Request) -> bool {
    let host = match request_authority(request) {
        Some(host) => host,
        None => return false,
    };
    let expected_port = config.server.port.to_string();
    if host
        .1
        .as_deref()
        .map(|port| port != expected_port)
        .unwrap_or(false)
    {
        return false;
    }
    config
        .server
        .allowed_hosts
        .iter()
        .any(|allowed| match split_authority(allowed) {
            Some((name, port)) => {
                if port
                    .as_deref()
                    .map(|port| port != expected_port)
                    .unwrap_or(false)
                {
                    return false;
                }
                name.eq_ignore_ascii_case(&host.0)
            }
            None => false,
        })
}

fn normalize_origin(origin: &str) -> String {
    origin.trim().trim_end_matches('/').to_ascii_lowercase()
}

fn origin_is_allowed(config: &ServerConfig, request: &Request, tls: bool, origin: &str) -> bool {
    if config
        .server
        .allowed_origins
        .iter()
        .any(|allowed| normalize_origin(allowed) == origin)
    {
        return true;
    }
    let (name, port) = match request_authority(request) {
        Some(authority) => authority,
        None => return false,
    };
    let host = match port {
        Some(port) => format!("{name}:{port}"),
        None => name,
    };
    let scheme = if tls { "https" } else { "http" };
    origin == format!("{scheme}://{}", host.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempPrivateDir;

    #[test]
    fn expired_lockout_clears_failure_count() {
        let dir = TempPrivateDir::new("lockout-store");
        let store = Arc::new(ClientStore::new(&dir.file("clients.sqlite3")).unwrap());
        let mut config = ServerConfig::default();
        config.security.auth_failures_before_lockout = 2;
        config.security.auth_lockout_seconds = 0;
        let context = SecurityContext::new(config, store, "secret".into(), "legacy".into(), false);
        let peer = IpAddr::V4(Ipv4Addr::LOCALHOST);

        context.record_failure(peer);
        context.record_failure(peer);
        assert!(context.check_lockout(peer).is_none());

        // The expired lockout reset the counter instead of re-arming instantly.
        context.record_failure(peer);
        assert!(context.check_lockout(peer).is_none());
        context.record_failure(peer);
        assert!(context.check_lockout(peer).is_none());

        drop(dir);
    }

    #[test]
    fn authority_from_request_uri_is_accepted_when_host_header_missing() {
        let mut config = ServerConfig::default();
        config.server.port = 18765;
        config.server.allowed_hosts = vec!["192.0.2.4:18765".to_string()];

        let allowed = Request::builder()
            .uri("https://192.0.2.4:18765/health")
            .body(Body::empty())
            .unwrap();
        assert!(valid_host(&config, &allowed));
        assert!(origin_is_allowed(
            &config,
            &allowed,
            true,
            "https://192.0.2.4:18765"
        ));

        let denied = Request::builder()
            .uri("https://evil.test:18765/health")
            .body(Body::empty())
            .unwrap();
        assert!(!valid_host(&config, &denied));
        assert!(!origin_is_allowed(
            &config,
            &denied,
            true,
            "https://192.0.2.4:18765"
        ));
    }

    #[test]
    fn wildcard_and_null_origins_are_never_accepted() {
        let mut config = ServerConfig::default();
        config.server.allowed_origins = vec!["https://*.example.test".to_string()];
        let request = Request::builder()
            .uri("https://127.0.0.1:8765/health")
            .body(Body::empty())
            .unwrap();

        assert!(!origin_is_allowed(&config, &request, true, "*"));
        assert!(!origin_is_allowed(&config, &request, true, "null"));
        assert!(!origin_is_allowed(
            &config,
            &request,
            true,
            "https://evil.example.test"
        ));
        assert!(!origin_is_allowed(
            &config,
            &request,
            true,
            "https://app.example.test"
        ));
    }
}
