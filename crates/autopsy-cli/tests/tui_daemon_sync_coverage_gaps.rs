//! Coverage-gap tests for `tui.rs` daemon synchronisation paths
//! (`sync_from_daemon`, `apply_daemon_impact`, `recompute_blast`,
//! `run_tui` no-daemon exit) via a fake raw-TCP HTTP daemon — the same
//! wire protocol as `daemon_coverage_gaps` (2026-12-13).

use autopsy_cli::run_cli;
use autopsy_cli::tui::TuiApp;
use crossterm::event::KeyCode;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

// Modes: 0 = full status+impact, 1 = empty status, 2 = impact HTTP 500.
static MODE: AtomicUsize = AtomicUsize::new(0);

fn set_env(key: &str, value: impl AsRef<std::ffi::OsStr>) {
    // SAFETY: single sequential test owns the env in this binary.
    unsafe { std::env::set_var(key, value) }
}
fn remove_env(key: &str) {
    unsafe { std::env::remove_var(key) }
}

fn start_fake_daemon(canonical_path: &str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind fake daemon");
    let port = listener.local_addr().unwrap().port();
    let canonical = canonical_path.to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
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
                            let len: usize = text[..pos]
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
            let request = String::from_utf8_lossy(&buf).into_owned();
            let route = request.lines().next().unwrap_or("").to_string();
            let mode = MODE.load(Ordering::SeqCst);
            let ok = |body: String| format!("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{body}");
            let response = if route.contains("/api/v1/analytics/report") && mode == 7 {
                "HTTP/1.1 500 Internal Server Error\r\nConnection: close\r\n\r\n{\"error\":\"boom\"}".to_string()
            } else if route.contains("/api/v1/analytics/report") {
                ok(
                    "{\"report_id\":\"rep-xyz\",\"static_unreferenced\":{\"status\":\"ok\"}}"
                        .to_string(),
                )
            } else if route.contains("/api/impact") && (mode == 2 || mode == 9) {
                "HTTP/1.1 500 Internal Server Error\r\nConnection: close\r\n\r\n{\"error\":\"boom\"}".to_string()
            } else if route.contains("/api/v1/status") && mode == 1 {
                "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{}".to_string()
            } else if route.contains("/api/v1/status") {
                let freshness = match mode {
                    3 => ",\"freshness\":\"custom-fresh\"",
                    4 | 9 => "",
                    _ => ",\"freshness\":\"live\"",
                };
                ok(format!(
                    "{{\"active_repo_id\":\"r1\",\"canonical_path\":{},\"snapshot_id\":\"snap1\",\"coverage_state\":\"verified\",\"symbol_count\":42,\"edge_count\":88,\"last_event_seq\":9{freshness}}}",
                    serde_json::json!(canonical)
                ))
            } else if route.contains("/api/v1/live/poll") {
                match mode {
                    3 => ok("{\"events\":[{\"other\":1}]}".to_string()),
                    4 | 9 => ok("{}".to_string()),
                    _ => ok("{\"events\":[{\"seq_id\":10},{\"seq_id\":12}]}".to_string()),
                }
            } else if route.contains("/api/impact") {
                match mode {
                    5 => ok("{\"verdict\":\"pass\",\"coverage_state\":\"partial\"}".to_string()),
                    6 => ok("{\"verdict\":\"unknown\",\"impact\":{}}".to_string()),
                    _ => ok("{\"verdict\":\"pass\",\"coverage_state\":\"verified\",\"impact\":{\"likely_affected\":[\"pkg::a\"],\"possibly_affected\":[\"pkg::b\"],\"entity_meta\":{\"pkg::a\":{\"hops\":2},\"pkg::b\":{\"hops\":5,\"weakest_link\":\"dynamic\"}},\"truncated\":true,\"impact_digest\":\"dig123\",\"query\":{\"direction\":\"forward\",\"profile\":{\"budget\":42}},\"traversal_profile\":\"full\"}}".to_string()),
                }
            } else {
                ok("{\"status\":\"ok\"}".to_string())
            };
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });
    port
}

fn scratch_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "autopsy-cli-tui-sync-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch directory");
    dir
}

#[test]
fn tui_daemon_sync_replay_impact_and_unavailable_paths() {
    // 1. run_tui with no daemon reachable fails fast (never hangs in loop).
    remove_env("SYNEVID_DAEMON_PORT");
    let plain = scratch_dir("nodaemon");
    let code = run_cli(&[
        "autopsy".to_string(),
        "--repo-root".to_string(),
        plain.to_string_lossy().replace('\\', "/"),
        "tui".to_string(),
    ]);
    assert_ne!(code, 0, "tui without daemon must error, code={code}");

    // 2. Full sync: status + replay + impact application.
    let root = scratch_dir("sync");
    let canonical = root
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/");
    let port = start_fake_daemon(&canonical);
    set_env("SYNEVID_DAEMON_PORT", port.to_string());
    set_env("SYNEVID_LOOPBACK_TOKEN", "test-token-123");
    remove_env("AUTOPSY_BUDGET_MS");

    MODE.store(0, Ordering::SeqCst);
    let mut app = TuiApp::new(root.clone());
    app.impact_seed = "pkg::seed".to_string();
    assert!(app.sync_from_daemon(), "sync succeeds against fake daemon");
    assert!(app.daemon_connected);
    assert_eq!(app.repository_id, "r1");
    assert_eq!(app.snapshot_id, "snap1");
    assert_eq!(app.coverage_state, "verified");
    assert_eq!(app.symbol_count, 42);
    assert_eq!(app.edge_count, 88);
    assert_eq!(
        app.last_event_seq, 12,
        "replayed cursor advances past status cursor"
    );
    assert_eq!(app.freshness, "replay complete");
    assert_eq!(app.likely_affected, vec![("pkg::a".to_string(), 2)]);
    assert_eq!(
        app.possibly_affected,
        vec![("pkg::b".to_string(), 5, "dynamic".to_string())]
    );
    assert_eq!(app.impact_verdict, "PASS");
    assert_eq!(app.impact_coverage, "verified");
    assert!(app.impact_truncated);
    assert_eq!(app.impact_digest, "dig123");
    assert_eq!(app.impact_direction, "forward");
    assert_eq!(app.impact_profile, "full");
    assert_eq!(app.impact_budget, 42);

    // Throttled second sync returns cached connected state.
    assert!(app.sync_from_daemon());

    // 3. Empty status: connected but no active repository.
    MODE.store(1, Ordering::SeqCst);
    let mut app = TuiApp::new(root.clone());
    assert!(app.sync_from_daemon());
    assert!(app.daemon_connected);
    assert!(app.repository_id.is_empty());
    assert!(
        app.freshness.contains("no active repository"),
        "{}",
        app.freshness
    );

    // 4. Impact 500: sync still succeeds overall, impact UNAVAILABLE.
    MODE.store(2, Ordering::SeqCst);
    let mut app = TuiApp::new(root.clone());
    app.impact_seed = "pkg::seed".to_string();
    assert!(
        app.sync_from_daemon(),
        "sync succeeds; only impact is unavailable"
    );
    assert_eq!(app.impact_verdict, "UNAVAILABLE");
    assert!(
        app.freshness.contains("daemon impact unavailable"),
        "{}",
        app.freshness
    );

    // 5. recompute_blast via search submit against the fake daemon.
    MODE.store(0, Ordering::SeqCst);
    let mut app = TuiApp::new(root.clone());
    app.daemon_connected = true;
    app.on_key(KeyCode::Char('/'));
    for c in "pkg::seed".chars() {
        app.on_key(KeyCode::Char(c));
    }
    app.on_key(KeyCode::Enter);
    assert_eq!(app.impact_seed, "pkg::seed");
    assert_eq!(
        app.impact_verdict, "PASS",
        "recompute applied daemon impact"
    );
    assert_eq!(app.impact_digest, "dig123");

    // Empty-seed recompute is a no-op (verdict untouched).
    app.impact_seed = "   ".to_string();
    let verdict_before = app.impact_verdict.clone();
    app.on_key(KeyCode::Char('/'));
    app.on_key(KeyCode::Enter);
    assert_eq!(app.impact_verdict, verdict_before);

    // 6. Poll events without seq_id: no replay, status freshness wins.
    MODE.store(3, Ordering::SeqCst);
    let mut app = TuiApp::new(root.clone());
    assert!(app.sync_from_daemon(), "sync with seq-less poll events");
    assert_eq!(app.freshness, "custom-fresh");
    assert_eq!(app.last_event_seq, 9, "cursor falls back to status cursor");

    // 7. Poll without an events array and status without freshness:
    //    default freshness label.
    MODE.store(4, Ordering::SeqCst);
    let mut app = TuiApp::new(root.clone());
    assert!(app.sync_from_daemon());
    assert_eq!(app.freshness, "daemon connected");

    // 8. Impact response without an `impact` object: verdict/coverage
    //    still applied, lists cleared.
    MODE.store(5, Ordering::SeqCst);
    let mut app = TuiApp::new(root.clone());
    app.impact_seed = "pkg::seed".to_string();
    assert!(app.sync_from_daemon());
    assert_eq!(app.impact_verdict, "PASS");
    assert_eq!(app.impact_coverage, "partial");
    assert!(app.likely_affected.is_empty());
    assert_eq!(app.impact_direction, "unknown");

    // 9. Empty impact object: every field falls back to its default.
    MODE.store(6, Ordering::SeqCst);
    let mut app = TuiApp::new(root.clone());
    app.impact_seed = "pkg::seed".to_string();
    assert!(app.sync_from_daemon());
    assert_eq!(app.impact_verdict, "UNKNOWN");
    assert_eq!(app.impact_coverage, "unknown");
    assert_eq!(app.impact_budget, 0);
    assert_eq!(app.impact_profile, "unknown");

    // 10. Second sync with no replay, same snapshot, and a digest already
    //     applied must NOT re-query impact (mode 9 impact would 500).
    MODE.store(0, Ordering::SeqCst);
    let mut app = TuiApp::new(root.clone());
    app.impact_seed = "pkg::seed".to_string();
    assert!(app.sync_from_daemon());
    assert_eq!(app.impact_digest, "dig123");
    std::thread::sleep(Duration::from_millis(300)); // clear the 250ms sync throttle
    MODE.store(9, Ordering::SeqCst);
    assert!(app.sync_from_daemon());
    assert_eq!(
        app.impact_verdict, "PASS",
        "stale-impact re-query must be skipped"
    );
    assert_eq!(app.impact_digest, "dig123");

    // 11. Analytics key ('a'): success fills report id/status; HTTP 500
    //     marks the report UNAVAILABLE.
    MODE.store(0, Ordering::SeqCst);
    let mut app = TuiApp::new(root.clone());
    app.on_key(KeyCode::Char('a'));
    assert_eq!(app.analytics_report_id, "rep-xyz");
    assert_eq!(app.analytics_report_status, "ok");
    assert!(
        app.freshness.contains("analytics rep-xyz"),
        "{}",
        app.freshness
    );

    MODE.store(7, Ordering::SeqCst);
    let mut app = TuiApp::new(root.clone());
    app.on_key(KeyCode::Char('a'));
    assert_eq!(app.analytics_report_status, "UNAVAILABLE");
    assert_eq!(app.freshness, "daemon analytics report unavailable");

    // 12. Blank seed: sync never queries impact.
    MODE.store(0, Ordering::SeqCst);
    let mut app = TuiApp::new(root.clone());
    assert!(app.sync_from_daemon());
    assert_ne!(
        app.impact_verdict, "PASS",
        "initial verdict untouched with no seed"
    );

    // 13. Recompute against a 500ing impact route: UNAVAILABLE branch.
    MODE.store(2, Ordering::SeqCst);
    let mut app = TuiApp::new(root.clone());
    app.daemon_connected = true;
    app.on_key(KeyCode::Char('/'));
    for c in "pkg::seed".chars() {
        app.on_key(KeyCode::Char(c));
    }
    app.on_key(KeyCode::Enter);
    assert_eq!(app.impact_verdict, "UNAVAILABLE");
    assert!(
        app.freshness.contains("daemon impact unavailable"),
        "{}",
        app.freshness
    );

    remove_env("SYNEVID_DAEMON_PORT");
    remove_env("SYNEVID_LOOPBACK_TOKEN");
}
