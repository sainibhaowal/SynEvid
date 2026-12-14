//! Fault-injection arms for `DashboardServer` handlers (llvm-cov
//! all-targets: the storage-error envelopes that WAL-tolerant file
//! corruption cannot reach — dropping individual tables through the
//! engine's own connection surfaces them deterministically).

use serde_json::{Value, json};
use std::fs;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use synevid_ui::server::DashboardServer;

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "synevid-ui-faults-{}-{id}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch");
    dir
}

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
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

fn j(s: &str) -> Value {
    serde_json::from_str(s).unwrap_or_else(|e| panic!("handler returned non-JSON ({e}): {s}"))
}

fn canonical(p: &Path) -> String {
    let c = p
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/");
    c.strip_prefix("//?/").unwrap_or(&c).to_string()
}

fn project_repo(name: &str) -> PathBuf {
    let repo = scratch(name);
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.name", "Test User"]);
    git(&repo, &["config", "user.email", "test@test.com"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    write(
        &repo,
        "src/main.ts",
        "import { helper } from './util';\nexport function entryPoint(): number { return helper() + 1; }\n",
    );
    write(
        &repo,
        "src/util.ts",
        "export function helper(): number { return 41; }\n",
    );
    write(
        &repo,
        "package.json",
        "{\"name\":\"demo\",\"version\":\"1.0.0\"}",
    );
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c1"]);
    repo
}

fn connected(name: &str) -> (DashboardServer, PathBuf, String, String) {
    let repo = project_repo(name);
    let data_root = scratch(&format!("{name}-data"));
    let server = DashboardServer::new_managed_runtime(data_root, "127.0.0.1".to_string(), 0);
    let connected =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    let repo_id = connected["repo_id"].as_str().expect("repo_id").to_string();
    let snapshot_id = {
        let repos = server.connected_repos.lock().unwrap();
        repos[&repo_id].latest_snap_id.clone().expect("snapshot")
    };
    (server, repo, repo_id, snapshot_id)
}

/// Replace the repo DB file with a directory so reopening fails even
/// through the corruption-recovery path. On Windows the open engine
/// holds the file briefly after the cache is cleared, so removal is
/// retried until it takes.
fn break_storage_db(repo: &Path) {
    let db_path = repo.join(".autopsy/storage.db");
    for _ in 0..60 {
        let _ = fs::remove_file(&db_path);
        let _ = fs::remove_file(repo.join(".autopsy/storage.db-wal"));
        let _ = fs::remove_file(repo.join(".autopsy/storage.db-shm"));
        if !db_path.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    fs::create_dir_all(&db_path).expect("db path as directory");
}

fn drop_repo_table(server: &DashboardServer, table: &str) {
    let engine = server.get_storage_for_active_repo().expect("repo storage");
    let conn = engine.raw_connection();
    let guard = conn.lock().unwrap();
    guard
        .execute(&format!("DROP TABLE {table}"), [])
        .expect("drop table");
}

fn drop_daemon_table(server: &DashboardServer, table: &str) {
    let guard = server.storage.lock().unwrap();
    let engine = guard.as_ref().expect("daemon storage");
    let conn = engine.raw_connection();
    let conn_guard = conn.lock().unwrap();
    conn_guard
        .execute(&format!("DROP TABLE {table}"), [])
        .expect("drop daemon table");
}

#[test]
fn analytics_storage_failure_envelopes() {
    // graph_rows fails -> ERR-ANALYTICS-500
    let (server, _repo, _id, _snap) = connected("fault-graph");
    drop_repo_table(&server, "graph_nodes");
    let report = j(&server.handle_analytics_report(""));
    assert_eq!(report["error_code"], "ERR-ANALYTICS-500", "{report}");

    // static findings persist fails -> ERR-ANALYTICS-STATIC-FINDING-PERSIST
    let (server, _repo, _id, _snap) = connected("fault-static");
    drop_repo_table(&server, "static_findings");
    let report = j(&server.handle_analytics_report(""));
    assert_eq!(
        report["error_code"], "ERR-ANALYTICS-STATIC-FINDING-PERSIST",
        "{report}"
    );

    // runtime windows read fails -> ERR-ANALYTICS-RUNTIME-READ
    let (server, _repo, _id, _snap) = connected("fault-runtime");
    drop_repo_table(&server, "runtime_observation_windows");
    let report = j(&server.handle_analytics_report(""));
    assert_eq!(
        report["error_code"], "ERR-ANALYTICS-RUNTIME-READ",
        "{report}"
    );
}

#[test]
fn ai_cache_storage_failure_arms() {
    let body = |extra: Value| {
        let mut b = json!({
            "session_id": "ai-fault",
            "query_kind": "callers",
            "symbol": "src/util.ts#fn:helper"
        });
        if let Value::Object(m) = extra {
            b.as_object_mut().unwrap().extend(m);
        }
        b.to_string()
    };

    // graph unavailable (graph_nodes dropped)
    let (server, _r, _id, snap) = connected("fault-ai-graph");
    drop_repo_table(&server, "graph_nodes");
    let r = j(&server.handle_ai_cache_query(&body(json!({"snapshot_id": snap}))));
    assert!(
        r["error"]
            .as_str()
            .is_some_and(|e| e.contains("graph is unavailable")),
        "{r}"
    );

    // NOTE: the ego-query failure arm (7707) has no black-box trigger:
    // ego and graph_rows select identical columns, so any schema fault
    // breaks graph_rows first. Documented gap, not covered here.

    // working-cache persist fails (ai_working_cache dropped)
    let (server, _r, _id, _snap) = connected("fault-ai-cache");
    drop_repo_table(&server, "ai_working_cache");
    let r = j(&server.handle_ai_cache_query(&body(json!({}))));
    assert!(
        r["error"]
            .as_str()
            .is_some_and(|e| e.contains("Unable to persist")),
        "{r}"
    );
}

#[test]
fn forensic_storage_failure_arms() {
    // Ledger unavailable on timeline.
    let (server, _r, _id, _snap) = connected("fault-ledger");
    let started = j(
        &server.handle_forensic_sessions_start(&json!({"session_id": "sess-fault"}).to_string())
    );
    assert_eq!(started["status"], "ACTIVE", "{started}");
    drop_repo_table(&server, "ai_session_ledger");
    let timeline = j(&server.handle_forensic_timeline("?session_id=sess-fault"));
    assert!(
        timeline["error"]
            .as_str()
            .is_some_and(|e| e.contains("ledger unavailable")),
        "{timeline}"
    );

    // Trajectory persist fails on event record.
    let (server, _r, _id, _snap) = connected("fault-trajectory");
    let started =
        j(&server
            .handle_forensic_sessions_start(&json!({"session_id": "sess-fault2"}).to_string()));
    assert_eq!(started["status"], "ACTIVE", "{started}");
    drop_repo_table(&server, "trajectory_events");
    let recorded = j(&server.handle_forensic_event_record(
        &json!({
            "event_type": "note.added",
            "summary": "will fail to persist",
            "evidence": {}
        })
        .to_string(),
    ));
    assert!(
        recorded["error"]
            .as_str()
            .is_some_and(|e| e.contains("failed to persist")),
        "{recorded}"
    );
}

#[test]
fn connect_switch_remove_storage_failure_envelopes() {
    // Connect: index ok, central register fails (repositories dropped).
    let repo = project_repo("fault-connect");
    let data_root = scratch("fault-connect-data");
    let server = DashboardServer::new_managed_runtime(data_root, "127.0.0.1".to_string(), 0);
    drop_daemon_table(&server, "repositories");
    let connect =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    assert_eq!(connect["error_code"], "ERR-STORAGE-102", "{connect}");

    // Switch: register into central fails the same way.
    let (server, _r, repo_id, _snap) = connected("fault-switch");
    drop_daemon_table(&server, "repositories");
    let switched = j(&server.handle_switch_repo(&json!({"repo_id": repo_id}).to_string()));
    assert_eq!(switched["error_code"], "ERR-STORAGE-102", "{switched}");

    // Switch reindex fails (snapshots table dropped in repo storage).
    let (server, _r, repo_id, _snap) = connected("fault-switch-index");
    {
        let mut repos = server.connected_repos.lock().unwrap();
        repos.get_mut(&repo_id).unwrap().latest_snap_id = None;
    }
    drop_repo_table(&server, "snapshots");
    let switched = j(&server.handle_switch_repo(&json!({"repo_id": repo_id}).to_string()));
    assert_eq!(switched["error_code"], "ERR-INDEX-001", "{switched}");

    // Remove: central delete fails.
    let (server, _r, repo_id, _snap) = connected("fault-remove-central");
    drop_daemon_table(&server, "repositories");
    let removed = j(&server.handle_remove_repo(&json!({"repo_id": repo_id}).to_string()));
    assert_eq!(removed["error_code"], "ERR-STORAGE-103", "{removed}");

    // Remove: repo-local delete fails (central intact).
    let (server, _r, repo_id, _snap) = connected("fault-remove-local");
    drop_repo_table(&server, "repositories");
    let removed = j(&server.handle_remove_repo(&json!({"repo_id": repo_id}).to_string()));
    assert_eq!(removed["error_code"], "ERR-STORAGE-103", "{removed}");
}

#[test]
fn otlp_window_persist_failure_envelope() {
    // SAFETY: only this test in this binary touches SYNEVID_TELEMETRY_SALT.
    let prev = std::env::var("SYNEVID_TELEMETRY_SALT").ok();
    unsafe {
        std::env::set_var("SYNEVID_TELEMETRY_SALT", "ef".repeat(32));
    }
    let (server, _r, _id, snap) = connected("fault-otlp");
    drop_repo_table(&server, "runtime_observation_windows");
    let body = json!({
        "snapshot_id": snap,
        "otlp_export": {
            "resourceSpans": [{
                "resource": {},
                "scopeSpans": [{
                    "scope": {},
                    "spans": [{
                        "traceId": "0123456789abcdef0123456789abcdef",
                        "spanId": "0123456789abcdef",
                        "name": "helper",
                        "startTimeUnixNano": "1700000000000000000",
                        "endTimeUnixNano": "1700000001000000000"
                    }]
                }]
            }]
        }
    })
    .to_string();
    let r = j(&server.handle_otlp_ingest(&body));
    assert_eq!(r["error_code"], "ERR-ANALYTICS-OTLP-PERSIST", "{r}");
    unsafe {
        match &prev {
            Some(v) => std::env::set_var("SYNEVID_TELEMETRY_SALT", v),
            None => std::env::remove_var("SYNEVID_TELEMETRY_SALT"),
        }
    }
}

fn http_raw(port: u16, path: &str) -> String {
    use std::io::{BufReader, Read, Write};
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .unwrap();
    stream
        .write_all(
            format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
    let mut reader = BufReader::new(stream);
    let mut out = String::new();
    let _ = reader.read_to_string(&mut out);
    out
}

fn wait_for_event(server: &DashboardServer, needle: &str, budget: Duration) -> bool {
    let deadline = Instant::now() + budget;
    loop {
        let poll = server.handle_live_poll("/api/v1/live/poll?since_seq=0");
        if poll.contains(needle) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn start_watcher_server(name: &str) -> (DashboardServer, PathBuf, u16) {
    let repo = project_repo(name);
    let data_root = scratch(&format!("{name}-data"));
    let port = 29000
        + ((std::process::id() % 1500) as u16)
        + (NEXT.fetch_add(1, Ordering::SeqCst) as u16) * 7 % 900;
    let server = DashboardServer::new_managed_runtime(data_root, "127.0.0.1".to_string(), port);
    let direct = server.clone();
    std::thread::spawn(move || {
        let _ = server.run();
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        assert!(Instant::now() < deadline, "watcher server never listened");
        std::thread::sleep(Duration::from_millis(50));
    }
    (direct, repo, port)
}

#[test]
fn watcher_git_head_register_failure_broadcasts() {
    let (server, repo, _port) = start_watcher_server("watcher-regfail");
    let connected =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    assert!(connected["repo_id"].is_string(), "{connected}");
    std::thread::sleep(Duration::from_millis(800));

    // Break repo-local persistence, then commit: refresh_active_git_head
    // must broadcast the register failure instead of claiming success.
    drop_repo_table(&server, "repositories");
    write(
        &repo,
        "src/util.ts",
        "export function helper(): number { return 42; }\n",
    );
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "trigger head refresh"]);

    assert!(
        wait_for_event(&server, "error.raised", Duration::from_secs(20)),
        "git_head_persist failure broadcast"
    );
}

#[test]
fn watcher_refresh_storage_and_index_failures_broadcast() {
    // (a) repository_storage itself fails: cache cleared + DB file
    //     replaced with garbage bytes so reopening fails.
    let (server, repo, _port) = start_watcher_server("watcher-storefail");
    let connected =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    assert!(connected["repo_id"].is_string(), "{connected}");
    std::thread::sleep(Duration::from_millis(800));

    {
        let mut cache = server.repository_storage_cache.lock().unwrap();
        cache.clear();
    }
    // A directory where the DB file was: even the corruption-recovery
    // open path cannot proceed (garbage bytes would simply be recovered).
    break_storage_db(&repo);
    write(
        &repo,
        "src/util.ts",
        "export function helper(): number { return 43; }\n",
    );
    assert!(
        wait_for_event(&server, "repo.index_failed", Duration::from_secs(20)),
        "repository_storage failure broadcast"
    );

    // (b) storage opens but indexing fails (snapshots table dropped).
    let (server, repo, _port) = start_watcher_server("watcher-indexfail");
    let connected =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    assert!(connected["repo_id"].is_string(), "{connected}");
    std::thread::sleep(Duration::from_millis(800));
    drop_repo_table(&server, "snapshots");
    write(
        &repo,
        "src/util.ts",
        "export function helper(): number { return 44; }\n",
    );
    assert!(
        wait_for_event(&server, "repo.index_failed", Duration::from_secs(20)),
        "repository_index failure broadcast"
    );
}

#[test]
fn watcher_single_refresh_with_head_change_broadcasts_both() {
    // File edit + commit land inside one debounce window: the refresh is
    // repository-shaped (not git-head-only), so it must broadcast BOTH
    // repo.indexed and git.head_changed from the same refresh pass.
    let (server, repo, _port) = start_watcher_server("watcher-single-refresh");
    let connected =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    assert!(connected["repo_id"].is_string(), "{connected}");
    std::thread::sleep(Duration::from_millis(800));

    write(
        &repo,
        "src/util.ts",
        "export function helper(): number { return 45; }\n",
    );
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "combined change"]);

    assert!(
        wait_for_event(&server, "repo.indexed", Duration::from_secs(20)),
        "single refresh indexed"
    );
    assert!(
        wait_for_event(&server, "git.head_changed", Duration::from_secs(20)),
        "single refresh also reports the head change"
    );
}

#[test]
fn impact_storage_failure_arms() {
    // (a) No analyzed snapshot: record has no snapshot identity and the
    //     reindex fails on the dropped graph table, leaving Ok(None).
    let (server, repo, port) = start_watcher_server("impact-nosnap");
    let connected =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    let repo_id = connected["repo_id"].as_str().expect("repo id").to_string();
    {
        let mut repos = server.connected_repos.lock().unwrap();
        repos.get_mut(&repo_id).unwrap().latest_snap_id = None;
    }
    drop_repo_table(&server, "graph_nodes");
    let body = http_raw(port, "/api/impact?seed=src/util.ts::helper");
    assert!(body.contains("no analyzed snapshot"), "{body}");

    // (b) Snapshot lookup itself errors (snapshots table dropped).
    let (server, repo, port) = start_watcher_server("impact-snaperr");
    let connected =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    assert!(connected["repo_id"].is_string(), "{connected}");
    drop_repo_table(&server, "snapshots");
    let body = http_raw(port, "/api/impact?seed=src/util.ts::helper");
    assert!(body.contains("\"ERROR\""), "snapshot error arm: {body}");

    // (c) Graph reconstruction: artifacts are built from the snapshot
    //     payload, so dropping graph_nodes does NOT fail the impact —
    //     the reindex fails, the fallback snapshot resolves, and the
    //     answer is still produced. (The 6914 reconstruction-failure arm
    //     has no black-box trigger via table drops; documented.)
    let (server, repo, port) = start_watcher_server("impact-artifacts");
    let connected =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    assert!(connected["repo_id"].is_string(), "{connected}");
    drop_repo_table(&server, "graph_nodes");
    let body = http_raw(port, "/api/impact?seed=src/util.ts::helper");
    assert!(
        body.contains("VERIFIED"),
        "fallback snapshot still answers: {body}"
    );
}

#[test]
fn connect_storage_open_failure_returns_storage101() {
    // .autopsy/storage.db as a directory: connect fails opening
    // repo-local storage BEFORE the scan, with ERR-STORAGE-101.
    let repo = project_repo("connect-scanfail");
    fs::create_dir_all(repo.join(".autopsy/storage.db")).unwrap();
    let data_root = scratch("connect-scanfail-data");
    let server = DashboardServer::new_managed_runtime(data_root, "127.0.0.1".to_string(), 0);
    let connect =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    assert_eq!(connect["error_code"], "ERR-STORAGE-101", "{connect}");
}

#[test]
fn connect_scan_failure_returns_index_error() {
    // Reopening succeeds (version-gated migrations never restore a
    // dropped NOT NULL column), but the scan's snapshot save fails:
    // ERR-INDEX-001 from the connect scan arm.
    let (server, repo, _id, _snap) = connected("connect-scanfail2");
    {
        let engine = server.get_storage_for_active_repo().expect("repo storage");
        let conn = engine.raw_connection();
        let guard = conn.lock().unwrap();
        guard
            .execute("ALTER TABLE snapshots DROP COLUMN revision", [])
            .expect("drop revision column");
    }
    let data_root = scratch("connect-scanfail2-data");
    let server2 = DashboardServer::new_managed_runtime(data_root, "127.0.0.1".to_string(), 0);
    let connect =
        j(&server2.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    assert_eq!(connect["error_code"], "ERR-INDEX-001", "{connect}");
}

#[test]
fn analytics_history_persist_failure_envelope() {
    let (server, _r, _id, _snap) = connected("fault-history");
    drop_repo_table(&server, "report_history");
    let report = j(&server.handle_analytics_report(""));
    assert_eq!(
        report["error_code"], "ERR-ANALYTICS-HISTORY-PERSIST",
        "{report}"
    );
}

#[test]
fn simulate_removing_only_caller_marks_helper_newly_dead() {
    // Newly-dead requires a Private/Internal symbol: a non-exported
    // helper whose only caller (entryPoint) stops calling it, while the
    // import stays (so this is not the broken-import path).
    let repo = scratch("simulate-newlydead-repo");
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.name", "Test User"]);
    git(&repo, &["config", "user.email", "test@test.com"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    write(
        &repo,
        "src/util.ts",
        "function helper(): number { return 41; }\n",
    );
    write(
        &repo,
        "src/main.ts",
        "import { helper } from './util';\nexport function entryPoint(): number { return helper() + 1; }\n",
    );
    write(
        &repo,
        "package.json",
        "{\"name\":\"demo\",\"version\":\"1.0.0\"}",
    );
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c1"]);

    let data_root = scratch("simulate-newlydead-data");
    let server = DashboardServer::new_managed_runtime(data_root, "127.0.0.1".to_string(), 0);
    let connected =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    assert!(connected["repo_id"].is_string(), "{connected}");

    let simulated = j(&server.handle_simulate_edit(
        &json!({
            "file_path": "src/main.ts",
            "unsaved_buffer": "import { helper } from './util';\nexport function entryPoint(): number { return 42; }\n"
        })
        .to_string(),
    ));
    let dead = simulated["newly_dead_symbols"]
        .as_array()
        .expect("newly_dead_symbols array");
    assert!(
        dead.iter().any(|d| d["stable_id"]
            .as_str()
            .is_some_and(|s| s.contains("helper"))),
        "helper newly dead after removing its only caller: {simulated}"
    );
}

#[test]
fn git_diff_and_time_travel_request_arms() {
    let (server, _r, _id, _snap) = connected("git-req-arms");

    // No base/head params and too few path segments.
    let bare = j(&server.handle_git_diff("/api/git/diff"));
    assert_eq!(bare["error_code"], "ERR-GIT-DIFF-REQUEST", "{bare}");

    // Bogus oids reach the differ and error there.
    let bogus = j(&server.handle_git_diff("?base=deadbeef&head=cafebabe"));
    assert_eq!(bogus["error_code"], "ERR-GIT-DIFF", "{bogus}");

    // Bare time-travel path defaults the oid segment to HEAD and builds
    // a frame instead of erroring.
    let tt = j(&server.handle_git_time_travel("/api/git/time-travel"));
    assert!(
        tt.get("error_code").is_none(),
        "bare time travel builds HEAD frame: {tt:.200}"
    );
}

#[test]
fn watcher_git_head_storage_failure_broadcasts_refresh_error() {
    let (server, repo, _port) = start_watcher_server("watcher-headstorefail");
    let connected =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    assert!(connected["repo_id"].is_string(), "{connected}");
    std::thread::sleep(Duration::from_millis(800));

    // A normal edit+commit refresh first, so the watcher caches storage.
    write(
        &repo,
        "src/util.ts",
        "export function helper(): number { return 46; }\n",
    );
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "warm refresh"]);
    assert!(
        wait_for_event(&server, "repo.indexed", Duration::from_secs(20)),
        "warm refresh indexed"
    );

    // Break repo-local storage reopening, then change ONLY git head via
    // an empty commit: the git-head refresh must broadcast its
    // storage-open failure (stage git_head_refresh), not silence it.
    {
        let mut cache = server.repository_storage_cache.lock().unwrap();
        cache.clear();
    }
    break_storage_db(&repo);
    git(
        &repo,
        &["commit", "--allow-empty", "-m", "head only change"],
    );

    assert!(
        wait_for_event(&server, "git_head_refresh", Duration::from_secs(20)),
        "git_head_refresh storage failure broadcast"
    );
}

#[test]
fn watcher_git_head_persist_failure_broadcasts() {
    // Empty-commit head change with the repo repositories table dropped:
    // the git-head refresh opens storage fine but register_repository
    // fails -> error.raised at stage git_head_persist.
    let (server, repo, _port) = start_watcher_server("watcher-headpersist");
    let connected =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    assert!(connected["repo_id"].is_string(), "{connected}");
    std::thread::sleep(Duration::from_millis(800));

    write(
        &repo,
        "src/util.ts",
        "export function helper(): number { return 47; }\n",
    );
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "warm refresh"]);
    assert!(
        wait_for_event(&server, "repo.indexed", Duration::from_secs(20)),
        "warm refresh indexed"
    );

    drop_repo_table(&server, "repositories");
    git(
        &repo,
        &["commit", "--allow-empty", "-m", "head only change"],
    );
    assert!(
        wait_for_event(&server, "git_head_persist", Duration::from_secs(20)),
        "git_head_persist failure broadcast"
    );
}

#[test]
fn connect_cache_object_failure_returns_storage101() {
    // cache/objects replaced by a regular file: storage OPEN fails
    // initializing cache storage (measured) -> ERR-STORAGE-101, before
    // the scan ever runs.
    let repo = project_repo("connect-cachefail");
    let cache_dir = repo.join(".autopsy/cache");
    fs::create_dir_all(&cache_dir).unwrap();
    fs::write(cache_dir.join("objects"), "not a directory").unwrap();
    let data_root = scratch("connect-cachefail-data");
    let server = DashboardServer::new_managed_runtime(data_root, "127.0.0.1".to_string(), 0);
    let connect =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    assert_eq!(connect["error_code"], "ERR-STORAGE-101", "{connect}");
}

#[test]
fn connect_register_failure_returns_index_error() {
    // Second connect after dropping the repo-local repositories table:
    // the scan persists snapshot+graph, then register_repository
    // fails -> ERR-INDEX-001.
    let (server, repo, _id, _snap) = connected("connect-regfail");
    drop_repo_table(&server, "repositories");
    let data_root = scratch("connect-regfail-data");
    let server2 = DashboardServer::new_managed_runtime(data_root, "127.0.0.1".to_string(), 0);
    let connect =
        j(&server2.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    assert_eq!(connect["error_code"], "ERR-INDEX-001", "{connect}");
}

// NOTE (measured 2026-12-14): the impact reconstruction-failure arm
// (server.rs graph reconstruction failed) and compute_impact error arm
// have no black-box trigger: reconstruction short-circuits through the
// process-wide in-memory per-file artifact cache populated at connect
// (cache-object deletion/blocking is healed or bypassed — verified
// empirically three ways), and compute_impact only errors on a missing
// seed, which the handler pre-resolves against the same graph.

#[test]
fn file_content_missing_file_and_deleted_root_arms() {
    let (server, repo, repo_id, _snap) = connected("filecontent-arms");

    // Safe relative path that does not exist: candidate canonicalize
    // fails -> ERR-FS-404 (distinct from the outside-root ERR-FS-403).
    let missing = j(&server.handle_file_content("?path=src/does-not-exist.ts"));
    assert_eq!(missing["error_code"], "ERR-FS-404", "{missing}");

    // Root no longer resolves (record repointed at a vanished dir —
    // deleting the real dir is impossible while its DB is open on
    // Windows): root canonicalize fails -> ERR-REPO-404.
    let vanished = repo.join("vanished-project-root");
    {
        let mut repos = server.connected_repos.lock().unwrap();
        repos.get_mut(&repo_id).unwrap().root_path = vanished.to_string_lossy().replace('\\', "/");
    }
    let gone = j(&server.handle_file_content("?path=src/util.ts"));
    assert_eq!(gone["error_code"], "ERR-REPO-404", "{gone}");
    assert!(
        gone["error"]
            .as_str()
            .is_some_and(|e| e.contains("repository root is unavailable")),
        "{gone}"
    );
}
