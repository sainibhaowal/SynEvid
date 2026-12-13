//! Coverage-gap tests round 2 for `lib.rs` handler branches
//! (llvm-cov all-targets zero ranges, 2026-12-13): run_cli help/parse,
//! storage-open plugin error, baseline incremental variants + warnings,
//! diff before/after resolution, impact seeds/edge-kinds, verify
//! debt/evaluator/strict branches, browse JSON + SARIF guard, map
//! projection scoping, edges directions, explain success, doctor
//! degraded paths, extension persist rows.

use autopsy_cli::{
    build_snapshot_and_graph, find_symbols, load_or_default_config, map_projection,
    open_storage_engine_with_registry, run_cli,
};
use autopsy_domain::{CoverageState, Finding, FindingStatus, Severity, SourceLocation};
use autopsy_plugin_api::StorageEngineConfig;
use autopsy_storage::{StorageEngine, StorageOptions};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_SCRATCH: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT_SCRATCH.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-cli-handlers2-{}-{id}-{name}",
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

fn plain_repo(name: &str) -> PathBuf {
    let root = scratch(name);
    write(
        &root,
        "src/lib.rs",
        "pub fn calculate(a: i32, b: i32) -> i32 { a + b }\npub fn caller() -> i32 { calculate(1, 2) }\n",
    );
    write(
        &root,
        "Cargo.toml",
        "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(
        &root,
        "package.json",
        "{\"name\":\"demo\",\"version\":\"1.0.0\"}",
    );
    root
}

fn latest_snapshot_id(repo: &Path) -> String {
    let db = repo.join(".autopsy/storage.db");
    let storage = StorageEngine::open(
        &db,
        StorageOptions {
            use_wal: false,
            cache_dir: Some(repo.join(".autopsy/cache")),
        },
    )
    .expect("storage opens");
    storage
        .get_latest_snapshot()
        .expect("latest snapshot query")
        .expect("a persisted snapshot exists")
        .snapshot_id
        .to_string()
}

fn git(repo: &Path, args: &[&str], ts: Option<i64>) {
    let mut cmd = Command::new("git");
    cmd.args(args).current_dir(repo);
    if let Some(ts) = ts {
        let date = format!("@{ts} +0000");
        cmd.env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_DATE", &date);
    }
    let out = cmd.output().expect("git runnable");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn git_repo(name: &str) -> PathBuf {
    let repo = scratch(name);
    git(&repo, &["init", "-b", "main"], None);
    git(&repo, &["config", "user.name", "Test User"], None);
    git(&repo, &["config", "user.email", "test@test.com"], None);
    git(&repo, &["config", "commit.gpgsign", "false"], None);
    write(&repo, "a.txt", "a1\n");
    write(&repo, "b.txt", "b1\n");
    git(&repo, &["add", "-A"], None);
    git(&repo, &["commit", "-m", "c1"], Some(1_700_000_000));
    for i in 2..=4 {
        write(&repo, "a.txt", &format!("a{i}\n"));
        write(&repo, "b.txt", &format!("b{i}\n"));
        git(&repo, &["add", "-A"], None);
        git(
            &repo,
            &["commit", "-m", &format!("c{i}")],
            Some(1_700_000_000 + i * 1000),
        );
    }
    repo
}

#[test]
fn run_cli_help_parse_error_and_storage_plugin_open_error() {
    assert_eq!(
        run_cli(&["autopsy".to_string(), "--help".to_string()]),
        0,
        "--help prints to stdout and passes"
    );
    assert_eq!(
        run_cli(&["autopsy".to_string(), "--bogus-flag".to_string()]),
        3,
        "unknown flag is an argument-parse analysis error"
    );

    // Storage plugin open failure surfaces as CliError::Storage (lib.rs:120-135):
    // the db parent path is a regular file, so SQLite cannot create the db.
    let root = scratch("storage-open-error");
    let blocker = root.join("blocker");
    fs::write(&blocker, "i am a file").unwrap();
    let registry = autopsy_cli::builtin_plugin_registry(&root);
    let err = open_storage_engine_with_registry(
        &registry,
        &StorageEngineConfig {
            database_path: blocker.join("storage.db"),
            cache_dir: None,
            use_wal: false,
            recover_corruption: false,
        },
    )
    .err()
    .expect("open through a file-blocked parent must fail");
    assert!(err.to_string().contains("Storage error"), "{err}");
    let err = open_storage_engine_with_registry(
        &registry,
        &StorageEngineConfig {
            database_path: blocker.join("storage.db"),
            cache_dir: None,
            use_wal: false,
            recover_corruption: true,
        },
    )
    .err()
    .expect("recover-open through a file-blocked parent must also fail");
    assert!(err.to_string().contains("Storage error"), "{err}");
}

#[test]
fn baseline_incremental_variants_and_warnings() {
    let repo = plain_repo("baseline-inc");
    // No stored baseline at all: full analysis fallback.
    assert_eq!(
        run(&repo, &["baseline", "--incremental"]),
        0,
        "incremental with no stored baseline"
    );
    assert_eq!(
        run(&repo, &["baseline", "--persist"]),
        0,
        "persist baseline"
    );
    let snap = latest_snapshot_id(&repo);

    // Explicit baseline id, unchanged tree: incremental reuse.
    assert_eq!(
        run(
            &repo,
            &["baseline", "--incremental", "--baseline-id", &snap]
        ),
        0,
        "incremental against explicit baseline id"
    );
    // Unknown baseline id: treated as no stored baseline (full analysis).
    assert_eq!(
        run(
            &repo,
            &[
                "baseline",
                "--incremental",
                "--baseline-id",
                "deadbeefdeadbeefdeadbeefdeadbeef"
            ]
        ),
        0,
        "incremental against unknown baseline id falls back"
    );
    // Resolution-context change (package.json content): cache cannot be
    // reused soundly, so the handler falls back to full analysis.
    write(
        &repo,
        "package.json",
        "{\"name\":\"demo\",\"version\":\"2.0.0\"}",
    );
    assert_eq!(
        run(
            &repo,
            &["baseline", "--incremental", "--baseline-id", &snap]
        ),
        0,
        "incremental with changed resolution context falls back to full"
    );

    // Empty repository baseline: warning on stderr, still exit 0.
    let empty = scratch("baseline-empty");
    assert_eq!(
        run(&empty, &["baseline"]),
        0,
        "empty baseline warns but passes"
    );

    // Oversize exclusion warning: tiny cap from autopsy.toml.
    let repo2 = plain_repo("baseline-oversize");
    assert_eq!(run(&repo2, &["init"]), 0, "init");
    let toml_path = repo2.join("autopsy.toml");
    let toml = fs::read_to_string(&toml_path).unwrap();
    let toml = toml.replace(
        "max_traversal_nodes = 1000",
        "max_traversal_nodes = 1000\nmax_file_bytes = 10",
    );
    fs::write(&toml_path, toml).unwrap();
    write(
        &repo2,
        "src/big.rs",
        "pub fn big_function_with_a_long_body() {}\n",
    );
    assert_eq!(
        run(&repo2, &["baseline"]),
        0,
        "baseline with oversize exclusion"
    );
    let db = repo2.join(".autopsy/storage.db");
    let storage = StorageEngine::open(
        &db,
        StorageOptions {
            use_wal: false,
            cache_dir: Some(repo2.join(".autopsy/cache")),
        },
    )
    .expect("storage opens");
    let snap = storage
        .get_latest_snapshot()
        .unwrap()
        .expect("snapshot stored");
    assert!(
        snap.skipped_oversize_files
            .iter()
            .any(|p| p == "src/big.rs"),
        "oversize file recorded: {:?}",
        snap.skipped_oversize_files
    );
}

#[test]
fn diff_before_after_resolution_variants() {
    let repo = plain_repo("diff-variants");
    assert_eq!(run(&repo, &["baseline", "--persist"]), 0);
    let snap = latest_snapshot_id(&repo);
    write(
        &repo,
        "src/lib.rs",
        "pub fn calculate(a: i32, b: i32) -> i32 { a + b + 1 }\npub fn caller() -> i32 { calculate(1, 2) }\n",
    );
    assert_eq!(
        run(
            &repo,
            &["diff", "--before", "deadbeefdeadbeefdeadbeefdeadbeef"]
        ),
        3,
        "unknown --before snapshot is a storage error"
    );
    assert_eq!(
        run(
            &repo,
            &["diff", "--before", &snap, "--after", "some-revision-label"]
        ),
        0,
        "unknown --after falls back to worktree with the label"
    );

    // No stored snapshot anywhere: before falls back to the after snapshot.
    let fresh = plain_repo("diff-fresh");
    assert_eq!(
        run(&fresh, &["diff"]),
        0,
        "diff with no stored baseline compares worktree to itself"
    );
}

#[test]
fn impact_seeds_edge_kinds_and_snapshot_errors() {
    let repo = plain_repo("impact-variants2");
    assert_eq!(run(&repo, &["baseline", "--persist"]), 0);

    assert_eq!(
        run(
            &repo,
            &[
                "impact",
                "--symbol",
                "calculate",
                "--snapshot-id",
                "deadbeefdeadbeefdeadbeefdeadbeef"
            ]
        ),
        3,
        "unknown snapshot id is a storage error"
    );
    assert_eq!(
        run(&repo, &["impact", "--symbol", "pkg::ghost"]),
        3,
        "unresolved qualified seed fails in the engine"
    );
    assert_eq!(
        run(
            &repo,
            &["impact", "--symbol", "calculate", "--direction", "forward"]
        ),
        0,
        "explicit forward direction"
    );
    for kind in [
        "contains",
        "imports",
        "references",
        "calls",
        "implements",
        "inherits",
        "reads-schema",
        "writes-schema",
        "test-covers",
        "reads_schema",
        "test_covers",
    ] {
        assert_eq!(
            run(
                &repo,
                &["impact", "--symbol", "calculate", "--edge-kinds", kind]
            ),
            0,
            "edge kind {kind}"
        );
    }
    assert_eq!(
        run(
            &repo,
            &[
                "impact",
                "--symbol",
                "calculate",
                "--edge-kinds",
                "bogus-kind"
            ]
        ),
        3,
        "unknown edge kind is a config error"
    );
    assert_ne!(
        run(
            &repo,
            &["impact", "--symbol", "calculate", "--edge-kinds", ""]
        ),
        0,
        "empty edge-kinds names no kinds and must fail"
    );
}

const FORBIDDEN_YML: &str = "version: \"0.0.1\"\ninvariants:\n  - id: \"no-any-dep\"\n    kind: \"forbidden_dependency\"\n    description: \"no edges at all\"\n    severity: \"error\"\n    scope:\n      source: \"*\"\n      target: \"*\"\n";

#[test]
fn verify_failure_debt_evaluator_and_strict_branches() {
    let repo = plain_repo("verify-fail");
    write(&repo, ".autopsy/invariants.yml", FORBIDDEN_YML);
    assert_eq!(
        run(&repo, &["verify"]),
        2,
        "forbidden edge anywhere must fail policy"
    );

    // Accepted debt flips the fail to a pass with a marker.
    write(
        &repo,
        ".autopsy/baseline.json",
        "{\"version\":\"0.0.1\",\"accepted_debt\":[{\"fingerprint\":\"*\",\"rule_id\":\"no-any-dep\"}]}",
    );
    assert_eq!(
        run(&repo, &["verify"]),
        0,
        "accepted baseline debt waives the finding"
    );

    // Corrupt debt file: ignored (empty debt), clean fixture passes.
    let clean = plain_repo("verify-debt-corrupt");
    write(&clean, ".autopsy/baseline.json", "not json{{");
    assert_eq!(
        run(&clean, &["verify"]),
        0,
        "corrupt baseline.json degrades to no debt"
    );

    // Unreadable debt file (a directory): also no debt, still passes.
    let clean2 = plain_repo("verify-debt-dir");
    fs::create_dir_all(clean2.join(".autopsy/baseline.json")).unwrap();
    assert_eq!(
        run(&clean2, &["verify"]),
        0,
        "unreadable baseline.json degrades to no debt"
    );

    // Unknown invariant kind: evaluator error -> exit 3.
    let bogus = plain_repo("verify-bogus-kind");
    write(
        &bogus,
        ".autopsy/invariants.yml",
        "version: \"0.0.1\"\ninvariants:\n  - id: \"x\"\n    kind: \"bogus_kind\"\n    description: \"x\"\n    severity: \"error\"\n",
    );
    assert_eq!(
        run(&bogus, &["verify"]),
        3,
        "unknown invariant kind is an invariant error"
    );

    // Explicit invariants file that does not exist.
    assert_eq!(
        run(&clean, &["verify", "--invariants-file", "no-such.yml"]),
        3,
        "missing explicit invariants file is a config error"
    );
    // Unknown baseline id.
    assert_eq!(
        run(
            &clean,
            &[
                "verify",
                "--baseline-id",
                "deadbeefdeadbeefdeadbeefdeadbeef"
            ]
        ),
        3,
        "unknown baseline id is a storage error"
    );

    // Strict mode over Unknown coverage (eval): unsupported, not pass.
    let dyn_repo = scratch("verify-strict-unknown");
    write(
        &dyn_repo,
        "src/dyn.ts",
        "export function f(x: string): unknown {\n  return eval(x);\n}\n",
    );
    assert_eq!(
        run(&dyn_repo, &["verify", "--strict"]),
        4,
        "strict + Unknown coverage -> unsupported"
    );
    assert_eq!(
        run(&dyn_repo, &["verify"]),
        0,
        "non-strict Unknown coverage alone is not a failure"
    );
}

#[test]
fn browse_json_sarif_guard_and_pinned_errors() {
    let repo = plain_repo("browse2");
    assert_eq!(run(&repo, &["baseline", "--persist"]), 0);

    assert_eq!(
        run(&repo, &["--format", "sarif", "symbols"]),
        3,
        "SARIF symbols rejected"
    );
    assert_eq!(
        run(&repo, &["--format", "sarif", "find", "calculate"]),
        3,
        "SARIF find rejected"
    );
    assert_eq!(
        run(&repo, &["--format", "sarif", "map"]),
        3,
        "SARIF map rejected"
    );
    assert_eq!(
        run(
            &repo,
            &["--format", "sarif", "edges", "--source", "calculate"]
        ),
        3,
        "SARIF edges rejected"
    );

    assert_eq!(
        run(
            &repo,
            &[
                "symbols",
                "--snapshot-id",
                "deadbeefdeadbeefdeadbeefdeadbeef"
            ]
        ),
        3,
        "pinned symbols with unknown snapshot"
    );
    assert_eq!(
        run(&repo, &["symbols", "--snapshot-id", "   "]),
        0,
        "blank snapshot pin is unpinned, not an error"
    );

    assert_eq!(
        run(&repo, &["--format", "json", "symbols"]),
        0,
        "symbols json"
    );
    assert_eq!(
        run(&repo, &["--format", "json", "symbols", "--limit", "99999"]),
        0,
        "symbols limit clamps"
    );
    assert_eq!(
        run(&repo, &["--format", "json", "find", "calculate"]),
        0,
        "find json"
    );
    assert_eq!(run(&repo, &["--format", "json", "map"]), 0, "map json");
    assert_eq!(
        run(
            &repo,
            &["--format", "json", "edges", "--source", "calculate"]
        ),
        0,
        "edges json"
    );
    assert_eq!(
        run(&repo, &["find", "   "]),
        3,
        "blank find pattern is a caller bug"
    );
    assert_eq!(
        run(&repo, &["edges", "--source", "nosuchsym"]),
        3,
        "unknown edge source"
    );
    assert_eq!(
        run(
            &repo,
            &["edges", "--source", "calculate", "--direction", "forward"]
        ),
        0,
        "edges forward"
    );
    assert_eq!(
        run(
            &repo,
            &[
                "edges",
                "--source",
                "calculate",
                "--direction",
                "bidirectional"
            ]
        ),
        0,
        "edges bidirectional"
    );
}

#[test]
fn find_and_map_projection_pure_contracts() {
    let repo = plain_repo("pure-projection");
    let cfg = load_or_default_config(&repo).unwrap();
    let artifacts = build_snapshot_and_graph(&repo, &cfg, None, None).expect("build");

    // Direct find_symbols: empty pattern errors even before repo work.
    assert!(find_symbols(&artifacts.symbols, "  ", None, false, 10, 0).is_err());

    // Path-substring match (name_only still matches paths by design).
    let by_path = find_symbols(&artifacts.symbols, "src/lib", None, true, 10, 0).unwrap();
    assert!(by_path.total >= 1, "path match: {by_path:?}");

    // Full stable id: matches without name_only, excluded with it (the
    // full 64-char id cannot appear in any qualified name or path).
    let id = artifacts.symbols[0].stable_id.to_string();
    let needle = id.as_str();
    let by_id = find_symbols(&artifacts.symbols, needle, None, false, 10, 0).unwrap();
    assert!(by_id.total >= 1, "id match for {needle}");
    let name_only = find_symbols(&artifacts.symbols, needle, None, true, 10, 0).unwrap();
    assert_eq!(name_only.total, 0, "name_only must not match stable ids");

    // Kind filter + limit clamp.
    let kind = artifacts.symbols[0].kind.clone();
    let filtered =
        find_symbols(&artifacts.symbols, "calculate", Some(&kind), false, 5000, 0).unwrap();
    assert_eq!(filtered.limit, 1000, "find limit clamps to 1000");

    // map_projection: single-segment path, ranged/unranged symbols,
    // edges to unknown ids, scoped vs unscoped.
    let mut symbols = artifacts.symbols.clone();
    symbols[0].range.as_mut().unwrap().path = "main.rs".to_string();
    if symbols.len() > 1 {
        symbols[1].range = None;
    }
    let mut edges = artifacts.edges.clone();
    if let Some(e) = edges.first_mut() {
        e.source = autopsy_domain::SymbolId::new("bogus-source".to_string());
    }
    if let Some(e) = edges.get_mut(1) {
        e.target = autopsy_domain::SymbolId::new("bogus-target".to_string());
    }
    let report = map_projection(&symbols, &edges, "snap", 10, None);
    assert_eq!(report.symbols_total, symbols.len());
    assert!(
        report.package_counts.contains_key("main.rs"),
        "single-segment package key: {:?}",
        report.package_counts
    );
    let scoped = map_projection(&symbols, &edges, "snap", 10, Some("src/"));
    assert_eq!(scoped.under.as_deref(), Some("src/"));
    assert!(scoped.symbols_total < report.symbols_total, "scope narrows");
}

#[test]
fn explain_success_text_and_json() {
    let repo = plain_repo("explain-ok");
    let db = repo.join(".autopsy/storage.db");
    fs::create_dir_all(repo.join(".autopsy")).unwrap();
    let storage = StorageEngine::open(
        &db,
        StorageOptions {
            use_wal: false,
            cache_dir: Some(repo.join(".autopsy/cache")),
        },
    )
    .expect("storage opens");
    let finding = Finding {
        id: "FIND-1".to_string(),
        rule_id: "rule-1".to_string(),
        status: FindingStatus::Fail,
        severity: Severity::Error,
        message: "broken".to_string(),
        entities: vec!["src/lib.rs".to_string()],
        coverage: CoverageState::Partial,
    };
    let evidence = autopsy_evidence::EvidenceReceipt {
        finding_id: "FIND-1".to_string(),
        rule_id: "rule-1".to_string(),
        snapshots: vec![],
        analyzer_version: "0.0.1".to_string(),
        locations: vec![SourceLocation {
            path: "src/lib.rs".to_string(),
            start_line: 1,
            end_line: 2,
            start_col: None,
            end_col: None,
            symbol_id: None,
        }],
        paths: vec![vec!["src/lib.rs".to_string()]],
        deltas: vec![],
        evidence_digest: "digest-1".to_string(),
    };
    let analysis_run = autopsy_domain::AnalysisRun {
        run_id: "run-explain".to_string(),
        command: "verify".to_string(),
        analyzer_version: "0.0.1".to_string(),
        duration_ms: 0,
        result_digest: "d".to_string(),
    };
    storage
        .save_run(&analysis_run, &[finding], &[evidence])
        .expect("seed evidence");
    drop(storage);

    assert_eq!(
        run(&repo, &["explain", "FIND-1"]),
        0,
        "explain text success"
    );
    assert_eq!(
        run(&repo, &["--format", "json", "explain", "FIND-1"]),
        0,
        "explain json success"
    );
}

#[test]
fn doctor_degraded_storage_and_invariants() {
    // Invalid invariants file syntax.
    let repo = plain_repo("doctor-inv");
    write(&repo, ".autopsy/invariants.yml", "invariants: [unclosed\n");
    assert_eq!(
        run(&repo, &["doctor"]),
        3,
        "invalid invariants degrade the doctor"
    );

    // Storage db path is a directory: storage init fails.
    let repo2 = plain_repo("doctor-storage-dir");
    fs::create_dir_all(repo2.join(".autopsy/storage.db")).unwrap();
    assert_eq!(
        run(&repo2, &["doctor"]),
        3,
        "unopenable storage degrades the doctor"
    );

    // Cache dir is a regular file: cache write (or open) fails.
    let repo3 = plain_repo("doctor-cache-file");
    fs::create_dir_all(repo3.join(".autopsy")).unwrap();
    fs::write(repo3.join(".autopsy/cache"), "i am a file").unwrap();
    assert_eq!(
        run(&repo3, &["doctor"]),
        3,
        "file-blocked cache degrades the doctor"
    );
}

#[test]
fn extension_persist_temporal_and_cochange_rows() {
    let repo = git_repo("persist-rows");

    // Direct temporal outcome: journal projection is a facts array.
    let cli = {
        use clap::Parser;
        autopsy_cli::Cli::try_parse_from([
            "autopsy",
            "--repo-root",
            &repo.to_string_lossy().replace('\\', "/"),
            "temporal",
        ])
        .unwrap()
    };
    let outcome =
        autopsy_cli::extensions::temporal(&cli, None, 100, false).expect("temporal builds");
    let journal = &outcome.envelope.payload["journal"];
    assert!(
        journal.is_array(),
        "journal projection must be a facts array: {journal}"
    );
    assert!(
        !journal.as_array().unwrap().is_empty(),
        "facts present for a 4-commit history"
    );

    assert_eq!(
        run(&repo, &["--persist", "temporal"]),
        0,
        "temporal persist writes rows"
    );
    assert_eq!(
        run(&repo, &["--persist", "cochange"]),
        0,
        "cochange persist writes edge rows"
    );
    assert!(repo.join(".autopsy/storage.db").is_file());
}

#[test]
fn tui_dispatch_without_daemon_fails_cleanly() {
    let repo = plain_repo("tui-dispatch");
    assert_eq!(
        run(&repo, &["tui"]),
        3,
        "offline tui without a daemon must error, not hang"
    );
}
