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
        // Phase 11: real-only Prometheus metrics & digest-verifiable diagnostics bundle
        .route("/api/v1/metrics", get(metrics_handler))
        .route("/api/v1/diagnostics/bundle", get(diagnostics_bundle))
        .route(
            "/api/v1/diagnostics/bundle/verify",
            post(diagnostics_bundle_verify),
        )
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
        // Request ID + structured logging + metrics middleware for correlation across all routes
        .layer(middleware::from_fn_with_state(
            state.clone(),
            request_id_middleware,
        ))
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

/// Health check endpoint (enriched per Phase 11 P11-07)
async fn health_check(State(state): State<AppState>) -> impl axum::response::IntoResponse {
    use axum::Json;

    let last_event_seq = state.event_store.latest_seq();
    let live_queue_depth = state.event_store.buffered_event_count();
    Json(json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "daemon": "autopsy-daemon",
        "engine": "offline-deterministic",
        "uptime_secs": state.metrics.uptime_secs(),
        "live_queue_depth": live_queue_depth,
        "last_event_seq": last_event_seq
    }))
}

/// Phase 11 P11-05: Prometheus metrics endpoint (maintained counters only).
async fn metrics_handler(State(state): State<AppState>) -> Response {
    let last_event_seq = state.event_store.latest_seq();
    let live_queue_depth = state.event_store.buffered_event_count();
    let body = state.metrics.render_prometheus(
        env!("CARGO_PKG_VERSION"),
        live_queue_depth,
        last_event_seq,
    );
    Response::builder()
        .status(StatusCode::OK)
        .header(
            axum::http::header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )
        .body(Body::from(body))
        .unwrap()
}

/// Phase 11 P11-06: Export bounded, redacted, digest-verifiable diagnostics bundle.
async fn diagnostics_bundle(State(state): State<AppState>) -> impl axum::response::IntoResponse {
    let last_event_seq = state.event_store.latest_seq();
    let live_queue_depth = state.event_store.buffered_event_count();
    let health = json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "daemon": "autopsy-daemon",
        "uptime_secs": state.metrics.uptime_secs(),
        "live_queue_depth": live_queue_depth,
        "last_event_seq": last_event_seq
    });
    let caps = json!({
        "languages": ["TypeScript", "JavaScript", "Python", "Go", "Rust", "Java", "C#"],
        "diagnostics_bundle": true,
        "metrics_endpoint": "/api/v1/metrics"
    });
    let bundle = state.metrics.build_diagnostics_bundle(
        "autopsy-daemon",
        env!("CARGO_PKG_VERSION"),
        health,
        caps,
        vec![],
    );
    Json(bundle)
}

/// Phase 11 P11-06: Verify an imported diagnostics bundle (read-only; executes nothing).
async fn diagnostics_bundle_verify(Json(bundle): Json<Value>) -> Response {
    match crate::observability::verify_diagnostics_bundle(&bundle) {
        Ok(summary) => (StatusCode::OK, Json(summary)).into_response(),
        Err(msg) => (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "valid": false,
                "error_code": if msg.starts_with("ERR-DIAG-FORMAT") {
                    "ERR-DIAG-FORMAT"
                } else if msg.starts_with("ERR-DIAG-TAMPER") {
                    "ERR-DIAG-TAMPER"
                } else {
                    "ERR-DIAG-DIGEST"
                },
                "error": msg,
                "next_action": "Re-export a fresh bundle from GET /api/v1/diagnostics/bundle without modifying it."
            })),
        )
            .into_response(),
    }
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

/// Request ID middleware - sanitizes/generates request IDs, records §4 log records & real metrics.
async fn request_id_middleware(
    State(state): State<AppState>,
    mut request: Request<Body>,
    next: Next,
) -> Response {
    let started = std::time::Instant::now();
    let method_str = request.method().as_str().to_string();
    let path_str = request.uri().path().to_string();
    let operation_id = crate::observability::compute_operation_id(&method_str, &path_str);
    let budget_ms = parse_budget_ms_from_uri(request.uri());

    // Sanitize inbound request ID; reject empty/oversize/control-char values by regenerating.
    let request_id = request
        .headers()
        .get(REQUEST_ID_HEADER)
        .and_then(|h| h.to_str().ok())
        .and_then(crate::observability::sanitize_request_id)
        .unwrap_or_else(|| state.metrics.next_request_id("autopsy-daemon"));

    request.extensions_mut().insert(request_id.clone());

    let mut response = next.run(request).await;
    let status = response.status().as_u16();
    let duration_ms = started.elapsed().as_secs_f64() * 1000.0;
    let budget_exhausted = budget_ms.is_some_and(|b| duration_ms > b);

    state.metrics.record_request(&method_str, &path_str, status);
    let error_code = if status == 401 {
        Some("ERR-AUTH-401".to_string())
    } else if status >= 400 {
        Some(format!("ERR-HTTP-{status}"))
    } else {
        None
    };
    if let Some(code) = &error_code {
        state.metrics.record_error(code);
    }

    state.metrics.record_log(crate::observability::LogRecord {
        timestamp: chrono::Utc::now().to_rfc3339(),
        severity: if status >= 500 {
            "error"
        } else if status >= 400 {
            "warn"
        } else {
            "info"
        }
        .to_string(),
        class: "transport".to_string(),
        component: "autopsy-daemon".to_string(),
        component_version: env!("CARGO_PKG_VERSION").to_string(),
        operation_id,
        request_id: request_id.clone(),
        client_id: None,
        client_type: None,
        repository_id: None,
        snapshot_id: None,
        session_id: None,
        workflow_id: None,
        event_seq: Some(state.event_store.latest_seq()),
        status: if status >= 400 { "ERROR" } else { "OK" }.to_string(),
        error_code,
        duration_ms: Some(duration_ms),
        budget_ms,
        budget_exhausted,
        coverage_state: None,
        truncated: false,
        result_digest: None,
        message: format!("{method_str} {path_str} -> {status}"),
    });

    if let Ok(header_val) = request_id.parse() {
        response.headers_mut().insert(REQUEST_ID_HEADER, header_val);
    }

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
            metrics: Arc::new(crate::observability::MetricsRegistry::new()),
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
            metrics: Arc::new(crate::observability::MetricsRegistry::new()),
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

    #[tokio::test]
    async fn phase11_metrics_health_request_id_and_diagnostics_bundle_e2e() {
        let (app, token, _data_dir) = test_app().await;
        let auth = format!("Bearer {token}");

        // Metrics requires loopback auth (401 without token).
        let unauth = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/metrics")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        // Two identical health calls get distinct request IDs and enriched fields.
        let h1 = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let h2 = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let id1 = h1
            .headers()
            .get(REQUEST_ID_HEADER)
            .and_then(|v| v.to_str().ok())
            .unwrap()
            .to_string();
        let id2 = h2
            .headers()
            .get(REQUEST_ID_HEADER)
            .and_then(|v| v.to_str().ok())
            .unwrap()
            .to_string();
        assert_ne!(id1, id2);
        let h1_json: Value =
            serde_json::from_slice(&to_bytes(h1.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(h1_json["status"], "ok");
        assert!(h1_json.get("uptime_secs").is_some());
        assert!(h1_json.get("live_queue_depth").is_some());
        assert!(h1_json.get("last_event_seq").is_some());

        // Oversize inbound request ID is regenerated.
        let oversized = "x".repeat(200);
        let h3 = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/health")
                    .header(REQUEST_ID_HEADER, &oversized)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let id3 = h3
            .headers()
            .get(REQUEST_ID_HEADER)
            .and_then(|v| v.to_str().ok())
            .unwrap();
        assert_ne!(id3, oversized);
        assert!(id3.starts_with("req-autopsy-daemon-"));

        // Authenticated metrics reflects real recorded counters.
        let m = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/metrics")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(m.status(), StatusCode::OK);
        let m_text =
            String::from_utf8(to_bytes(m.into_body(), 16384).await.unwrap().to_vec()).unwrap();
        assert!(m_text.contains("autopsy_daemon_up 1"));
        assert!(m_text.contains("autopsy_requests_total"));
        assert!(m_text.contains("ERR-AUTH-401"));

        // Export diagnostics bundle -> verify OK -> tamper reject -> bad format reject.
        let b_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/diagnostics/bundle")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(b_resp.status(), StatusCode::OK);
        let bundle: Value =
            serde_json::from_slice(&to_bytes(b_resp.into_body(), 65536).await.unwrap()).unwrap();
        assert_eq!(bundle["manifest"]["format"], "synevid-diagnostics/1");
        assert!(bundle["log_tail"].as_array().unwrap().len() >= 4);

        let v_ok = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/diagnostics/bundle/verify")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .header(axum::http::header::CONTENT_TYPE, "application/json")
                    .body(Body::from(bundle.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let v_ok_status = v_ok.status();
        let v_ok_body =
            String::from_utf8_lossy(&to_bytes(v_ok.into_body(), 4096).await.unwrap()).to_string();
        assert_eq!(v_ok_status, StatusCode::OK, "verify failed: {v_ok_body}");

        let mut tampered = bundle.clone();
        tampered["health"]["status"] = json!("forged");
        let v_bad = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/diagnostics/bundle/verify")
                    .header(axum::http::header::AUTHORIZATION, &auth)
                    .header(axum::http::header::CONTENT_TYPE, "application/json")
                    .body(Body::from(tampered.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(v_bad.status(), StatusCode::BAD_REQUEST);
        let v_bad_json: Value =
            serde_json::from_slice(&to_bytes(v_bad.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(v_bad_json["error_code"], "ERR-DIAG-TAMPER");
    }
}
