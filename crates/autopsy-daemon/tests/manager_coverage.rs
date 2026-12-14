//! Coverage-gap tests for `autopsy-daemon` compiled modules
//! (llvm-cov all-targets: crate 24.90% before this batch — events,
//! repository, runtime, auth, error, config were exercised only via
//! two auth-middleware tests): direct manager/store/auth/error tests.

use autopsy_daemon::auth::LoopbackAuth;
use autopsy_daemon::config::DaemonConfig;
use autopsy_daemon::error::AppError;
use autopsy_daemon::events::{EventRecord, EventStore};
use autopsy_daemon::repository::RepositoryManager;
use autopsy_daemon::runtime::{ClientType, RuntimeManager};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-daemon-mgr-{}-{id}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch");
    dir
}

fn event(event_type: &str, session: Option<&str>) -> EventRecord {
    EventRecord {
        seq_id: 0,
        event_type: event_type.to_string(),
        timestamp: 1_700_000_000_000,
        source_client_id: "cli-1".to_string(),
        source_client_type: "cli".to_string(),
        source_lease_id: None,
        repository_id: Some("repo-1".to_string()),
        session_id: session.map(str::to_string),
        workflow_id: None,
        payload: serde_json::json!({"hello": "world"}),
        evidence_digest: "digest".to_string(),
    }
}

#[tokio::test]
async fn event_store_append_broadcast_persist_and_replay() {
    let dir = scratch("events");
    let store = EventStore::new(&dir).expect("store opens");
    let mut rx = store.subscribe();

    let seq = store.append(event("boot", None)).await;
    assert_eq!(seq, 1, "first assigned seq is 1 on an empty store");
    assert_eq!(store.latest_seq(), 1);
    let received = rx.recv().await.expect("broadcast delivered");
    assert_eq!(received.event_type, "boot");

    let seq2 = store.append(event("step", Some("sess-9"))).await;
    assert_eq!(seq2, 2);
    assert_eq!(store.latest_seq(), 2);
    let since = store.get_events_since(0, 10).await;
    assert!(
        since.iter().any(|e| e.seq_id == 1) && since.iter().any(|e| e.seq_id == 2),
        "{since:?}"
    );
    assert!(store.get_events_since(2, 10).await.is_empty());

    // Persistence is a background blocking insert: give it a moment, then
    // a fresh store over the same dir replays from SQLite alone.
    tokio::time::sleep(Duration::from_millis(300)).await;
    drop(store);
    let reopened = EventStore::new(&dir).expect("store reopens");
    assert_eq!(reopened.latest_seq(), 2, "sequence survives restart");
    let replayed = reopened.get_events_since(0, 10).await;
    assert_eq!(
        replayed.iter().map(|e| e.seq_id).collect::<Vec<_>>(),
        [1, 2],
        "sqlite replay: {replayed:?}"
    );
    assert_eq!(
        reopened
            .get_latest_session()
            .await
            .expect("latest session query")
            .as_deref(),
        Some("sess-9")
    );
    let _ = fs::remove_dir_all(&dir);
}

fn project_dir(name: &str) -> PathBuf {
    let dir = scratch(name);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    dir
}

#[tokio::test]
async fn repository_manager_lifecycle() {
    let data_dir = scratch("repo-data");
    let mgr = RepositoryManager::new(&data_dir)
        .await
        .expect("manager opens");
    assert!(mgr.list_repositories().is_empty());
    assert!(mgr.get_active_repository().is_none());

    let proj_a = project_dir("repo-a");
    let rec_a = mgr
        .register_repository(&proj_a, Some("proj-a".to_string()))
        .await
        .expect("register A");
    assert_eq!(rec_a.display_name, "proj-a");
    assert_eq!(
        mgr.get_active_repo_id().as_deref(),
        Some(rec_a.repo_id.as_str())
    );
    assert_eq!(
        mgr.get_repository(&rec_a.repo_id).unwrap().root_path,
        rec_a.root_path
    );

    // Re-registering the same path returns the same record id.
    let again = mgr
        .register_repository(&proj_a, None)
        .await
        .expect("re-register");
    assert_eq!(again.repo_id, rec_a.repo_id);

    let missing = mgr
        .switch_repository("nope")
        .await
        .expect_err("switch missing");
    assert!(missing.contains("not found"), "{missing}");
    assert!(mgr.refresh_repository("nope").await.is_err());

    let proj_b = project_dir("repo-b");
    let rec_b = mgr
        .register_repository(&proj_b, None)
        .await
        .expect("register B");
    assert!(
        rec_b.display_name.ends_with("repo-b"),
        "display name defaults to dir name: {}",
        rec_b.display_name
    );
    let switched = mgr
        .switch_repository(&rec_a.repo_id)
        .await
        .expect("switch back");
    assert_eq!(switched.repo_id, rec_a.repo_id);
    assert_eq!(
        mgr.get_stored_active_repo()
            .await
            .expect("stored active")
            .as_deref(),
        Some(rec_a.repo_id.as_str()),
        "active repo persisted to daemon state"
    );
    mgr.refresh_repository(&rec_a.repo_id)
        .await
        .expect("refresh works");
    assert!(mgr.get_storage_for_repo(&rec_a.repo_id).is_some());
    assert!(mgr.get_storage_for_repo("ghost").is_none());
    let no_snap = match mgr.get_storage("no-such-snapshot") {
        Ok(_) => panic!("missing snapshot must be refused"),
        Err(e) => e,
    };
    assert!(no_snap.contains("Snapshot not found"), "{no_snap}");

    mgr.remove_repository(&rec_a.repo_id)
        .await
        .expect("remove active");
    assert!(
        mgr.get_active_repo_id().is_none(),
        "removing active clears it"
    );
    assert_eq!(mgr.list_repositories().len(), 1);

    // Persisted repositories reload into a fresh manager over the same dir.
    let reloaded = RepositoryManager::new(&data_dir)
        .await
        .expect("manager reloads");
    assert_eq!(reloaded.list_repositories().len(), 1);
    assert_eq!(reloaded.list_repositories()[0].repo_id, rec_b.repo_id);

    let proj_c = project_dir("repo-c");
    reloaded
        .register_initial_repository(&proj_c)
        .await
        .expect("initial register");
    assert_eq!(reloaded.list_repositories().len(), 2);
    assert!(reloaded.get_active_session().is_none());

    let _ = fs::remove_dir_all(&data_dir);
    let _ = fs::remove_dir_all(&proj_a);
    let _ = fs::remove_dir_all(&proj_b);
    let _ = fs::remove_dir_all(&proj_c);
}

#[tokio::test]
async fn runtime_manager_lease_lifecycle_and_restore() {
    let mgr = RuntimeManager::new();
    assert!(mgr.get_active_repository().is_none());
    mgr.set_active_repository(Some("r0".to_string()));
    assert_eq!(mgr.get_active_repository().as_deref(), Some("r0"));
    mgr.set_active_repository(None);
    assert!(mgr.get_active_repository().is_none());

    let connected = mgr
        .connect(
            "cli-1".to_string(),
            "cli".to_string(),
            Some("repo-1".to_string()),
            Some("sess-1".to_string()),
            Some("wf-1".to_string()),
            Some(5),
        )
        .await
        .expect("connect leases");
    let lease_id = connected["lease_id"]
        .as_str()
        .expect("lease id issued")
        .to_string();
    assert_eq!(mgr.get_active_repository().as_deref(), Some("repo-1"));
    assert_eq!(mgr.get_active_session().as_deref(), Some("sess-1"));

    let hb = mgr
        .heartbeat(&lease_id, Some(9), None, Some("wf-2".to_string()))
        .await
        .expect("heartbeat");
    assert_eq!(hb["status"], "ok");
    let hb_missing = mgr
        .heartbeat("no-such-lease", None, None, None)
        .await
        .expect_err("unknown lease");
    assert_eq!(hb_missing, "Lease not found");

    let status = mgr.get_status("cli-1");
    assert_eq!(status["protocol_version"], "v1");
    assert_eq!(status["active_leases"].as_array().unwrap().len(), 1);
    assert_eq!(
        mgr.get_status("nobody")["active_leases"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let clients = mgr.list_clients();
    let listed = clients["connected_clients"].as_array().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["client_id"], "cli-1");
    assert_eq!(listed[0]["client_type"], "Cli");
    assert_eq!(
        listed[0]["last_event_seq"], 9,
        "heartbeat advanced the cursor"
    );

    // ClientType parsing incl. unknown fallback.
    assert_eq!(ClientType::from("mcp".to_string()), ClientType::Mcp);
    assert_eq!(
        ClientType::from("weird".to_string()),
        ClientType::Unknown("weird".to_string())
    );

    // Fresh leases are not expired; disconnect by client id resolves the lease.
    mgr.cleanup_expired().await;
    assert_eq!(
        mgr.list_clients()["connected_clients"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let gone = mgr
        .disconnect(None, Some("cli-1".to_string()))
        .await
        .expect("disconnect by client");
    assert_eq!(gone["status"], "disconnected");
    assert!(
        mgr.heartbeat(&lease_id, None, None, None).await.is_err(),
        "lease is gone"
    );
    let gone_again = mgr
        .disconnect(Some("nope".to_string()), None)
        .await
        .expect("disconnect unknown is an outcome");
    assert_eq!(gone_again["status"], "disconnected");

    // Restore: active repo from repository storage, session from events.
    let data_dir = scratch("restore-data");
    let project = project_dir("restore-proj");
    let repo_mgr = std::sync::Arc::new(RepositoryManager::new(&data_dir).await.expect("repo mgr"));
    let record = repo_mgr
        .register_repository(&project, None)
        .await
        .expect("register");
    let events = std::sync::Arc::new(EventStore::new(&data_dir).expect("events"));
    events.append(event("step", Some("sess-restored"))).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let restored = RuntimeManager::new();
    restored
        .restore_state(&repo_mgr, &events)
        .await
        .expect("restore state");
    assert_eq!(
        restored.get_active_repository().as_deref(),
        Some(record.repo_id.as_str())
    );
    assert_eq!(
        restored.get_active_session().as_deref(),
        Some("sess-restored")
    );

    let _ = fs::remove_dir_all(&data_dir);
    let _ = fs::remove_dir_all(&project);
}

#[test]
fn loopback_auth_token_lifecycle() {
    // SAFETY: this single test owns SYNEVID_LOOPBACK_TOKEN in this binary
    // and removes it again before returning.
    unsafe { std::env::remove_var("SYNEVID_LOOPBACK_TOKEN") };

    // Pre-existing token file is loaded.
    let dir = scratch("auth-file");
    fs::write(dir.join("loopback-token"), "file-token-123\n").unwrap();
    let auth = LoopbackAuth::new(&dir).expect("auth loads file token");
    assert!(auth.validate("file-token-123"));
    assert!(!auth.validate("wrong"));
    assert_eq!(
        auth.ensure_token(),
        "file-token-123",
        "existing token is kept"
    );

    let mut headers = axum::http::HeaderMap::new();
    headers.insert("Authorization", "Bearer file-token-123".parse().unwrap());
    assert_eq!(
        auth.extract_from_headers(&headers).as_deref(),
        Some("file-token-123")
    );
    assert!(auth
        .extract_from_headers(&axum::http::HeaderMap::new())
        .is_none());
    let mut bad = axum::http::HeaderMap::new();
    bad.insert("Authorization", "Token file-token-123".parse().unwrap());
    assert!(
        auth.extract_from_headers(&bad).is_none(),
        "non-Bearer scheme rejected"
    );

    // Empty token file generates + persists a fresh token.
    let dir2 = scratch("auth-generated");
    fs::write(dir2.join("loopback-token"), "\n").unwrap();
    let auth2 = LoopbackAuth::new(&dir2).expect("auth opens");
    let generated = auth2.ensure_token();
    assert_eq!(generated.len(), 64, "blake3 hex token");
    assert!(auth2.validate(&generated));
    assert_eq!(
        fs::read_to_string(dir2.join("loopback-token")).unwrap(),
        generated
    );
    assert_eq!(auth2.ensure_token(), generated, "second ensure is stable");

    // Environment token wins over the file.
    unsafe { std::env::set_var("SYNEVID_LOOPBACK_TOKEN", "env-token-9") };
    let dir3 = scratch("auth-env");
    let auth3 = LoopbackAuth::new(&dir3).expect("auth env");
    assert!(auth3.validate("env-token-9"));
    unsafe { std::env::remove_var("SYNEVID_LOOPBACK_TOKEN") };

    let disabled = LoopbackAuth::disabled();
    assert!(disabled.validate("anything"), "disabled auth accepts all");
    assert_eq!(disabled.ensure_token(), "");
    assert!(disabled.get_token().is_none());
    assert!(disabled.is_disabled());
}

#[tokio::test]
async fn app_error_status_mapping() {
    use axum::response::IntoResponse;
    let cases: Vec<(AppError, u16, &str)> = vec![
        (AppError::Config("c".into()), 400, "ERR-CONFIG"),
        (AppError::Auth("a".into()), 401, "ERR-AUTH-401"),
        (AppError::Authorization("z".into()), 403, "ERR-AUTH-403"),
        (AppError::Analysis("a".into()), 500, "ERR-ANALYSIS-500"),
        (AppError::Storage("s".into()), 500, "ERR-STORAGE-500"),
        (AppError::Repository("r".into()), 404, "ERR-REPO-404"),
        (AppError::Git("g".into()), 500, "ERR-GIT-500"),
        (AppError::AnalysisError("a".into()), 500, "ERR-ANALYSIS-500"),
        (AppError::Validation("v".into()), 400, "ERR-VALIDATION-400"),
        (AppError::NotFound("n".into()), 404, "ERR-NOTFOUND-404"),
        (AppError::Internal("i".into()), 500, "ERR-INTERNAL-500"),
        (
            AppError::Unsupported("u".into()),
            501,
            "ERR-UNSUPPORTED-501",
        ),
        (AppError::RateLimited, 429, "ERR-RATELIMIT-429"),
        (AppError::Timeout, 408, "ERR-TIMEOUT-408"),
        (
            AppError::Io(std::io::Error::other("disk")),
            500,
            "ERR-IO-500",
        ),
        (
            AppError::Serialization(serde_json::from_str::<serde_json::Value>("{").unwrap_err()),
            400,
            "ERR-SERIALIZATION-400",
        ),
        (
            AppError::Database(rusqlite::Error::QueryReturnedNoRows),
            500,
            "ERR-DATABASE-500",
        ),
        (
            AppError::Parse("x".parse::<i64>().unwrap_err()),
            400,
            "ERR-PARSE-400",
        ),
    ];
    for (err, status, code) in cases {
        let label = format!("{err}");
        assert!(!label.is_empty());
        let response = err.into_response();
        assert_eq!(response.status().as_u16(), status, "{code}");
        let bytes = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["error_code"], code, "{body}");
        assert!(body["error"].is_string(), "{body}");
    }

    // String conversions land on Internal.
    let from_string: AppError = "boom".to_string().into();
    assert_eq!(from_string.into_response().status().as_u16(), 500);
    let from_str: AppError = "boom".into();
    assert_eq!(from_str.into_response().status().as_u16(), 500);
}

#[test]
fn daemon_config_accessors() {
    let mut cfg = DaemonConfig::default();
    assert_eq!(cfg.port, 3333);
    assert_eq!(cfg.socket_addr().to_string(), "127.0.0.1:3333");
    cfg.port = 4311;
    cfg.host = "0.0.0.0".to_string();
    assert_eq!(cfg.socket_addr().to_string(), "0.0.0.0:4311");
    assert_eq!(cfg.base_url(), "http://0.0.0.0:4311");
    assert_eq!(cfg.read_timeout(), Duration::from_secs(30));
    assert_eq!(cfg.write_timeout(), Duration::from_secs(30));
    assert_eq!(cfg.idle_timeout(), Duration::from_secs(60));
    assert_eq!(cfg.request_timeout(), Duration::from_secs(60));
    cfg.read_timeout_secs = 7;
    assert_eq!(cfg.read_timeout(), Duration::from_secs(7));
    let _path: &Path = &cfg.data_dir;
}

#[tokio::test]
async fn event_store_replay_dedups_memory_overlap() {
    let dir = scratch("events-dedup");
    let store = EventStore::new(&dir).expect("store opens");
    // No events yet: latest session query is Ok(None), not an error.
    assert_eq!(store.get_latest_session().await.expect("query runs"), None);
    store.append(event("boot", Some("s1"))).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    drop(store);

    // Reopened store: memory empty, DB has seq 1. Appending puts seq 2
    // in memory only (until its async persist lands); a merged read
    // must dedupe the overlap once persistence catches up.
    let store2 = EventStore::new(&dir).expect("store reopens");
    let seq2 = store2.append(event("step", Some("s2"))).await;
    assert_eq!(seq2, 2);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut ids: Vec<i64> = store2
        .get_events_since(0, 10)
        .await
        .iter()
        .map(|e| e.seq_id)
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, vec![1, 2], "memory+DB merged without duplicates");
    assert_eq!(
        store2
            .get_latest_session()
            .await
            .expect("latest session")
            .as_deref(),
        Some("s2")
    );
    let _ = fs::remove_dir_all(&dir);
}

fn drop_central_table(data_dir: &Path, table: &str) {
    let engine = autopsy_storage::StorageEngine::open(
        data_dir.join("storage.db"),
        autopsy_storage::StorageOptions {
            use_wal: true,
            cache_dir: None,
        },
    )
    .expect("central storage opens a second handle");
    let conn = engine.raw_connection();
    let guard = conn.lock().unwrap();
    guard
        .execute(&format!("DROP TABLE {table}"), [])
        .expect("drop central table");
}

#[tokio::test]
async fn repository_manager_persist_failure_arms() {
    // register: central persist fails (repositories dropped) but the
    // in-memory insert already happened first (order measured).
    let data_dir = scratch("repo-fault-reg");
    let mgr = RepositoryManager::new(&data_dir)
        .await
        .expect("manager opens");
    let proj = project_dir("fault-reg");
    drop_central_table(&data_dir, "repositories");
    let err = mgr
        .register_repository(&proj, None)
        .await
        .expect_err("register persist fails");
    assert!(err.contains("Failed to persist repository"), "{err}");

    // switch: set_daemon_state fails (daemon_state dropped).
    let data_dir = scratch("repo-fault-switch");
    let mgr = RepositoryManager::new(&data_dir)
        .await
        .expect("manager opens");
    let proj = project_dir("fault-switch");
    let rec = mgr
        .register_repository(&proj, None)
        .await
        .expect("register ok");
    drop_central_table(&data_dir, "daemon_state");
    let err = mgr
        .switch_repository(&rec.repo_id)
        .await
        .expect_err("switch persist fails");
    assert!(err.contains("Failed to set active repo"), "{err}");

    // remove (active): clear-active persist fails after row removal.
    let data_dir = scratch("repo-fault-remove");
    let mgr = RepositoryManager::new(&data_dir)
        .await
        .expect("manager opens");
    let proj = project_dir("fault-remove");
    let rec = mgr
        .register_repository(&proj, None)
        .await
        .expect("register ok");
    drop_central_table(&data_dir, "daemon_state");
    let err = mgr
        .remove_repository(&rec.repo_id)
        .await
        .expect_err("remove clear-active fails");
    assert!(err.contains("Failed to clear active repo"), "{err}");

    // refresh: repo storage open fails (storage.db as directory).
    let data_dir = scratch("repo-fault-refresh");
    let mgr = RepositoryManager::new(&data_dir)
        .await
        .expect("manager opens");
    let proj = project_dir("fault-refresh");
    let rec = mgr
        .register_repository(&proj, None)
        .await
        .expect("register ok");
    let db_path = proj.join(".autopsy/storage.db");
    let _ = fs::remove_file(&db_path);
    fs::create_dir_all(&db_path).unwrap();
    let err = mgr
        .refresh_repository(&rec.repo_id)
        .await
        .expect_err("refresh storage open fails");
    assert!(err.contains("Failed to open repository storage"), "{err}");

    // register with repo storage blocked from the start.
    let data_dir = scratch("repo-fault-open");
    let mgr = RepositoryManager::new(&data_dir)
        .await
        .expect("manager opens");
    let proj = project_dir("fault-open");
    fs::create_dir_all(proj.join(".autopsy/storage.db")).unwrap();
    let err = mgr
        .register_repository(&proj, None)
        .await
        .expect_err("register storage open fails");
    assert!(err.contains("Failed to open repository storage"), "{err}");

    // get_storage with no active repository at all.
    let data_dir = scratch("repo-fault-noactive");
    let mgr = RepositoryManager::new(&data_dir)
        .await
        .expect("manager opens");
    let err = match mgr.get_storage("any") {
        Ok(_) => panic!("no active repo must be refused"),
        Err(e) => e,
    };
    assert!(err.contains("No active repository"), "{err}");
    assert_eq!(
        mgr.get_stored_active_repo()
            .await
            .expect("stored query runs"),
        None,
        "nothing persisted yet"
    );
}
