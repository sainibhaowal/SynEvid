//! Server module - HTTP router and application state

use axum::{
    body::Body,
    extract::State,
    http::{Request, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json::json;
use std::sync::Arc;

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
        .layer(middleware::from_fn(request_id_middleware));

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
}
