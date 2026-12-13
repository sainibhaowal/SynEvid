//! Handler-variant coverage for `DashboardServer` (llvm-cov all-targets):
//! simulate-edit error/overlay arms and trajectory recording, analytics
//! report format/filter/error arms, OTLP ingest gate ladder (single
//! env-owning test), and report-history tamper-evidence arms.

use autopsy_storage::ReportHistoryRecord;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use synevid_ui::server::DashboardServer;

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "synevid-ui-variants-{}-{id}-{name}",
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

/// One-commit TS fixture with an unreferenced local (static-finding bait)
/// and a plain-text file (unsupported-overlay bait).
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
        "export function helper(): number { return 41; }\nfunction unusedLocal(): number { return 0; }\n",
    );
    write(&repo, "notes.txt", "plain notes\n");
    write(
        &repo,
        "package.json",
        "{\"name\":\"demo\",\"version\":\"1.0.0\"}",
    );
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c1"]);
    repo
}

fn python_repo(name: &str) -> PathBuf {
    let repo = scratch(name);
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.name", "Test User"]);
    git(&repo, &["config", "user.email", "test@test.com"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    write(
        &repo,
        "main.py",
        "def helper():\n    return 41\n\ndef entry():\n    return helper() + 1\n",
    );
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c1"]);
    repo
}

fn connected_server(repo: &Path) -> (DashboardServer, String, String) {
    let data_root = scratch("variants-data");
    let server = DashboardServer::new_managed_runtime(data_root, "127.0.0.1".to_string(), 0);
    let connected =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(repo)}).to_string()));
    let repo_id = connected["repo_id"].as_str().expect("repo_id").to_string();
    let snapshot_id = {
        let repos = server.connected_repos.lock().unwrap();
        repos
            .get(&repo_id)
            .and_then(|r| r.latest_snap_id.clone())
            .expect("snapshot id after connect")
    };
    (server, repo_id, snapshot_id)
}

const VALID_BUFFER: &str = "import { helper } from './util';\nexport function entryPoint(): number { return helper() + 99; }\n";

#[test]
fn simulate_edit_error_and_overlay_variants() {
    let repo = project_repo("sim-variants");
    let (server, repo_id, _snapshot_id) = connected_server(&repo);

    // Invalid JSON body.
    let bad = j(&server.handle_simulate_edit("not json"));
    assert!(bad["error"].is_string(), "{bad}");

    // Valid edit on the active repo (happy overlay path).
    let ok = j(&server.handle_simulate_edit(
        &json!({
            "file_path": "src/main.ts",
            "unsaved_buffer": VALID_BUFFER,
        })
        .to_string(),
    ));
    assert!(ok.get("verdict").is_some(), "overlay verdict present: {ok}");

    // Repo matched by explicit repo_root (canonical compare arm).
    let by_root = j(&server.handle_simulate_edit(
        &json!({
            "repo_root": canonical(&repo),
            "file_path": "src/main.ts",
            "unsaved_buffer": VALID_BUFFER,
        })
        .to_string(),
    ));
    assert!(by_root.get("verdict").is_some(), "{by_root}");

    // Repo matched by repo_id while repo_root is garbage: analysis succeeds
    // via repo_id, then storage_for_request_root fails canonicalization,
    // exercising the plain-broadcast else arm.
    let by_id_bad_root = j(&server.handle_simulate_edit(
        &json!({
            "repo_id": repo_id,
            "repo_root": "/definitely/missing-xyz-123",
            "file_path": "src/main.ts",
            "unsaved_buffer": VALID_BUFFER,
        })
        .to_string(),
    ));
    assert!(by_id_bad_root.get("verdict").is_some(), "{by_id_bad_root}");

    // Unknown repo_root with no repo_id: named not-connected error.
    let unknown_root = j(&server.handle_simulate_edit(
        &json!({
            "repo_root": canonical(&scratch("unconnected")),
            "file_path": "src/main.ts",
            "unsaved_buffer": VALID_BUFFER,
        })
        .to_string(),
    ));
    assert!(
        unknown_root["error"]
            .as_str()
            .is_some_and(|e| e.contains("repository is not connected")),
        "{unknown_root}"
    );

    // Unsafe paths rejected before snapshot work.
    for path in ["../escape.ts", ".git/config", "src/../../etc/passwd"] {
        let r = j(&server.handle_simulate_edit(
            &json!({
                "file_path": path,
                "unsaved_buffer": "x",
            })
            .to_string(),
        ));
        assert!(
            r["error"]
                .as_str()
                .is_some_and(|e| e.contains("safe repository-relative")),
            "{path}: {r}"
        );
    }

    // Unknown baseline snapshot id.
    let bogus_baseline = j(&server.handle_simulate_edit(
        &json!({
            "file_path": "src/main.ts",
            "unsaved_buffer": VALID_BUFFER,
            "baseline_snapshot_id": "bogus-snapshot",
        })
        .to_string(),
    ));
    assert!(bogus_baseline["error"].is_string(), "{bogus_baseline}");

    // File outside the baseline snapshot.
    let ghost = j(&server.handle_simulate_edit(
        &json!({
            "file_path": "src/ghost.ts",
            "unsaved_buffer": "export const x = 1;\n",
        })
        .to_string(),
    ));
    assert!(
        ghost["error"]
            .as_str()
            .is_some_and(|e| e.contains("not part of the baseline")),
        "{ghost}"
    );

    // Unsupported-language file falls back to the plain parser (UNKNOWN).
    let txt = j(&server.handle_simulate_edit(
        &json!({
            "file_path": "notes.txt",
            "unsaved_buffer": "edited notes\n",
        })
        .to_string(),
    ));
    assert!(txt.is_object(), "{txt}");
    assert!(
        txt.get("verdict").is_some() || txt.get("error").is_some(),
        "honest unsupported-overlay outcome: {txt}"
    );
}

#[test]
fn simulate_edit_without_baseline_and_session_recording() {
    let repo = project_repo("sim-session");
    let (server, repo_id, snapshot_id) = connected_server(&repo);

    // No-baseline error: a connected record whose latest_snap_id is None.
    {
        let mut repos = server.connected_repos.lock().unwrap();
        let record = repos.get_mut(&repo_id).expect("record");
        record.latest_snap_id = None;
    }
    let no_baseline = j(&server.handle_simulate_edit(
        &json!({
            "file_path": "src/main.ts",
            "unsaved_buffer": VALID_BUFFER,
        })
        .to_string(),
    ));
    assert!(
        no_baseline["error"]
            .as_str()
            .is_some_and(|e| e.contains("no indexed baseline")),
        "{no_baseline}"
    );
    // Restore the snapshot id for the session flow below.
    {
        let mut repos = server.connected_repos.lock().unwrap();
        repos.get_mut(&repo_id).expect("record").latest_snap_id = Some(snapshot_id.clone());
    }

    // Session-carrying simulate records a trajectory step + broadcasts.
    let with_session = j(&server.handle_simulate_edit(
        &json!({
            "file_path": "src/main.ts",
            "unsaved_buffer": VALID_BUFFER,
            "session_id": "sess-variants-1",
        })
        .to_string(),
    ));
    assert!(with_session.get("verdict").is_some(), "{with_session}");
    let poll = server.handle_live_poll("/api/v1/live/poll?since_seq=0");
    assert!(
        poll.contains("trajectory.step_recorded"),
        "trajectory broadcast: {poll}"
    );
    assert!(
        poll.contains("simulate_edit_completed") || poll.contains("simulate.edit_completed"),
        "simulate broadcast: {poll}"
    );

    // Python overlay exercises the non-incremental candidate build path.
    let pyrepo = python_repo("sim-python");
    let (server2, _rid, _snap) = connected_server(&pyrepo);
    let py = j(&server2.handle_simulate_edit(&json!({
        "file_path": "main.py",
        "unsaved_buffer": "def helper():\n    return 42\n\ndef entry():\n    return helper() + 1\n",
    }).to_string()));
    assert!(py.is_object(), "{py}");
}

#[test]
fn simulate_edit_no_repo_connected() {
    let data_root = scratch("sim-no-repo-data");
    let server = DashboardServer::new_managed_runtime(data_root, "127.0.0.1".to_string(), 0);
    let r = j(&server.handle_simulate_edit(
        &json!({
            "file_path": "src/main.ts",
            "unsaved_buffer": VALID_BUFFER,
        })
        .to_string(),
    ));
    assert_eq!(r["error"], "repository is not connected", "{r}");
}

#[test]
fn analytics_report_error_and_format_variants() {
    // No repository connected.
    let bare_data = scratch("analytics-bare-data");
    let bare = DashboardServer::new_managed_runtime(bare_data, "127.0.0.1".to_string(), 0);
    let no_repo = j(&bare.handle_analytics_report(""));
    assert_eq!(no_repo["error_code"], "ERR-ANALYTICS-404", "{no_repo}");

    // Bad format rejected before repo lookup.
    let bad_format = j(&bare.handle_analytics_report("?format=xml"));
    assert_eq!(
        bad_format["error_code"], "ERR-ANALYTICS-400",
        "{bad_format}"
    );

    let repo = project_repo("analytics-variants");
    let (server, repo_id, snapshot_id) = connected_server(&repo);

    // Happy JSON report (also persists history).
    let report = j(&server.handle_analytics_report(""));
    assert!(report.get("error_code").is_none(), "json report: {report}");

    // Format renderers + filters.
    for url in [
        "?format=markdown",
        "?format=html",
        "?format=sarif",
        "?format=bundle",
        "?compact=true",
        "?evidence=true",
        "?state=candidate",
        "?severity=high",
        "?state=unknown&severity=low",
    ] {
        let r = server.handle_analytics_report(url);
        assert!(!r.contains("ERR-ANALYTICS-400"), "{url}: {r}");
        assert!(!r.trim().is_empty(), "{url} produced output");
    }

    // Storage-fallback record resolution: drop the in-memory record; the
    // durable daemon registry must still resolve the active repository.
    {
        let mut repos = server.connected_repos.lock().unwrap();
        repos.remove(&repo_id);
    }
    let via_storage = j(&server.handle_analytics_report(""));
    assert!(
        via_storage.get("error_code").is_none(),
        "storage fallback: {via_storage}"
    );

    // Record without a snapshot: honest 404. (Rebuild the record literal
    // directly — calling handlers while holding the registry lock would
    // deadlock.)
    {
        let mut repos = server.connected_repos.lock().unwrap();
        let rec = repos
            .entry(repo_id.clone())
            .or_insert_with(|| autopsy_storage::RepoRecord {
                repo_id: repo_id.clone(),
                root_path: canonical(&repo),
                display_name: "fixture".to_string(),
                active_branch: Some("main".to_string()),
                head_commit_oid: None,
                latest_snap_id: None,
                languages_json: "[]".to_string(),
                monorepo_json: "{}".to_string(),
                last_indexed_seq: 0,
            });
        rec.latest_snap_id = None;
    }
    let no_snap = j(&server.handle_analytics_report(""));
    assert_eq!(no_snap["error_code"], "ERR-ANALYTICS-404", "{no_snap}");
    assert!(
        no_snap["error"]
            .as_str()
            .is_some_and(|e| e.contains("no indexed snapshot")),
        "{no_snap}"
    );

    // Record whose root is a regular file: storage unavailable 404.
    {
        let mut repos = server.connected_repos.lock().unwrap();
        let rec = repos.get_mut(&repo_id).expect("record");
        rec.root_path = canonical(&repo.join("notes.txt"));
        rec.latest_snap_id = Some(snapshot_id.clone());
    }
    let bad_root = j(&server.handle_analytics_report(""));
    assert_eq!(bad_root["error_code"], "ERR-ANALYTICS-404", "{bad_root}");
}

#[test]
fn otlp_ingest_gate_ladder() {
    // SAFETY: this is the only test in this binary that reads or writes
    // SYNEVID_TELEMETRY_SALT; the variable is restored before returning.
    let repo = project_repo("otlp-variants");
    let (server, repo_id, snapshot_id) = connected_server(&repo);
    let prev_salt = std::env::var("SYNEVID_TELEMETRY_SALT").ok();

    unsafe {
        std::env::remove_var("SYNEVID_TELEMETRY_SALT");
    }

    // Invalid JSON.
    let bad = j(&server.handle_otlp_ingest("not json"));
    assert_eq!(bad["error_code"], "ERR-ANALYTICS-OTLP-400", "{bad}");

    // Missing snapshot_id.
    let no_snap = j(&server.handle_otlp_ingest("{}"));
    assert_eq!(no_snap["error_code"], "ERR-ANALYTICS-OTLP-400", "{no_snap}");

    // Snapshot mismatch -> 409.
    let mismatch = j(&server.handle_otlp_ingest(&json!({"snapshot_id": "bogus"}).to_string()));
    assert_eq!(
        mismatch["error_code"], "ERR-ANALYTICS-OTLP-409",
        "{mismatch}"
    );

    // Missing otlp_export.
    let no_export = j(&server.handle_otlp_ingest(&json!({"snapshot_id": snapshot_id}).to_string()));
    assert_eq!(
        no_export["error_code"], "ERR-ANALYTICS-OTLP-400",
        "{no_export}"
    );
    assert!(
        no_export["error"]
            .as_str()
            .is_some_and(|e| e.contains("otlp_export")),
        "{no_export}"
    );

    // Salt not configured.
    let valid_body = || {
        json!({
            "snapshot_id": snapshot_id,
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
        .to_string()
    };
    let no_salt = j(&server.handle_otlp_ingest(&valid_body()));
    assert_eq!(
        no_salt["error_code"], "ERR-ANALYTICS-OTLP-CONFIG",
        "{no_salt}"
    );

    // Salt present but wrong length.
    unsafe {
        std::env::set_var("SYNEVID_TELEMETRY_SALT", "abcd");
    }
    let short_salt = j(&server.handle_otlp_ingest(&valid_body()));
    assert_eq!(
        short_salt["error_code"], "ERR-ANALYTICS-OTLP-CONFIG",
        "{short_salt}"
    );

    // Salt right length, non-hex.
    unsafe {
        std::env::set_var("SYNEVID_TELEMETRY_SALT", "z".repeat(64));
    }
    let hex_salt = j(&server.handle_otlp_ingest(&valid_body()));
    assert_eq!(
        hex_salt["error_code"], "ERR-ANALYTICS-OTLP-CONFIG",
        "{hex_salt}"
    );

    // Storage-fallback repository resolution still reaches the salt gate:
    // drop the in-memory record, keep the durable one.
    unsafe {
        std::env::set_var("SYNEVID_TELEMETRY_SALT", "ab".repeat(32));
    }
    {
        let mut repos = server.connected_repos.lock().unwrap();
        repos.remove(&repo_id);
    }
    // An empty export converts to an empty (unknown-coverage) topology;
    // a malformed trace id is the genuine 422.
    let empty_export = j(&server.handle_otlp_ingest(
        &json!({
            "snapshot_id": snapshot_id,
            "otlp_export": {}
        })
        .to_string(),
    ));
    assert!(
        empty_export.get("error_code").is_none(),
        "empty export ingests: {empty_export}"
    );
    let malformed = j(&server.handle_otlp_ingest(
        &json!({
            "snapshot_id": snapshot_id,
            "otlp_export": {
                "resourceSpans": [{
                    "resource": {},
                    "scopeSpans": [{
                        "scope": {},
                        "spans": [{
                            "traceId": "not-hex-at-all",
                            "spanId": "0123456789abcdef",
                            "name": "helper",
                            "startTimeUnixNano": "1700000000000000000",
                            "endTimeUnixNano": "1700000001000000000"
                        }]
                    }]
                }]
            }
        })
        .to_string(),
    ));
    assert_eq!(
        malformed["error_code"], "ERR-ANALYTICS-OTLP-422",
        "{malformed}"
    );

    // Valid OTLP export converts and persists a topology window.
    let ok = j(&server.handle_otlp_ingest(&valid_body()));
    assert!(ok.get("error_code").is_none(), "valid ingest: {ok}");

    // No-repository server hits the 404 gate.
    let bare_data = scratch("otlp-bare-data");
    let bare = DashboardServer::new_managed_runtime(bare_data, "127.0.0.1".to_string(), 0);
    let no_repo = j(&bare.handle_otlp_ingest(&valid_body()));
    assert_eq!(no_repo["error_code"], "ERR-ANALYTICS-OTLP-404", "{no_repo}");

    unsafe {
        match &prev_salt {
            Some(v) => std::env::set_var("SYNEVID_TELEMETRY_SALT", v),
            None => std::env::remove_var("SYNEVID_TELEMETRY_SALT"),
        }
    }
}

#[test]
fn report_history_listing_and_tamper_arms() {
    // No repository: both list and get degrade to the same 404.
    let bare_data = scratch("history-bare-data");
    let bare = DashboardServer::new_managed_runtime(bare_data, "127.0.0.1".to_string(), 0);
    let list404 = j(&bare.handle_report_history(""));
    assert_eq!(list404["error_code"], "ERR-ANALYTICS-404", "{list404}");
    let get404 = j(&bare.handle_get_report_history("anything"));
    assert_eq!(get404["error_code"], "ERR-ANALYTICS-404", "{get404}");

    let repo = project_repo("history-variants");
    let (server, repo_id, snapshot_id) = connected_server(&repo);

    // Unknown id -> Report not found.
    let missing = j(&server.handle_get_report_history("no-such-report"));
    assert_eq!(missing["error_code"], "ERR-ANALYTICS-404", "{missing}");

    // Unknown snapshot filter -> 404 snapshot not registered.
    let bad_snap = j(&server.handle_report_history("?snapshot_id=bogus&limit=5"));
    assert_eq!(bad_snap["error_code"], "ERR-ANALYTICS-404", "{bad_snap}");

    // Generate a real report so history has one row.
    let _report = j(&server.handle_analytics_report(""));
    let history = j(&server.handle_report_history(&format!("?snapshot_id={snapshot_id}&limit=10")));
    assert_eq!(history["report_count"], 1, "{history}");
    let report_id = history["reports"][0]["report_id"]
        .as_str()
        .expect("report_id")
        .to_string();

    // Happy get round-trip.
    let got = j(&server.handle_get_report_history(&report_id));
    assert_eq!(got["report_id"], report_id, "{got}");

    // Tamper 1: persisted JSON garbage -> CORRUPT arm (no report returned).
    let registry = autopsy_cli::builtin_plugin_registry(&repo);
    let storage = synevid_ui::indexer::open_repository_storage_with_registry(&repo, &registry)
        .expect("repo storage");
    let mut tampered = ReportHistoryRecord {
        report_id: report_id.clone(),
        repository_id: repo_id.clone(),
        snapshot_id: snapshot_id.clone(),
        format: "json".to_string(),
        report_json: "not json at all".to_string(),
        evidence_digest: "blake3:deadbeef".to_string(),
        created_at: 1,
        schema_version: "synevid.analytics.v1".to_string(),
    };
    storage
        .save_report_history(&tampered)
        .expect("save tampered");
    let corrupt = j(&server.handle_get_report_history(&report_id));
    assert_eq!(
        corrupt["error_code"], "ERR-ANALYTICS-HISTORY-CORRUPT",
        "{corrupt}"
    );
    assert!(
        corrupt.get("report").is_none(),
        "no report leaked: {corrupt}"
    );

    // Tamper 2: valid JSON, mismatched identity -> IDENTITY arm.
    tampered.report_json =
        "{\"report_id\":\"someone-else\",\"result_digest\":\"blake3:00\"}".to_string();
    storage
        .save_report_history(&tampered)
        .expect("save tampered 2");
    let identity = j(&server.handle_get_report_history(&report_id));
    assert_eq!(
        identity["error_code"], "ERR-ANALYTICS-HISTORY-IDENTITY",
        "{identity}"
    );

    // Storage-fallback resolution for the list gate: drop the in-memory
    // record; listing must still resolve via the durable registry.
    {
        let mut repos = server.connected_repos.lock().unwrap();
        repos.remove(&repo_id);
    }
    let via_storage = j(&server.handle_report_history(""));
    assert!(
        via_storage.get("error_code").is_none(),
        "storage fallback list: {via_storage}"
    );
}
