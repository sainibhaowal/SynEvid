//! Coverage-gap tests for `session.rs`, `workspace.rs`, `init.rs`, and
//! `suggestions.rs` handlers (llvm-cov all-targets zero lines, 2026-12-13).

use autopsy_cli::run_cli;
use autopsy_cli::suggestions;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_SCRATCH: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT_SCRATCH.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-cli-session-gaps-{}-{id}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch directory");
    dir
}

fn write(root: &Path, relative: &str, content: &str) {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("parent directory");
    }
    fs::write(&path, content).expect("fixture file");
}

fn run(repo: &Path, tail: &[&str]) -> i32 {
    let mut args: Vec<String> = vec![
        "autopsy".to_string(),
        "--offline".to_string(),
        "--repo-root".to_string(),
        repo.to_string_lossy().replace('\\', "/"),
    ];
    args.extend(tail.iter().map(|s| s.to_string()));
    run_cli(&args)
}

fn store_json(repo: &Path) -> serde_json::Value {
    let path = repo.join(".autopsy/sessions.json");
    serde_json::from_str(&fs::read_to_string(path).expect("sessions.json exists"))
        .expect("sessions.json parses")
}

fn only_session_id(repo: &Path) -> String {
    let store = store_json(repo);
    let sessions = store["sessions"].as_object().expect("sessions map");
    assert_eq!(sessions.len(), 1, "store: {store}");
    sessions.keys().next().unwrap().clone()
}

// ---------------------------------------------------------------------------
// session lifecycle + handlers
// ---------------------------------------------------------------------------

#[test]
fn session_lifecycle_show_list_report_close() {
    let repo = scratch("lifecycle");
    assert_eq!(run(&repo, &["session", "start"]), 0, "start");
    let id = only_session_id(&repo);
    assert_eq!(store_json(&repo)["sessions"][&id]["status"], "open");

    assert_eq!(
        run(
            &repo,
            &[
                "session",
                "record",
                "--session-id",
                &id,
                "--exit-code",
                "0",
                "--note",
                "first",
                "--",
                "verify"
            ]
        ),
        0,
        "record evidence step"
    );
    assert_eq!(
        run(
            &repo,
            &[
                "session",
                "record",
                "--session-id",
                &id,
                "--exit-code",
                "0",
                "--",
                "find",
                "x"
            ]
        ),
        0,
        "record non-evidence step"
    );

    assert_eq!(
        run(&repo, &["session", "show", "--session-id", &id]),
        0,
        "show text"
    );
    assert_eq!(
        run(
            &repo,
            &["--format", "json", "session", "show", "--session-id", &id]
        ),
        0,
        "show json"
    );
    assert_eq!(run(&repo, &["session", "list"]), 0, "list text");
    assert_eq!(
        run(&repo, &["--format", "json", "session", "list"]),
        0,
        "list json"
    );
    assert_eq!(
        run(&repo, &["session", "report", "--session-id", &id]),
        0,
        "report by id"
    );
    assert_eq!(
        run(&repo, &["session", "report"]),
        0,
        "report defaults to latest"
    );

    // Close with a passing last evidence step -> exit 0, verdict pass.
    assert_eq!(
        run(&repo, &["session", "close", "--session-id", &id]),
        0,
        "close pass"
    );
    let store = store_json(&repo);
    assert_eq!(store["sessions"][&id]["status"], "closed");
    assert_eq!(store["sessions"][&id]["receipt"]["verdict"], "pass");
    assert!(
        repo.join(".autopsy/runs/latest.md").exists(),
        "forensic markdown persisted"
    );
    assert!(
        repo.join(".autopsy/runs/latest.json").exists(),
        "forensic json persisted"
    );
}

#[test]
fn session_error_paths_are_exit_3_not_panics() {
    let repo = scratch("session-errors");
    let missing = "deadbeefdeadbeefdeadbeefdeadbeef";

    assert_eq!(
        run(
            &repo,
            &[
                "session",
                "record",
                "--session-id",
                missing,
                "--exit-code",
                "0",
                "--",
                "verify"
            ]
        ),
        3,
        "record into missing session"
    );
    assert_eq!(
        run(&repo, &["session", "show", "--session-id", missing]),
        3,
        "show missing"
    );
    assert_eq!(
        run(&repo, &["session", "close", "--session-id", missing]),
        3,
        "close missing"
    );
    assert_eq!(
        run(&repo, &["session", "report", "--session-id", missing]),
        3,
        "report missing"
    );
    assert_eq!(
        run(&repo, &["session", "report"]),
        3,
        "report with no sessions recorded"
    );

    assert_eq!(run(&repo, &["session", "start"]), 0);
    let id = only_session_id(&repo);
    assert_eq!(
        run(&repo, &["session", "close", "--session-id", &id]),
        3,
        "close with no evidence step -> unknown -> 3"
    );
    assert_eq!(
        run(&repo, &["session", "close", "--session-id", &id]),
        3,
        "double close rejected"
    );
    assert_eq!(
        run(
            &repo,
            &[
                "session",
                "record",
                "--session-id",
                &id,
                "--exit-code",
                "0",
                "--",
                "verify"
            ]
        ),
        3,
        "record into closed session rejected"
    );
}

#[test]
fn session_close_verdicts_follow_last_evidence_step() {
    // Failing evidence step -> close returns that exit code, verdict fail.
    let repo = scratch("session-fail");
    assert_eq!(run(&repo, &["session", "start"]), 0);
    let id = only_session_id(&repo);
    assert_eq!(
        run(
            &repo,
            &[
                "session",
                "record",
                "--session-id",
                &id,
                "--exit-code",
                "2",
                "--",
                "verify",
                "--strict"
            ]
        ),
        0,
        "record failing step"
    );
    assert_eq!(
        run(&repo, &["session", "close", "--session-id", &id]),
        2,
        "close propagates evidence failure"
    );
    assert_eq!(
        store_json(&repo)["sessions"][&id]["receipt"]["verdict"],
        "fail"
    );
}

#[test]
fn session_corrupt_store_is_storage_error() {
    let repo = scratch("session-corrupt");
    write(&repo, ".autopsy/sessions.json", "not json{{");
    assert_eq!(
        run(&repo, &["session", "list"]),
        3,
        "corrupt store must error, not panic"
    );
}

// ---------------------------------------------------------------------------
// workspace register/list/remove
// ---------------------------------------------------------------------------

fn workspace_file(repo: &Path) -> serde_json::Value {
    serde_json::from_str(
        &fs::read_to_string(repo.join(".autopsy/workspace.json")).expect("workspace.json exists"),
    )
    .expect("workspace.json parses")
}

#[test]
fn workspace_register_list_remove_roundtrip() {
    let ws = scratch("ws-root");
    let repo_a = scratch("ws-repo-a");
    write(&repo_a, "src/lib.rs", "pub fn f() {}\n");
    let repo_b = scratch("ws-repo-b");

    assert_eq!(
        run(&ws, &["workspace", "list"]),
        0,
        "empty list creates store"
    );
    assert_eq!(
        run(&ws, &["workspace", "register", &repo_a.to_string_lossy()]),
        0,
        "register a"
    );
    let id_a = repo_a.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(
        run(
            &ws,
            &[
                "workspace",
                "register",
                &repo_b.to_string_lossy(),
                "--id",
                "custom-b"
            ]
        ),
        0,
        "register b with id"
    );
    assert!(
        workspace_file(&ws)["entries"]
            .as_object()
            .unwrap()
            .contains_key(&id_a)
    );
    assert!(
        workspace_file(&ws)["entries"]
            .as_object()
            .unwrap()
            .contains_key("custom-b")
    );

    assert_eq!(
        run(&ws, &["workspace", "register", &repo_a.to_string_lossy()]),
        3,
        "duplicate id rejected"
    );
    assert_eq!(
        run(
            &ws,
            &[
                "workspace",
                "register",
                &ws.join("missing").to_string_lossy()
            ]
        ),
        0,
        "missing path registers as inaccessible"
    );
    assert_eq!(
        workspace_file(&ws)["entries"]["missing"]["accessible"],
        false
    );

    assert_eq!(run(&ws, &["workspace", "list"]), 0, "list re-detects");
    assert_eq!(
        run(&ws, &["--format", "json", "workspace", "list"]),
        0,
        "list json"
    );

    // Remove by path (normalised) and by id; missing target errors.
    let repo_a_norm = repo_a.to_string_lossy().replace('\\', "/");
    assert_eq!(
        run(&ws, &["workspace", "remove", "--id", &repo_a_norm]),
        0,
        "remove by path"
    );
    assert_eq!(
        run(&ws, &["workspace", "remove", "--id", "custom-b"]),
        0,
        "remove by id"
    );
    assert_eq!(
        run(&ws, &["workspace", "remove", "--id", "custom-b"]),
        3,
        "remove missing errors"
    );
}

#[test]
fn workspace_list_detects_analyzed_repo() {
    let ws = scratch("ws-analyzed-root");
    let repo = scratch("ws-analyzed-repo");
    write(&repo, "src/lib.rs", "pub fn f() {}\n");
    write(
        &repo,
        "Cargo.toml",
        "[package]\nname=\"x\"\nversion=\"0.1.0\"\nedition=\"2021\"\n",
    );

    assert_eq!(
        run(&ws, &["workspace", "register", &repo.to_string_lossy()]),
        0
    );
    let id = repo.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(
        workspace_file(&ws)["entries"][&id]["analyzed"],
        false,
        "not analyzed yet"
    );

    assert_eq!(
        run(&repo, &["baseline", "--persist"]),
        0,
        "persist a snapshot"
    );
    assert_eq!(
        run(&ws, &["workspace", "list"]),
        0,
        "list re-detects analyzed"
    );
    assert_eq!(
        workspace_file(&ws)["entries"][&id]["analyzed"],
        true,
        "list must persist re-detected analyzed=true"
    );
}

#[test]
fn workspace_corrupt_store_is_storage_error() {
    let ws = scratch("ws-corrupt");
    write(&ws, ".autopsy/workspace.json", "not json{{");
    assert_eq!(
        run(&ws, &["workspace", "list"]),
        3,
        "corrupt workspace store must error"
    );
}

// ---------------------------------------------------------------------------
// init
// ---------------------------------------------------------------------------

#[test]
fn init_creates_preserves_and_forces() {
    let repo = scratch("init");
    write(&repo, "src/main.rs", "fn main() {}\n");

    assert_eq!(run(&repo, &["init"]), 0, "first init");
    assert!(repo.join("autopsy.toml").is_file());
    assert!(repo.join(".autopsy/invariants.yml").is_file());
    assert!(repo.join(".autopsy/baseline.json").is_file());
    assert!(repo.join(".autopsy/runs").is_dir());

    // Preserve: user edits survive a non-force re-init.
    let toml = repo.join("autopsy.toml");
    let original = fs::read_to_string(&toml).unwrap();
    fs::write(&toml, format!("{original}\n# MARKER\n")).unwrap();
    assert_eq!(run(&repo, &["init"]), 0, "re-init preserves");
    assert!(
        fs::read_to_string(&toml).unwrap().contains("# MARKER"),
        "marker preserved"
    );

    assert_eq!(run(&repo, &["init", "--force"]), 0, "force overwrites");
    assert!(
        !fs::read_to_string(&toml).unwrap().contains("# MARKER"),
        "marker overwritten"
    );

    assert_eq!(
        run(&repo, &["--format", "json", "init", "--force"]),
        0,
        "json init"
    );

    let missing = repo.join("does-not-exist");
    assert_eq!(
        run(&missing, &["init"]),
        3,
        "init on missing root is config error"
    );
}

// ---------------------------------------------------------------------------
// suggestions receipts
// ---------------------------------------------------------------------------

#[test]
fn suggestion_receipt_records_command_name_for_every_subcommand() {
    use clap::Parser;
    let root = scratch("suggestions");
    let root_s = root.to_string_lossy().replace('\\', "/");
    let salt = "a".repeat(64);
    let cases: Vec<(Vec<String>, &str)> = vec![
        (vec![], "attach"),
        (vec!["status".into()], "status"),
        (vec!["analytics-report".into()], "analytics-report"),
        (vec!["active-repo".into()], "active-repo"),
        (vec!["events".into()], "events"),
        (vec!["disconnect".into()], "disconnect"),
        (vec!["baseline".into()], "baseline"),
        (
            vec!["impact".into(), "--symbol".into(), "x".into()],
            "impact",
        ),
        (vec!["diff".into()], "diff"),
        (vec!["verify".into()], "verify"),
        (vec!["explain".into(), "x".into()], "explain"),
        (vec!["symbols".into()], "symbols"),
        (vec!["edges".into(), "--source".into(), "x".into()], "edges"),
        (vec!["find".into(), "x".into()], "find"),
        (vec!["map".into()], "map"),
        (vec!["session".into(), "start".into()], "session"),
        (vec!["workspace".into(), "list".into()], "workspace"),
        (vec!["temporal".into()], "temporal"),
        (vec!["lineage".into()], "lineage"),
        (vec!["test-select".into()], "test-select"),
        (
            vec!["contract-dist".into(), "a.json".into(), "b.json".into()],
            "contract-dist",
        ),
        (
            vec![
                "telemetry".into(),
                "traces.json".into(),
                "--salt".into(),
                salt.clone(),
            ],
            "telemetry",
        ),
        (vec!["cochange".into()], "cochange"),
        (vec!["catalog".into()], "catalog"),
        (
            vec!["blast-radius".into(), "component:default/x".into()],
            "blast-radius",
        ),
        (vec!["doctor".into()], "doctor"),
        (vec!["tools".into()], "tools"),
        (vec!["ui".into()], "ui"),
        (vec!["tui".into()], "tui"),
        (vec!["watch".into()], "watch"),
        (vec!["version".into()], "version"),
        (vec!["init".into()], "init"),
        (vec!["git".into(), "status".into()], "git"),
    ];
    for (tail, expected) in cases {
        let mut argv: Vec<String> = vec![
            "autopsy".to_string(),
            "--repo-root".to_string(),
            root_s.clone(),
            "--suggestion".to_string(),
            "test fix".to_string(),
        ];
        if tail.is_empty() {
            argv.push("attach".to_string());
            argv.push(".".to_string());
        } else {
            argv.extend(tail.iter().cloned());
        }
        let cli = autopsy_cli::Cli::try_parse_from(&argv)
            .unwrap_or_else(|e| panic!("parse {argv:?} for {expected}: {e}"));
        let id = suggestions::record_suggestion(&cli, &argv, 0)
            .unwrap_or_else(|e| panic!("record {expected}: {e}"))
            .expect("receipt id");
        let store: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(root.join(".autopsy/suggestions.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            store["suggestions"][&id]["command"], expected,
            "command name for {tail:?}"
        );
        assert_eq!(store["suggestions"][&id]["text"], "test fix");
    }
}

#[test]
fn suggestion_suppression_and_helpers() {
    use clap::Parser;
    let root = scratch("suggestions-off");
    let root_s = root.to_string_lossy().replace('\\', "/");

    // No --suggestion flag: nothing recorded.
    let cli =
        autopsy_cli::Cli::try_parse_from(["autopsy", "--repo-root", &root_s, "version"]).unwrap();
    assert_eq!(
        suggestions::record_suggestion(&cli, &["autopsy".into(), "version".into()], 0).unwrap(),
        None
    );

    // Blank suggestion text is treated as absent.
    let cli = autopsy_cli::Cli::try_parse_from([
        "autopsy",
        "--repo-root",
        &root_s,
        "--suggestion",
        "   ",
        "version",
    ])
    .unwrap();
    assert_eq!(
        suggestions::record_suggestion(&cli, &["autopsy".into()], 0).unwrap(),
        None
    );

    // --disable-suggestion suppresses even with text present.
    let cli = autopsy_cli::Cli::try_parse_from([
        "autopsy",
        "--repo-root",
        &root_s,
        "--suggestion",
        "fix",
        "--disable-suggestion",
        "version",
    ])
    .unwrap();
    assert_eq!(
        suggestions::record_suggestion(&cli, &["autopsy".into()], 0).unwrap(),
        None
    );
    assert_eq!(
        suggestions::failure_hint(&cli),
        None,
        "hint suppressed when disabled"
    );

    // Enabled: hint present, echo format exact, argv helper drops argv0.
    let cli =
        autopsy_cli::Cli::try_parse_from(["autopsy", "--repo-root", &root_s, "version"]).unwrap();
    assert!(
        suggestions::failure_hint(&cli)
            .unwrap()
            .contains("--suggestion")
    );
    assert_eq!(
        suggestions::receipt_echo("abc123"),
        "suggestion_recorded: abc123"
    );
    assert_eq!(
        suggestions::invoked_argv(&["autopsy".into(), "--offline".into(), "status".into()]),
        vec!["--offline".to_string(), "status".to_string()]
    );
    assert!(suggestions::invoked_argv(&[]).is_empty());
}

#[test]
fn init_detects_languages_and_layers() {
    let repo = scratch("init-detect");
    for (path, content) in [
        ("src/api/main.py", "x=1\n"),
        ("src/services/app.go", "package main\n"),
        ("src/Main.java", "class Main {}\n"),
        ("src/App.kt", "fun main() {}\n"),
        ("src/Program.cs", "class Program {}\n"),
        ("web/app.js", "console.log(1)\n"),
        ("src/lib.rs", "pub fn f() {}\n"),
        ("src/page.ts", "export const x = 1;\n"),
    ] {
        write(&repo, path, content);
    }

    assert_eq!(run(&repo, &["init"]), 0, "init detects");
    let toml = fs::read_to_string(repo.join("autopsy.toml")).unwrap();
    for needle in [
        "**/*.py",
        "**/*.go",
        "**/*.java",
        "**/*.kt",
        "**/*.cs",
        "**/*.js",
        "**/*.rs",
        "**/*.ts",
    ] {
        assert!(
            toml.contains(needle),
            "autopsy.toml must contain {needle}:\n{toml}"
        );
    }
    let invariants = fs::read_to_string(repo.join(".autopsy/invariants.yml")).unwrap();
    assert!(
        invariants.contains("CLEAN_ARCHITECTURE_LAYERS"),
        "two detected layers must emit the layers invariant:\n{invariants}"
    );
    assert!(
        invariants.contains("presentation") && invariants.contains("application"),
        "{invariants}"
    );
}

#[test]
fn init_without_layers_omits_layers_invariant() {
    let repo = scratch("init-nolayers");
    write(&repo, "src/main.rs", "fn main() {}\n");
    assert_eq!(run(&repo, &["init"]), 0);
    let invariants = fs::read_to_string(repo.join(".autopsy/invariants.yml")).unwrap();
    assert!(
        !invariants.contains("CLEAN_ARCHITECTURE_LAYERS"),
        "{invariants}"
    );
    let toml = fs::read_to_string(repo.join("autopsy.toml")).unwrap();
    assert!(toml.contains("**/*.rs"), "rust detected:\n{toml}");
    assert!(!toml.contains("**/*.py"), "no python files: {toml}");
}

#[test]
fn suggestions_corrupt_and_unwritable_stores_error() {
    use clap::Parser;
    let root = scratch("suggestions-corrupt");
    let root_s = root.to_string_lossy().replace('\\', "/");
    write(&root, ".autopsy/suggestions.json", "not json{{");
    let cli = autopsy_cli::Cli::try_parse_from([
        "autopsy",
        "--repo-root",
        &root_s,
        "--suggestion",
        "fix",
        "version",
    ])
    .unwrap();
    let err = suggestions::record_suggestion(&cli, &["autopsy".into()], 0)
        .expect_err("corrupt store must error");
    assert!(err.to_string().contains("unreadable"), "{err}");

    // .autopsy as a regular file: save must fail creating the parent dir.
    let root2 = scratch("suggestions-unwritable");
    fs::write(root2.join(".autopsy"), "i am a file").unwrap();
    let root2_s = root2.to_string_lossy().replace('\\', "/");
    let cli = autopsy_cli::Cli::try_parse_from([
        "autopsy",
        "--repo-root",
        &root2_s,
        "--suggestion",
        "fix",
        "version",
    ])
    .unwrap();
    assert!(
        suggestions::record_suggestion(&cli, &["autopsy".into()], 0).is_err(),
        "save into a file-blocked .autopsy must error"
    );
}

#[test]
fn workspace_register_with_corrupt_storage_db_is_not_analyzed() {
    let ws = scratch("ws-corrupt-db-root");
    let repo = scratch("ws-corrupt-db-repo");
    write(&repo, ".autopsy/storage.db", "garbage-not-sqlite");
    write(&repo, "src/lib.rs", "pub fn f() {}\n");
    assert_eq!(
        run(&ws, &["workspace", "register", &repo.to_string_lossy()]),
        0
    );
    let id = repo.file_name().unwrap().to_string_lossy().into_owned();
    let entries = workspace_file(&ws);
    assert_eq!(
        entries["entries"][&id]["analyzed"], false,
        "corrupt db is not analyzed evidence"
    );
    assert_eq!(entries["entries"][&id]["accessible"], true);
}

#[test]
fn workspace_autopsy_as_file_fails_to_save() {
    let ws = scratch("ws-file-autopsy");
    fs::write(ws.join(".autopsy"), "i am a file").unwrap();
    let repo = scratch("ws-file-target");
    assert_eq!(
        run(&ws, &["workspace", "register", &repo.to_string_lossy()]),
        3,
        "save_workspace must fail when .autopsy cannot be created"
    );
}

#[test]
fn workspace_remove_json_format_branch() {
    let ws = scratch("ws-remove-json");
    let repo = scratch("ws-remove-json-repo");
    assert_eq!(
        run(&ws, &["workspace", "register", &repo.to_string_lossy()]),
        0
    );
    let id = repo.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(
        run(
            &ws,
            &["--format", "json", "workspace", "remove", "--id", &id]
        ),
        0,
        "json remove branch"
    );
}

#[test]
fn session_started_snapshot_and_blank_snapshot_id_and_show_receipt() {
    let repo = scratch("session-snap");
    write(&repo, "src/lib.rs", "pub fn f() {}\n");
    write(
        &repo,
        "Cargo.toml",
        "[package]\nname=\"x\"\nversion=\"0.1.0\"\nedition=\"2021\"\n",
    );
    assert_eq!(
        run(&repo, &["baseline", "--persist"]),
        0,
        "persist baseline first"
    );

    assert_eq!(run(&repo, &["session", "start"]), 0);
    let id = only_session_id(&repo);
    let started = store_json(&repo)["sessions"][&id]["started_snapshot"].clone();
    assert!(
        !started.is_null() && started.as_str().unwrap_or("").len() >= 8,
        "started_snapshot recorded: {started}"
    );

    // Blank snapshot id trims to None (stored step has no snapshot).
    assert_eq!(
        run(
            &repo,
            &[
                "session",
                "record",
                "--session-id",
                &id,
                "--exit-code",
                "0",
                "--snapshot-id",
                "   ",
                "--",
                "verify"
            ]
        ),
        0
    );
    let step = &store_json(&repo)["sessions"][&id]["steps"][0];
    assert!(
        step["snapshot_id"].is_null(),
        "blank snapshot id must store null: {step}"
    );

    assert_eq!(run(&repo, &["session", "close", "--session-id", &id]), 0);
    // Show after close exercises the receipt printing branch.
    assert_eq!(
        run(&repo, &["session", "show", "--session-id", &id]),
        0,
        "show closed with receipt"
    );
}

#[test]
fn session_negative_exit_and_empty_invoked_and_snapshot_step() {
    let repo = scratch("session-negative");
    assert_eq!(run(&repo, &["session", "start"]), 0);
    let id = only_session_id(&repo);

    // Negative evidence exit code: verdict arms for <0 in close receipt
    // and trajectory sync; empty invoked argv defaults the event type.
    assert_eq!(
        run(
            &repo,
            &["session", "record", "--session-id", &id, "--exit-code=-1"]
        ),
        0,
        "record with negative exit and no invoked command"
    );
    let store = store_json(&repo);
    assert_eq!(store["sessions"][&id]["steps"][0]["exit_code"], -1);
    assert_eq!(
        run(&repo, &["session", "close", "--session-id", &id]),
        3,
        "negative evidence verdict is unknown -> close fails"
    );
    assert_eq!(
        store_json(&repo)["sessions"][&id]["receipt"]["verdict"],
        "unknown"
    );

    // Snapshot-pinned step is hashed into the forensic report on close.
    let repo2 = scratch("session-snap-step");
    assert_eq!(run(&repo2, &["session", "start"]), 0);
    let id2 = only_session_id(&repo2);
    assert_eq!(
        run(
            &repo2,
            &[
                "session",
                "record",
                "--session-id",
                &id2,
                "--exit-code",
                "0",
                "--snapshot-id",
                "snap-1",
                "--",
                "verify",
            ]
        ),
        0
    );
    assert_eq!(run(&repo2, &["session", "close", "--session-id", &id2]), 0);
    assert_eq!(
        store_json(&repo2)["sessions"][&id2]["steps"][0]["snapshot_id"],
        "snap-1"
    );
}

#[test]
fn session_storage_poisoned_sync_paths_are_ignored() {
    let repo = scratch("session-poisoned");
    // storage.db as a directory: get_storage fails inside the sync helpers,
    // which must degrade silently (session lifecycle itself still works).
    fs::create_dir_all(repo.join(".autopsy/storage.db")).unwrap();
    assert_eq!(
        run(&repo, &["session", "start"]),
        0,
        "start survives poisoned storage"
    );
    let id = only_session_id(&repo);
    assert_eq!(
        run(
            &repo,
            &[
                "session",
                "record",
                "--session-id",
                &id,
                "--exit-code",
                "0",
                "--",
                "verify"
            ]
        ),
        0,
        "record survives poisoned storage"
    );
    assert_eq!(run(&repo, &["session", "close", "--session-id", &id]), 0);
}

#[test]
fn session_start_autopsy_as_file_and_preseeded_fail_report() {
    // .autopsy as a regular file: save_store cannot create the parent dir.
    let repo = scratch("session-file-autopsy");
    fs::write(repo.join(".autopsy"), "i am a file").unwrap();
    assert_eq!(
        run(&repo, &["session", "start"]),
        3,
        "save into a file-blocked .autopsy fails"
    );

    // Pre-seeded fail receipt with no failing steps: report guidance falls
    // back to the receipt's evidence step.
    let repo2 = scratch("session-preseeded");
    write(
        &repo2,
        ".autopsy/sessions.json",
        "{\"format_version\":\"0.0.1\",\"sessions\":{\"seeded1\":{\"session_id\":\"seeded1\",\"status\":\"open\",\"started_snapshot\":null,\"steps\":[],\"receipt\":{\"verdict\":\"fail\",\"evidence_exit_code\":2,\"evidence_step\":\"verify\",\"steps\":0,\"session_id\":\"seeded1\"}}}}",
    );
    assert_eq!(
        run(&repo2, &["session", "report", "--session-id", "seeded1"]),
        0,
        "report over a pre-seeded fail receipt"
    );
}

#[test]
fn workspace_duplicate_entry_ids_in_corrupt_store_error() {
    let ws = scratch("ws-dup-ids");
    write(
        &ws,
        ".autopsy/workspace.json",
        "{\"format_version\":\"0.0.1\",\"entries\":{\"k1\":{\"id\":\"dup\",\"path\":\"plainname\",\"accessible\":true,\"analyzed\":false},\"k2\":{\"id\":\"dup\",\"path\":\"x/y\",\"accessible\":true,\"analyzed\":false}}}",
    );
    let repo = scratch("ws-dup-register-target");
    assert_eq!(
        run(&ws, &["workspace", "register", &repo.to_string_lossy()]),
        3,
        "registry duplicate id surfaces as a storage error on register"
    );
    assert_eq!(
        run(&ws, &["workspace", "list"]),
        3,
        "registry duplicate id surfaces as a storage error on list"
    );
}

#[test]
fn workspace_list_inaccessible_only_and_init_defaults() {
    // Only inaccessible entries registered: list still succeeds.
    let ws = scratch("ws-inaccessible");
    assert_eq!(
        run(
            &ws,
            &[
                "workspace",
                "register",
                &ws.join("missing-repo").to_string_lossy()
            ]
        ),
        0
    );
    assert_eq!(
        run(&ws, &["workspace", "list"]),
        0,
        "list with only inaccessible repos"
    );

    // No recognized source files: init defaults the language set to typescript.
    let repo = scratch("init-default-lang");
    write(&repo, "notes.txt", "plain\n");
    assert_eq!(run(&repo, &["init"]), 0);
    let toml = fs::read_to_string(repo.join("autopsy.toml")).unwrap();
    assert!(
        toml.contains("**/*.ts"),
        "default typescript include: {toml}"
    );
}

#[test]
fn init_skips_symlinks_and_bounds_entry_scan() {
    let repo = scratch("init-symlink");
    write(&repo, "src/lib.rs", "pub fn f() {}\n");
    #[cfg(unix)]
    std::os::unix::fs::symlink(repo.join("src/lib.rs"), repo.join("src/link.py")).unwrap();
    #[cfg(windows)]
    let _ = std::os::windows::fs::symlink_file(repo.join("src/lib.rs"), repo.join("src/link.py"));
    assert_eq!(run(&repo, &["init"]), 0);
    let toml = fs::read_to_string(repo.join("autopsy.toml")).unwrap();
    assert!(toml.contains("**/*.rs"), "real rust detected: {toml}");
    assert!(
        !toml.contains("**/*.py"),
        "symlinked python must not be detected: {toml}"
    );

    // Entry bound: thousands of files still init successfully (scan stops
    // at the bound instead of walking forever).
    let big = scratch("init-many-files");
    for i in 0..5100 {
        fs::write(big.join(format!("f{i}.txt")), "x").unwrap();
    }
    assert_eq!(
        run(&big, &["init"]),
        0,
        "init over a >5000-entry tree completes"
    );
    assert!(big.join("autopsy.toml").is_file());
}
