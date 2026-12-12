//! Shared outbound HTTP/TLS policy for NOVA clients.
//!
//! Every Rust client that can leave the process builds its `reqwest::Client`
//! here. The policy deliberately enables rustls explicitly, keeps certificate
//! and hostname verification on, and gives callers typed, secret-free failure
//! categories.

use reqwest::{redirect, tls::Certificate, Client, Proxy, Url};
use std::{error::Error, fmt, net::IpAddr, path::Path, time::Duration};

/// Default request timeout used by model provider calls.
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(300);
/// Timeout for establishing a TCP/TLS connection before sending a request.
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Maximum number of same-origin redirects followed by shared clients.
pub const DEFAULT_MAX_REDIRECTS: usize = 10;

/// Explicit rustls trust-root source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootPolicy {
    /// Trust certificates chaining to the Windows/macOS/Linux system store.
    Native,
    /// Trust the bundled `webpki-roots` set, independent of the host store.
    Bundled,
}

/// Explicit proxy behavior.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProxyPolicy {
    /// Honor the platform/system proxy configuration (including `NO_PROXY`).
    System,
    /// Bypass all proxies.
    Direct,
    /// Use one fixed proxy URL. Credentials, if any, are never logged.
    Fixed(String),
}

/// Typed failure category shared by all outbound clients.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkFailureKind {
    Configuration,
    InvalidTarget,
    Dns,
    Tls,
    Certificate,
    Proxy,
    Connect,
    Timeout,
    Redirect,
    HttpStatus,
    Body,
    Other,
}

/// A diagnosable outbound failure that never carries headers, URLs with
/// credentials, certificate contents, or other secret material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkError {
    Configuration(&'static str),
    InvalidTarget(&'static str),
    Dns {
        host: Option<String>,
    },
    Tls {
        host: Option<String>,
    },
    Certificate {
        host: Option<String>,
        reason: &'static str,
    },
    Proxy {
        host: Option<String>,
    },
    Connect {
        host: Option<String>,
    },
    Timeout {
        host: Option<String>,
    },
    Redirect {
        host: Option<String>,
    },
    HttpStatus(u16),
    Body,
    Other {
        host: Option<String>,
    },
}

impl NetworkError {
    /// Return the coarse category for logging, tests, and mapping into
    /// crate-specific error types.
    pub fn kind(&self) -> NetworkFailureKind {
        match self {
            Self::Configuration(_) => NetworkFailureKind::Configuration,
            Self::InvalidTarget(_) => NetworkFailureKind::InvalidTarget,
            Self::Dns { .. } => NetworkFailureKind::Dns,
            Self::Tls { .. } => NetworkFailureKind::Tls,
            Self::Certificate { .. } => NetworkFailureKind::Certificate,
            Self::Proxy { .. } => NetworkFailureKind::Proxy,
            Self::Connect { .. } => NetworkFailureKind::Connect,
            Self::Timeout { .. } => NetworkFailureKind::Timeout,
            Self::Redirect { .. } => NetworkFailureKind::Redirect,
            Self::HttpStatus(_) => NetworkFailureKind::HttpStatus,
            Self::Body => NetworkFailureKind::Body,
            Self::Other { .. } => NetworkFailureKind::Other,
        }
    }

    /// Classify a `reqwest` transport failure without retaining its raw text.
    pub fn from_reqwest(error: &reqwest::Error, target: &str) -> Self {
        let host = safe_host(target);
        let chain = error_chain(error);

        if chain.contains("proxy")
            || (chain.contains("sendrequest")
                && (chain.contains("connection error")
                    || chain.contains("connection closed")
                    || chain.contains("aborted by the software"))
                && !chain.contains("tcp connect error"))
        {
            return Self::Proxy { host };
        }
        if chain.contains("dns error")
            || chain.contains("lookup")
            || chain.contains("name resolution")
            || chain.contains("no such host")
            || chain.contains("temporary failure in name resolution")
        {
            return Self::Dns { host };
        }
        if let Some(reason) = certificate_reason(&chain) {
            return Self::Certificate { host, reason };
        }
        if chain.contains("tls")
            || chain.contains("rustls")
            || chain.contains("handshake")
            || chain.contains("corrupt message")
            || chain.contains("invalidcontenttype")
        {
            return Self::Tls { host };
        }
        if error.is_connect() {
            return Self::Connect { host };
        }
        if error.is_timeout() {
            return Self::Timeout { host };
        }
        if chain.contains("redirect") || chain.contains("too many redirects") {
            return Self::Redirect { host };
        }
        if chain.contains("decode") || chain.contains("json") || chain.contains("body") {
            return Self::Body;
        }
        Self::Other { host }
    }
}

impl fmt::Display for NetworkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Configuration(reason) => write!(f, "outbound client configuration: {reason}"),
            Self::InvalidTarget(reason) => write!(f, "invalid outbound target: {reason}"),
            Self::Dns { host } => write!(
                f,
                "outbound request failed during DNS resolution (host: {})",
                host.as_deref().unwrap_or("unknown")
            ),
            Self::Tls { host } => write!(
                f,
                "outbound request failed during TLS handshake (host: {})",
                host.as_deref().unwrap_or("unknown")
            ),
            Self::Certificate { host, reason } => write!(
                f,
                "outbound request failed certificate validation: {reason} (host: {})",
                host.as_deref().unwrap_or("unknown")
            ),
            Self::Proxy { host } => write!(
                f,
                "outbound request failed at the configured proxy (host: {})",
                host.as_deref().unwrap_or("unknown")
            ),
            Self::Connect { host } => write!(
                f,
                "outbound request failed to connect (host: {})",
                host.as_deref().unwrap_or("unknown")
            ),
            Self::Timeout { host } => write!(
                f,
                "outbound request timed out (host: {})",
                host.as_deref().unwrap_or("unknown")
            ),
            Self::Redirect { host } => write!(
                f,
                "outbound request failed redirect handling (host: {})",
                host.as_deref().unwrap_or("unknown")
            ),
            Self::HttpStatus(status) => write!(f, "outbound request returned HTTP {status}"),
            Self::Body => write!(f, "outbound response body could not be read"),
            Self::Other { host } => write!(
                f,
                "outbound request failed (host: {})",
                host.as_deref().unwrap_or("unknown")
            ),
        }
    }
}

impl Error for NetworkError {}

/// Complete outbound client policy. Clone it and adjust only the fields a
/// caller genuinely needs; never disable certificate validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundPolicy {
    roots: RootPolicy,
    built_in_roots: bool,
    custom_ca_pem: Option<String>,
    proxy: ProxyPolicy,
    connect_timeout: Duration,
    request_timeout: Duration,
    max_redirects: usize,
}

impl Default for OutboundPolicy {
    fn default() -> Self {
        Self {
            roots: RootPolicy::Native,
            built_in_roots: true,
            custom_ca_pem: None,
            proxy: ProxyPolicy::System,
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
            max_redirects: DEFAULT_MAX_REDIRECTS,
        }
    }
}

impl OutboundPolicy {
    /// Select system trust roots or bundled WebPKI roots.
    pub fn with_roots(mut self, roots: RootPolicy) -> Self {
        self.roots = roots;
        self
    }

    /// Enable or disable both built-in root sets. Disabling is only useful
    /// together with `with_ca_pem` for a private-CA deployment.
    pub fn with_built_in_roots(mut self, enabled: bool) -> Self {
        self.built_in_roots = enabled;
        self
    }

    /// Add one PEM-encoded custom CA certificate to the selected roots.
    pub fn with_ca_pem(mut self, pem: impl Into<String>) -> Self {
        self.custom_ca_pem = Some(pem.into());
        self
    }

    /// Add a custom CA certificate from a PEM file.
    pub fn with_ca_pem_file(mut self, path: &Path) -> Result<Self, NetworkError> {
        let pem = std::fs::read_to_string(path)
            .map_err(|_| NetworkError::Configuration("custom CA file could not be read"))?;
        self.custom_ca_pem = Some(pem);
        Ok(self)
    }

    /// Select system, direct, or fixed-proxy behavior.
    pub fn with_proxy(mut self, proxy: ProxyPolicy) -> Self {
        self.proxy = proxy;
        self
    }

    pub fn with_connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = timeout;
        self
    }

    pub fn with_request_timeout(mut self, timeout: Duration) -> Self {
        self.request_timeout = timeout;
        self
    }

    pub fn with_max_redirects(mut self, max_redirects: usize) -> Self {
        self.max_redirects = max_redirects;
        self
    }

    /// Build the one `reqwest::Client` shape used by NOVA's outbound clients.
    pub fn build_client(&self) -> Result<Client, NetworkError> {
        let mut builder = Client::builder()
            .connect_timeout(self.connect_timeout)
            .timeout(self.request_timeout)
            .redirect(same_origin_redirect_policy(self.max_redirects))
            .tls_built_in_native_certs(self.built_in_roots && self.roots == RootPolicy::Native)
            .tls_built_in_webpki_certs(self.built_in_roots && self.roots == RootPolicy::Bundled);

        builder = match &self.proxy {
            ProxyPolicy::System => builder,
            ProxyPolicy::Direct => builder.no_proxy(),
            ProxyPolicy::Fixed(url) => {
                let proxy = Proxy::all(url)
                    .map_err(|_| NetworkError::Configuration("invalid proxy configuration"))?;
                builder.no_proxy().proxy(proxy)
            }
        };

        if let Some(pem) = &self.custom_ca_pem {
            if !pem.contains("-----BEGIN CERTIFICATE-----") {
                return Err(NetworkError::Configuration("invalid custom CA certificate"));
            }
            let certificate = Certificate::from_pem(pem.as_bytes())
                .map_err(|_| NetworkError::Configuration("invalid custom CA certificate"))?;
            builder = builder.add_root_certificate(certificate);
        }

        builder
            .build()
            .map_err(|_| NetworkError::Configuration("outbound client could not be built"))
    }
}

/// Validate a provider base URL and keep local HTTP separate from remote HTTPS.
///
/// Loopback HTTP is allowed for Ollama and other local services. Every remote
/// target must use HTTPS, and embedded credentials, paths, queries, and
/// fragments are rejected so secrets cannot be placed in a provider URL.
pub fn validate_provider_base_url(input: Option<&str>) -> Result<String, NetworkError> {
    let raw = input.unwrap_or("http://127.0.0.1:11434");
    let mut url =
        Url::parse(raw).map_err(|_| NetworkError::InvalidTarget("URL could not be parsed"))?;

    if !url.username().is_empty() || url.password().is_some() {
        return Err(NetworkError::InvalidTarget(
            "embedded credentials are not allowed",
        ));
    }
    if !matches!(url.scheme(), "http" | "https") {
        return Err(NetworkError::InvalidTarget("scheme must be http or https"));
    }
    if url.path() != "/" && !url.path().is_empty() {
        return Err(NetworkError::InvalidTarget("path is not allowed"));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(NetworkError::InvalidTarget(
            "query and fragment are not allowed",
        ));
    }
    if url.host_str().is_none() {
        return Err(NetworkError::InvalidTarget("host is required"));
    }
    if !is_loopback_url(&url) && url.scheme() != "https" {
        return Err(NetworkError::InvalidTarget(
            "remote providers must use https",
        ));
    }

    url.set_path("");
    url.set_query(None);
    url.set_fragment(None);
    Ok(url.to_string().trim_end_matches('/').to_string())
}

/// Validate the base URL of an HTTP API that is addressed below a path, such
/// as an OpenAI-compatible service (`https://openrouter.ai/api/v1`).
///
/// Same rules as [`validate_provider_base_url`] except that a path is kept:
/// remote targets must use HTTPS, and embedded credentials, queries, and
/// fragments are rejected so secrets cannot be placed in the URL. The result
/// has no trailing slash, so callers append `/models`, `/chat/completions`.
pub fn validate_api_base_url(input: &str) -> Result<String, NetworkError> {
    let mut url = Url::parse(input.trim())
        .map_err(|_| NetworkError::InvalidTarget("URL could not be parsed"))?;

    if !url.username().is_empty() || url.password().is_some() {
        return Err(NetworkError::InvalidTarget(
            "embedded credentials are not allowed",
        ));
    }
    if !matches!(url.scheme(), "http" | "https") {
        return Err(NetworkError::InvalidTarget("scheme must be http or https"));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(NetworkError::InvalidTarget(
            "query and fragment are not allowed",
        ));
    }
    if url.host_str().is_none() {
        return Err(NetworkError::InvalidTarget("host is required"));
    }
    if !is_loopback_url(&url) && url.scheme() != "https" {
        return Err(NetworkError::InvalidTarget(
            "remote providers must use https",
        ));
    }

    let path = url.path().trim_end_matches('/').to_string();
    url.set_path(&path);
    Ok(url.to_string().trim_end_matches('/').to_string())
}

/// True for loopback hosts and IP addresses. These are the only targets
/// allowed to use plaintext HTTP by the shared provider URL policy.
pub fn is_loopback_url(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<IpAddr>()
        .map(|ip| ip.is_loopback())
        .unwrap_or(false)
}

/// [`is_loopback_url`] for a URL string; unparseable input is not loopback.
pub fn is_loopback_url_str(input: &str) -> bool {
    Url::parse(input).is_ok_and(|url| is_loopback_url(&url))
}

fn same_origin_redirect_policy(max_redirects: usize) -> redirect::Policy {
    redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() > max_redirects {
            return attempt.error("redirect limit exceeded");
        }
        if let Some(previous) = attempt.previous().last() {
            if !same_origin(previous, attempt.url()) {
                // Stopping without following prevents Authorization headers and
                // other credentials from reaching a different origin.
                return attempt.stop();
            }
        }
        attempt.follow()
    })
}

fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str() == b.host_str()
        && a.port_or_known_default() == b.port_or_known_default()
}

fn safe_host(target: &str) -> Option<String> {
    Url::parse(target)
        .ok()
        .and_then(|url| url.host_str().map(ToString::to_string))
}

fn error_chain(error: &dyn Error) -> String {
    let mut text = String::new();
    let mut current = Some(error);
    while let Some(err) = current {
        text.push_str(&err.to_string());
        text.push('\n');
        current = err.source();
    }
    text.to_lowercase()
}

fn certificate_reason(chain: &str) -> Option<&'static str> {
    if chain.contains("notvalidforname")
        || chain.contains("not valid for name")
        || chain.contains("only valid for")
        || chain.contains("hostname")
        || chain.contains("doesn't match")
        || chain.contains("does not match")
    {
        Some("hostname mismatch")
    } else if chain.contains("expired") || chain.contains("validity") {
        Some("expired certificate")
    } else if chain.contains("unknownissuer")
        || chain.contains("unable to get local issuer")
        || chain.contains("untrusted")
        || chain.contains("webpkierror(unknownissuer)")
    {
        Some("untrusted certificate")
    } else if chain.contains("certificate") || chain.contains("webpki") {
        Some("certificate validation failed")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_ollama_default_is_preserved() {
        assert_eq!(
            validate_provider_base_url(None).unwrap(),
            "http://127.0.0.1:11434"
        );
    }

    #[test]
    fn remote_http_and_embedded_credentials_are_rejected() {
        assert_eq!(
            validate_provider_base_url(Some("http://api.example.com"))
                .unwrap_err()
                .kind(),
            NetworkFailureKind::InvalidTarget
        );
        assert_eq!(
            validate_provider_base_url(Some("https://user:pass@api.example.com"))
                .unwrap_err()
                .kind(),
            NetworkFailureKind::InvalidTarget
        );
        assert_eq!(
            validate_provider_base_url(Some("https://api.example.com/v1"))
                .unwrap_err()
                .kind(),
            NetworkFailureKind::InvalidTarget
        );
    }

    #[test]
    fn remote_https_is_normalized_without_trailing_slash() {
        assert_eq!(
            validate_provider_base_url(Some("https://api.example.com/")).unwrap(),
            "https://api.example.com"
        );
    }

    #[test]
    fn api_base_url_keeps_path_but_not_secrets_or_plain_http() {
        assert_eq!(
            validate_api_base_url("https://openrouter.ai/api/v1/").unwrap(),
            "https://openrouter.ai/api/v1"
        );
        assert_eq!(
            validate_api_base_url("https://api.example.com").unwrap(),
            "https://api.example.com"
        );
        assert_eq!(
            validate_api_base_url("http://127.0.0.1:1234/v1").unwrap(),
            "http://127.0.0.1:1234/v1"
        );
        assert!(matches!(
            validate_api_base_url("http://api.example.com/v1"),
            Err(NetworkError::InvalidTarget(
                "remote providers must use https"
            ))
        ));
        assert!(matches!(
            validate_api_base_url("https://user:key@api.example.com/v1"),
            Err(NetworkError::InvalidTarget(
                "embedded credentials are not allowed"
            ))
        ));
        assert!(matches!(
            validate_api_base_url("https://api.example.com/v1?key=secret"),
            Err(NetworkError::InvalidTarget(
                "query and fragment are not allowed"
            ))
        ));
        assert!(validate_api_base_url("ftp://api.example.com").is_err());
        assert!(validate_api_base_url("not a url").is_err());
        assert!(is_loopback_url_str("http://127.0.0.1:1234/v1"));
        assert!(is_loopback_url_str("http://localhost:1234"));
        assert!(!is_loopback_url_str("https://openrouter.ai/api/v1"));
        assert!(!is_loopback_url_str("nonsense"));
    }
}
