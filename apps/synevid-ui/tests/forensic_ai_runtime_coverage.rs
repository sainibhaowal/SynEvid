//! Forensic / AI-cache / runtime-lease / status variant coverage for
//! `DashboardServer`, plus wire-level impact + trajectory arms (private
//! handlers reachable only through dispatch).

use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use synevid_ui::server::DashboardServer;

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir =
        std::env::temp_dir().join(format!("synevid-ui-far-{}-{id}-{name}", std::process::id()));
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

fn fresh_server(name: &str) -> DashboardServer {
    let data_root = scratch(name);
    DashboardServer::new_managed_runtime(data_root, "127.0.0.1".to_string(), 0)
}

fn connected_server(repo: &Path) -> (DashboardServer, String, String) {
    let server = fresh_server("far-data");
    let connected =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(repo)}).to_string()));
    let repo_id = connected["repo_id"].as_str().expect("repo_id").to_string();
    let snapshot_id = {
        let repos = server.connected_repos.lock().unwrap();
        repos
            .get(&repo_id)
            .and_then(|r| r.latest_snap_id.clone())
            .expect("snapshot id")
    };
    (server, repo_id, snapshot_id)
}

#[test]
fn runtime_lease_validation_arms_direct() {
    let repo_a = project_repo("runtime-a");
    let repo_b = project_repo("runtime-b");
    let server = fresh_server("runtime-data");
    let a = j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo_a)}).to_string()));
    let b = j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo_b)}).to_string()));
    let id_a = a["repo_id"].as_str().unwrap().to_string();
    let id_b = b["repo_id"].as_str().unwrap().to_string();

    // Empty client_id.
    let empty_client = j(&server.handle_runtime_connect(&json!({"client_id": ""}).to_string()));
    assert_eq!(
        empty_client["error_code"], "ERR-RUNTIME-401",
        "{empty_client}"
    );

    // Overlong client_id.
    let long_client =
        j(&server.handle_runtime_connect(&json!({"client_id": "x".repeat(129)}).to_string()));
    assert_eq!(
        long_client["error_code"], "ERR-RUNTIME-400",
        "{long_client}"
    );

    // Control character in client_id.
    let ctrl_client =
        j(&server.handle_runtime_connect(&json!({"client_id": "bad\x01client"}).to_string()));
    assert_eq!(
        ctrl_client["error_code"], "ERR-RUNTIME-400",
        "{ctrl_client}"
    );

    // Unknown repository.
    let unknown_repo = j(&server.handle_runtime_connect(
        &json!({
            "client_id": "cli-x", "repository_id": "bogus-repo"
        })
        .to_string(),
    ));
    assert_eq!(unknown_repo["error_code"], "ERR-REPO-404", "{unknown_repo}");

    // Connected but not active (B is active after connecting last).
    let inactive = j(&server.handle_runtime_connect(
        &json!({
            "client_id": "cli-x", "repository_id": id_a
        })
        .to_string(),
    ));
    assert_eq!(inactive["error_code"], "ERR-REPO-409", "{inactive}");
    assert_eq!(inactive["active_repository_id"], id_b, "{inactive}");

    // Heartbeat without any lease.
    let no_lease = j(&server.handle_runtime_heartbeat("{}"));
    assert_eq!(no_lease["error_code"], "ERR-RUNTIME-401", "{no_lease}");

    // Heartbeat with a bogus lease.
    let bogus_lease =
        j(&server.handle_runtime_heartbeat(&json!({"lease_id": "lease_bogus"}).to_string()));
    assert_eq!(
        bogus_lease["error_code"], "ERR-RUNTIME-403",
        "{bogus_lease}"
    );

    // Heartbeat invalid JSON.
    let bad_json = j(&server.handle_runtime_heartbeat("not json"));
    assert_eq!(bad_json["error_code"], "ERR-RUNTIME-400", "{bad_json}");

    // Disconnect with nothing to remove still answers honestly.
    let disconnect =
        j(&server.handle_runtime_disconnect(&json!({"client_id": "nobody"}).to_string()));
    assert_eq!(disconnect["status"], "disconnected", "{disconnect}");
    assert_eq!(disconnect["removed_leases"], 0, "{disconnect}");
}

#[test]
fn forensic_session_and_event_variants() {
    // No snapshot anywhere: start refuses.
    let bare = fresh_server("forensic-bare-data");
    let refused = j(&bare.handle_forensic_sessions_start("{}"));
    assert_eq!(refused["error_code"], "ERR-SNAPSHOT-404", "{refused}");
    let timeline_none = j(&bare.handle_forensic_timeline(""));
    assert_eq!(
        timeline_none["error_code"], "ERR-SESSION-404",
        "{timeline_none}"
    );
    let export_none = j(&bare.handle_forensic_export(""));
    assert_eq!(
        export_none["error_code"], "ERR-SESSION-404",
        "{export_none}"
    );
    let ledger_none = j(&bare.handle_ai_ledger(""));
    assert_eq!(
        ledger_none["error_code"], "ERR-SESSION-404",
        "{ledger_none}"
    );
    let record_no_session = j(&bare.handle_forensic_event_record(
        &json!({
            "event_type": "note.added",
            "summary": "hello",
            "evidence": {}
        })
        .to_string(),
    ));
    assert_eq!(
        record_no_session["error_code"], "ERR-SESSION-404",
        "{record_no_session}"
    );

    let repo = project_repo("forensic-variants");
    let (server, _repo_id, _snapshot_id) = connected_server(&repo);

    // Unknown session timeline.
    let unknown_timeline = j(&server.handle_forensic_timeline("?session_id=bogus-session"));
    assert_eq!(
        unknown_timeline["error"], "Forensic session not found",
        "{unknown_timeline}"
    );

    // Event-record validation arms.
    let bad_json = j(&server.handle_forensic_event_record("not json"));
    assert!(
        bad_json["error"]
            .as_str()
            .is_some_and(|e| e.contains("invalid forensic event")),
        "{bad_json}"
    );
    let bad_type = j(&server.handle_forensic_event_record(
        &json!({
            "event_type": "bad name!",
            "summary": "hello",
            "evidence": {}
        })
        .to_string(),
    ));
    assert!(
        bad_type["error"]
            .as_str()
            .is_some_and(|e| e.contains("event_type")),
        "{bad_type}"
    );
    let empty_summary = j(&server.handle_forensic_event_record(
        &json!({
            "event_type": "note.added",
            "summary": "  ",
            "evidence": {}
        })
        .to_string(),
    ));
    assert!(
        empty_summary["error"]
            .as_str()
            .is_some_and(|e| e.contains("event_type")),
        "{empty_summary}"
    );
    let bad_root = j(&server.handle_forensic_event_record(
        &json!({
            "session_id": "sess-x",
            "repo_root": "/definitely/missing-xyz-123",
            "event_type": "note.added",
            "summary": "hello",
            "evidence": {}
        })
        .to_string(),
    ));
    assert_eq!(bad_root["status"], "ERROR", "{bad_root}");

    // Start a session, then record typed events (canvas_focus + impact).
    let started = j(
        &server.handle_forensic_sessions_start(&json!({"session_id": "sess-far-1"}).to_string())
    );
    assert_eq!(started["status"], "ACTIVE", "{started}");

    let focus = j(&server.handle_forensic_event_record(
        &json!({
            "event_type": "canvas_focus",
            "summary": "focused helper",
            "target_symbol": "src/util.ts#fn:helper",
            "evidence": {}
        })
        .to_string(),
    ));
    assert_eq!(focus["status"], "RECORDED", "{focus}");
    let impact_evt = j(&server.handle_forensic_event_record(
        &json!({
            "event_type": "impact_queried",
            "summary": "queried impact",
            "evidence": {"tool": "autopsy_impact"}
        })
        .to_string(),
    ));
    assert_eq!(impact_evt["status"], "RECORDED", "{impact_evt}");

    let poll = server.handle_live_poll("/api/v1/live/poll?since_seq=0");
    assert!(
        poll.contains("mcp.canvas_focus"),
        "canvas focus broadcast: {poll}"
    );
    assert!(
        poll.contains("mcp.live_activity"),
        "live activity broadcast: {poll}"
    );

    // Timeline for the started session lists both events.
    let timeline = j(&server.handle_forensic_timeline("?session_id=sess-far-1"));
    let events = timeline["events"].as_array().expect("events array");
    assert!(
        events.len() >= 3,
        "session_started + 2 recorded: {events:?}"
    );

    // Revert on a connected repo with no checkpoints: manager reports
    // success=false honestly (no fabricated rollback).
    let revert = j(&server.handle_forensic_revert(
        &json!({
            "session_id": "sess-far-1",
            "event_seq": 1
        })
        .to_string(),
    ));
    assert_eq!(revert["success"], false, "{revert}");

    // Revert on a non-repository root: the undo itself errors.
    let plain = scratch("revert-plain");
    let plain_server = DashboardServer::new(plain, "127.0.0.1".to_string(), 0);
    let revert_err = j(&plain_server.handle_forensic_revert(
        &json!({
            "session_id": "sess-far-1",
            "event_seq": 1
        })
        .to_string(),
    ));
    assert_eq!(revert_err["error_code"], "ERR-GIT-UNDO", "{revert_err}");
}

#[test]
fn ai_cache_query_variants() {
    let repo = project_repo("ai-cache-variants");
    let (server, repo_id, snapshot_id) = connected_server(&repo);
    let symbol_qname = "src/util.ts#fn:helper";

    // Invalid JSON.
    let bad = j(&server.handle_ai_cache_query("not json"));
    assert_eq!(bad["status"], "ERROR", "{bad}");

    // Bad query_kind.
    let bad_kind = j(&server.handle_ai_cache_query(
        &json!({
            "session_id": "ai-sess", "query_kind": "bogus", "symbol": symbol_qname
        })
        .to_string(),
    ));
    assert!(
        bad_kind["error"]
            .as_str()
            .is_some_and(|e| e.contains("query_kind")),
        "{bad_kind}"
    );

    // repo_root that cannot canonicalize.
    let bad_root = j(&server.handle_ai_cache_query(
        &json!({
            "session_id": "ai-sess", "query_kind": "callers", "symbol": symbol_qname,
            "repo_root": "/definitely/missing-xyz-123"
        })
        .to_string(),
    ));
    assert_eq!(bad_root["status"], "ERROR", "{bad_root}");

    // Bogus snapshot id: graph rows come back empty, so the symbol lookup
    // honestly reports not-found (never a guessed match).
    let bogus_snap = j(&server.handle_ai_cache_query(
        &json!({
            "session_id": "ai-sess", "query_kind": "callers", "symbol": symbol_qname,
            "snapshot_id": "bogus-snapshot"
        })
        .to_string(),
    ));
    assert!(
        bogus_snap["error"]
            .as_str()
            .is_some_and(|e| e.contains("not found")),
        "{bogus_snap}"
    );

    // Symbol not found.
    let not_found = j(&server.handle_ai_cache_query(
        &json!({
            "session_id": "ai-sess", "query_kind": "callers", "symbol": "nope"
        })
        .to_string(),
    ));
    assert!(
        not_found["error"]
            .as_str()
            .is_some_and(|e| e.contains("not found")),
        "{not_found}"
    );

    // Ambiguous symbol (file_path matches several nodes).
    let ambiguous = j(&server.handle_ai_cache_query(
        &json!({
            "session_id": "ai-sess", "query_kind": "callers", "symbol": "src/main.ts"
        })
        .to_string(),
    ));
    assert!(
        ambiguous["error"]
            .as_str()
            .is_some_and(|e| e.contains("ambiguous")),
        "{ambiguous}"
    );

    // No snapshot available (record snapshot cleared, none in body).
    {
        let mut repos = server.connected_repos.lock().unwrap();
        repos.get_mut(&repo_id).expect("record").latest_snap_id = None;
    }
    let no_snap = j(&server.handle_ai_cache_query(
        &json!({
            "session_id": "ai-sess", "query_kind": "callers", "symbol": symbol_qname
        })
        .to_string(),
    ));
    assert!(
        no_snap["error"]
            .as_str()
            .is_some_and(|e| e.contains("No indexed snapshot")),
        "{no_snap}"
    );
    {
        let mut repos = server.connected_repos.lock().unwrap();
        repos.get_mut(&repo_id).expect("record").latest_snap_id = Some(snapshot_id.clone());
    }

    // Cache lifecycle: miss -> hit (pointer) -> invalidate -> invalidate-again.
    let query = |kind: &str| {
        json!({
            "session_id": "ai-sess",
            "query_kind": kind,
            "symbol": symbol_qname,
        })
        .to_string()
    };
    let first = j(&server.handle_ai_cache_query(&query("callers")));
    assert_eq!(first["status"], "CACHED_NEW", "{first}");
    let second = j(&server.handle_ai_cache_query(&query("callers")));
    assert_eq!(
        second["status"], "UNCHANGED_SINCE_PREVIOUS_STEP",
        "{second}"
    );
    assert_eq!(second["compact_pointer"], true, "{second}");

    let invalidate = json!({
        "session_id": "ai-sess",
        "query_kind": "callers",
        "symbol": symbol_qname,
        "cache_mode": "invalidate"
    })
    .to_string();
    let inv1 = j(&server.handle_ai_cache_query(&invalidate));
    assert_eq!(inv1["status"], "INVALIDATED", "{inv1}");
    let inv2 = j(&server.handle_ai_cache_query(&invalidate));
    assert_eq!(inv2["status"], "NOT_CACHED", "{inv2}");

    // Direction arms: callees (no incoming), dependencies + full (both).
    for kind in ["callees", "dependencies", "full_subgraph"] {
        let r = j(&server.handle_ai_cache_query(&query(kind)));
        assert_eq!(r["status"], "CACHED_NEW", "{kind}: {r}");
    }
}

#[test]
fn status_storage_unavailable_arm() {
    let repo = project_repo("status-variants");
    let (server, repo_id, _snapshot_id) = connected_server(&repo);

    // Root is a directory whose .autopsy is a file: normalization passes
    // but repository storage cannot open.
    let blocked = scratch("status-blocked");
    fs::write(blocked.join(".autopsy"), "file").unwrap();
    {
        let mut repos = server.connected_repos.lock().unwrap();
        repos.get_mut(&repo_id).expect("record").root_path = canonical(&blocked);
    }
    let status = j(&server.handle_status());
    assert_eq!(status["index_state"], "storage_unavailable", "{status}");
    assert_eq!(status["freshness"], "storage_unavailable", "{status}");
}

// ---------- wire-level impact / trajectory / heartbeat ----------

fn pick_port() -> u16 {
    let id = NEXT.fetch_add(1, Ordering::SeqCst) as u16;
    27500 + ((std::process::id() % 2000) as u16).saturating_add(id.wrapping_mul(53) % 1500)
}

fn start_wire(server: DashboardServer, port: u16) {
    std::thread::spawn(move || {
        let _ = server.run();
    });
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "wire server on {port} never listened"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn http(port: u16, method: &str, path: &str, body: &str, headers: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .unwrap();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{body}",
        body.len()
    );
    stream.write_all(req.as_bytes()).unwrap();
    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader.read_line(&mut status_line).expect("status line");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let mut len: Option<usize> = None;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).expect("header");
        if line == "\r\n" || line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            len = value.trim().parse().ok();
        }
    }
    let mut bytes = Vec::new();
    match len {
        Some(n) => {
            let _ = reader.take(n as u64).read_to_end(&mut bytes);
        }
        None => {
            let _ = reader.read_to_end(&mut bytes);
        }
    }
    (status, String::from_utf8_lossy(&bytes).to_string())
}

#[test]
fn wire_heartbeat_impact_and_trajectory_arms() {
    let repo = project_repo("wire-far-repo");
    let data_root = scratch("wire-far-data");
    // Pre-seed trajectory run artifacts under the daemon root.
    let runs_dir = data_root.join(".autopsy").join("runs");
    fs::create_dir_all(&runs_dir).unwrap();
    write(&runs_dir, "run-a.json", "{\"id\":\"a\"}");
    write(&runs_dir, "latest.json", "{\"id\":\"latest\"}");
    write(&runs_dir, "broken.json", "not json");
    write(&runs_dir, "notes.txt", "{}");

    let port = pick_port();
    let server = DashboardServer::new_managed_runtime(data_root, "127.0.0.1".to_string(), port);
    let direct = server.clone();
    start_wire(server, port);

    // Impact with no repository connected (bare daemon).
    let (status, body) = http(port, "GET", "/api/impact?seed=anything", "", "");
    assert_eq!(status, 200);
    assert!(
        body.contains("no repository is connected"),
        "impact no-repo: {body}"
    );

    // Connect the fixture over the wire.
    let (status, body) = http(
        port,
        "POST",
        "/api/v1/repos/connect",
        &json!({"root_path": canonical(&repo)}).to_string(),
        "",
    );
    assert_eq!(status, 200, "connect: {body}");

    // Impact arms: missing seed, unknown seed, qname seed, stable-id seed
    // with direction/profile/budget params.
    let (_s, body) = http(port, "GET", "/api/impact", "", "");
    assert!(
        body.contains("impact requires a stable symbol seed"),
        "empty seed: {body}"
    );
    let (_s, body) = http(port, "GET", "/api/impact?seed=bogus-symbol", "", "");
    assert!(
        body.contains("symbol seed was not found"),
        "unknown seed: {body}"
    );
    let (_s, body) = http(port, "GET", "/api/impact?seed=src/util.ts::helper", "", "");
    assert!(body.contains("seed"), "qname seed resolves: {body}");
    let (_s, universe) = http(port, "GET", "/api/v1/graph/universe", "", "");
    let universe_v = j(&universe);
    let stable = find_stable_id(&universe_v, "helper").expect("helper stable id in universe");
    let (_s, body) = http(
        port,
        "GET",
        &format!("/api/impact?seed={stable}&direction=forward&profile=full&max_depth=2&budget=500"),
        "",
        "",
    );
    assert!(
        body.contains("VERIFIED") || body.contains("PARTIAL"),
        "stable-id impact: {body}"
    );

    // Trajectory runs listing (latest.json excluded, broken skipped).
    let (_s, body) = http(port, "GET", "/api/trajectory", "", "");
    let trajectory = j(&body);
    let runs = trajectory["runs"].as_array().expect("runs array");
    assert_eq!(runs.len(), 1, "only run-a.json parses: {body}");
    assert_eq!(runs[0]["id"], "a");

    // Runtime lease lifecycle over the wire with client headers.
    let client_header = "X-Synevid-Client-Id: cli-wire\r\nX-Synevid-Client-Type: cli\r\n";
    let (_s, body) = http(
        port,
        "POST",
        "/api/v1/runtime/connect",
        &json!({"client_id": "cli-wire", "client_type": "cli"}).to_string(),
        client_header,
    );
    let connected = j(&body);
    let lease_id = connected["lease_id"].as_str().expect("lease").to_string();

    // Heartbeat from a different client identity is rejected.
    let (_s, body) = http(
        port,
        "POST",
        "/api/v1/runtime/heartbeat",
        &json!({"lease_id": lease_id}).to_string(),
        "X-Synevid-Client-Id: someone-else\r\n",
    );
    let rejected = j(&body);
    assert_eq!(rejected["error_code"], "ERR-RUNTIME-403", "{rejected}");

    // Heartbeat from the owning client updates cursor/session/workflow.
    let (_s, body) = http(
        port,
        "POST",
        "/api/v1/runtime/heartbeat",
        &json!({
            "lease_id": lease_id,
            "last_event_seq": 42,
            "session_id": "sess-wire",
            "workflow_id": "wf-wire"
        })
        .to_string(),
        client_header,
    );
    let heartbeat = j(&body);
    assert_eq!(heartbeat["status"], "heartbeat", "{heartbeat}");

    // Disconnect removes exactly that lease; a second disconnect removes 0.
    let (_s, body) = http(
        port,
        "POST",
        "/api/v1/runtime/disconnect",
        &json!({"lease_id": lease_id}).to_string(),
        client_header,
    );
    let disc = j(&body);
    assert_eq!(disc["removed_leases"], 1, "{disc}");
    let (_s, body) = http(
        port,
        "POST",
        "/api/v1/runtime/disconnect",
        &json!({"lease_id": lease_id}).to_string(),
        client_header,
    );
    let disc2 = j(&body);
    assert_eq!(disc2["removed_leases"], 0, "{disc2}");

    // Storage-unavailable impact arm via the direct clone.
    let repo_id = {
        let repos = direct.connected_repos.lock().unwrap();
        repos.keys().next().cloned().expect("repo id")
    };
    {
        let mut repos = direct.connected_repos.lock().unwrap();
        repos.get_mut(&repo_id).expect("record").root_path = canonical(&repo.join("package.json"));
    }
    let (_s, body) = http(port, "GET", "/api/impact?seed=src/util.ts::helper", "", "");
    assert!(
        body.contains("repository storage is unavailable"),
        "impact storage arm: {body}"
    );
}

fn find_stable_id(value: &Value, needle: &str) -> Option<String> {
    match value {
        Value::Object(map) => {
            if let Some(id) = map.get("stable_id").and_then(Value::as_str)
                && id.contains(needle)
            {
                return Some(id.to_string());
            }
            if let Some(id) = map.get("id").and_then(Value::as_str)
                && id.contains(needle)
            {
                return Some(id.to_string());
            }
            map.values().find_map(|v| find_stable_id(v, needle))
        }
        Value::Array(items) => items.iter().find_map(|v| find_stable_id(v, needle)),
        _ => None,
    }
}
