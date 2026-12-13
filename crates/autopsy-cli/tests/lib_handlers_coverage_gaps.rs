//! Coverage-gap tests for `autopsy-cli` offline handlers in lib.rs
//! (handle_baseline/diff/impact/verify/symbols/find/edges/map/explain/
//! doctor/version — llvm-cov all-targets zero lines, 2026-12-13).
//! Real temp repos on disk, real CLI dispatch via `run_cli --offline`.

use autopsy_cli::run_cli;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const PASS: i32 = 0;
const ANALYSIS_ERROR: i32 = 3;

static NEXT_SCRATCH: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT_SCRATCH.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-cli-libhandlers-{}-{id}-{name}",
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

fn fixture_repo(name: &str) -> PathBuf {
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
    root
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

#[test]
fn offline_baseline_impact_verify_flow() {
    let repo = fixture_repo("flow");
    assert_eq!(run(&repo, &["baseline"]), PASS, "baseline");
    assert_eq!(
        run(&repo, &["impact", "--symbol", "calculate"]),
        PASS,
        "impact on known symbol"
    );
    assert_eq!(
        run(&repo, &["impact", "--symbol", "nosuchsymbolxyz"]),
        ANALYSIS_ERROR,
        "impact on unknown symbol must fail"
    );
    assert_eq!(run(&repo, &["verify"]), PASS, "verify after baseline");
    assert_eq!(
        run(&repo, &["baseline", "--incremental"]),
        PASS,
        "incremental baseline reuses artifacts"
    );
}

#[test]
fn offline_browse_commands_symbols_find_edges_map() {
    let repo = fixture_repo("browse");
    assert_eq!(run(&repo, &["baseline"]), PASS);

    assert_eq!(run(&repo, &["symbols"]), PASS, "symbols list");
    assert_eq!(
        run(&repo, &["symbols", "--kind", "function"]),
        PASS,
        "symbols kind filter"
    );
    assert_eq!(
        run(&repo, &["symbols", "--limit", "1", "--offset", "1"]),
        PASS,
        "symbols pagination"
    );

    assert_eq!(run(&repo, &["find", "calculate"]), PASS, "find by pattern");
    assert_eq!(
        run(&repo, &["find", "calculate", "--name-only"]),
        PASS,
        "find name-only"
    );
    assert_eq!(
        run(&repo, &["find", "calculate", "--kind", "function"]),
        PASS,
        "find kind filter"
    );
    assert_eq!(
        run(&repo, &["find", "zzz-no-match"]),
        PASS,
        "find with no matches is empty, not error"
    );

    assert_eq!(
        run(&repo, &["edges", "--source", "calculate"]),
        PASS,
        "edges by qualified name"
    );
    assert_eq!(
        run(
            &repo,
            &[
                "edges",
                "--source",
                "calculate",
                "--direction",
                "backward",
                "--kind",
                "calls"
            ]
        ),
        PASS,
        "edges backward calls"
    );

    assert_eq!(run(&repo, &["map"]), PASS, "map top-n");
    assert_eq!(
        run(&repo, &["map", "--top", "5", "--under", "src"]),
        PASS,
        "map under prefix"
    );
}

#[test]
fn offline_diff_between_snapshots() {
    let repo = fixture_repo("diff");
    assert_eq!(run(&repo, &["baseline"]), PASS);
    write(
        &repo,
        "src/lib.rs",
        "pub fn calculate(a: i32, b: i32) -> i32 { a + b + 1 }\npub fn caller() -> i32 { calculate(1, 2) }\n",
    );
    assert_eq!(
        run(&repo, &["diff"]),
        PASS,
        "diff worktree against baseline"
    );
}

#[test]
fn doctor_and_version_exit_codes() {
    let repo = fixture_repo("doctor");
    assert_eq!(run(&repo, &["doctor"]), PASS, "doctor on a real directory");

    let missing = repo.join("does-not-exist");
    assert_eq!(
        run(&missing, &["doctor"]),
        ANALYSIS_ERROR,
        "doctor on a missing root must degrade to analysis error"
    );

    assert_eq!(run(&repo, &["version"]), PASS, "version prints and passes");
}

#[test]
fn explain_unknown_target_is_analysis_error() {
    let repo = fixture_repo("explain");
    assert_eq!(
        run(&repo, &["baseline", "--persist"]),
        PASS,
        "baseline with persist"
    );
    assert_eq!(
        run(&repo, &["explain", "no-such-target"]),
        ANALYSIS_ERROR,
        "unknown evidence target must not invent an explanation"
    );
}

#[test]
fn empty_repo_impact_and_symbols_do_not_panic() {
    let repo = scratch("empty");
    // Impact on an empty tree cannot resolve the symbol: error, not panic.
    assert_ne!(
        run(&repo, &["impact", "--symbol", "anything"]),
        PASS,
        "impact on empty repo must fail cleanly"
    );
    // Symbols on an empty tree is a valid empty listing.
    assert_eq!(run(&repo, &["symbols"]), PASS, "symbols on empty repo");
    assert_eq!(run(&repo, &["map"]), PASS, "map on empty repo");
}
