//! Coverage-gap tests for offline dispatch arms in `lib.rs`
//! `execute_local` (temporal/lineage/cochange/contract-dist/test-select/
//! catalog/blast-radius/telemetry via `run_extension`, persist write-back,
//! suggestion emit on success/failure, baseline/impact/verify snapshot-id
//! flows, doctor-after-init) — llvm-cov zero lines, 2026-12-13.

use autopsy_cli::run_cli;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_SCRATCH: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT_SCRATCH.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-cli-dispatch-gaps-{}-{id}-{name}",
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

fn git(repo: &Path, args: &[&str], ts: Option<i64>) -> String {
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
    String::from_utf8_lossy(&out.stdout).trim().to_string()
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

fn git_repo(name: &str) -> PathBuf {
    let repo = scratch(name);
    git(&repo, &["init", "-b", "main"], None);
    git(&repo, &["config", "user.name", "Test User"], None);
    git(&repo, &["config", "user.email", "test@test.com"], None);
    git(&repo, &["config", "commit.gpgsign", "false"], None);
    write(
        &repo,
        "src/lib.rs",
        "pub fn calculate(a: i32, b: i32) -> i32 { a + b }\npub fn caller() -> i32 { calculate(1, 2) }\n",
    );
    write(
        &repo,
        "Cargo.toml",
        "[package]\nname=\"fixture\"\nversion=\"0.1.0\"\nedition=\"2021\"\n",
    );
    write(
        &repo,
        "catalog-info.yaml",
        "apiVersion: backstage.io/v1alpha1\nkind: Component\nmetadata:\n  name: checkout\nspec:\n  owner: group:default/team-payments\n",
    );
    write(
        &repo,
        "package.json",
        "{\"name\":\"demo\",\"version\":\"1.0.0\",\"dependencies\":{\"react\":\"^18.2.0\"}}",
    );
    git(&repo, &["add", "-A"], None);
    git(&repo, &["commit", "-m", "c1"], Some(1_700_000_000));
    write(
        &repo,
        "src/lib.rs",
        "pub fn calculate(a: i32, b: i32) -> i32 { a + b }\npub fn caller() -> i32 { calculate(1, 2) }\npub fn extra() {}\n",
    );
    git(&repo, &["add", "-A"], None);
    git(&repo, &["commit", "-m", "c2"], Some(1_700_001_000));
    repo
}

fn latest_snapshot_id(repo: &Path) -> String {
    let db = repo.join(".autopsy/storage.db");
    let options = autopsy_storage::StorageOptions {
        use_wal: false,
        cache_dir: Some(repo.join(".autopsy/cache")),
    };
    let storage = autopsy_storage::StorageEngine::open(&db, options).expect("storage opens");
    let snap = storage
        .get_latest_snapshot()
        .expect("latest snapshot query")
        .expect("a persisted snapshot exists");
    snap.snapshot_id.to_string()
}

const OPENAPI_V1: &str = "{\"openapi\":\"3.1.0\",\"info\":{\"title\":\"t\",\"version\":\"1\"},\"paths\":{\"/a\":{\"get\":{\"responses\":{\"200\":{\"description\":\"ok\"}}}}}}";
const OPENAPI_V2: &str = "{\"openapi\":\"3.1.0\",\"info\":{\"title\":\"t\",\"version\":\"1\"},\"paths\":{\"/a\":{\"get\":{\"responses\":{\"200\":{\"description\":\"ok\"}}}},\"/b\":{\"get\":{\"responses\":{\"200\":{\"description\":\"ok\"}}}}}}";
const TRACES: &str = "{\"resourceSpans\":[{\"resource\":{\"attributes\":[{\"key\":\"service.name\",\"value\":{\"stringValue\":\"svc\"}}]},\"scopeSpans\":[{\"scope\":{\"name\":\"s\"},\"spans\":[{\"traceId\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"spanId\":\"bbbbbbbbbbbbbbbb\",\"name\":\"op\",\"kind\":2,\"startTimeUnixNano\":\"100\",\"endTimeUnixNano\":\"200\",\"status\":{\"code\":1}}]}]}]}";

#[test]
fn offline_extension_commands_dispatch() {
    let repo = git_repo("extdispatch");
    assert_eq!(run(&repo, &["temporal"]), 0, "temporal");
    assert_eq!(
        run(&repo, &["temporal", "--compact", "--top-k", "2"]),
        0,
        "temporal compact"
    );
    assert_eq!(run(&repo, &["temporal", "--strict"]), 0, "temporal strict");
    assert_eq!(
        run(&repo, &["lineage"]),
        0,
        "lineage default (first parent)"
    );
    assert_eq!(
        run(
            &repo,
            &[
                "lineage",
                "--from",
                "HEAD~1",
                "--to",
                "HEAD",
                "--threshold",
                "0.5",
                "--margin",
                "0.1"
            ]
        ),
        0,
        "lineage explicit revisions"
    );
    assert_eq!(run(&repo, &["cochange"]), 0, "cochange");
    assert_eq!(run(&repo, &["catalog"]), 0, "catalog");
    assert_eq!(
        run(&repo, &["blast-radius", "component:default/checkout"]),
        0,
        "blast-radius by catalog ref"
    );

    write(&repo, "a.json", OPENAPI_V1);
    write(&repo, "b.json", OPENAPI_V2);
    // contract_dist reads paths as given (relative to process cwd), so pass absolutes.
    let a_json = repo.join("a.json").to_string_lossy().into_owned();
    let b_json = repo.join("b.json").to_string_lossy().into_owned();
    assert_eq!(
        run(&repo, &["contract-dist", &a_json, &b_json]),
        0,
        "contract-dist offline dispatch"
    );
    assert_eq!(
        run(
            &repo,
            &[
                "contract-dist",
                &a_json,
                &b_json,
                "--compact",
                "--top-k",
                "3"
            ]
        ),
        0,
        "contract-dist compact"
    );

    write(
        &repo,
        "src/a.test.ts",
        "import { describe, it, expect } from 'vitest';\nimport { calculate } from './lib';\ndescribe('a', () => { it('works', () => { expect(calculate(1,2)).toBe(3); }); });\n",
    );
    assert_eq!(
        run(&repo, &["test-select", "--changed", "src/lib.rs"]),
        0,
        "test-select offline dispatch"
    );

    write(&repo, "traces.json", TRACES);
    let salt = "a".repeat(64);
    let traces_abs = repo.join("traces.json").to_string_lossy().into_owned();
    assert_eq!(
        run(&repo, &["telemetry", &traces_abs, "--salt", &salt]),
        0,
        "telemetry offline dispatch"
    );
}

#[test]
fn extension_persist_writes_storage_rows() {
    let repo = git_repo("extpersist");
    assert_eq!(
        run(&repo, &["--persist", "temporal"]),
        0,
        "temporal persist"
    );
    assert!(
        repo.join(".autopsy/storage.db").is_file(),
        "storage created by persist"
    );
    assert_eq!(
        run(&repo, &["--persist", "cochange"]),
        0,
        "cochange persist"
    );
}

#[test]
fn suggestion_emit_on_success_and_failure() {
    let repo = git_repo("suggestemit");
    let root_s = repo.to_string_lossy().replace('\\', "/");

    let ok_args: Vec<String> = [
        "autopsy",
        "--offline",
        "--repo-root",
        &root_s,
        "--suggestion",
        "the fix",
        "version",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(run_cli(&ok_args), 0, "version with suggestion");

    let fail_args: Vec<String> = [
        "autopsy",
        "--offline",
        "--repo-root",
        &root_s,
        "--suggestion",
        "repair",
        "impact",
        "--symbol",
        "nosuchsymbolxyz",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(run_cli(&fail_args), 3, "failing impact with suggestion");

    let store: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.join(".autopsy/suggestions.json"))
            .expect("suggestions store written"),
    )
    .unwrap();
    let suggestions = store["suggestions"].as_object().unwrap();
    assert_eq!(suggestions.len(), 2, "both runs recorded: {store}");
    let commands: Vec<&str> = suggestions
        .values()
        .filter_map(|v| v["command"].as_str())
        .collect();
    assert!(
        commands.contains(&"version") && commands.contains(&"impact"),
        "{commands:?}"
    );
}

#[test]
fn snapshot_id_flows_baseline_impact_symbols_diff() {
    let repo = git_repo("snapflows");
    assert_eq!(
        run(&repo, &["baseline", "--persist"]),
        0,
        "baseline persist 1"
    );
    let snap1 = latest_snapshot_id(&repo);
    assert!(!snap1.is_empty());

    assert_eq!(
        run(
            &repo,
            &["impact", "--symbol", "calculate", "--snapshot-id", &snap1]
        ),
        0,
        "impact against stored snapshot"
    );
    assert_eq!(
        run(&repo, &["symbols", "--snapshot-id", &snap1]),
        0,
        "symbols against stored snapshot"
    );
    assert_eq!(
        run(&repo, &["verify", "--baseline-id", &snap1]),
        0,
        "verify against baseline snapshot"
    );

    write(
        &repo,
        "src/lib.rs",
        "pub fn calculate(a: i32, b: i32) -> i32 { a + b + 1 }\npub fn caller() -> i32 { calculate(1, 2) }\npub fn extra() {}\n",
    );
    assert_eq!(
        run(&repo, &["baseline", "--persist"]),
        0,
        "baseline persist 2"
    );
    let snap2 = latest_snapshot_id(&repo);
    assert_ne!(
        snap1, snap2,
        "changed content must produce a new snapshot id"
    );

    assert_eq!(
        run(&repo, &["diff", "--before", &snap1, "--after", &snap2]),
        0,
        "diff between stored snapshots"
    );
    assert_eq!(
        run(&repo, &["baseline", "--revision", "HEAD"]),
        0,
        "baseline at revision"
    );
    // Measured semantics: an unknown revision string is used as the snapshot
    // label while the worktree is analyzed (it does not resolve-or-fail).
    assert_eq!(
        run(
            &repo,
            &[
                "baseline",
                "--revision",
                "0000000000000000000000000000000000000000"
            ]
        ),
        0,
        "baseline with unknown revision label falls back to worktree analysis"
    );
}

#[test]
fn impact_variant_flags_and_verify_invariants_file() {
    let repo = git_repo("impactvariants");
    assert_eq!(run(&repo, &["baseline"]), 0);
    for tail in [
        vec!["impact", "--symbol", "calculate", "--direction", "backward"],
        vec![
            "impact",
            "--symbol",
            "calculate",
            "--direction",
            "bidirectional",
        ],
        vec!["impact", "--symbol", "calculate", "--profile", "callers"],
        vec!["impact", "--symbol", "calculate", "--edge-kinds", "calls"],
        vec![
            "impact",
            "--symbol",
            "calculate",
            "--budget",
            "5",
            "--max-depth",
            "1",
        ],
        vec!["impact", "--symbol", "calculate", "--symbol", "caller"],
        vec!["impact", "--symbol", "calculate", "--top-k", "3"],
    ] {
        assert_eq!(run(&repo, &tail), 0, "impact variant {tail:?}");
    }
    assert_eq!(
        run(&repo, &["verify", "--strict"]),
        0,
        "strict verify on clean fixture"
    );

    assert_eq!(run(&repo, &["init"]), 0, "init to generate invariants file");
    let inv = repo.join(".autopsy/invariants.yml");
    assert_eq!(
        run(
            &repo,
            &["verify", "--invariants-file", &inv.to_string_lossy()]
        ),
        0,
        "verify with explicit invariants file"
    );
    assert_eq!(run(&repo, &["doctor"]), 0, "doctor healthy after init");
}

#[test]
fn emit_formats_json_and_sarif_for_baseline() {
    let repo = git_repo("formats");
    let root_s = repo.to_string_lossy().replace('\\', "/");
    for format in ["json", "sarif"] {
        let args: Vec<String> = vec![
            "autopsy".into(),
            "--offline".into(),
            "--repo-root".into(),
            root_s.clone(),
            "--format".into(),
            format.into(),
            "baseline".into(),
        ];
        assert_eq!(run_cli(&args), 0, "baseline format {format}");
    }
}
