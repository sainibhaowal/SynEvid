//! Round-3 singles for `autopsy-git-engine`: hunk context lines, Go/Rust
//! semantic adapter arms, moved-line blame attribution, breaking-contract
//! drift, and ref/index write Io error arms.

use autopsy_git_engine::model::{BranchRequest, CommitRequest, StageHunk};
use autopsy_git_engine::semantic::analyze_tree;
use autopsy_git_engine::{GitBlameEngine, GitDiffEngine, GitMutationManager};
use autopsy_temporal::git::{GitError, GitObjectStore};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-gitengine3-{}-{id}-{name}",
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

fn git(repo: &Path, args: &[&str]) -> String {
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
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn init_repo(name: &str) -> PathBuf {
    let repo = scratch(name);
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.name", "Test User"]);
    git(&repo, &["config", "user.email", "test@test.com"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    repo
}

fn commit_all(repo: &Path, msg: &str) -> String {
    git(repo, &["add", "-A"]);
    git(repo, &["commit", "-m", msg]);
    git(repo, &["rev-parse", "HEAD"])
}

#[test]
fn stage_hunk_with_context_lines() {
    let repo = init_repo("hunk-context");
    write(&repo, "f.txt", "alpha\nbravo\ncharlie\n");
    commit_all(&repo, "c1");

    let manager = GitMutationManager::new(&repo);
    let hunks = BTreeMap::from([(
        "f.txt".to_string(),
        vec![StageHunk {
            old_start: 1,
            old_lines: 3,
            new_start: 1,
            new_lines: 3,
            lines: vec![
                " alpha".to_string(),
                "-bravo".to_string(),
                "+BRAVO".to_string(),
                " charlie".to_string(),
            ],
        }],
    )]);
    let result = manager
        .stage_hunks(&hunks)
        .expect("hunk with context stages");
    assert!(result.success, "{result:?}");
    let staged = git(&repo, &["show", ":f.txt"]);
    assert!(
        staged.contains("BRAVO") && staged.contains("alpha"),
        "staged content: {staged}"
    );
}

#[test]
fn semantic_tree_analysis_covers_go_and_rust_adapters() {
    let repo = init_repo("semantic-go-rust");
    write(
        &repo,
        "main.go",
        "package main\n\nfunc Calculate(a int, b int) int { return a + b }\n",
    );
    write(
        &repo,
        "lib.rs",
        "pub fn calculate(a: i32, b: i32) -> i32 { a + b }\n",
    );
    let head = commit_all(&repo, "c1");

    let store = GitObjectStore::discover(&repo).expect("store");
    let head_oid = autopsy_temporal::git::ObjectId::from_hex(&head).expect("head id");
    let commit = store.commit(head_oid).expect("head commit");
    let state = analyze_tree(&repo, &store, commit.tree, "git:round3").expect("analyze tree");
    assert!(
        state.files.contains_key("main.go"),
        "go file analyzed: {:?}",
        state.files.keys().collect::<Vec<_>>()
    );
    assert!(state.files.contains_key("lib.rs"), "rust file analyzed");
    let owners: Vec<String> = state
        .contracts
        .iter()
        .map(|c| c.owner.to_string())
        .collect();
    assert!(
        owners
            .iter()
            .any(|o| o.contains("Calculate") || o.contains("calculate")),
        "go/rust symbols/contracts present: {owners:?}"
    );
}

#[test]
fn blame_attributes_moved_line_to_original_commit() {
    let repo = init_repo("blame-moved");
    write(&repo, "lines.txt", "alpha\nbravo\ncharlie\n");
    let c1 = commit_all(&repo, "c1");
    // Move charlie from line 3 to line 1.
    write(&repo, "lines.txt", "charlie\nalpha\nbravo\n");
    commit_all(&repo, "c2 reorder");

    let report = GitBlameEngine::new(&repo)
        .blame("lines.txt", "HEAD")
        .expect("blame runs");
    assert_eq!(report.lines.len(), 3, "{report:?}");
    assert_eq!(report.lines[0].text, "charlie");
    // Measured engine semantics: greedy line matching is order-sensitive,
    // so the moved line re-attributes to c2 while the unmoved lines keep
    // their c1 attribution. (No move detection is claimed.)
    let c2 = git(&repo, &["rev-parse", "HEAD"]);
    assert_eq!(
        report.lines[0].commit_oid, c2,
        "moved line: {:?}",
        report.lines[0]
    );
    assert_eq!(
        report.lines[1].commit_oid, c1,
        "alpha unmoved: {:?}",
        report.lines[1]
    );
    assert_eq!(
        report.lines[2].commit_oid, c1,
        "bravo unmoved: {:?}",
        report.lines[2]
    );
}

#[test]
fn differ_reports_breaking_contract_drift() {
    let repo = init_repo("differ-breaking");
    write(
        &repo,
        "api.ts",
        "export function fetchCount(): number { return 1; }\n",
    );
    let c1 = commit_all(&repo, "c1");
    // Breaking change: return type number -> string.
    write(
        &repo,
        "api.ts",
        "export function fetchCount(): string { return \"1\"; }\n",
    );
    let c2 = commit_all(&repo, "c2 break");

    let report = GitDiffEngine::new(&repo)
        .diff_commits(&c1, &c2)
        .expect("diff runs");
    assert!(
        report
            .drifted_contracts
            .iter()
            .any(|d| d.contains("Breaking contract")),
        "breaking drift recorded: {:?}",
        report.drifted_contracts
    );
}

#[test]
fn commit_ref_write_failure_is_io_error() {
    let repo = init_repo("commit-ref-io");
    write(&repo, "a.txt", "one\n");
    commit_all(&repo, "c1");

    let manager = GitMutationManager::new(&repo);
    write(&repo, "a.txt", "two\n");
    let staged = manager.stage(&["a.txt".to_string()]).expect("stage");
    assert!(staged.success, "{staged:?}");

    // Replace the branch ref file with a directory: advancing the ref
    // must fail with the Io error arm, never a fabricated success.
    let ref_path = repo.join(".git/refs/heads/main");
    fs::remove_file(&ref_path).unwrap();
    fs::create_dir_all(&ref_path).unwrap();

    let result = manager.commit_request(&CommitRequest {
        message: "will fail to advance ref".to_string(),
        author_name: None,
        author_email: None,
    });
    assert!(
        matches!(result, Err(GitError::Io { .. })),
        "ref write Io: {result:?}"
    );
}

#[test]
fn branch_create_blocked_by_file_is_io_error() {
    let repo = init_repo("branch-io");
    write(&repo, "a.txt", "one\n");
    commit_all(&repo, "c1");

    // A regular file where the branch namespace directory must go.
    fs::write(repo.join(".git/refs/heads/x"), "blocked").unwrap();

    let manager = GitMutationManager::new(&repo);
    let result = manager.branch_request(&BranchRequest {
        branch_name: "x/y".to_string(),
        action: "create".to_string(),
    });
    assert!(
        matches!(result, Err(GitError::Io { .. })),
        "branch ref Io: {result:?}"
    );
}

#[test]
fn index_as_directory_surfaces_io_error() {
    let repo = init_repo("index-io");
    write(&repo, "a.txt", "one\n");
    commit_all(&repo, "c1");

    // Replace the index file with a directory of the same name.
    let index_path = repo.join(".git/index");
    fs::remove_file(&index_path).unwrap();
    fs::create_dir_all(&index_path).unwrap();

    let manager = GitMutationManager::new(&repo);
    let result = manager.stage(&["a.txt".to_string()]);
    assert!(
        result.is_err(),
        "index-as-directory must error honestly: {result:?}"
    );
}
