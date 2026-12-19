//! Server module - HTTP router and application state

use axum::{
    body::Body,
    extract::State,
    http::{Request, StatusCode, Uri},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Instant;

use crate::handlers::{repo, runtime};
use crate::{error::AppError, AppState};

/// Build the main router with all routes
pub fn router(state: AppState) -> Result<axum::Router<AppState>, AppError> {
    let protected_api: Router<AppState> = Router::new()
        // Repository management
        .route("/api/v1/repos/connect", post(repo::connect))
        .route("/api/v1/repos/list", get(repo::list))
        .route("/api/v1/repos/switch", post(repo::switch))
        .route("/api/v1/repos/remove", post(repo::remove))
        .route("/api/v1/repos/export", get(repo::export))
        // Runtime (lease management)
        .route("/api/v1/runtime/connect", post(runtime::connect))
        .route("/api/v1/runtime/heartbeat", post(runtime::heartbeat))
        .route("/api/v1/runtime/disconnect", post(runtime::disconnect))
        .route("/api/v1/runtime/status", get(runtime::status))
        // Filesystem
        .route("/api/v1/fs/browse", get(repo::browse))
        .route("/api/v1/files", get(repo::files))
        .route("/api/v1/files/content", get(repo::file_content))
        // Capabilities
        .route("/api/v1/capabilities", get(capabilities))
        .route_layer(middleware::from_fn_with_state(
            state.loopback_auth.clone(),
            require_loopback_auth,
        ));

    let router = Router::new()
        .merge(protected_api)
        // Liveness is public so launchers can wait for startup without credentials.
        .route("/api/v1/health", get(health_check))
        // CORS preflight
        .route("/{*path}", axum::routing::options(cors_preflight))
        // Root
        .route("/", get(root))
        // Request ID middleware for correlation across all routes
        .layer(middleware::from_fn(request_id_middleware))
        // Phase 10: performance budget middleware — measures latency and applies
        // budget exhaustion (PASS -> PARTIAL) for all API responses
        .layer(middleware::from_fn(budget_middleware));

    Ok(router)
}

async fn require_loopback_auth(
    State(auth): State<Arc<crate::auth::LoopbackAuth>>,
    request: Request<Body>,
    next: Next,
) -> Response {
    if auth.is_disabled()
        || auth
            .extract_from_headers(request.headers())
            .is_some_and(|token| auth.validate(&token))
    {
        return next.run(request).await;
    }

    (
        StatusCode::UNAUTHORIZED,
        Json(json!({
            "error_code": "ERR-AUTH-401",
            "error": "A valid local loopback token is required"
        })),
    )
        .into_response()
}

/// Health check endpoint
async fn health_check() -> impl axum::response::IntoResponse {
    use axum::Json;

    Json(json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "daemon": "autopsy-daemon",
        "engine": "offline-deterministic"
    }))
}

/// Root endpoint
async fn root() -> impl axum::response::IntoResponse {
    use axum::Json;

    Json(serde_json::json!({
        "daemon": "autopsy-daemon",
        "status": "online",
        "version": env!("CARGO_PKG_VERSION"),
        "engine": "offline-deterministic",
        "api_base": "/api/v1",
        "documentation": "/api/v1/capabilities"
    }))
}

/// CORS preflight handler
async fn cors_preflight() -> impl axum::response::IntoResponse {
    use axum::http::StatusCode;
    (StatusCode::OK, [("Access-Control-Allow-Origin", "*")])
}

/// Request ID header name
const REQUEST_ID_HEADER: &str = "x-synevid-request-id";

/// Request ID middleware - generates and propagates request IDs for correlation
async fn request_id_middleware(mut request: Request<Body>, next: Next) -> Response {
    // Extract or generate request ID
    let request_id = request
        .headers()
        .get(REQUEST_ID_HEADER)
        .and_then(|h| h.to_str().ok())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("req-{}", uuid::Uuid::new_v4().simple()));

    // Store request ID in extensions for handlers to access
    request.extensions_mut().insert(request_id.clone());

    // Run the request
    let mut response = next.run(request).await;

    // Add request ID to response headers for correlation
    response
        .headers_mut()
        .insert(REQUEST_ID_HEADER, request_id.parse().unwrap());

    response
}

/// Parse `budget_ms` query parameter from request URI
fn parse_budget_ms_from_uri(uri: &Uri) -> Option<f64> {
    let query = uri.query()?;
    for param in query.split('&') {
        if let Some((key, value)) = param.split_once('=') {
            if key == "budget_ms" {
                return value
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite() && *v > 0.0);
            }
        }
    }
    None
}

/// Budget middleware - measures request latency and applies budget exhaustion logic.
///
/// Measures wall-clock latency from request start to response completion.
/// Parses optional `budget_ms` query parameter. If measured latency exceeds
/// the budget, `budget_exhausted` is set to true and any `PASS` verdict in
/// the JSON response body is downgraded to `PARTIAL`.
async fn budget_middleware(request: Request<Body>, next: Next) -> Response {
    let start_time = Instant::now();
    let budget_ms = parse_budget_ms_from_uri(request.uri());

    let mut response = next.run(request).await;

    let latency_ms = start_time.elapsed().as_secs_f64() * 1000.0;
    let budget_exhausted = budget_ms.is_some_and(|b| latency_ms > b);

    // Only decorate JSON responses
    if response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.contains("application/json"))
        .unwrap_or(false)
    {
        let (mut parts, body) = response.into_parts();
        let bytes = match axum::body::to_bytes(body, 1024 * 1024).await {
            Ok(b) => b,
            Err(_) => {
                return Response::from_parts(parts, Body::from(Vec::new()));
            }
        };

        let mut value: Value = match serde_json::from_slice(&bytes) {
            Ok(v) => v,
            Err(_) => return Response::from_parts(parts, Body::from(bytes)),
        };

        if let Some(obj) = value.as_object_mut() {
            obj.insert("latency_ms".to_string(), json!(latency_ms));
            if let Some(b) = budget_ms {
                obj.insert("budget_ms".to_string(), json!(b));
            }
            obj.insert("budget_exhausted".to_string(), json!(budget_exhausted));

            // Budget exhaustion downgrades PASS to PARTIAL — never PASS on over-budget
            if budget_exhausted {
                if let Some(verdict) = obj.get("verdict").and_then(|v| v.as_str()) {
                    if verdict == "PASS" {
                        obj.insert("verdict".to_string(), json!("PARTIAL"));
                    }
                }
            }
        }

        if let Ok(new_bytes) = serde_json::to_vec(&value) {
            // Remove content-length since body length changed
            parts.headers.remove("content-length");
            response = Response::from_parts(parts, Body::from(new_bytes));
        } else {
            response = Response::from_parts(parts, Body::from(bytes));
        }
    }

    response
}

/// Capabilities endpoint
async fn capabilities() -> impl axum::response::IntoResponse {
    use axum::Json;

    Json(json!({
        "languages": ["TypeScript", "JavaScript", "Python", "Go", "Rust", "Java", "C#"],
        "resolvers": ["imports", "references", "calls", "inherits", "implements"],
        "layouts": ["force-directed", "hierarchical"],
        "gates": ["CLEAN_ARCHITECTURE_LAYERS", "NO_CIRCULAR_DEPS", "API_COMPATIBILITY"],
        "storage_engine": "sqlite",
        "coverage_state": "verified",
        "error": null
    }))
}

pub use crate::handlers;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        auth::LoopbackAuth, config::DaemonConfig, events::EventStore,
        repository::RepositoryManager, runtime::RuntimeManager, AppState,
    };
    use axum::body::to_bytes;
    use std::sync::Arc;
    use tempfile::TempDir;
    use tower::ServiceExt;

    async fn test_app() -> (Router, String, TempDir) {
        let data_dir = tempfile::tempdir().expect("temporary daemon data dir");
        let auth = Arc::new(LoopbackAuth::new(data_dir.path()).expect("loopback auth"));
        let token = auth.ensure_token();
        let state = AppState {
            config: DaemonConfig::default(),
            event_store: Arc::new(EventStore::new(data_dir.path()).expect("event store")),
            runtime_manager: Arc::new(RuntimeManager::new()),
            repository_manager: Arc::new(
                RepositoryManager::new(data_dir.path())
                    .await
                    .expect("repository manager"),
            ),
            loopback_auth: auth,
        };
        let app = router(state.clone())
            .expect("daemon router")
            .with_state(state);
        (app, token, data_dir)
    }

    #[tokio::test]
    async fn protected_routes_reject_missing_and_invalid_tokens() {
        let (app, _, _data_dir) = test_app().await;
        for authorization in [None, Some("Bearer incorrect-token")] {
            let mut request = Request::builder().uri("/api/v1/runtime/status");
            if let Some(value) = authorization {
                request = request.header(axum::http::header::AUTHORIZATION, value);
            }
            let response = app
                .clone()
                .oneshot(request.body(Body::empty()).expect("request"))
                .await
                .expect("response");
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
            let body = to_bytes(response.into_body(), 4096)
                .await
                .expect("error response body");
            let value: serde_json::Value =
                serde_json::from_slice(&body).expect("structured error JSON");
            assert_eq!(value["error_code"], "ERR-AUTH-401");
        }
    }

    #[tokio::test]
    async fn valid_token_is_accepted_and_health_remains_public() {
        let (app, token, _data_dir) = test_app().await;
        let protected = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/runtime/status")
                    .header(axum::http::header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .expect("authenticated request"),
            )
            .await
            .expect("authenticated response");
        assert_eq!(protected.status(), StatusCode::OK);

        let health = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/health")
                    .body(Body::empty())
                    .expect("health request"),
            )
            .await
            .expect("health response");
        assert_eq!(health.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn budget_middleware_adds_latency_ms_to_response() {
        let (app, token, _data_dir) = test_app().await;
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/health")
                    .header(axum::http::header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .expect("health request"),
            )
            .await
            .expect("health response");

        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 4096)
            .await
            .expect("response body");
        let value: Value = serde_json::from_slice(&body).expect("health JSON");
        assert!(
            value.get("latency_ms").is_some(),
            "latency_ms field missing: {value}"
        );
        assert!(
            value.get("latency_ms").and_then(|v| v.as_f64()).is_some(),
            "latency_ms should be a number"
        );
    }

    #[tokio::test]
    async fn budget_middleware_adds_budget_ms_when_requested() {
        let (app, token, _data_dir) = test_app().await;
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/health?budget_ms=500")
                    .header(axum::http::header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .expect("health request"),
            )
            .await
            .expect("health response");

        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 4096)
            .await
            .expect("response body");
        let value: Value = serde_json::from_slice(&body).expect("health JSON");
        assert_eq!(value.get("budget_ms").and_then(|v| v.as_f64()), Some(500.0));
        assert_eq!(
            value.get("budget_exhausted").and_then(|v| v.as_bool()),
            Some(false)
        );
        assert!(
            value.get("latency_ms").and_then(|v| v.as_f64()).is_some(),
            "latency_ms should be present"
        );
    }

    #[tokio::test]
    async fn budget_middleware_no_budget_param_returns_null() {
        let (app, token, _data_dir) = test_app().await;
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/health")
                    .header(axum::http::header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .expect("health request"),
            )
            .await
            .expect("health response");

        let body = to_bytes(response.into_body(), 4096)
            .await
            .expect("response body");
        let value: Value = serde_json::from_slice(&body).expect("health JSON");
        assert_eq!(value.get("budget_ms"), None);
        assert_eq!(
            value.get("budget_exhausted").and_then(|v| v.as_bool()),
            Some(false)
        );
    }

    #[tokio::test]
    async fn budget_middleware_downgrades_pass_to_partial() {
        let test_router = Router::new()
            .route(
                "/verdict-pass",
                get(|| async {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                    Json(json!({ "verdict": "PASS" }))
                }),
            )
            .layer(middleware::from_fn(budget_middleware));

        // Over budget -> PASS must downgrade to PARTIAL
        let over_budget = test_router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/verdict-pass?budget_ms=0.5")
                    .body(Body::empty())
                    .expect("over-budget request"),
            )
            .await
            .expect("over-budget response");

        assert_eq!(over_budget.status(), StatusCode::OK);
        let body = to_bytes(over_budget.into_body(), 4096)
            .await
            .expect("response body");
        let value: Value = serde_json::from_slice(&body).expect("verdict JSON");

        assert_eq!(
            value.get("budget_exhausted").and_then(|v| v.as_bool()),
            Some(true),
            "budget_exhausted should be true when latency exceeds budget_ms"
        );
        assert_eq!(
            value.get("verdict").and_then(|v| v.as_str()),
            Some("PARTIAL"),
            "PASS verdict must downgrade to PARTIAL when budget is exhausted"
        );
        assert_eq!(value.get("budget_ms").and_then(|v| v.as_f64()), Some(0.5));
        assert!(
            value.get("latency_ms").and_then(|v| v.as_f64()).is_some(),
            "latency_ms should be present"
        );

        // Within budget -> PASS remains PASS
        let within_budget = test_router
            .oneshot(
                Request::builder()
                    .uri("/verdict-pass?budget_ms=5000")
                    .body(Body::empty())
                    .expect("within-budget request"),
            )
            .await
            .expect("within-budget response");

        let body_ok = to_bytes(within_budget.into_body(), 4096)
            .await
            .expect("within-budget body");
        let value_ok: Value = serde_json::from_slice(&body_ok).expect("within-budget JSON");
        assert_eq!(
            value_ok.get("budget_exhausted").and_then(|v| v.as_bool()),
            Some(false)
        );
        assert_eq!(
            value_ok.get("verdict").and_then(|v| v.as_str()),
            Some("PASS")
        );
    }

    #[tokio::test]
    async fn budget_middleware_ignores_invalid_budget_and_preserves_non_json() {
        let test_router = Router::new()
            .route("/plain", get(|| async { "plain text" }))
            .route("/json", get(|| async { Json(json!({ "ok": true })) }))
            .layer(middleware::from_fn(budget_middleware));

        for bad in ["0", "-5", "abc", "NaN", "inf"] {
            let res = test_router
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(format!("/json?budget_ms={bad}"))
                        .body(Body::empty())
                        .expect("bad budget request"),
                )
                .await
                .expect("bad budget response");
            let body = to_bytes(res.into_body(), 4096).await.expect("body");
            let value: Value = serde_json::from_slice(&body).expect("json");
            assert_eq!(
                value.get("budget_ms"),
                None,
                "invalid budget {bad} must be ignored"
            );
            assert_eq!(
                value.get("budget_exhausted").and_then(|v| v.as_bool()),
                Some(false)
            );
        }

        let plain = test_router
            .oneshot(
                Request::builder()
                    .uri("/plain?budget_ms=10")
                    .body(Body::empty())
                    .expect("plain request"),
            )
            .await
            .expect("plain response");
        assert_eq!(plain.status(), StatusCode::OK);
        let plain_body = to_bytes(plain.into_body(), 4096).await.expect("plain body");
        assert_eq!(&plain_body[..], b"plain text");
    }

    #[tokio::test]
    async fn repo_and_runtime_http_endpoints_end_to_end() {
        let (app, token, _data_dir) = test_app().await;
        let repo_dir = tempfile::tempdir().expect("repo_dir");
        let auth = format!("Bearer {token}");

        // Root & capabilities
        let root_res = app
            .clone()
            .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(root_res.status(), StatusCode::OK);

        let caps_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/capabilities")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(caps_res.status(), StatusCode::OK);

        let status_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/runtime/status")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(status_res.status(), StatusCode::OK);

        // Connect repo
        let connect_body = serde_json::json!({
            "root_path": repo_dir.path().to_string_lossy(),
            "display_name": "Demo"
        });
        let connect_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/repos/connect")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .header(axum::http::header::CONTENT_TYPE, "application/json")
                    .body(Body::from(connect_body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(connect_res.status(), StatusCode::OK);
        let conn_bytes = to_bytes(connect_res.into_body(), 8192).await.unwrap();
        let conn_json: Value = serde_json::from_slice(&conn_bytes).unwrap();
        let repo_id = conn_json["repo_id"].as_str().unwrap().to_string();

        // List repos
        let list_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/repos/list")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(list_res.status(), StatusCode::OK);

        // Switch repo (valid + missing -> error)
        let switch_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/repos/switch")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .header(axum::http::header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::json!({ "repo_id": repo_id }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(switch_res.status(), StatusCode::OK);

        let switch_missing = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/repos/switch")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .header(axum::http::header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::json!({ "repo_id": "missing" }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_ne!(switch_missing.status(), StatusCode::OK);

        // Export repo (no snapshot yet -> 404)
        let export_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/repos/export")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(export_res.status(), StatusCode::NOT_FOUND);

        // Browse, files, and file_content while repo is active
        let browse_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/fs/browse?path=.")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(browse_res.status(), StatusCode::OK);

        let files_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/files")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(files_res.status(), StatusCode::OK);

        let fc_ok = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/files/content?path=a.ts")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(fc_ok.status(), StatusCode::OK);

        let fc_missing = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/files/content")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(fc_missing.status(), StatusCode::BAD_REQUEST);

        // Runtime connect -> heartbeat -> disconnect
        let rt_conn = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/runtime/connect")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .header(axum::http::header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "client_id": "c1",
                            "client_type": "cli",
                            "repository_id": repo_id,
                            "session_id": "s1",
                            "workflow_id": "w1",
                            "last_event_seq": 0
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(rt_conn.status(), StatusCode::OK);
        let rt_bytes = to_bytes(rt_conn.into_body(), 8192).await.unwrap();
        let rt_json: Value = serde_json::from_slice(&rt_bytes).unwrap();
        let lease_id = rt_json["lease_id"].as_str().unwrap().to_string();
        assert!(!lease_id.is_empty());

        let rt_hb = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/runtime/heartbeat")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .header(axum::http::header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "lease_id": lease_id,
                            "last_event_seq": 1,
                            "session_id": "s1"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(rt_hb.status(), StatusCode::OK);

        let rt_disc = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/runtime/disconnect")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .header(axum::http::header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::json!({ "lease_id": lease_id }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(rt_disc.status(), StatusCode::OK);

        // Remove repo
        let remove_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/repos/remove")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .header(axum::http::header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::json!({ "repo_id": repo_id }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(remove_res.status(), StatusCode::OK);

        // Browse & files without active repo -> 404
        let browse_404 = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/fs/browse")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(browse_404.status(), StatusCode::NOT_FOUND);

        let files_404 = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/files")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(files_404.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn cors_request_id_export_list_repos_and_middleware_edge_arms() {
        let (app, token, data_dir) = test_app().await;
        let auth = format!("Bearer {token}");

        // CORS preflight OPTIONS + explicit x-synevid-request-id echo
        let cors = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("OPTIONS")
                    .uri("/api/v1/preflight-check")
                    .header(REQUEST_ID_HEADER, "custom-req-42")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(cors.status(), StatusCode::OK);
        assert_eq!(
            cors.headers()
                .get("access-control-allow-origin")
                .and_then(|v| v.to_str().ok()),
            Some("*")
        );
        assert_eq!(
            cors.headers()
                .get(REQUEST_ID_HEADER)
                .and_then(|v| v.to_str().ok()),
            Some("custom-req-42")
        );

        // Export without active repo -> 404
        let export_no_repo = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/repos/export")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(export_no_repo.status(), StatusCode::NOT_FOUND);

        // Export with explicit repo_id & snapshot_id -> 200 not_implemented stub
        let export_stub = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/repos/export?repo_id=r1&snapshot_id=s1")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(export_stub.status(), StatusCode::OK);
        let exp_body = to_bytes(export_stub.into_body(), 4096).await.unwrap();
        let exp_json: Value = serde_json::from_slice(&exp_body).unwrap();
        assert_eq!(exp_json["export"], "not_implemented");

        // Runtime status when an active repository is registered
        let repo_dir = tempfile::tempdir().expect("repo_dir");
        let _ = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/repos/connect")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .header(axum::http::header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "root_path": repo_dir.path().to_string_lossy()
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status_active = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/runtime/status?foo=bar&budget_ms=1000")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(status_active.status(), StatusCode::OK);

        // Legacy handlers::repo::list_repos direct call
        let state = AppState {
            config: DaemonConfig::default(),
            event_store: Arc::new(EventStore::new(data_dir.path()).expect("events")),
            runtime_manager: Arc::new(RuntimeManager::new()),
            repository_manager: Arc::new(
                RepositoryManager::new(data_dir.path())
                    .await
                    .expect("repos"),
            ),
            loopback_auth: Arc::new(LoopbackAuth::disabled()),
        };
        let Json(legacy_list) = crate::handlers::repo::list_repos(State(state))
            .await
            .expect("list_repos");
        assert!(legacy_list.is_array());

        // budget_middleware with invalid JSON body and >1 MiB JSON body
        let edge_router = Router::new()
            .route(
                "/bad-json",
                get(|| async {
                    Response::builder()
                        .header("content-type", "application/json")
                        .body(Body::from("{not json"))
                        .unwrap()
                }),
            )
            .route(
                "/huge-json",
                get(|| async {
                    Response::builder()
                        .header("content-type", "application/json")
                        .body(Body::from(vec![b' '; 1024 * 1024 + 16]))
                        .unwrap()
                }),
            )
            .layer(middleware::from_fn(budget_middleware));

        let bad_json = edge_router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/bad-json")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let bad_body = to_bytes(bad_json.into_body(), 4096).await.unwrap();
        assert_eq!(&bad_body[..], b"{not json");

        let huge_json = edge_router
            .oneshot(
                Request::builder()
                    .uri("/huge-json")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let huge_body = to_bytes(huge_json.into_body(), 4096).await.unwrap();
        assert!(huge_body.is_empty());

        // Over-budget response must downgrade PASS to PARTIAL.
        let budget_router = Router::new()
            .route(
                "/slow-pass",
                get(|| async {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                    Json(json!({ "verdict": "PASS" }))
                }),
            )
            .layer(middleware::from_fn(budget_middleware));
        let slow_resp = budget_router
            .oneshot(
                Request::builder()
                    .uri("/slow-pass?budget_ms=0.0001")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let slow_body = to_bytes(slow_resp.into_body(), 4096).await.unwrap();
        let slow_json: Value = serde_json::from_slice(&slow_body).unwrap();
        assert_eq!(slow_json["budget_exhausted"], true);
        assert_eq!(slow_json["verdict"], "PARTIAL");
    }
}
