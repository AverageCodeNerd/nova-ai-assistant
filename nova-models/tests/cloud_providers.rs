//! End-to-end tests for the cloud providers against a tiny loopback HTTP
//! server. No real keys and no network access are used.

use futures_util::StreamExt;
use nova_models::{
    AnthropicProvider, ApiKey, ChatMessage, ChatRequest, ModelProvider, OpenAiProvider,
    ProviderError, Role,
};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

/// What the fake provider received.
struct Captured {
    head: String,
    body: serde_json::Value,
}

/// How the fake provider answers.
enum Reply {
    /// Status line + headers, then body parts written with a short pause
    /// between them, then the connection is closed.
    Parts { head: String, parts: Vec<Vec<u8>> },
    /// Send the head and first part, then keep writing keep-alives; report
    /// whether the client closed the connection.
    UntilClientCloses { head: String, first: Vec<u8> },
}

fn sse_head() -> String {
    "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n".into()
}

fn json_head(status: &str, extra: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\n{extra}connection: close\r\n\r\n"
    )
}

/// Serve exactly one request on a fresh loopback port.
async fn serve_once(reply: Reply) -> (String, JoinHandle<(Captured, bool)>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();

        // Read the request head, then exactly content-length body bytes.
        let mut raw = Vec::new();
        let mut buf = [0u8; 4096];
        let head_end = loop {
            let n = socket.read(&mut buf).await.unwrap();
            assert!(n > 0, "client closed before sending a request");
            raw.extend_from_slice(&buf[..n]);
            if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
        };
        let head = String::from_utf8_lossy(&raw[..head_end]).to_string();
        let length = head
            .lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.eq_ignore_ascii_case("content-length")
                    .then(|| v.trim().parse::<usize>().unwrap())
            })
            .unwrap_or(0);
        while raw.len() < head_end + length {
            let n = socket.read(&mut buf).await.unwrap();
            raw.extend_from_slice(&buf[..n]);
        }
        let body = if length == 0 {
            serde_json::Value::Null
        } else {
            serde_json::from_slice(&raw[head_end..head_end + length]).unwrap()
        };
        let captured = Captured { head, body };

        match reply {
            Reply::Parts { head, parts } => {
                socket.write_all(head.as_bytes()).await.unwrap();
                for part in parts {
                    socket.write_all(&part).await.unwrap();
                    socket.flush().await.unwrap();
                    tokio::time::sleep(Duration::from_millis(15)).await;
                }
                let _ = socket.shutdown().await;
                (captured, false)
            }
            Reply::UntilClientCloses { head, first } => {
                socket.write_all(head.as_bytes()).await.unwrap();
                socket.write_all(&first).await.unwrap();
                let mut client_closed = false;
                for _ in 0..200 {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                    if socket.write_all(b": keep-alive\n\n").await.is_err()
                        || socket.flush().await.is_err()
                    {
                        client_closed = true;
                        break;
                    }
                }
                (captured, client_closed)
            }
        }
    });
    (base, handle)
}

fn request(model: &str) -> ChatRequest {
    ChatRequest {
        model: model.into(),
        messages: vec![
            ChatMessage {
                role: Role::System,
                content: "Be brief.".into(),
            },
            ChatMessage {
                role: Role::User,
                content: "Say hello".into(),
            },
        ],
        stream: true,
    }
}

fn key(value: &str) -> ApiKey {
    ApiKey::new(value).unwrap()
}

/// Collect a whole reply: (text, ended with a done chunk).
async fn collect(
    provider: &dyn ModelProvider,
    req: ChatRequest,
) -> Result<(String, bool), ProviderError> {
    let mut stream = provider.chat_stream(req).await?;
    let mut text = String::new();
    let mut done = false;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        text.push_str(&chunk.content);
        if chunk.done {
            done = true;
            break;
        }
    }
    Ok((text, done))
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

#[tokio::test]
async fn anthropic_streams_a_reply_split_inside_utf8() {
    let stream = concat!(
        "event: message_start\n",
        "data: {\"type\":\"message_start\",\"message\":{\"model\":\"claude-test\"}}\n\n",
        "event: ping\ndata: {\"type\":\"ping\"}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello \"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"👋 there\"}}\n\n",
        "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
    )
    .as_bytes();
    // Cut the stream inside the 4-byte emoji.
    let emoji = stream
        .windows(4)
        .position(|w| w == "👋".as_bytes())
        .unwrap();
    let parts = vec![stream[..emoji + 2].to_vec(), stream[emoji + 2..].to_vec()];
    let (base, server) = serve_once(Reply::Parts {
        head: sse_head(),
        parts,
    })
    .await;

    let provider = AnthropicProvider::with_base_url(&base, key("sk-ant-test-key"))
        .unwrap()
        .with_max_tokens(256);
    let (text, done) = collect(&provider, request("claude-test")).await.unwrap();
    assert_eq!(text, "Hello 👋 there");
    assert!(done);

    let (captured, _) = server.await.unwrap();
    assert!(captured.head.starts_with("POST /v1/messages "));
    assert_eq!(header(&captured.head, "x-api-key"), Some("sk-ant-test-key"));
    assert_eq!(
        header(&captured.head, "anthropic-version"),
        Some("2023-06-01")
    );
    assert_eq!(header(&captured.head, "authorization"), None);
    assert_eq!(captured.body["system"], "Be brief.");
    assert_eq!(captured.body["max_tokens"], 256);
    assert_eq!(captured.body["messages"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn anthropic_rejected_key_is_an_auth_error_without_the_key() {
    let body = br#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key sk-ant-test-key"}}"#;
    let (base, server) = serve_once(Reply::Parts {
        head: json_head("401 Unauthorized", ""),
        parts: vec![body.to_vec()],
    })
    .await;
    let provider = AnthropicProvider::with_base_url(&base, key("sk-ant-test-key")).unwrap();
    match collect(&provider, request("claude-test")).await {
        Err(ProviderError::Auth(message)) => assert!(!message.contains("sk-ant-test-key")),
        other => panic!("expected auth error, got {:?}", other.map(|_| ())),
    }
    server.await.unwrap();
}

#[tokio::test]
async fn anthropic_lists_models() {
    let body = br#"{"data":[{"type":"model","id":"claude-a","display_name":"A","created_at":"2026-01-01T00:00:00Z"},{"type":"model","id":"claude-b","display_name":"B"}],"has_more":false,"last_id":"claude-b"}"#;
    let (base, server) = serve_once(Reply::Parts {
        head: json_head("200 OK", ""),
        parts: vec![body.to_vec()],
    })
    .await;
    let provider = AnthropicProvider::with_base_url(&base, key("sk-ant-test-key")).unwrap();
    let names: Vec<String> = provider
        .list_models()
        .await
        .unwrap()
        .into_iter()
        .map(|m| m.name)
        .collect();
    assert_eq!(names, vec!["claude-a", "claude-b"]);
    let (captured, _) = server.await.unwrap();
    assert!(captured.head.starts_with("GET /v1/models?limit=1000 "));
}

#[tokio::test]
async fn openai_streams_with_bearer_auth_under_the_base_path() {
    let parts = vec![
        b"data: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"\"}}]}\n\n".to_vec(),
        b"data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hi\"}}]}\n\ndata: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\" you\"}}]}\n\n".to_vec(),
        b"data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n".to_vec(),
    ];
    let (base, server) = serve_once(Reply::Parts {
        head: sse_head(),
        parts,
    })
    .await;
    let provider =
        OpenAiProvider::openai_with_base_url(&format!("{base}/v1"), key("sk-proj-test")).unwrap();
    let (text, done) = collect(&provider, request("gpt-test")).await.unwrap();
    assert_eq!(text, "Hi you");
    assert!(done);

    let (captured, _) = server.await.unwrap();
    assert!(captured.head.starts_with("POST /v1/chat/completions "));
    assert_eq!(
        header(&captured.head, "authorization"),
        Some("Bearer sk-proj-test")
    );
    assert_eq!(captured.body["messages"][0]["role"], "system");
    assert_eq!(captured.body["model"], "gpt-test");
}

#[tokio::test]
async fn compatible_server_without_done_marker_finishes_after_finish_reason() {
    let parts = vec![
        b"data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"local\"},\"finish_reason\":null}]}\n\n".to_vec(),
        b"data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n".to_vec(),
    ];
    let (base, server) = serve_once(Reply::Parts {
        head: sse_head(),
        parts,
    })
    .await;
    // A server on this computer (like LM Studio) may be used without a key.
    let provider = OpenAiProvider::compatible(&format!("{base}/v1"), None).unwrap();
    let (text, done) = collect(&provider, request("local-model")).await.unwrap();
    assert_eq!(text, "local");
    assert!(done);
    let (captured, _) = server.await.unwrap();
    assert_eq!(header(&captured.head, "authorization"), None);
}

#[tokio::test]
async fn connection_closed_mid_reply_is_an_error_not_a_short_answer() {
    let parts = vec![
        b"data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Half an\"}}]}\n\n".to_vec(),
    ];
    let (base, server) = serve_once(Reply::Parts {
        head: sse_head(),
        parts,
    })
    .await;
    let provider =
        OpenAiProvider::openai_with_base_url(&format!("{base}/v1"), key("sk-proj-test")).unwrap();
    match collect(&provider, request("gpt-test")).await {
        Err(ProviderError::Stream(message)) => {
            assert!(message.contains("before the reply was complete"))
        }
        other => panic!("expected stream error, got {:?}", other.map(|_| ())),
    }
    server.await.unwrap();
}

#[tokio::test]
async fn rate_limit_carries_retry_after() {
    let (base, server) = serve_once(Reply::Parts {
        head: json_head("429 Too Many Requests", "retry-after: 12\r\n"),
        parts: vec![br#"{"error":{"message":"Rate limit reached"}}"#.to_vec()],
    })
    .await;
    let provider =
        OpenAiProvider::openai_with_base_url(&format!("{base}/v1"), key("sk-proj-test")).unwrap();
    assert!(matches!(
        collect(&provider, request("gpt-test")).await,
        Err(ProviderError::RateLimited(Some(12)))
    ));
    server.await.unwrap();
}

#[tokio::test]
async fn unknown_model_is_model_not_found() {
    let (base, server) = serve_once(Reply::Parts {
        head: json_head("404 Not Found", ""),
        parts: vec![br#"{"error":{"message":"The model `gpt-nope` does not exist"}}"#.to_vec()],
    })
    .await;
    let provider =
        OpenAiProvider::openai_with_base_url(&format!("{base}/v1"), key("sk-proj-test")).unwrap();
    assert!(matches!(
        collect(&provider, request("gpt-nope")).await,
        Err(ProviderError::ModelNotFound(m)) if m == "gpt-nope"
    ));
    server.await.unwrap();
}

#[tokio::test]
async fn openai_lists_models_sorted_and_show_model_finds_one() {
    let body = br#"{"object":"list","data":[{"id":"gpt-b","object":"model"},{"id":"gpt-a","object":"model"}]}"#;
    let (base, server) = serve_once(Reply::Parts {
        head: json_head("200 OK", ""),
        parts: vec![body.to_vec()],
    })
    .await;
    let provider =
        OpenAiProvider::openai_with_base_url(&format!("{base}/v1"), key("sk-proj-test")).unwrap();
    let names: Vec<String> = provider
        .list_models()
        .await
        .unwrap()
        .into_iter()
        .map(|m| m.name)
        .collect();
    assert_eq!(names, vec!["gpt-a", "gpt-b"]);
    let (captured, _) = server.await.unwrap();
    assert!(captured.head.starts_with("GET /v1/models "));
}

#[tokio::test]
async fn dropping_the_stream_closes_the_connection() {
    let first =
        b"data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"start\"}}]}\n\n".to_vec();
    let (base, server) = serve_once(Reply::UntilClientCloses {
        head: sse_head(),
        first,
    })
    .await;
    let provider =
        OpenAiProvider::openai_with_base_url(&format!("{base}/v1"), key("sk-proj-test")).unwrap();
    let mut stream = provider.chat_stream(request("gpt-test")).await.unwrap();
    let first = stream.next().await.unwrap().unwrap();
    assert_eq!(first.content, "start");
    drop(stream); // what NOVA's cancel does

    let (_, client_closed) = tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .expect("server did not notice the closed connection")
        .unwrap();
    assert!(
        client_closed,
        "the provider connection stayed open after cancel"
    );
}

fn openrouter(base: &str) -> OpenAiProvider {
    OpenAiProvider::openrouter_with_base_url(&format!("{base}/api/v1"), key("sk-or-test")).unwrap()
}

#[tokio::test]
async fn openrouter_checks_the_key_where_a_wrong_one_is_noticed() {
    let (base, server) = serve_once(Reply::Parts {
        head: json_head("401 Unauthorized", ""),
        parts: vec![br#"{"error":{"message":"User not found.","code":401}}"#.to_vec()],
    })
    .await;
    assert!(matches!(
        openrouter(&base).check_key().await,
        Err(ProviderError::Auth(_))
    ));
    let (captured, _) = server.await.unwrap();
    assert!(captured.head.starts_with("GET /api/v1/key "));
    assert!(captured
        .head
        .to_lowercase()
        .contains("authorization: bearer sk-or-test"));
}

#[tokio::test]
async fn openrouter_reports_which_models_can_use_tools() {
    let body = br#"{"data":[{"id":"b/plain","supported_parameters":["top_p"]},{"id":"a/tools:free","supported_parameters":["tools"]},{"id":"c/none","supported_parameters":null}]}"#;
    let (base, server) = serve_once(Reply::Parts {
        head: json_head("200 OK", ""),
        parts: vec![body.to_vec()],
    })
    .await;
    let models = openrouter(&base).list_models().await.unwrap();
    assert_eq!(models[0].name, "a/tools:free");
    assert_eq!(models[0].capabilities, vec!["completion", "tools"]);
    assert_eq!(models[1].capabilities, vec!["completion"]);
    assert_eq!(models.len(), 3);
    server.await.unwrap();
}

#[tokio::test]
async fn openrouter_explains_credit_and_routing_errors() {
    for (status, message) in [
        ("402 Payment Required", "Insufficient credits"),
        ("403 Forbidden", "Input was flagged"),
        ("404 Not Found", "No endpoints found that support tool use"),
    ] {
        let (base, server) = serve_once(Reply::Parts {
            head: json_head(status, ""),
            parts: vec![format!(r#"{{"error":{{"message":"{message}"}}}}"#).into_bytes()],
        })
        .await;
        let error = collect(&openrouter(&base), request("a/b"))
            .await
            .unwrap_err();
        assert!(
            matches!(&error, ProviderError::Http(m) if m.contains(message)),
            "{error}"
        );
        server.await.unwrap();
    }
}

#[tokio::test]
async fn openrouter_streams_past_keep_alive_comments_and_reports_late_errors() {
    let (base, server) = serve_once(Reply::Parts {
        head: sse_head(),
        parts: vec![
            b": OPENROUTER PROCESSING\n\n".to_vec(),
            b"data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hi\"}}]}\n\n".to_vec(),
            b"data: {\"error\":{\"code\":502,\"message\":\"Provider went away\"},\"choices\":[{\"index\":0,\"delta\":{\"content\":\"\"},\"finish_reason\":\"error\"}]}\n\n".to_vec(),
        ],
    })
    .await;
    let mut stream = openrouter(&base).chat_stream(request("a/b")).await.unwrap();
    assert_eq!(stream.next().await.unwrap().unwrap().content, "Hi");
    assert!(matches!(
        stream.next().await.unwrap(),
        Err(ProviderError::Stream(m)) if m == "Provider went away"
    ));
    server.await.unwrap();
}
