use nova_platform::outbound::{
    NetworkError, NetworkFailureKind, OutboundPolicy, ProxyPolicy, RootPolicy,
};
use rcgen::{
    date_time_ymd, BasicConstraints, Certificate, CertificateParams, DnType,
    ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose,
};
use reqwest::{header::AUTHORIZATION, Client, StatusCode};
use rustls::ServerConfig;
use std::{
    net::SocketAddr,
    path::PathBuf,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::mpsc,
    task::JoinHandle,
    time::timeout,
};
use tokio_rustls::TlsAcceptor;

#[derive(Clone)]
enum ResponseMode {
    Ok,
    RedirectTo(SocketAddr),
    SameOriginRedirect,
    CaptureAuth(mpsc::UnboundedSender<bool>),
    Hang,
}

struct TlsServer {
    addr: SocketAddr,
    task: JoinHandle<()>,
}

impl Drop for TlsServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn make_ca() -> (Certificate, KeyPair) {
    let key = KeyPair::generate().expect("generate CA key");
    let mut params = CertificateParams::default();
    params
        .distinguished_name
        .push(DnType::CommonName, "NOVA L5 test CA");
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let cert = params.self_signed(&key).expect("generate CA certificate");
    (cert, key)
}

fn make_leaf(
    ca: &Certificate,
    ca_key: &KeyPair,
    sans: Vec<String>,
    expired: bool,
) -> (Certificate, KeyPair) {
    let key = KeyPair::generate().expect("generate leaf key");
    let mut params = CertificateParams::new(sans).expect("generate leaf params");
    params
        .distinguished_name
        .push(DnType::CommonName, "NOVA L5 test leaf");
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    if expired {
        params.not_before = date_time_ymd(2020, 1, 1);
        params.not_after = date_time_ymd(2020, 1, 2);
    }
    let cert = params
        .signed_by(&key, ca, ca_key)
        .expect("generate leaf certificate");
    (cert, key)
}

fn server_config(cert: &Certificate, key: &KeyPair) -> Arc<ServerConfig> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let cert_chain = vec![cert.der().to_vec().into()];
    let key_der = rustls::pki_types::PrivateKeyDer::Pkcs8(key.serialize_der().into());
    Arc::new(
        ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(cert_chain, key_der)
            .expect("build test server TLS config"),
    )
}

async fn spawn_tls_server(cert: &Certificate, key: &KeyPair, mode: ResponseMode) -> TlsServer {
    let acceptor = TlsAcceptor::from(server_config(cert, key));
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind local TLS test server");
    let addr = listener.local_addr().expect("local test server address");
    let task = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            let mode = mode.clone();
            tokio::spawn(async move {
                let Ok(mut tls) = acceptor.accept(stream).await else {
                    return;
                };
                let mut request = [0_u8; 4096];
                let _ = tls.read(&mut request).await;
                let request_text = String::from_utf8_lossy(&request).to_ascii_lowercase();

                let response = match mode {
                    ResponseMode::Ok => Some(
                        "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"
                            .to_string(),
                    ),
                    ResponseMode::RedirectTo(target) => Some(format!(
                        "HTTP/1.1 302 Found\r\nLocation: https://127.0.0.1:{}/landed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        target.port()
                    )),
                    ResponseMode::SameOriginRedirect => {
                        if request_text.starts_with("get /landed") {
                            Some("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".to_string())
                        } else {
                            Some("HTTP/1.1 302 Found\r\nLocation: /landed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string())
                        }
                    }
                    ResponseMode::CaptureAuth(sender) => {
                        let _ = sender.send(request_text.contains("authorization:"));
                        Some("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".to_string())
                    }
                    ResponseMode::Hang => None,
                };

                if let Some(response) = response {
                    let _ = tls.write_all(response.as_bytes()).await;
                    let _ = tls.flush().await;
                } else {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
            });
        }
    });
    TlsServer { addr, task }
}

async fn spawn_plain_http_server() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind local plaintext test server");
    let addr = listener.local_addr().expect("local plaintext address");
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let _ = stream.write_all(b"NOT A TLS HANDSHAKE\r\n\r\n").await;
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });
    addr
}

async fn spawn_closing_proxy() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind local proxy test server");
    let addr = listener.local_addr().expect("local proxy address");
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            drop(stream);
        }
    });
    addr
}

fn ca_only_client(ca_pem: &str) -> Client {
    OutboundPolicy::default()
        .with_roots(RootPolicy::Bundled)
        .with_built_in_roots(false)
        .with_ca_pem(ca_pem)
        .with_proxy(ProxyPolicy::Direct)
        .build_client()
        .expect("build custom-CA client")
}

fn classify(error: &reqwest::Error, url: &str) -> NetworkError {
    NetworkError::from_reqwest(error, url)
}

#[tokio::test]
async fn valid_certificate_and_hostname_are_accepted() {
    let (ca, ca_key) = make_ca();
    let (leaf, key) = make_leaf(&ca, &ca_key, vec!["127.0.0.1".to_string()], false);
    let server = spawn_tls_server(&leaf, &key, ResponseMode::Ok).await;
    let url = format!("https://127.0.0.1:{}/", server.addr.port());
    let client = ca_only_client(&ca.pem());

    let response = client.get(&url).send().await.expect("valid TLS request");

    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn expired_certificate_is_rejected() {
    let (ca, ca_key) = make_ca();
    let (leaf, key) = make_leaf(&ca, &ca_key, vec!["127.0.0.1".to_string()], true);
    let server = spawn_tls_server(&leaf, &key, ResponseMode::Ok).await;
    let url = format!("https://127.0.0.1:{}/", server.addr.port());
    let client = ca_only_client(&ca.pem());

    let error = client
        .get(&url)
        .send()
        .await
        .expect_err("expired certificate must be rejected");

    assert_eq!(
        classify(&error, &url).kind(),
        NetworkFailureKind::Certificate
    );
}

#[tokio::test]
async fn untrusted_certificate_is_rejected() {
    let (trusted_ca, _) = make_ca();
    let (other_ca, other_key) = make_ca();
    let (leaf, key) = make_leaf(&other_ca, &other_key, vec!["127.0.0.1".to_string()], false);
    let server = spawn_tls_server(&leaf, &key, ResponseMode::Ok).await;
    let url = format!("https://127.0.0.1:{}/", server.addr.port());
    let client = ca_only_client(&trusted_ca.pem());

    let error = client
        .get(&url)
        .send()
        .await
        .expect_err("untrusted certificate must be rejected");

    assert_eq!(
        classify(&error, &url).kind(),
        NetworkFailureKind::Certificate
    );
}

#[tokio::test]
async fn hostname_mismatch_is_rejected() {
    let (ca, ca_key) = make_ca();
    let (leaf, key) = make_leaf(&ca, &ca_key, vec!["wrong.example".to_string()], false);
    let server = spawn_tls_server(&leaf, &key, ResponseMode::Ok).await;
    let url = format!("https://127.0.0.1:{}/", server.addr.port());
    let client = ca_only_client(&ca.pem());

    let error = client
        .get(&url)
        .send()
        .await
        .expect_err("hostname mismatch must be rejected");
    let failure = classify(&error, &url);

    assert_eq!(failure.kind(), NetworkFailureKind::Certificate);
    assert!(format!("{failure}").contains("hostname mismatch"));
}

#[tokio::test]
async fn malformed_custom_ca_is_a_configuration_error() {
    let error = OutboundPolicy::default()
        .with_ca_pem("not a certificate")
        .build_client()
        .expect_err("malformed custom CA must be rejected");

    assert_eq!(error.kind(), NetworkFailureKind::Configuration);
}

#[tokio::test]
async fn custom_ca_file_is_supported() {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("nova-l5-ca-{}-{unique}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temporary CA directory");
    let path: PathBuf = dir.join("ca.pem");

    let (ca, ca_key) = make_ca();
    let (leaf, key) = make_leaf(&ca, &ca_key, vec!["127.0.0.1".to_string()], false);
    std::fs::write(&path, ca.pem()).expect("write temporary CA certificate");
    let server = spawn_tls_server(&leaf, &key, ResponseMode::Ok).await;
    let url = format!("https://127.0.0.1:{}/", server.addr.port());
    let client = OutboundPolicy::default()
        .with_roots(RootPolicy::Bundled)
        .with_built_in_roots(false)
        .with_ca_pem_file(&path)
        .expect("load custom CA file")
        .with_proxy(ProxyPolicy::Direct)
        .build_client()
        .expect("build custom CA file client");

    let response = client.get(&url).send().await.expect("custom CA request");

    assert_eq!(response.status(), StatusCode::OK);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn cross_origin_redirect_does_not_forward_credentials() {
    let (ca, ca_key) = make_ca();
    let (leaf, key) = make_leaf(&ca, &ca_key, vec!["127.0.0.1".to_string()], false);
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let target = spawn_tls_server(&leaf, &key, ResponseMode::CaptureAuth(sender)).await;
    let first = spawn_tls_server(&leaf, &key, ResponseMode::RedirectTo(target.addr)).await;
    let url = format!("https://127.0.0.1:{}/", first.addr.port());
    let client = ca_only_client(&ca.pem());

    let response = client
        .get(&url)
        .header(AUTHORIZATION, "Bearer l5-test-token")
        .send()
        .await
        .expect("redirect request");

    assert_eq!(response.status(), StatusCode::FOUND);
    if let Ok(Some(auth_was_present)) = timeout(Duration::from_millis(300), receiver.recv()).await {
        assert!(!auth_was_present, "credential reached a different origin");
    }
}

#[tokio::test]
async fn same_origin_redirect_is_followed() {
    let (ca, ca_key) = make_ca();
    let (leaf, key) = make_leaf(&ca, &ca_key, vec!["127.0.0.1".to_string()], false);
    let server = spawn_tls_server(&leaf, &key, ResponseMode::SameOriginRedirect).await;
    let url = format!("https://127.0.0.1:{}/", server.addr.port());
    let client = ca_only_client(&ca.pem());

    let response = client
        .get(&url)
        .header(AUTHORIZATION, "Bearer l5-test-token")
        .send()
        .await
        .expect("same-origin redirect request");

    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn tls_handshake_failure_is_classified_as_tls() {
    let addr = spawn_plain_http_server().await;
    let url = format!("https://127.0.0.1:{}/", addr.port());
    let client = OutboundPolicy::default()
        .with_proxy(ProxyPolicy::Direct)
        .build_client()
        .expect("build direct TLS client");

    let error = client
        .get(&url)
        .send()
        .await
        .expect_err("plaintext server must fail TLS handshake");

    assert_eq!(classify(&error, &url).kind(), NetworkFailureKind::Tls);
}

#[tokio::test]
async fn fixed_proxy_failure_is_classified_as_proxy() {
    let proxy = spawn_closing_proxy().await;
    let url = "http://127.0.0.1:9/";
    let client = OutboundPolicy::default()
        .with_proxy(ProxyPolicy::Fixed(format!("http://{}", proxy)))
        .with_connect_timeout(Duration::from_millis(500))
        .build_client()
        .expect("build fixed-proxy client");

    let error = client
        .get(url)
        .send()
        .await
        .expect_err("proxy connection must fail");

    assert_eq!(classify(&error, url).kind(), NetworkFailureKind::Proxy);
}

#[tokio::test]
async fn request_timeout_is_classified_as_timeout() {
    let (ca, ca_key) = make_ca();
    let (leaf, key) = make_leaf(&ca, &ca_key, vec!["127.0.0.1".to_string()], false);
    let server = spawn_tls_server(&leaf, &key, ResponseMode::Hang).await;
    let url = format!("https://127.0.0.1:{}/", server.addr.port());
    let client = OutboundPolicy::default()
        .with_roots(RootPolicy::Bundled)
        .with_built_in_roots(false)
        .with_ca_pem(ca.pem())
        .with_proxy(ProxyPolicy::Direct)
        .with_request_timeout(Duration::from_millis(200))
        .build_client()
        .expect("build timeout test client");

    let error = client
        .get(&url)
        .send()
        .await
        .expect_err("hanging server must time out");

    assert_eq!(classify(&error, &url).kind(), NetworkFailureKind::Timeout);
}

#[tokio::test]
async fn connection_failure_is_classified_as_connect() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind temporary socket");
    let addr = listener.local_addr().expect("temporary socket address");
    drop(listener);
    let url = format!("http://{addr}/");
    let client = OutboundPolicy::default()
        .with_proxy(ProxyPolicy::Direct)
        .with_connect_timeout(Duration::from_millis(500))
        .build_client()
        .expect("build direct client");

    let error = client
        .get(&url)
        .send()
        .await
        .expect_err("closed port must fail to connect");

    assert_eq!(classify(&error, &url).kind(), NetworkFailureKind::Connect);
}

#[tokio::test]
async fn dns_failure_is_classified_as_dns() {
    let too_long_label = "a".repeat(64);
    let url = format!("http://{too_long_label}.invalid/");
    let client = OutboundPolicy::default()
        .with_proxy(ProxyPolicy::Direct)
        .with_connect_timeout(Duration::from_secs(2))
        .build_client()
        .expect("build direct client");

    let error = client
        .get(&url)
        .send()
        .await
        .expect_err("invalid host must fail DNS resolution");

    assert_eq!(classify(&error, &url).kind(), NetworkFailureKind::Dns);
}

#[test]
fn both_explicit_root_policies_build_clients() {
    for roots in [RootPolicy::Native, RootPolicy::Bundled] {
        OutboundPolicy::default()
            .with_roots(roots)
            .build_client()
            .expect("explicit root policy must build");
    }
}
