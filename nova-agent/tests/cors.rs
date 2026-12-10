use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::get;
use axum::Router;
use tower::ServiceExt;

fn app() -> Router {
    Router::new()
        .route("/v1/status", get(|| async { "ok" }))
        .layer(nova_agent::cors_layer())
}

fn preflight(origin: &str) -> Request<Body> {
    Request::builder()
        .method("OPTIONS")
        .uri("/v1/status")
        .header("origin", origin)
        .header("access-control-request-method", "POST")
        .header("access-control-request-headers", "authorization,content-type")
        .body(Body::empty())
        .unwrap()
}

#[tokio::test]
async fn allowed_origins_receive_cors_headers() {
    for origin in nova_agent::ALLOWED_CORS_ORIGINS {
        let response = app().oneshot(preflight(origin)).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{origin}");
        assert_eq!(
            response
                .headers()
                .get("access-control-allow-origin")
                .and_then(|value| value.to_str().ok()),
            Some(*origin),
        );
    }
}

#[tokio::test]
async fn foreign_origins_receive_no_cors_headers() {
    for origin in ["https://evil.example", "null", "http://localhost:1421"] {
        let response = app().oneshot(preflight(origin)).await.unwrap();
        assert!(
            response
                .headers()
                .get("access-control-allow-origin")
                .is_none(),
            "{origin} must not be allowed",
        );
    }
}

#[test]
fn allowlist_never_contains_wildcards() {
    for origin in nova_agent::ALLOWED_CORS_ORIGINS {
        assert_ne!(*origin, "*");
        assert_ne!(*origin, "null");
    }
}
