//! Coverage-gap tests for `daemon.rs` (raw-TCP daemon client) and the
//! daemon-mode dispatch in `handle_via_daemon` (llvm-cov all-targets:
//! daemon.rs 8.38%, lib.rs daemon arms largely uncovered, 2026-12-13).
//!
//! A fake daemon is a real `TcpListener` speaking just enough HTTP/1.1:
//! the production client is a hand-rolled TCP writer, so this exercises
//! the exact wire path (connect → route → render) without a daemon binary.
//!
//! One single sequential test owns the process env vars
//! (`SYNEVID_DAEMON_PORT` etc. are process-global); do not parallelise.

use autopsy_cli::daemon::{
    fetch_analytics_report, fetch_blast_radius, fetch_catalog, fetch_cochange,
    fetch_contract_dist, fetch_diff, fetch_edges, fetch_find, fetch_git,
    fetch_impact_for_client, fetch_lineage, fetch_live_events_for_client, fetch_map,
    fetch_session, fetch_status_for_client, fetch_telemetry, fetch_temporal, fetch_test_select,
};
use autopsy_cli::extensions::ContractProtocol;
use autopsy_cli::{CliImpactDirection, run_cli};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

// Modes: 0 = ok canned JSON, 1 = HTTP 500, 2 = garbage body, 3 = incomplete response.
static MODE: AtomicUsize = AtomicUsize::new(0);

struct FakeDaemon {
    port: u16,
    requests: Arc<Mutex<Vec<String>>>,
}

fn read_request(stream: &mut std::net::TcpStream) -> String {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf);
                if let Some(pos) = text.find("\r\n\r\n") {
                    let headers = &text[..pos];
                    let len: usize = headers
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|v| v.trim().parse().ok())
                        })
                        .unwrap_or(0);
                    if text.len() >= pos + 4 + len {
                        break;
                    }
                }
            }
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

fn canned_body(route: &str) -> String {
    if route.contains("/api/v1/status") {
        return "{\"status\":\"ok\",\"active_repo_id\":\"r1\",\"snapshot_id\":\"s1\",\"last_event_seq\":7}".to_string();
    }
    if route.contains("/api/v1/analytics/report") {
        return "{\"report_id\":\"rep-1\",\"scope\":{\"repository_id\":\"r1\",\"snapshot_id\":\"s1\"},\"generated_at\":123}"
            .to_string();
    }
    "{\"status\":\"ok\"}".to_string()
}

fn start_fake_daemon() -> FakeDaemon {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind fake daemon");
    let port = listener.local_addr().unwrap().port();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let recorded = requests.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let request = read_request(&mut stream);
            recorded.lock().unwrap().push(request.clone());
            let route = request.lines().next().unwrap_or("").to_string();
            let mode = MODE.load(Ordering::SeqCst);
            let response = match mode {
                1 => "HTTP/1.1 500 Internal Server Error\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"error\":\"boom\"}".to_string(),
                2 => "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nnot-json".to_string(),
                3 => "HTTP/1.1 200 OK\r\n".to_string(),
                _ => {
                    let body = canned_body(&route);
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    )
                }
            };
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });
    FakeDaemon { port, requests }
}

fn requests_text(fake: &FakeDaemon) -> String {
    fake.requests.lock().unwrap().join("\n---\n")
}

fn cli_for_test() -> autopsy_cli::Cli {
    use clap::Parser;
    autopsy_cli::Cli::try_parse_from(["autopsy", "--repo-root", ".", "version"])
        .expect("test cli must parse")
}

fn run(args: &[&str]) -> i32 {
    run_cli(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
}

// SAFETY (test-local): the single sequential daemon test owns these vars;
// no other test in this binary reads them concurrently.
fn set_env(key: &str, value: impl AsRef<std::ffi::OsStr>) {
    unsafe { std::env::set_var(key, value) }
}
fn remove_env(key: &str) {
    unsafe { std::env::remove_var(key) }
}

#[test]
fn daemon_mode_commands_end_to_end_over_fake_http() {
    let fake = start_fake_daemon();
    set_env("SYNEVID_DAEMON_PORT", fake.port.to_string());
    set_env("SYNEVID_LOOPBACK_TOKEN", "test-token-123");
    remove_env("SYNEVID_LEASE_ID");
    remove_env("SYNEVID_CLIENT_ID");
    remove_env("AUTOPSY_BUDGET_MS");
    MODE.store(0, Ordering::SeqCst);

    // --- daemon-mode commands through the full dispatch -----------------
    assert_eq!(run(&["autopsy", "status"]), 0, "status via daemon");
    assert_eq!(
        run(&["autopsy", "active-repo"]),
        0,
        "active-repo via daemon"
    );
    assert_eq!(
        run(&["autopsy", "events", "--since-seq", "5"]),
        0,
        "events via daemon"
    );
    assert_eq!(run(&["autopsy", "disconnect"]), 0, "disconnect via daemon");
    assert_eq!(
        run(&[
            "autopsy",
            "--repo-root",
            ".",
            "impact",
            "--symbol",
            "calculate"
        ]),
        0,
        "impact via daemon"
    );
    assert_eq!(
        run(&["autopsy", "--repo-root", ".", "verify"]),
        0,
        "verify via daemon"
    );
    assert_eq!(
        run(&["autopsy", "--repo-root", ".", "symbols"]),
        0,
        "symbols via daemon"
    );
    assert_eq!(
        run(&["autopsy", "--repo-root", ".", "baseline"]),
        0,
        "baseline via daemon"
    );
    assert_eq!(
        run(&["autopsy", "--repo-root", ".", "analytics-report"]),
        0,
        "analytics-report via daemon"
    );
    assert_eq!(
        run(&["autopsy", "--repo-root", ".", "session", "start"]),
        0,
        "session start via daemon"
    );
    assert_eq!(
        run(&["autopsy", "--repo-root", ".", "git", "status"]),
        0,
        "git status via daemon"
    );
    // Regression: commands without daemon handlers fell into infinite
    // recursion (connect -> default -> execute -> connect ...) whenever
    // the daemon was reachable. With the fake daemon up they must now
    // fall back to local execution and terminate.
    assert_eq!(
        run(&["autopsy", "tools"]),
        0,
        "tools daemon-mode fallback (recursion regression)"
    );
    assert_eq!(
        run(&["autopsy", "version"]),
        0,
        "version daemon-mode fallback"
    );

    // Output formats exercise print_result's Json and Sarif arms.
    assert_eq!(
        run(&[
            "autopsy",
            "--format",
            "json",
            "--repo-root",
            ".",
            "impact",
            "--symbol",
            "calculate"
        ]),
        0,
        "impact json format"
    );
    assert_eq!(
        run(&[
            "autopsy",
            "--format",
            "sarif",
            "--repo-root",
            ".",
            "impact",
            "--symbol",
            "calculate"
        ]),
        0,
        "impact sarif format"
    );

    // --- direct fetch_*_for_client calls (client_type propagation) -------
    let cli = cli_for_test();
    assert_eq!(fetch_status_for_client("mcp").unwrap()["status"], "ok");
    assert_eq!(
        fetch_live_events_for_client(3, "tui").unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_impact_for_client("mySeed", "web").unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_find(&cli, "calc", None, true, 10, 0, None).unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_edges(
            &cli,
            "src/a.ts::f",
            CliImpactDirection::Backward,
            None,
            10,
            0,
            None
        )
        .unwrap()["status"],
        "ok"
    );
    assert_eq!(fetch_map(&cli, 5, None, None).unwrap()["status"], "ok");

    let recorded = requests_text(&fake);
    for needle in [
        "POST /api/v1/runtime/connect",
        "/api/v1/status",
        "/api/v1/live/poll?since_seq=5",
        "/api/impact?seed=calculate",
        "/api/v1/verify",
        "/api/v1/symbols?",
        "/api/v1/baseline",
        "/api/v1/analytics/report?format=",
        "/api/v1/find?pattern=calc",
        "name_only=true",
        "/api/v1/edges?source=",
        "direction=backward",
        "X-Synevid-Client-Type: mcp",
        "X-Synevid-Client-Type: tui",
        "X-Synevid-Client-Type: web",
        "Authorization: Bearer test-token-123",
    ] {
        assert!(
            recorded.contains(needle),
            "recorded requests missing {needle:?}:\n{recorded}"
        );
    }

    // --- remaining daemon-mode commands via CLI dispatch ------------------
    assert_eq!(run(&["autopsy", "--repo-root", ".", "temporal"]), 0, "temporal via daemon");
    assert_eq!(run(&["autopsy", "--repo-root", ".", "lineage"]), 0, "lineage via daemon");
    assert_eq!(run(&["autopsy", "--repo-root", ".", "cochange"]), 0, "cochange via daemon");
    assert_eq!(
        run(&["autopsy", "--repo-root", ".", "contract-dist", "a.json", "b.json"]),
        0,
        "contract-dist via daemon"
    );
    assert_eq!(
        run(&["autopsy", "--repo-root", ".", "test-select", "--changed", "src/a.ts"]),
        0,
        "test-select via daemon"
    );
    assert_eq!(run(&["autopsy", "--repo-root", ".", "catalog"]), 0, "catalog via daemon");
    assert_eq!(
        run(&["autopsy", "--repo-root", ".", "blast-radius", "component:default/checkout"]),
        0,
        "blast-radius via daemon"
    );
    let salt = "a".repeat(64);
    assert_eq!(
        run(&["autopsy", "--repo-root", ".", "telemetry", "traces.json", "--salt", &salt]),
        0,
        "telemetry via daemon"
    );
    assert_eq!(run(&["autopsy", "--repo-root", ".", "diff"]), 0, "diff via daemon");

    // --- direct fetch_* calls (optional-field branches) -------------------
    assert_eq!(fetch_diff(&cli, Some("HEAD~1"), Some("HEAD")).unwrap()["status"], "ok");
    assert_eq!(fetch_diff(&cli, None, None).unwrap()["status"], "ok");
    assert_eq!(
        fetch_temporal(&cli, Some("HEAD~1"), 10, true, true, Some(5)).unwrap()["status"],
        "ok"
    );
    assert_eq!(fetch_temporal(&cli, None, 10, false, false, None).unwrap()["status"], "ok");
    assert_eq!(
        fetch_lineage(&cli, Some("HEAD~1"), Some("HEAD"), Some(0.5), Some(0.1), 100, 1000, true, true, Some(3))
            .unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_lineage(&cli, None, None, None, None, 100, 1000, false, false, None).unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_cochange(&cli, 3600, 100, 50, 2, true, true, Some(4)).unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_contract_dist(&cli, std::path::Path::new("a.json"), std::path::Path::new("b.json"), ContractProtocol::Openapi, true, true, Some(2))
            .unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_contract_dist(&cli, std::path::Path::new("a.json"), std::path::Path::new("b.json"), ContractProtocol::Pact, false, false, None)
            .unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_test_select(&cli, vec!["src/a.ts".to_string()], vec![std::path::PathBuf::from("cov.lcov")], true, true)
            .unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_catalog(&cli, Some(std::path::Path::new(".")), Some(2048), true, true, Some(2)).unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_catalog(&cli, None, None, false, false, None).unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_blast_radius(&cli, "group:default/team", Some(std::path::Path::new(".")), Some(1024), false, false, None)
            .unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_telemetry(&cli, std::path::Path::new("traces.json"), "salt", Some(std::path::Path::new("surface.json")), 5, true, true, true, true, Some(9))
            .unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_telemetry(&cli, std::path::Path::new("traces.json"), "salt", None, 5, false, false, false, false, None)
            .unwrap()["status"],
        "ok"
    );
    assert_eq!(fetch_git(&cli, "status", &[]).unwrap()["status"], "ok");
    assert_eq!(
        fetch_git(&cli, "diff", &["--base".to_string(), "HEAD~1".to_string()]).unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_session(&cli, "record", Some("s1"), Some(vec!["verify".to_string()]), Some(0), Some("snap"), Some("note"))
            .unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_analytics_report(&cli, "markdown", true, true, Some("verified"), Some("error"))
            .unwrap()["report_id"],
        "rep-1"
    );

    // --- error surfacing ---------------------------------------------------
    MODE.store(1, Ordering::SeqCst);
    assert_ne!(
        run(&["autopsy", "--repo-root", ".", "verify"]),
        0,
        "HTTP 500 must fail"
    );
    MODE.store(2, Ordering::SeqCst);
    assert_ne!(
        run(&["autopsy", "--repo-root", ".", "verify"]),
        0,
        "invalid JSON must fail"
    );
    MODE.store(3, Ordering::SeqCst);
    assert_ne!(
        run(&["autopsy", "--repo-root", ".", "verify"]),
        0,
        "incomplete response must fail"
    );
    MODE.store(0, Ordering::SeqCst);

    set_env("SYNEVID_DAEMON_PORT", "not-a-port");
    assert_ne!(
        run(&["autopsy", "status"]),
        0,
        "invalid daemon port must be a config error"
    );
    set_env("SYNEVID_DAEMON_PORT", fake.port.to_string());
    assert_eq!(
        run(&["autopsy", "status"]),
        0,
        "daemon reachable again after restore"
    );

    remove_env("SYNEVID_DAEMON_PORT");
    remove_env("SYNEVID_LOOPBACK_TOKEN");
}
