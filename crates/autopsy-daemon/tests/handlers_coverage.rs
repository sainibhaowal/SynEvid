//! Handler + router coverage for `autopsy-daemon` (llvm-cov all-targets:
//! handlers/repo.rs 0% and handlers/runtime.rs mostly untouched — the
//! in-crate tests only probe auth rejection + health). Drives the real
//! axum router in-process with loopback-token auth, plus one direct call
//! to the legacy list handler that has no route.

use autopsy_daemon::{
    auth::LoopbackAuth, config::DaemonConfig, events::EventStore, handlers::repo,
    repository::RepositoryManager, runtime::RuntimeManager, server::router, AppState,
};
use axum::{
    body::{to_bytes, Body},
    extract::State,
    http::{Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tempfile::TempDir;
use tower::ServiceExt;

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-daemon-handlers-{}-{id}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch");
    dir
}

fn git(repo: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .expect("git runnable");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn project_repo() -> PathBuf {
    let repo = scratch("fixture-repo");
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.name", "Test User"]);
    git(&repo, &["config", "user.email", "test@test.com"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("src/main.ts"),
        "import { helper } from './util';\nexport function entryPoint(): number { return helper() + 1; }\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/util.ts"),
        "export function helper(): number { return 41; }\n",
    )
    .unwrap();
    fs::write(
        repo.join("package.json"),
        "{\"name\":\"demo\",\"version\":\"1.0.0\"}",
    )
    .unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c1"]);
    repo
}

fn canonical(p: &Path) -> String {
    let c = p
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/");
    c.strip_prefix("//?/").unwrap_or(&c).to_string()
}

struct TestApp {
    app: Router,
    token: String,
    state: AppState,
    _data_dir: TempDir,
}

async fn test_app() -> TestApp {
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
        .with_state(state.clone());
    TestApp {
        app,
        token,
        state,
        _data_dir: data_dir,
    }
}

async fn call(
    app: &Router,
    token: Option<&str>,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header(axum::http::header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let request = match body {
        Some(value) => builder
            .header(axum::http::header::CONTENT_TYPE, "application/json")
            .body(Body::from(value.to_string()))
            .expect("request"),
        None => builder.body(Body::empty()).expect("request"),
    };
    let response = app.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024)
        .await
        .expect("body bytes");
    let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

#[test]
fn public_routes_root_health_and_cors() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(async {
            let app = test_app().await;

            // Root discovery (server.rs root handler).
            let (status, body) = call(&app.app, None, "GET", "/", None).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["daemon"], "autopsy-daemon", "{body}");

            // Health is public.
            let (status, body) = call(&app.app, None, "GET", "/api/v1/health", None).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["status"], "ok", "{body}");

            // CORS preflight wildcard.
            let (status, _body) = call(&app.app, None, "OPTIONS", "/anything/here", None).await;
            assert_eq!(status, StatusCode::OK);

            // Capabilities requires auth, then answers.
            let (status, _) = call(&app.app, None, "GET", "/api/v1/capabilities", None).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED);
            let (status, body) = call(
                &app.app,
                Some(&app.token),
                "GET",
                "/api/v1/capabilities",
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert!(body["languages"].is_array(), "{body}");
        });
}

#[test]
fn repo_handlers_end_to_end() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(async {
            let app = test_app().await;
            let token = app.token.as_str();
            let repo = project_repo();

            // Export/browse/files before any repo: honest 404s.
            let (status, body) =
                call(&app.app, Some(token), "GET", "/api/v1/repos/export", None).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
            assert!(
                body["error"]
                    .as_str()
                    .is_some_and(|e| e.contains("No active repository")),
                "{body}"
            );
            let (status, _) = call(
                &app.app,
                Some(token),
                "GET",
                "/api/v1/fs/browse?path=/tmp",
                None,
            )
            .await;
            assert_eq!(status, StatusCode::NOT_FOUND);
            let (status, _) = call(&app.app, Some(token), "GET", "/api/v1/files", None).await;
            assert_eq!(status, StatusCode::NOT_FOUND);

            // Connect a missing path: repository error surfaces.
            let (status, body) = call(
                &app.app,
                Some(token),
                "POST",
                "/api/v1/repos/connect",
                Some(json!({"root_path": "/definitely/missing-xyz-123"})),
            )
            .await;
            assert_ne!(status, StatusCode::OK, "missing repo rejected: {body}");

            // Connect the fixture.
            let (status, body) = call(
                &app.app,
                Some(token),
                "POST",
                "/api/v1/repos/connect",
                Some(json!({"root_path": canonical(&repo), "display_name": "fixture"})),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["status"], "connected", "{body}");
            let repo_id = body["repo_id"].as_str().expect("repo_id").to_string();

            // List contains it.
            let (status, body) =
                call(&app.app, Some(token), "GET", "/api/v1/repos/list", None).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert!(body.to_string().contains(&repo_id), "{body}");

            // Legacy direct handler agrees.
            let legacy = repo::list_repos(State(app.state.clone()))
                .await
                .expect("legacy list");
            assert!(legacy.0.to_string().contains(&repo_id), "{legacy:?}");

            // Export without a snapshot: daemon registration records no
            // snapshot id, so the honest answer is "No snapshot available".
            let (status, body) =
                call(&app.app, Some(token), "GET", "/api/v1/repos/export", None).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
            assert!(
                body["error"]
                    .as_str()
                    .is_some_and(|e| e.contains("No snapshot")),
                "{body}"
            );
            // With an explicit snapshot_id param the stub export resolves.
            let (status, body) = call(
                &app.app,
                Some(token),
                "GET",
                &format!("/api/v1/repos/export?repo_id={repo_id}&snapshot_id=snap-1"),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["export"], "not_implemented", "{body}");
            assert_eq!(body["snapshot_id"], "snap-1", "{body}");

            // Export with unknown repo: no snapshot available.
            let (status, body) = call(
                &app.app,
                Some(token),
                "GET",
                "/api/v1/repos/export?repo_id=bogus-repo",
                None,
            )
            .await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
            assert!(
                body["error"]
                    .as_str()
                    .is_some_and(|e| e.contains("No snapshot")),
                "{body}"
            );

            // Browse/files/file-content happy stubs with an active repo.
            let (status, body) = call(
                &app.app,
                Some(token),
                "GET",
                "/api/v1/fs/browse?path=/tmp",
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["current_path"], "/tmp", "{body}");
            let (status, body) = call(&app.app, Some(token), "GET", "/api/v1/files", None).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["repo_id"], repo_id, "{body}");
            let (status, body) = call(
                &app.app,
                Some(token),
                "GET",
                "/api/v1/files/content?path=src/main.ts",
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["file_path"], "src/main.ts", "{body}");

            // File content without path param: validation error.
            let (status, body) =
                call(&app.app, Some(token), "GET", "/api/v1/files/content", None).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

            // Switch: unknown id errors, known id switches.
            let (status, _) = call(
                &app.app,
                Some(token),
                "POST",
                "/api/v1/repos/switch",
                Some(json!({"repo_id": "bogus"})),
            )
            .await;
            assert_ne!(status, StatusCode::OK);
            let (status, body) = call(
                &app.app,
                Some(token),
                "POST",
                "/api/v1/repos/switch",
                Some(json!({"repo_id": repo_id})),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["status"], "switched", "{body}");

            // Remove: unknown ids are an idempotent no-op (200 removed);
            // known ids actually remove.
            let (status, body) = call(
                &app.app,
                Some(token),
                "POST",
                "/api/v1/repos/remove",
                Some(json!({"repo_id": "bogus"})),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["status"], "removed", "{body}");
            let (status, body) = call(
                &app.app,
                Some(token),
                "POST",
                "/api/v1/repos/remove",
                Some(json!({"repo_id": repo_id})),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["status"], "removed", "{body}");
        });
}

#[test]
fn runtime_handlers_lease_lifecycle() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(async {
            let app = test_app().await;
            let token = app.token.as_str();
            let repo = project_repo();

            let (status, body) = call(
                &app.app,
                Some(token),
                "POST",
                "/api/v1/repos/connect",
                Some(json!({"root_path": canonical(&repo)})),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            let repo_id = body["repo_id"].as_str().expect("repo_id").to_string();

            // Status before any lease: no clients.
            let (status, body) =
                call(&app.app, Some(token), "GET", "/api/v1/runtime/status", None).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["active_repo_id"], repo_id, "{body}");
            assert_eq!(
                body["connected_clients"]["connected_clients"]
                    .as_array()
                    .map(Vec::len),
                Some(0),
                "{body}"
            );

            // Connect a lease (full body, then defaults-only body).
            let (status, body) = call(
                &app.app,
                Some(token),
                "POST",
                "/api/v1/runtime/connect",
                Some(json!({
                    "client_id": "cli-1",
                    "client_type": "cli",
                    "repository_id": repo_id,
                    "session_id": "sess-1",
                    "workflow_id": "wf-1",
                    "last_event_seq": 7
                })),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            let lease_id = body["lease_id"].as_str().expect("lease").to_string();
            assert_eq!(body["session_id"], "sess-1", "{body}");

            let (status, body) = call(
                &app.app,
                Some(token),
                "POST",
                "/api/v1/runtime/connect",
                Some(json!({})),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "defaults connect: {body}");
            assert!(body["lease_id"].is_string(), "{body}");

            // Heartbeat happy + unknown lease.
            let (status, body) = call(
                &app.app,
                Some(token),
                "POST",
                "/api/v1/runtime/heartbeat",
                Some(json!({"lease_id": lease_id, "last_event_seq": 9})),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["status"], "ok", "{body}");
            let (status, _) = call(
                &app.app,
                Some(token),
                "POST",
                "/api/v1/runtime/heartbeat",
                Some(json!({"lease_id": "lease_bogus"})),
            )
            .await;
            assert_ne!(status, StatusCode::OK, "bogus lease rejected");

            // Status now lists the connected client.
            let (status, body) =
                call(&app.app, Some(token), "GET", "/api/v1/runtime/status", None).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            let clients = body["connected_clients"]["connected_clients"]
                .as_array()
                .expect("clients");
            assert!(!clients.is_empty(), "leases listed: {body}");

            // Disconnect by lease, then by client id.
            let (status, body) = call(
                &app.app,
                Some(token),
                "POST",
                "/api/v1/runtime/disconnect",
                Some(json!({"lease_id": lease_id})),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["status"], "disconnected", "{body}");
            let (status, body) = call(
                &app.app,
                Some(token),
                "POST",
                "/api/v1/runtime/disconnect",
                Some(json!({"client_id": "anonymous"})),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
        });
}
