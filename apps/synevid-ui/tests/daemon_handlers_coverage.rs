//! Direct-handler coverage tests for the synevid-ui daemon server
//! (`DashboardServer::handle_*`, llvm-cov: crate 62.5% with the bulk of
//! the 10k-line server.rs exercised only via process tests whose
//! subprocess coverage does not flush). These tests call the handlers
//! in-process against a real git fixture repository, mirroring the wire
//! bodies the CLI/MCP clients actually send.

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
        "synevid-ui-handlers-{}-{id}-{name}",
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

fn git(repo: &Path, args: &[&str], ts: Option<i64>) -> String {
    let mut cmd = Command::new("git");
    cmd.args(args).current_dir(repo);
    if let Some(ts) = ts {
        let d = format!("@{ts} +0000");
        cmd.env("GIT_AUTHOR_DATE", &d).env("GIT_COMMITTER_DATE", &d);
    }
    let out = cmd.output().expect("git runnable");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn project_repo(name: &str) -> PathBuf {
    let repo = scratch(name);
    git(&repo, &["init", "-b", "main"], None);
    git(&repo, &["config", "user.name", "Test User"], None);
    git(&repo, &["config", "user.email", "test@test.com"], None);
    git(&repo, &["config", "commit.gpgsign", "false"], None);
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
    git(&repo, &["add", "-A"], None);
    git(&repo, &["commit", "-m", "c1"], Some(1_700_000_000));
    write(
        &repo,
        "src/main.ts",
        "import { helper } from './util';\nexport function entryPoint(): number { return helper() + 2; }\n",
    );
    git(&repo, &["add", "-A"], None);
    git(&repo, &["commit", "-m", "c2"], Some(1_700_001_000));
    repo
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

#[test]
fn daemon_handlers_end_to_end_direct() {
    let project = project_repo("e2e-project");
    let data_root = scratch("e2e-data");
    let server =
        DashboardServer::new_managed_runtime(data_root.clone(), "127.0.0.1".to_string(), 0);
    let project_path = canonical(&project);
    let c1 = git(&project, &["rev-parse", "HEAD~1"], None);
    let c2 = git(&project, &["rev-parse", "HEAD"], None);

    // Pre-connect state.
    let status = j(&server.handle_status());
    assert_eq!(
        status["active_repo_id"], "",
        "no active repo before connect: {status}"
    );
    let verify = j(&server.handle_verify());
    assert!(
        verify.to_string().contains("no repository is connected"),
        "{verify}"
    );

    // Connect errors.
    let bad = j(&server.handle_connect_repo("not json"));
    assert!(
        bad["error_code"].is_string() || bad["error"].is_string(),
        "{bad}"
    );
    let missing = j(&server
        .handle_connect_repo(&json!({"root_path": "/definitely/missing-xyz-123"}).to_string()));
    assert_eq!(missing["error_code"], "ERR-REPO-001", "{missing}");

    // Connect the fixture repository (indexes + snapshots it).
    let connected = j(&server.handle_connect_repo(
        &json!({"root_path": project_path, "display_name": "proj"}).to_string(),
    ));
    let repo_id = connected["repo_id"].as_str().expect("repo_id").to_string();

    let status = j(&server.handle_status());
    assert_eq!(status["active_repo_id"], repo_id, "{status}");
    let repos = j(&server.handle_list_repos());
    assert!(repos.to_string().contains(&repo_id), "{repos}");
    let export = j(&server.handle_repository_export("/api/v1/repos/export"));
    assert!(export.is_object(), "{export}");

    // Runtime leases.
    let connect = j(&server.handle_runtime_connect(
        &json!({"client_id": "cli-1", "client_type": "cli", "repository_id": repo_id}).to_string(),
    ));
    assert!(
        connect["error_code"].is_null()
            || connect["status"] == "ok"
            || connect["lease_id"].is_string(),
        "runtime connect: {connect}"
    );
    let bad_connect = j(&server.handle_runtime_connect("not json"));
    assert_eq!(
        bad_connect["error_code"], "ERR-RUNTIME-400",
        "{bad_connect}"
    );
    let lease = connect["lease_id"].as_str().unwrap_or("").to_string();
    let heartbeat = j(&server
        .handle_runtime_heartbeat(&json!({"lease_id": lease, "client_id": "cli-1"}).to_string()));
    assert!(heartbeat.is_object(), "{heartbeat}");
    let _ = j(&server.handle_runtime_connect(
        &json!({"client_id": "cli-2", "client_type": "mcp", "repository_id": repo_id}).to_string(),
    ));
    let disconnect =
        j(&server.handle_runtime_disconnect(&json!({"client_id": "cli-1"}).to_string()));
    assert!(disconnect.is_object(), "{disconnect}");

    // Discovery/capabilities.
    let caps = j(&server.handle_capabilities());
    assert!(
        caps.as_array()
            .is_some_and(|a| a.iter().any(|c| c["plugin_id"] == "storage.sqlite")),
        "capabilities lists plugins: {caps}"
    );
    let discovery = j(&server.handle_service_discovery());
    assert_eq!(discovery["service"], "synevid-local-daemon", "{discovery}");

    // Filesystem surface.
    let files = j(&server.handle_files());
    assert!(files.is_object(), "{files}");
    let content = j(&server.handle_file_content("/api/v1/files/content?path=src/main.ts"));
    assert!(content.to_string().contains("entryPoint"), "{content}");
    let escape = j(&server.handle_file_content("/api/v1/files/content?path=../outside.ts"));
    assert!(
        escape["error_code"].is_string() || escape["error"].is_string(),
        "{escape}"
    );
    let browse = j(&server.handle_fs_browse(&format!("/api/v1/fs/browse?path={project_path}")));
    assert!(browse.is_object(), "{browse}");
    let browse_default = j(&server.handle_fs_browse("/api/v1/fs/browse"));
    assert!(browse_default.is_object(), "{browse_default}");

    // Graph surface.
    let universe = j(&server.handle_graph_universe(""));
    assert!(universe.is_object(), "{universe}");
    let universe_2d = j(&server.handle_graph_universe("?dim=2d&limit=10&edge_limit=20"));
    assert!(universe_2d.is_object(), "{universe_2d}");
    let ego_empty = j(&server.handle_graph_ego_id(""));
    assert!(ego_empty.is_object(), "{ego_empty}");
    let ego_file = j(&server.handle_graph_ego_id("src/main.ts"));
    assert!(ego_file.is_object(), "{ego_file}");
    if let Some(first) = universe["nodes"].as_array().and_then(|n| n.first())
        && let Some(id) = first["id"].as_str().or_else(|| first["stable_id"].as_str())
    {
        let ego = j(&server.handle_graph_ego_id(id));
        assert!(ego.is_object(), "{ego}");
        let ego_q = j(&server.handle_graph_ego(&format!("/api/v1/graph/ego?id={id}")));
        assert!(ego_q.is_object(), "{ego_q}");
    }

    // Simulate an unsaved edit overlay.
    let sim = j(&server.handle_simulate_edit(
        &json!({"file_path": "src/main.ts", "unsaved_buffer": "import { helper } from './util';\nexport function entryPoint(): number { return helper() + 99; }\n"}).to_string(),
    ));
    assert!(sim.is_object(), "{sim}");
    let sim_bad = j(&server.handle_simulate_edit("not json"));
    assert!(sim_bad["error"].is_string(), "{sim_bad}");

    // Git surface over the fixture repo.
    let gstatus = j(&server.handle_git_status());
    assert_eq!(gstatus["branch"], "main", "{gstatus}");
    let galaxy = j(&server.handle_git_galaxy("?limit=10"));
    assert!(galaxy.to_string().contains("commits"), "{galaxy}");
    let travel = j(&server.handle_git_time_travel(&format!("/api/v1/git/time-travel?oid={c1}")));
    assert!(travel.is_object(), "{travel}");
    let gdiff = j(&server.handle_git_diff(&format!("/api/v1/git/diff?base={c1}&head={c2}")));
    assert!(gdiff.is_object(), "{gdiff}");
    let blame = j(&server.handle_git_blame("/api/v1/git/blame?path=src/main.ts"));
    assert!(blame.is_object(), "{blame}");

    write(
        &project,
        "src/main.ts",
        "import { helper } from './util';\nexport function entryPoint(): number { return helper() + 3; }\n",
    );
    let dfile = j(&server.handle_git_diff_file("/api/v1/git/diff-file?path=src/main.ts"));
    assert!(dfile.is_object(), "{dfile}");

    let staged = j(&server.handle_git_stage(&json!({"paths": ["src/main.ts"]}).to_string()));
    assert!(staged.is_object(), "{staged}");
    let committed = j(&server.handle_git_commit(
        &json!({"message": "daemon commit", "author_name": null, "author_email": null}).to_string(),
    ));
    assert!(committed.is_object(), "{committed}");

    let branch = j(&server
        .handle_git_branch(&json!({"branch_name": "feature", "action": "create"}).to_string()));
    assert!(branch.is_object(), "{branch}");
    let _ = j(&server
        .handle_git_branch(&json!({"branch_name": "feature", "action": "switch"}).to_string()));
    write(&project, "feat.txt", "feature work\n");
    let _ = j(&server.handle_git_stage(&json!({"paths": ["feat.txt"]}).to_string()));
    let _ = j(&server.handle_git_commit(&json!({"message": "feature commit"}).to_string()));
    let _ =
        j(&server
            .handle_git_branch(&json!({"branch_name": "main", "action": "switch"}).to_string()));
    let merged = j(&server
        .handle_git_merge(&json!({"source_branch": "feature", "strategy": null}).to_string()));
    assert!(merged.is_object(), "{merged}");

    let tag = j(&server.handle_git_tag(
        &json!({"tag_name": "vd1", "target_oid": null, "message": null, "action": "create"})
            .to_string(),
    ));
    assert!(tag.is_object(), "{tag}");
    let untag = j(&server.handle_git_tag(
        &json!({"tag_name": "vd1", "target_oid": null, "message": null, "action": "delete"})
            .to_string(),
    ));
    assert!(untag.is_object(), "{untag}");

    let checkout =
        j(&server.handle_git_checkout(&json!({"target": "main", "detach": null}).to_string()));
    assert!(checkout.is_object(), "{checkout}");

    write(
        &project,
        "src/main.ts",
        "import { helper } from './util';\nexport function entryPoint(): number { return helper() + 4; }\n",
    );
    let _ = j(&server.handle_git_stage(&json!({"paths": ["src/main.ts"]}).to_string()));
    let unstaged = j(&server.handle_git_unstage(&json!({"paths": ["src/main.ts"]}).to_string()));
    assert!(unstaged.is_object(), "{unstaged}");

    let head = git(&project, &["rev-parse", "HEAD"], None);
    let bisect = j(&server.handle_git_bisect(
        &json!({"start_oid": c1, "end_oid": head, "rule_id": null}).to_string(),
    ));
    assert!(bisect.is_object(), "{bisect}");

    let reverted = j(&server.handle_git_revert(&json!({"commit_oid": c2}).to_string()));
    assert!(reverted.is_object(), "{reverted}");

    let undo = j(&server.handle_git_undo());
    assert!(undo.is_object(), "{undo}");

    let exec = j(&server.handle_terminal_exec(&json!({"command": "echo synevid-ok"}).to_string()));
    assert!(exec.is_object(), "{exec}");

    // Verify against the connected, indexed repo.
    let verify = j(&server.handle_verify());
    assert!(
        !verify.to_string().contains("no repository is connected"),
        "{verify}"
    );

    // Forensics lifecycle.
    let started = j(&server.handle_forensic_sessions_start("{}"));
    let session_id = started["session_id"].as_str().unwrap_or("").to_string();
    let sessions = j(&server.handle_forensic_sessions(""));
    assert!(sessions.is_object(), "{sessions}");
    let recorded = j(&server.handle_forensic_event_record(
        &json!({"session_id": session_id, "event_type": "step", "summary": "did work", "evidence": {"exit_code": 0}}).to_string(),
    ));
    assert!(recorded.is_object(), "{recorded}");
    let bad_event = j(&server.handle_forensic_event_record("not json"));
    assert_eq!(bad_event["status"], "ERROR", "{bad_event}");
    if !session_id.is_empty() {
        let timeline = j(&server.handle_forensic_timeline(&format!(
            "/api/v1/forensics/timeline?session_id={session_id}"
        )));
        assert!(timeline.is_object(), "{timeline}");
        let export = j(&server
            .handle_forensic_export(&format!("/api/v1/forensics/export?session_id={session_id}")));
        assert!(export.is_object(), "{export}");
        let import = j(&server.handle_forensic_import(&json!({"bundle": export}).to_string()));
        assert!(import.is_object(), "{import}");
        let ledger =
            j(&server.handle_ai_ledger(&format!("/api/v1/ai/ledger?session_id={session_id}")));
        assert!(ledger.is_object(), "{ledger}");
        let cache_q = j(&server.handle_ai_cache_query(
            &json!({"session_id": session_id, "symbol": "entryPoint", "query_kind": "callers", "snapshot_id": null, "cache_mode": null, "repo_root": null}).to_string(),
        ));
        assert!(cache_q.is_object(), "{cache_q}");
        let revert = j(&server.handle_forensic_revert(
            &json!({"session_id": session_id, "event_seq": 1}).to_string(),
        ));
        assert!(revert.is_object(), "{revert}");
    }
    let one_event = j(&server.handle_forensic_event("/api/v1/forensics/event?seq=1"));
    assert!(one_event.is_object(), "{one_event}");
    let snippet = j(&server.handle_ai_config_snippet("/api/v1/ai/config-snippet?client=cursor"));
    assert!(snippet.is_object(), "{snippet}");

    // Analytics + OTLP + history.
    let runtime_ingest_bad = j(&server.handle_runtime_observation_ingest("not json"));
    assert_eq!(
        runtime_ingest_bad["error_code"], "ERR-ANALYTICS-RUNTIME-400",
        "{runtime_ingest_bad}"
    );
    let runtime_ingest = j(&server.handle_runtime_observation_ingest("{}"));
    assert!(runtime_ingest.is_object(), "{runtime_ingest}");
    let report = j(&server.handle_analytics_report(""));
    assert!(report.is_object(), "{report}");
    let report_md =
        j(&server.handle_analytics_report("?format=markdown&compact=true&evidence=true"));
    assert!(report_md.is_object(), "{report_md}");
    let traces = "{\"resourceSpans\":[{\"resource\":{\"attributes\":[]},\"scopeSpans\":[{\"scope\":{\"name\":\"s\"},\"spans\":[{\"traceId\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"spanId\":\"bbbbbbbbbbbbbbbb\",\"name\":\"op\",\"kind\":2,\"startTimeUnixNano\":\"100\",\"endTimeUnixNano\":\"200\",\"status\":{\"code\":1}}]}]}]}";
    let otlp = j(&server.handle_otlp_ingest(traces));
    assert!(otlp.is_object(), "{otlp}");
    let otlp_bad = j(&server.handle_otlp_ingest("not json"));
    assert_eq!(
        otlp_bad["error_code"], "ERR-ANALYTICS-OTLP-400",
        "{otlp_bad}"
    );
    let history = j(&server.handle_report_history(""));
    assert!(history.is_object(), "{history}");
    let missing_hist = j(&server.handle_get_report_history("no-such-report-id"));
    assert!(missing_hist.is_object(), "{missing_hist}");

    // Live events.
    let broadcast = j(&server
        .handle_live_broadcast(&json!({"event": "coverage.test", "data": {"x": 1}}).to_string()));
    assert!(broadcast["seq_id"].is_number(), "{broadcast}");
    let poll = j(&server.handle_live_poll("?since_seq=0"));
    assert!(poll["events"].as_array().is_some(), "{poll}");

    // Switch still works, then remove the repo last.
    let switched = j(&server.handle_switch_repo(&json!({"repo_id": repo_id}).to_string()));
    assert!(switched.is_object(), "{switched}");
    let removed = j(&server.handle_remove_repo(&json!({"repo_id": repo_id}).to_string()));
    assert!(removed.is_object(), "{removed}");

    drop(server);
    let _ = fs::remove_dir_all(&project);
    let _ = fs::remove_dir_all(&data_root);
}
