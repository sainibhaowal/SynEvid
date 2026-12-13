//! Handler-variant coverage round 2 for `DashboardServer`: connect
//! idempotence/storage errors, repository export resolution arms,
//! runtime-observation ingest gate ladder (incl. a real telemetry
//! topology report), switch reindex/fallback arms, remove next-active
//! selection, and files/file-content filesystem arms.

use serde_json::{Value, json};
use std::fs;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use synevid_ui::server::DashboardServer;

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "synevid-ui-variants2-{}-{id}-{name}",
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

fn fresh_server(name: &str) -> DashboardServer {
    let data_root = scratch(name);
    DashboardServer::new_managed_runtime(data_root, "127.0.0.1".to_string(), 0)
}

fn connected_server(repo: &Path) -> (DashboardServer, String, String) {
    let server = fresh_server("variants2-data");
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
fn connect_variants_idempotent_and_storage_errors() {
    let repo = project_repo("connect-variants");
    let server = fresh_server("connect-data");

    // Missing directory.
    let missing = j(&server
        .handle_connect_repo(&json!({"root_path": "/definitely/missing-xyz-123"}).to_string()));
    assert_eq!(missing["error_code"], "ERR-REPO-001", "{missing}");

    // First connect indexes; second connect of the same directory is the
    // idempotent activation arm.
    let first = j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    let repo_id = first["repo_id"].as_str().expect("repo_id").to_string();
    let second =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    assert_eq!(second["status"], "connected", "{second}");
    assert_eq!(second["repo_id"], repo_id, "{second}");
    assert!(
        second.get("scan").is_none(),
        "activation does not rescan: {second}"
    );

    // Storage-open failure: .autopsy exists as a regular file.
    let blocked = scratch("connect-blocked");
    git(&blocked, &["init", "-b", "main"]);
    fs::write(blocked.join(".autopsy"), "i am a file").unwrap();
    let storage_err =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(&blocked)}).to_string()));
    assert_eq!(
        storage_err["error_code"], "ERR-STORAGE-101",
        "{storage_err}"
    );
}

#[test]
fn repository_export_resolution_variants() {
    // No active repository at all.
    let bare = fresh_server("export-bare-data");
    let none = j(&bare.handle_repository_export("/api/v1/repos/export"));
    assert_eq!(none["error"], "No active repository", "{none}");

    let repo = project_repo("export-variants");
    let (server, repo_id, snapshot_id) = connected_server(&repo);

    // Happy export + explicit snapshot query.
    let ok = j(&server.handle_repository_export("/api/v1/repos/export"));
    assert!(
        ok.get("digest").is_some(),
        "export envelope: {:.120}",
        ok.to_string()
    );
    let by_snap = j(&server
        .handle_repository_export(&format!("/api/v1/repos/export?snapshot_id={snapshot_id}")));
    assert!(by_snap.get("digest").is_some(), "{by_snap}");

    // Unknown snapshot id.
    let bogus = j(&server.handle_repository_export("/api/v1/repos/export?snapshot_id=bogus"));
    assert_eq!(bogus["error"], "Snapshot is unavailable", "{bogus}");

    // Storage-fallback record resolution.
    {
        let mut repos = server.connected_repos.lock().unwrap();
        repos.remove(&repo_id);
    }
    let via_storage = j(&server.handle_repository_export("/api/v1/repos/export"));
    assert!(
        via_storage.get("digest").is_some(),
        "storage fallback export: {:.120}",
        via_storage.to_string()
    );

    // Active id with no record anywhere.
    *server.active_repo_id.lock().unwrap() = "ghost-repo".to_string();
    let ghost = j(&server.handle_repository_export("/api/v1/repos/export"));
    assert_eq!(
        ghost["error"], "Active repository record is unavailable",
        "{ghost}"
    );

    // Record without any snapshot.
    let (server2, repo_id2, _snap2) = connected_server(&repo);
    {
        let mut repos = server2.connected_repos.lock().unwrap();
        repos.get_mut(&repo_id2).expect("record").latest_snap_id = None;
    }
    let no_snap = j(&server2.handle_repository_export("/api/v1/repos/export"));
    assert_eq!(
        no_snap["error"], "Active repository has no indexed snapshot",
        "{no_snap}"
    );
}

fn real_topology_report() -> Value {
    let export = json!({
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
    });
    let request =
        autopsy_telemetry::parse_otlp_traces("<test>", &export.to_string()).expect("parse otlp");
    let traces = autopsy_telemetry::sanitize_traces(
        &request,
        &autopsy_telemetry::IngestOptions::with_salt([7u8; 32]),
    )
    .expect("sanitize");
    let surface = autopsy_telemetry::DeclaredSurface {
        routes: Vec::new(),
        symbols: Vec::new(),
    };
    let report = autopsy_telemetry::correlate_topology(
        &[traces],
        &surface,
        &autopsy_telemetry::TopologyOptions::new(NonZeroU32::new(3).unwrap()),
    );
    serde_json::to_value(&report).expect("report value")
}

#[test]
fn runtime_observation_ingest_gate_ladder() {
    // No repository.
    let bare = fresh_server("ingest-bare-data");
    let no_repo = j(&bare.handle_runtime_observation_ingest("{}"));
    assert_eq!(
        no_repo["error_code"], "ERR-ANALYTICS-RUNTIME-404",
        "{no_repo}"
    );

    let repo = project_repo("ingest-variants");
    let (server, repo_id, snapshot_id) = connected_server(&repo);

    let bad_json = j(&server.handle_runtime_observation_ingest("not json"));
    assert_eq!(
        bad_json["error_code"], "ERR-ANALYTICS-RUNTIME-400",
        "{bad_json}"
    );

    let no_snap = j(&server.handle_runtime_observation_ingest("{}"));
    assert_eq!(
        no_snap["error_code"], "ERR-ANALYTICS-RUNTIME-400",
        "{no_snap}"
    );

    let mismatch = j(&server.handle_runtime_observation_ingest(
        &json!({"snapshot_id": "bogus", "report": {}}).to_string(),
    ));
    assert_eq!(
        mismatch["error_code"], "ERR-ANALYTICS-RUNTIME-409",
        "{mismatch}"
    );

    let no_report =
        j(&server
            .handle_runtime_observation_ingest(&json!({"snapshot_id": snapshot_id}).to_string()));
    assert_eq!(
        no_report["error_code"], "ERR-ANALYTICS-RUNTIME-400",
        "{no_report}"
    );

    // Report present but observation coverage fields absent.
    let no_coverage = j(&server.handle_runtime_observation_ingest(
        &json!({
            "snapshot_id": snapshot_id,
            "report": {}
        })
        .to_string(),
    ));
    assert_eq!(
        no_coverage["error_code"], "ERR-ANALYTICS-RUNTIME-422",
        "{no_coverage}"
    );
    assert!(
        no_coverage["error"]
            .as_str()
            .is_some_and(|e| e.contains("observation-window")),
        "{no_coverage}"
    );

    // Observation fields valid but topology shape wrong (no digest/arrays).
    let shapeless = j(&server.handle_runtime_observation_ingest(
        &json!({
            "snapshot_id": snapshot_id,
            "report": {
                "observation": {
                    "required_windows": 3,
                    "windows_observed": 1,
                    "complete_observation": false
                }
            }
        })
        .to_string(),
    ));
    assert_eq!(
        shapeless["error_code"], "ERR-ANALYTICS-RUNTIME-422",
        "{shapeless}"
    );

    // Digest + arrays present, schema still invalid (missing typed fields).
    let schema_bad = j(&server.handle_runtime_observation_ingest(
        &json!({
            "snapshot_id": snapshot_id,
            "report": {
                "digest": "blake3:00",
                "dead_code": [],
                "insufficient_evidence": [],
                "observation": {
                    "required_windows": 3,
                    "windows_observed": 1,
                    "complete_observation": false
                }
            }
        })
        .to_string(),
    ));
    assert_eq!(
        schema_bad["error_code"], "ERR-ANALYTICS-RUNTIME-422",
        "{schema_bad}"
    );

    // Real topology report with a tampered digest.
    let mut report = real_topology_report();
    report["digest"] =
        json!("blake3:0000000000000000000000000000000000000000000000000000000000000000");
    let tampered = j(&server.handle_runtime_observation_ingest(
        &json!({
            "snapshot_id": snapshot_id,
            "report": report,
        })
        .to_string(),
    ));
    assert_eq!(
        tampered["error_code"], "ERR-ANALYTICS-RUNTIME-DIGEST",
        "{tampered}"
    );

    // Storage-fallback repository resolution reaches the same gates.
    {
        let mut repos = server.connected_repos.lock().unwrap();
        repos.remove(&repo_id);
    }
    let via_storage = j(&server.handle_runtime_observation_ingest(
        &json!({"snapshot_id": "bogus", "report": {}}).to_string(),
    ));
    assert_eq!(
        via_storage["error_code"], "ERR-ANALYTICS-RUNTIME-409",
        "{via_storage}"
    );

    // Valid report persists as a runtime observation window.
    let good = real_topology_report();
    let stored = j(&server.handle_runtime_observation_ingest(
        &json!({
            "snapshot_id": snapshot_id,
            "report": good,
        })
        .to_string(),
    ));
    assert_eq!(stored["status"], "STORED", "{stored}");
    assert!(stored["window_id"].is_string(), "{stored}");
}

#[test]
fn switch_repo_fallback_reindex_and_errors() {
    let repo_a = project_repo("switch-a");
    let repo_b = project_repo("switch-b");
    let server = fresh_server("switch-data");
    let a = j(&server.handle_connect_repo(
        &json!({"root_path": canonical(&repo_a), "display_name": "alpha"}).to_string(),
    ));
    let b = j(&server.handle_connect_repo(
        &json!({"root_path": canonical(&repo_b), "display_name": "beta"}).to_string(),
    ));
    let id_a = a["repo_id"].as_str().unwrap().to_string();
    let id_b = b["repo_id"].as_str().unwrap().to_string();

    // Unknown repo id.
    let unknown = j(&server.handle_switch_repo(&json!({"repo_id": "nope"}).to_string()));
    assert_eq!(unknown["error_code"], "ERR-REPO-404", "{unknown}");

    // Switch back to A (already-indexed state transition).
    let to_a = j(&server.handle_switch_repo(&json!({"repo_id": id_a}).to_string()));
    assert_eq!(to_a["status"], "switched", "{to_a}");

    // Storage fallback: drop B from memory, switch by durable record.
    {
        let mut repos = server.connected_repos.lock().unwrap();
        repos.remove(&id_b);
    }
    let via_storage = j(&server.handle_switch_repo(&json!({"repo_id": id_b}).to_string()));
    assert_eq!(via_storage["status"], "switched", "{via_storage}");

    // Record with no snapshot identity reindexes on switch.
    {
        let mut repos = server.connected_repos.lock().unwrap();
        repos.get_mut(&id_a).expect("record A").latest_snap_id = None;
    }
    let reindexed = j(&server.handle_switch_repo(&json!({"repo_id": id_a}).to_string()));
    assert_eq!(reindexed["status"], "switched", "{reindexed}");

    // No-snapshot record rooted at a dir whose .autopsy is a file:
    // normalization passes (it is a directory) but storage open fails.
    let blocked = scratch("switch-blocked");
    fs::write(blocked.join(".autopsy"), "i am a file").unwrap();
    {
        let mut repos = server.connected_repos.lock().unwrap();
        let rec = repos.get_mut(&id_b).expect("record B");
        rec.root_path = canonical(&blocked);
        rec.latest_snap_id = None;
    }
    let storage_err = j(&server.handle_switch_repo(&json!({"repo_id": id_b}).to_string()));
    assert_eq!(
        storage_err["error_code"], "ERR-STORAGE-101",
        "{storage_err}"
    );
}

#[test]
fn remove_repo_unknown_and_next_active_selection() {
    let repo_a = project_repo("remove-a");
    let repo_b = project_repo("remove-b");
    let server = fresh_server("remove-data");
    let a = j(&server.handle_connect_repo(
        &json!({"root_path": canonical(&repo_a), "display_name": "alpha"}).to_string(),
    ));
    let b = j(&server.handle_connect_repo(
        &json!({"root_path": canonical(&repo_b), "display_name": "beta"}).to_string(),
    ));
    let id_a = a["repo_id"].as_str().unwrap().to_string();
    let id_b = b["repo_id"].as_str().unwrap().to_string();

    // Unknown id.
    let unknown = j(&server.handle_remove_repo(&json!({"repo_id": "nope"}).to_string()));
    assert_eq!(unknown["error_code"], "ERR-REPO-404", "{unknown}");

    // Remove the active repo (B, connected last): next-active selection by
    // display-name order picks A.
    let removed_b = j(&server.handle_remove_repo(&json!({"repo_id": id_b}).to_string()));
    assert_eq!(removed_b["status"], "removed", "{removed_b}");
    let status = j(&server.handle_status());
    assert_eq!(
        status["active_repo_id"], id_a,
        "next active after removal: {status}"
    );

    // Remove the last repo: active id empties honestly.
    let removed_a = j(&server.handle_remove_repo(&json!({"repo_id": id_a}).to_string()));
    assert_eq!(removed_a["status"], "removed", "{removed_a}");
    let status = j(&server.handle_status());
    assert_eq!(
        status["active_repo_id"], "",
        "no active repo remains: {status}"
    );
}

#[test]
fn files_and_file_content_filesystem_arms() {
    // No record: empty unknown listing, not an error.
    let bare = fresh_server("files-bare-data");
    let empty = j(&bare.handle_files());
    assert_eq!(empty["total_files"], 0, "{empty}");
    assert_eq!(empty["coverage_state"], "unknown");

    let repo = project_repo("files-variants");
    let (server, repo_id, snapshot_id) = connected_server(&repo);
    let big_text = "x".repeat(1_100_000);
    write(&repo, "src/big.txt", &big_text);
    fs::write(repo.join("src/binary.dat"), [0xff_u8, 0xfe, 0x00, 0x01]).unwrap();

    // Storage-unavailable listing (record root is a file).
    {
        let mut repos = server.connected_repos.lock().unwrap();
        repos.get_mut(&repo_id).expect("record").root_path = canonical(&repo.join("package.json"));
    }
    let storage_down = j(&server.handle_files());
    assert_eq!(
        storage_down["index_state"], "storage_unavailable",
        "{storage_down}"
    );

    // Unindexed listing (record root has no snapshots at all).
    let empty_dir = scratch("files-unindexed-root");
    {
        let mut repos = server.connected_repos.lock().unwrap();
        let rec = repos.get_mut(&repo_id).expect("record");
        rec.root_path = canonical(&empty_dir);
        rec.latest_snap_id = None;
    }
    let unindexed = j(&server.handle_files());
    assert_eq!(unindexed["index_state"], "unindexed", "{unindexed}");

    // Restore for content arms.
    {
        let mut repos = server.connected_repos.lock().unwrap();
        let rec = repos.get_mut(&repo_id).expect("record");
        rec.root_path = canonical(&repo);
        rec.latest_snap_id = Some(snapshot_id);
    }

    // Unknown repo_id parameter.
    let unknown_repo =
        j(&server.handle_file_content("/api/v1/files/content?path=src/main.ts&repo_id=bogus"));
    assert_eq!(unknown_repo["error_code"], "ERR-REPO-404", "{unknown_repo}");

    // Directory instead of a file.
    let dir_path = j(&server.handle_file_content("/api/v1/files/content?path=src"));
    assert_eq!(dir_path["error_code"], "ERR-FS-403", "{dir_path}");

    // Missing file.
    let missing = j(&server.handle_file_content("/api/v1/files/content?path=src/nope.ts"));
    assert_eq!(missing["error_code"], "ERR-FS-404", "{missing}");

    // Oversize file (1 MiB editor cap).
    let big = j(&server.handle_file_content("/api/v1/files/content?path=src/big.txt"));
    assert_eq!(big["error_code"], "ERR-FS-413", "{big}");
    assert_eq!(big["coverage_state"], "partial");

    // Non-UTF-8 file.
    let binary = j(&server.handle_file_content("/api/v1/files/content?path=src/binary.dat"));
    assert_eq!(binary["error_code"], "ERR-FS-415", "{binary}");

    // Unsafe path still rejected first.
    let unsafe_path = j(&server.handle_file_content("/api/v1/files/content?path=.git/config"));
    assert_eq!(unsafe_path["error_code"], "ERR-FS-400", "{unsafe_path}");

    // Record root canonicalization failure.
    {
        let mut repos = server.connected_repos.lock().unwrap();
        repos.get_mut(&repo_id).expect("record").root_path =
            "/definitely/missing-xyz-123".to_string();
    }
    let bad_root = j(&server.handle_file_content("/api/v1/files/content?path=src/main.ts"));
    assert_eq!(bad_root["error_code"], "ERR-REPO-404", "{bad_root}");
    assert!(
        bad_root["error"]
            .as_str()
            .is_some_and(|e| e.contains("root is unavailable")),
        "{bad_root}"
    );
}
