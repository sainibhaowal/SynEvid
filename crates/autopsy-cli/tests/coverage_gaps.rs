//! Coverage-gap tests for `autopsy-cli` subcommand surfaces with zero
//! all-targets coverage (llvm-cov, 2026-12-13): `git_cmd.rs` (all 11 arms),
//! `toolspec::handle_tools` text branch + `spec_covers_command`
//! (toolspec.rs 660–682), and the `watch` startup error path (watch.rs
//! watch-initialisation failure on a missing directory — the interactive
//! loop itself needs a TTY and is documented as a remaining gap).

use autopsy_cli::run_cli;
use autopsy_cli::toolspec::{spec_covers_command, toolspec};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_SCRATCH: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT_SCRATCH.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-cli-gaps-{}-{id}-{name}",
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

fn git(repo: &Path, args: &[&str]) -> String {
    String::from_utf8_lossy(&git_raw(repo, args))
        .trim()
        .to_string()
}

/// Untrimmed stdout — porcelain's leading XY columns are significant.
fn git_raw(repo: &Path, args: &[&str]) -> Vec<u8> {
    let out = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .expect("git must be runnable in the test environment");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

fn init_repo(name: &str) -> PathBuf {
    let repo = scratch(name);
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.name", "Test User"]);
    git(&repo, &["config", "user.email", "test@test.com"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    write(&repo, "a.txt", "one\n");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "initial"]);
    repo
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

fn head(repo: &Path) -> String {
    git(repo, &["rev-parse", "HEAD"])
}

#[test]
fn git_status_clean_dirty_and_json() {
    let repo = init_repo("status");
    assert_eq!(run(&repo, &["git", "status"]), 0, "clean status");

    write(&repo, "a.txt", "modified\n");
    write(&repo, "untracked.txt", "new\n");
    assert_eq!(run(&repo, &["git", "status"]), 0, "dirty status");

    let json_args: Vec<String> = [
        "autopsy",
        "--offline",
        "--repo-root",
        &repo.to_string_lossy().replace('\\', "/"),
        "--format",
        "json",
        "git",
        "status",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(run_cli(&json_args), 0, "json status");
}

#[test]
fn git_galaxy_diff_and_diff_file() {
    let repo = init_repo("galaxy");
    let c1 = head(&repo);
    write(&repo, "a.txt", "two\n");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "second"]);
    let c2 = head(&repo);

    assert_eq!(run(&repo, &["git", "galaxy", "--limit", "10"]), 0, "galaxy");
    assert_eq!(
        run(&repo, &["git", "diff", "--base", &c1, "--head", &c2]),
        0,
        "any-to-any diff over real commits"
    );
    assert_ne!(
        run(
            &repo,
            &[
                "git",
                "diff",
                "--base",
                "0000000000000000000000000000000000000000",
                "--head",
                &c2
            ]
        ),
        0,
        "diff against a nonexistent base must fail"
    );

    write(&repo, "a.txt", "three\n");
    assert_eq!(
        run(&repo, &["git", "diff-file", "a.txt"]),
        0,
        "worktree file diff"
    );
}

#[test]
fn git_stage_commit_tag_branch_unstage_flow() {
    let repo = init_repo("flow");
    write(&repo, "a.txt", "staged change\n");

    assert_eq!(run(&repo, &["git", "stage", "a.txt"]), 0, "stage");
    let porcelain =
        String::from_utf8_lossy(&git_raw(&repo, &["status", "--porcelain"])).into_owned();
    assert!(
        porcelain.starts_with("M "),
        "change must be staged: {porcelain:?}"
    );

    assert_eq!(run(&repo, &["git", "unstage", "a.txt"]), 0, "unstage one");
    let porcelain =
        String::from_utf8_lossy(&git_raw(&repo, &["status", "--porcelain"])).into_owned();
    assert!(
        porcelain.starts_with(" M"),
        "change must be unstaged again: {porcelain:?}"
    );

    assert_eq!(run(&repo, &["git", "stage", "a.txt"]), 0, "re-stage");
    assert_eq!(
        run(&repo, &["git", "commit", "-m", "work", "--tag", "v1.0"]),
        0,
        "manager commit with tag"
    );
    assert!(
        git(&repo, &["tag", "-l"]).contains("v1.0"),
        "tag v1.0 must exist"
    );
    assert_eq!(git(&repo, &["log", "-1", "--format=%s"]), "work");

    assert_eq!(
        run(&repo, &["git", "branch", "feature-x", "--action", "create"]),
        0,
        "branch create"
    );
    assert!(git(&repo, &["branch", "--list"]).contains("feature-x"));
    assert_eq!(
        run(&repo, &["git", "branch", "feature-x", "--action", "switch"]),
        0,
        "branch switch"
    );
    assert_eq!(git(&repo, &["branch", "--show-current"]), "feature-x");
    assert_eq!(
        run(&repo, &["git", "branch", "main", "--action", "switch"]),
        0,
        "switch back to main"
    );

    assert_eq!(
        run(&repo, &["git", "tag", "v1.0", "--delete"]),
        0,
        "tag delete"
    );
    assert!(
        !git(&repo, &["tag", "-l"]).contains("v1.0"),
        "tag must be gone"
    );
}

#[test]
fn git_merge_bisect_and_undo() {
    let repo = init_repo("merge");
    let c1 = head(&repo);

    git(&repo, &["checkout", "-b", "feature"]);
    write(&repo, "feat.txt", "feature work\n");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "feature commit"]);
    git(&repo, &["checkout", "main"]);

    assert_eq!(run(&repo, &["git", "merge", "feature"]), 0, "guarded merge");
    let merged_head = head(&repo);
    assert!(git(&repo, &["log", "-1", "--format=%s"]).contains("merge") || merged_head != c1);

    // Bisect over a valid range completes (breaking or not); garbage fails.
    assert_eq!(
        run(
            &repo,
            &["git", "bisect", "--good", &c1, "--bad", &merged_head]
        ),
        0,
        "bisect over valid range"
    );
    assert_ne!(
        run(
            &repo,
            &[
                "git",
                "bisect",
                "--good",
                "0000000000000000000000000000000000000000",
                "--bad",
                &merged_head
            ]
        ),
        0,
        "bisect from nonexistent good commit must fail"
    );

    // Undo: a manager commit saves a checkpoint; undo restores prior HEAD.
    let before = head(&repo);
    write(&repo, "a.txt", "undoable\n");
    assert_eq!(run(&repo, &["git", "stage", "a.txt"]), 0);
    assert_eq!(run(&repo, &["git", "commit", "-m", "undo me"]), 0);
    assert_ne!(head(&repo), before);
    assert_eq!(run(&repo, &["git", "undo"]), 0, "undo last mutation");
    assert_eq!(head(&repo), before, "undo must restore the pre-commit HEAD");
}

#[test]
fn tools_text_branch_and_spec_covers_command() {
    // Without --offline the CLI tries the daemon first (connection refused
    // in tests); --offline exercises the local text listing branch.
    let code = run_cli(&[
        "autopsy".to_string(),
        "--offline".to_string(),
        "tools".to_string(),
    ]);
    assert_eq!(code, 0, "text-format tools listing");

    let spec = toolspec(autopsy_cli::ANALYZER_VERSION);
    assert!(
        spec_covers_command(&spec, "tools"),
        "spec must cover its own command"
    );
    assert!(spec_covers_command(&spec, "baseline"));
    assert!(!spec_covers_command(&spec, "definitely-not-a-command"));
}

#[test]
fn watch_on_missing_directory_fails_fast() {
    let missing = scratch("watchparent").join("does-not-exist");
    let code = run(&missing, &["watch"]);
    assert_ne!(
        code, 0,
        "watch on a nonexistent directory must error, not hang"
    );
}
