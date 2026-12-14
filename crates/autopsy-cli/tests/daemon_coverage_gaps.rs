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
    fetch_analytics_report, fetch_analytics_report_for_client, fetch_baseline, fetch_blast_radius,
    fetch_catalog, fetch_cochange, fetch_contract_dist, fetch_diff, fetch_edges, fetch_find,
    fetch_git, fetch_impact, fetch_impact_for_client, fetch_lineage, fetch_live_events_for_client,
    fetch_map, fetch_session, fetch_status_for_client, fetch_symbols, fetch_telemetry,
    fetch_temporal, fetch_test_select, fetch_verify,
};
use autopsy_cli::extensions::ContractProtocol;
use autopsy_cli::{CliImpactDirection, run_cli};
use std::fs;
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
        return "{\"report_id\":\"rep-1\",\"scope\":{\"repository_id\":\"r1\",\"snapshot_id\":\"s1\"},\"generated_at\":123,\"coverage_state\":\"partial\",\
\"static_unreferenced\":{\"status\":\"ok\",\"excluded_count\":3,\
\"verified_candidates\":[{\"qualified_name\":\"pkg::v\",\"stable_id\":\"id-v\",\"file_path\":\"src/v.ts\",\"line\":11,\"finding_state\":\"verified\",\"evidence\":{\"evidence_basis\":\"static\",\"coverage_state\":\"verified\",\"reason\":\"unused\",\"analysis_method\":\"graph\",\"residual_unknowns\":[\"r1\",\"r2\"]},\"false_positive_controls\":[{\"category\":\"test\",\"description\":\"covered by tests\"}]}],\
\"unknown_candidates\":[{\"qualified_name\":\"pkg::u\",\"stable_id\":\"id-u\",\"file_path\":\"src/u.ts\",\"line\":22,\"finding_state\":\"unknown\",\"evidence\":{}}]},\
\"runtime_unobserved\":{\"status\":\"partial\",\"windows_analyzed\":4,\"unobserved_candidates\":[{\"qualified_name\":\"pkg::r\",\"stable_id\":\"id-r\",\"file_path\":\"src/r.ts\",\"line\":33,\"finding_state\":\"candidate\",\"evidence\":{}}]},\
\"git_evolution\":{\"semantic_git_risk\":{\"status\":\"low\",\"risk_score\":0.25},\"velocity\":{\"commits_analyzed\":42},\"change_concentration\":{\"hot_files\":[\"a\",\"b\"]}}}"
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
            let _ = if mode == 4 {
                // Non-UTF-8 garbage payload (client must reject, not panic).
                stream.write_all(&[0xff, 0xfe, 0xfd, 0x80])
            } else {
                stream.write_all(response.as_bytes())
            };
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
    assert_eq!(
        run(&["autopsy", "--repo-root", ".", "temporal"]),
        0,
        "temporal via daemon"
    );
    assert_eq!(
        run(&["autopsy", "--repo-root", ".", "lineage"]),
        0,
        "lineage via daemon"
    );
    assert_eq!(
        run(&["autopsy", "--repo-root", ".", "cochange"]),
        0,
        "cochange via daemon"
    );
    assert_eq!(
        run(&[
            "autopsy",
            "--repo-root",
            ".",
            "contract-dist",
            "a.json",
            "b.json"
        ]),
        0,
        "contract-dist via daemon"
    );
    assert_eq!(
        run(&[
            "autopsy",
            "--repo-root",
            ".",
            "test-select",
            "--changed",
            "src/a.ts"
        ]),
        0,
        "test-select via daemon"
    );
    assert_eq!(
        run(&["autopsy", "--repo-root", ".", "catalog"]),
        0,
        "catalog via daemon"
    );
    assert_eq!(
        run(&[
            "autopsy",
            "--repo-root",
            ".",
            "blast-radius",
            "component:default/checkout"
        ]),
        0,
        "blast-radius via daemon"
    );
    let salt = "a".repeat(64);
    assert_eq!(
        run(&[
            "autopsy",
            "--repo-root",
            ".",
            "telemetry",
            "traces.json",
            "--salt",
            &salt
        ]),
        0,
        "telemetry via daemon"
    );
    assert_eq!(
        run(&["autopsy", "--repo-root", ".", "diff"]),
        0,
        "diff via daemon"
    );

    // --- direct fetch_* calls (optional-field branches) -------------------
    assert_eq!(
        fetch_diff(&cli, Some("HEAD~1"), Some("HEAD")).unwrap()["status"],
        "ok"
    );
    assert_eq!(fetch_diff(&cli, None, None).unwrap()["status"], "ok");
    assert_eq!(
        fetch_temporal(&cli, Some("HEAD~1"), 10, true, true, Some(5)).unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_temporal(&cli, None, 10, false, false, None).unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_lineage(
            &cli,
            Some("HEAD~1"),
            Some("HEAD"),
            Some(0.5),
            Some(0.1),
            100,
            1000,
            true,
            true,
            Some(3)
        )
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
        fetch_contract_dist(
            &cli,
            std::path::Path::new("a.json"),
            std::path::Path::new("b.json"),
            ContractProtocol::Openapi,
            true,
            true,
            Some(2)
        )
        .unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_contract_dist(
            &cli,
            std::path::Path::new("a.json"),
            std::path::Path::new("b.json"),
            ContractProtocol::Pact,
            false,
            false,
            None
        )
        .unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_test_select(
            &cli,
            vec!["src/a.ts".to_string()],
            vec![std::path::PathBuf::from("cov.lcov")],
            true,
            true
        )
        .unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_catalog(
            &cli,
            Some(std::path::Path::new(".")),
            Some(2048),
            true,
            true,
            Some(2)
        )
        .unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_catalog(&cli, None, None, false, false, None).unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_blast_radius(
            &cli,
            "group:default/team",
            Some(std::path::Path::new(".")),
            Some(1024),
            false,
            false,
            None
        )
        .unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_telemetry(
            &cli,
            std::path::Path::new("traces.json"),
            "salt",
            Some(std::path::Path::new("surface.json")),
            5,
            true,
            true,
            true,
            true,
            Some(9)
        )
        .unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_telemetry(
            &cli,
            std::path::Path::new("traces.json"),
            "salt",
            None,
            5,
            false,
            false,
            false,
            false,
            None
        )
        .unwrap()["status"],
        "ok"
    );
    assert_eq!(fetch_git(&cli, "status", &[]).unwrap()["status"], "ok");
    assert_eq!(
        fetch_git(&cli, "diff", &["--base".to_string(), "HEAD~1".to_string()]).unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_session(
            &cli,
            "record",
            Some("s1"),
            Some(vec!["verify".to_string()]),
            Some(0),
            Some("snap"),
            Some("note")
        )
        .unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_analytics_report(
            &cli,
            "markdown",
            true,
            true,
            Some("verified"),
            Some("error")
        )
        .unwrap()["report_id"],
        "rep-1"
    );

    // --- analytics-report text/evidence branches (offline dispatch) -------
    assert_eq!(
        run(&[
            "autopsy",
            "--offline",
            "--repo-root",
            ".",
            "analytics-report"
        ]),
        0,
        "analytics text counts branch"
    );
    assert_eq!(
        run(&[
            "autopsy",
            "--offline",
            "--repo-root",
            ".",
            "analytics-report",
            "--evidence"
        ]),
        0,
        "analytics evidence findings branch"
    );
    assert_eq!(
        run(&[
            "autopsy",
            "--offline",
            "--repo-root",
            ".",
            "analytics-report",
            "--report-format",
            "markdown",
            "--compact",
            "--state",
            "verified",
            "--severity",
            "error",
        ]),
        0,
        "analytics markdown/compact/state/severity query"
    );
    assert_ne!(
        run(&[
            "autopsy",
            "--offline",
            "--repo-root",
            ".",
            "analytics-report",
            "--report-format",
            "bogus"
        ]),
        0,
        "invalid analytics format is a config error before any request"
    );

    // --- attach via fake daemon -------------------------------------------
    let attach_target =
        std::env::temp_dir().join(format!("autopsy-cli-attach-target-{}", std::process::id()));
    std::fs::create_dir_all(&attach_target).unwrap();
    assert_eq!(
        run(&[
            "autopsy",
            "--offline",
            "--repo-root",
            ".",
            "attach",
            &attach_target.to_string_lossy(),
            "--display-name",
            "My Repo",
        ]),
        0,
        "attach registers repo via repos/connect"
    );
    let _ = std::fs::remove_dir_all(&attach_target);

    // --- remaining daemon-mode CLI arms -------------------------------------
    for (label, args) in [
        ("find", vec!["autopsy", "--repo-root", ".", "find", "calc"]),
        (
            "edges",
            vec![
                "autopsy",
                "--repo-root",
                ".",
                "edges",
                "--source",
                "calculate",
            ],
        ),
        ("map", vec!["autopsy", "--repo-root", ".", "map"]),
        (
            "session record",
            vec![
                "autopsy",
                "--repo-root",
                ".",
                "session",
                "record",
                "--session-id",
                "s1",
                "--exit-code",
                "0",
                "--",
                "verify",
            ],
        ),
        (
            "git galaxy",
            vec![
                "autopsy",
                "--repo-root",
                ".",
                "git",
                "galaxy",
                "--limit",
                "5",
            ],
        ),
        (
            "git diff",
            vec![
                "autopsy",
                "--repo-root",
                ".",
                "git",
                "diff",
                "--base",
                "abc",
                "--head",
                "def",
            ],
        ),
        (
            "git stage",
            vec!["autopsy", "--repo-root", ".", "git", "stage", "a.txt"],
        ),
        (
            "git commit",
            vec![
                "autopsy",
                "--repo-root",
                ".",
                "git",
                "commit",
                "--message",
                "work",
                "--tag",
                "v9",
                "--author",
                "A U Thor",
                "--email",
                "a@b.c",
            ],
        ),
        (
            "git branch create",
            vec![
                "autopsy",
                "--repo-root",
                ".",
                "git",
                "branch",
                "feature-x",
                "--action",
                "create",
            ],
        ),
        (
            "git tag",
            vec![
                "autopsy",
                "--repo-root",
                ".",
                "git",
                "tag",
                "v9",
                "--target",
                "abc123",
                "--delete",
            ],
        ),
        (
            "git merge",
            vec!["autopsy", "--repo-root", ".", "git", "merge", "feature"],
        ),
        (
            "git diff-file",
            vec!["autopsy", "--repo-root", ".", "git", "diff-file", "a.txt"],
        ),
        (
            "git unstage",
            vec!["autopsy", "--repo-root", ".", "git", "unstage", "a.txt"],
        ),
        (
            "git bisect",
            vec![
                "autopsy",
                "--repo-root",
                ".",
                "git",
                "bisect",
                "--good",
                "good1",
                "--bad",
                "bad1",
            ],
        ),
        (
            "git undo",
            vec!["autopsy", "--repo-root", ".", "git", "undo"],
        ),
    ] {
        assert_eq!(run(&args), 0, "{label} via daemon");
    }

    let recorded = requests_text(&fake);
    for needle in [
        "/api/v1/repos/connect",
        "/api/v1/forensics/sessions",
        "/api/v1/git",
        "\"galaxy\"",
        "\"commit\"",
        "\"bisect\"",
        "format=markdown",
        "state=verified",
        "severity=error",
    ] {
        assert!(
            recorded.contains(needle),
            "recorded requests missing {needle:?}"
        );
    }

    // --- remaining direct fetch_* optional-field branches ------------------
    assert_eq!(fetch_impact("seeded").unwrap()["status"], "ok");
    assert_eq!(
        fetch_baseline(&cli, Some("HEAD~1"), true, Some("base-1")).unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_verify(
            &cli,
            true,
            Some(std::path::Path::new("inv.yml")),
            Some("base-1")
        )
        .unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_symbols(&cli, 5, 2, Some("function"), Some("snap-1")).unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_find(&cli, "calc", Some("function"), false, 5, 1, Some("snap-1")).unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_edges(
            &cli,
            "src/a.ts::f",
            CliImpactDirection::Forward,
            Some("calls"),
            5,
            1,
            Some("snap-1")
        )
        .unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_map(&cli, 5, Some("src"), Some("snap-1")).unwrap()["status"],
        "ok"
    );
    assert_eq!(
        fetch_analytics_report_for_client("mcp", true, true).unwrap()["report_id"],
        "rep-1"
    );
    assert_eq!(
        run(&[
            "autopsy",
            "--offline",
            "--repo-root",
            ".",
            "analytics-report",
            "--format",
            "sarif"
        ]),
        0,
        "analytics sarif global-format branch (offline dispatch still queries daemon)"
    );
    assert_eq!(
        run(&[
            "autopsy",
            "--repo-root",
            ".",
            "session",
            "record",
            "--session-id",
            "s1",
            "--exit-code",
            "0",
            "--snapshot-id",
            "snap-9",
            "--note",
            "hi",
            "--",
            "verify",
        ]),
        0,
        "session record with snapshot+note via daemon"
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

    // --- env-driven headers: client id, lease id, host, non-UTF8 ----------
    set_env("SYNEVID_CLIENT_ID", "custom-client-1");
    assert_eq!(fetch_status_for_client("cli").unwrap()["status"], "ok");
    set_env("SYNEVID_CLIENT_ID", "   ");
    assert_eq!(fetch_status_for_client("mcp").unwrap()["status"], "ok");
    remove_env("SYNEVID_CLIENT_ID");

    set_env("SYNEVID_LEASE_ID", "lease-9");
    assert_eq!(run(&["autopsy", "status"]), 0, "status with lease env");
    remove_env("SYNEVID_LEASE_ID");

    set_env("SYNEVID_DAEMON_HOST", "256.256.256.256");
    assert_ne!(
        run(&["autopsy", "status"]),
        0,
        "unresolvable daemon host must fail"
    );
    remove_env("SYNEVID_DAEMON_HOST");
    assert_eq!(
        run(&["autopsy", "status"]),
        0,
        "daemon reachable after host restore"
    );

    MODE.store(4, Ordering::SeqCst);
    assert_ne!(
        run(&["autopsy", "--repo-root", ".", "verify"]),
        0,
        "non-UTF-8 daemon response must fail"
    );
    MODE.store(0, Ordering::SeqCst);

    // --- analytics client flags + blast top_k -------------------------------
    assert_eq!(
        fetch_analytics_report_for_client("tui", true, true).unwrap()["report_id"],
        "rep-1"
    );
    assert_eq!(
        fetch_blast_radius(
            &cli,
            "component:default/checkout",
            None,
            None,
            false,
            false,
            Some(7)
        )
        .unwrap()["status"],
        "ok"
    );

    // --- impact with every option via daemon -------------------------------
    assert_eq!(
        run(&[
            "autopsy",
            "--repo-root",
            ".",
            "impact",
            "--symbol",
            "calculate",
            "--direction",
            "backward",
            "--snapshot-id",
            "snap-9",
            "--edge-kinds",
            "calls",
            "--top-k",
            "3",
        ]),
        0,
        "impact with direction/snapshot/edge-kinds/top-k via daemon"
    );

    // --- remaining session daemon arms ---------------------------------------
    for action in ["show", "close", "report", "list"] {
        let mut args: Vec<&str> = vec!["autopsy", "--repo-root", ".", "session", action];
        if action != "list" {
            args.extend(["--session-id", "s1"]);
        }
        assert_eq!(run(&args), 0, "session {action} via daemon");
    }

    // --- git branch/tag optionless variants via daemon -----------------------
    assert_eq!(
        run(&[
            "autopsy",
            "--repo-root",
            ".",
            "git",
            "branch",
            "--action",
            "create"
        ]),
        0,
        "git branch without a name via daemon"
    );
    assert_eq!(
        run(&["autopsy", "--repo-root", ".", "git", "tag", "vplain"]),
        0,
        "git tag without target/delete via daemon"
    );

    // --- telemetry salt from file via daemon ---------------------------------
    let salt_path = std::env::temp_dir().join(format!(
        "autopsy-cli-daemon-salt-{}.txt",
        std::process::id()
    ));
    fs::write(&salt_path, format!("{}\n", "b".repeat(64))).unwrap();
    assert_eq!(
        run(&[
            "autopsy",
            "--repo-root",
            ".",
            "telemetry",
            "traces.json",
            "--salt-file",
            salt_path.to_str().unwrap(),
        ]),
        0,
        "telemetry --salt-file via daemon"
    );
    let _ = fs::remove_file(&salt_path);

    // --- attach to a regular file is rejected before any request ------------
    let file_target = std::env::temp_dir().join(format!(
        "autopsy-cli-attach-file-{}.txt",
        std::process::id()
    ));
    fs::write(&file_target, "not a directory").unwrap();
    assert_ne!(
        run(&[
            "autopsy",
            "--offline",
            "--repo-root",
            ".",
            "attach",
            file_target.to_str().unwrap(),
        ]),
        0,
        "attach to a file must fail with ERR-REPO-001"
    );
    let _ = fs::remove_file(&file_target);

    let recorded = requests_text(&fake);
    for needle in [
        "X-Synevid-Client-Id: custom-client-1",
        "X-Synevid-Client-Id: mcp:default",
        "X-Synevid-Lease-Id: lease-9",
        "compact=true",
        "evidence=true",
        "\"top_k\":7",
        "direction=backward",
        "snapshot_id=snap-9",
        "edge_kinds=calls",
        "top_k=3",
        "\"action\":\"show\"",
        "\"action\":\"close\"",
        "\"action\":\"report\"",
        "\"action\":\"list\"",
    ] {
        assert!(
            recorded.contains(needle),
            "recorded requests missing {needle:?}"
        );
    }

    // Missing salt file: daemon-mode telemetry reads it before any
    // network call and fails as an analysis error.
    let salt_code = run(&[
        "autopsy",
        "telemetry",
        "input.json",
        "--salt-file",
        "/definitely/missing-salt-hex.txt",
    ]);
    assert_ne!(salt_code, 0, "missing salt file rejected: {salt_code}");

    remove_env("SYNEVID_DAEMON_PORT");
    remove_env("SYNEVID_LOOPBACK_TOKEN");
}
