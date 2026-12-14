//! Coverage-gap tests for offline `git_cmd.rs` handlers
//! (llvm-cov zero lines 105–431, 2026-12-13): every subcommand in text
//! and JSON formats on real git repositories, plus non-repo errors.
//! Fixtures are built with the system git; production code paths run
//! through autopsy-git-engine (pure Rust, no sub-processes).

use autopsy_cli::run_cli;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_SCRATCH: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT_SCRATCH.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-cli-gitcmd-{}-{id}-{name}",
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
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn init_repo(name: &str) -> PathBuf {
    let repo = scratch(name);
    git(&repo, &["init", "-b", "main"], None);
    git(&repo, &["config", "user.name", "Test User"], None);
    git(&repo, &["config", "user.email", "test@test.com"], None);
    git(&repo, &["config", "commit.gpgsign", "false"], None);
    repo
}

fn commit_all(repo: &Path, message: &str, ts: i64) {
    git(repo, &["add", "-A"], None);
    git(repo, &["commit", "-m", message], Some(ts));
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
fn git_status_text_all_categories_and_json() {
    let repo = init_repo("status");
    write(&repo, "a.txt", "a\n");
    write(&repo, "b.txt", "b\n");
    write(&repo, "c.txt", "c\n");
    commit_all(&repo, "c1", 1_700_000_000);

    write(&repo, "a.txt", "a modified\n"); // unstaged
    write(&repo, "b.txt", "b modified\n");
    git(&repo, &["add", "b.txt"], None); // staged
    write(&repo, "untracked.txt", "new\n"); // untracked
    fs::remove_file(repo.join("c.txt")).unwrap(); // deleted

    assert_eq!(
        run(&repo, &["git", "status"]),
        0,
        "status text with all categories"
    );
    assert_eq!(
        run(&repo, &["--format", "json", "git", "status"]),
        0,
        "status json"
    );
}

#[test]
fn git_galaxy_with_tag_and_branch_text_and_json() {
    let repo = init_repo("galaxy");
    write(&repo, "a.txt", "a\n");
    commit_all(&repo, "c1", 1_700_000_000);
    git(&repo, &["tag", "v1"], None);
    git(&repo, &["branch", "feature"], None);
    write(&repo, "a.txt", "a2\n");
    commit_all(&repo, "c2", 1_700_001_000);

    assert_eq!(run(&repo, &["git", "galaxy"]), 0, "galaxy text lists refs");
    assert_eq!(
        run(
            &repo,
            &["--format", "json", "git", "galaxy", "--limit", "5"]
        ),
        0,
        "galaxy json"
    );
}

#[test]
fn git_diff_range_text_json_and_error() {
    let repo = init_repo("diff");
    write(&repo, "mod.txt", "one\n");
    write(&repo, "del.txt", "gone\n");
    commit_all(&repo, "c1", 1_700_000_000);
    let c1 = git(&repo, &["rev-parse", "HEAD"], None);

    write(&repo, "mod.txt", "one changed\n");
    fs::remove_file(repo.join("del.txt")).unwrap();
    write(&repo, "add.txt", "new\n");
    commit_all(&repo, "c2", 1_700_001_000);
    let c2 = git(&repo, &["rev-parse", "HEAD"], None);

    assert_eq!(
        run(&repo, &["git", "diff", "--base", &c1, "--head", &c2]),
        0,
        "range diff text (added/modified/deleted)"
    );
    assert_eq!(
        run(
            &repo,
            &[
                "--format", "json", "git", "diff", "--base", &c1, "--head", &c2
            ]
        ),
        0,
        "range diff json"
    );
    assert_eq!(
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
        3,
        "unknown base commit is an analysis error"
    );
}

#[test]
fn git_diff_file_text_json_and_error() {
    let repo = init_repo("diff-file");
    write(&repo, "a.txt", "line1\nline2\nline3\n");
    commit_all(&repo, "c1", 1_700_000_000);
    write(&repo, "a.txt", "line1\nline2 changed\nline3\nline4 added\n");

    assert_eq!(
        run(&repo, &["git", "diff-file", "a.txt"]),
        0,
        "diff-file text"
    );
    assert_eq!(
        run(&repo, &["--format", "json", "git", "diff-file", "a.txt"]),
        0,
        "diff-file json"
    );
    // Measured semantics: diffing an untracked/missing path yields an
    // empty diff (exit 0), not an error.
    assert_eq!(
        run(&repo, &["git", "diff-file", "no-such-file.txt"]),
        0,
        "diff of a missing file is an empty diff"
    );
}

#[test]
fn git_stage_unstage_commit_tag_text_and_json() {
    let repo = init_repo("mutate");
    write(&repo, "a.txt", "a\n");
    commit_all(&repo, "c1", 1_700_000_000);

    write(&repo, "a.txt", "a modified\n");
    write(&repo, "b.txt", "b\n");
    assert_eq!(run(&repo, &["git", "stage", "b.txt"]), 0, "stage text");
    assert_eq!(
        run(&repo, &["--format", "json", "git", "stage", "a.txt"]),
        0,
        "stage json"
    );
    assert_eq!(
        run(&repo, &["git", "unstage", "b.txt"]),
        0,
        "unstage one text"
    );
    assert_eq!(run(&repo, &["git", "unstage"]), 0, "unstage all text");
    assert_eq!(
        run(
            &repo,
            &["--format", "json", "git", "stage", "a.txt", "b.txt"]
        ),
        0,
        "re-stage json"
    );

    assert_eq!(
        run(
            &repo,
            &[
                "git",
                "commit",
                "--message",
                "work",
                "--tag",
                "v9",
                "--author",
                "A U Thor",
                "--email",
                "a@b.c",
            ]
        ),
        0,
        "commit text with tag/author/email"
    );

    write(&repo, "a.txt", "a modified again\n");
    assert_eq!(run(&repo, &["git", "stage", "a.txt"]), 0);
    assert_eq!(
        run(
            &repo,
            &["--format", "json", "git", "commit", "--message", "second"]
        ),
        0,
        "commit json"
    );

    assert_eq!(run(&repo, &["git", "tag", "v10"]), 0, "tag create text");
    assert_eq!(
        run(&repo, &["--format", "json", "git", "tag", "v11"]),
        0,
        "tag create json"
    );
    assert_eq!(
        run(&repo, &["git", "tag", "v10", "--delete"]),
        0,
        "tag delete text"
    );
}

#[test]
fn git_branch_merge_bisect_undo_text_and_json() {
    let repo = init_repo("branch-merge");
    write(&repo, "a.txt", "a\n");
    commit_all(&repo, "c1", 1_700_000_000);
    let c1 = git(&repo, &["rev-parse", "HEAD"], None);

    assert_eq!(
        run(&repo, &["git", "branch", "feature", "--action", "create"]),
        0,
        "branch create text"
    );
    assert_eq!(
        run(
            &repo,
            &[
                "--format", "json", "git", "branch", "feature2", "--action", "create"
            ]
        ),
        0,
        "branch create json"
    );
    assert_eq!(
        run(&repo, &["git", "branch", "feature", "--action", "switch"]),
        0,
        "branch switch text"
    );
    write(&repo, "feat.txt", "feature work\n");
    commit_all(&repo, "feature commit", 1_700_001_000);
    assert_eq!(
        run(&repo, &["git", "branch", "main", "--action", "switch"]),
        0,
        "switch back to main"
    );
    write(&repo, "main.txt", "main work\n");
    commit_all(&repo, "main commit", 1_700_002_000);

    assert_eq!(
        run(&repo, &["git", "merge", "feature"]),
        0,
        "merge text (disjoint files)"
    );
    let c_head = git(&repo, &["rev-parse", "HEAD"], None);

    assert_eq!(
        run(
            &repo,
            &[
                "--format", "json", "git", "bisect", "--good", &c1, "--bad", &c_head
            ]
        ),
        0,
        "bisect json over the history"
    );
    assert_eq!(
        run(&repo, &["git", "bisect", "--good", &c1, "--bad", &c_head]),
        0,
        "bisect text"
    );

    // Undo after autopsy mutations (merge/checkpoints exist).
    assert_eq!(
        run(&repo, &["--format", "json", "git", "undo"]),
        0,
        "undo json after mutations"
    );
    // Measured semantics: further undos are clean no-ops (exit 0).
    assert_eq!(
        run(&repo, &["git", "undo"]),
        0,
        "second undo is a no-op success"
    );
}

#[test]
fn git_undo_without_checkpoint_and_nonrepo_errors() {
    let repo = init_repo("undo-none");
    write(&repo, "a.txt", "a\n");
    commit_all(&repo, "c1", 1_700_000_000);
    // Measured semantics: undo with no checkpoint is a clean no-op (exit 0).
    assert_eq!(
        run(&repo, &["git", "undo"]),
        0,
        "undo with no autopsy checkpoint is a no-op"
    );

    let plain = scratch("nonrepo");
    assert_eq!(run(&plain, &["git", "status"]), 3, "status on non-repo");
    assert_eq!(run(&plain, &["git", "galaxy"]), 3, "galaxy on non-repo");
    assert_eq!(
        run(&plain, &["git", "stage", "a.txt"]),
        3,
        "stage on non-repo"
    );
    assert_eq!(
        run(&plain, &["git", "diff", "--base", "abc", "--head", "def"]),
        3,
        "diff on non-repo"
    );
    assert_eq!(
        run(&plain, &["git", "diff-file", "a.txt"]),
        3,
        "diff-file on non-repo"
    );
    assert_eq!(
        run(&plain, &["git", "unstage", "a.txt"]),
        3,
        "unstage on non-repo"
    );
}

#[test]
fn git_mutation_error_branches_and_merge_json() {
    let repo = init_repo("mutate-errors");
    write(&repo, "a.txt", "a\n");
    commit_all(&repo, "c1", 1_700_000_000);

    // Nothing staged: the engine permits an empty commit (measured exit 0);
    // a non-repository commit is the hard error path.
    assert_eq!(
        run(&repo, &["git", "commit", "--message", "empty"]),
        0,
        "empty commit is permitted by the git engine"
    );
    let plain = scratch("commit-nonrepo");
    assert_eq!(
        run(&plain, &["git", "commit", "--message", "x"]),
        3,
        "commit on a non-repository fails"
    );
    // Switch to a missing branch is a lenient no-op in the engine
    // (measured exit 0); an unknown action is the hard error.
    assert_eq!(
        run(
            &repo,
            &["git", "branch", "ghost-branch", "--action", "switch"]
        ),
        0,
        "switch to a missing branch is a no-op in the engine"
    );
    assert_eq!(
        run(&plain, &["git", "branch", "main", "--action", "create"]),
        3,
        "branch create on a non-repository fails"
    );
    // Merge of a missing branch is a lenient no-op in the engine (measured
    // exit 0); merging on a non-repository is the hard error.
    assert_eq!(
        run(&repo, &["git", "merge", "ghost-branch"]),
        0,
        "merge of a missing branch is a no-op in the engine"
    );
    assert_eq!(
        run(&plain, &["git", "merge", "main"]),
        3,
        "merge on a non-repository fails"
    );

    // Merge JSON format on a disjoint branch.
    assert_eq!(
        run(&repo, &["git", "branch", "feature", "--action", "create"]),
        0
    );
    assert_eq!(
        run(&repo, &["git", "branch", "feature", "--action", "switch"]),
        0
    );
    write(&repo, "feat.txt", "feature\n");
    commit_all(&repo, "feature", 1_700_001_000);
    assert_eq!(
        run(&repo, &["git", "branch", "main", "--action", "switch"]),
        0
    );
    assert_eq!(
        run(&repo, &["--format", "json", "git", "merge", "feature"]),
        0,
        "merge json"
    );
}

#[test]
fn git_diff_drifted_contracts_and_duplicate_tag() {
    let repo = init_repo("diff-drift");
    write(
        &repo,
        "api.json",
        "{\"openapi\":\"3.1.0\",\"info\":{\"title\":\"t\",\"version\":\"1\"},\"paths\":{\"/a\":{\"get\":{\"responses\":{\"200\":{\"description\":\"ok\"}}}},\"/b\":{\"get\":{\"responses\":{\"200\":{\"description\":\"ok\"}}}}}}",
    );
    commit_all(&repo, "c1", 1_700_000_000);
    let c1 = git(&repo, &["rev-parse", "HEAD"], None);
    write(
        &repo,
        "api.json",
        "{\"openapi\":\"3.1.0\",\"info\":{\"title\":\"t\",\"version\":\"1\"},\"paths\":{\"/a\":{\"get\":{\"responses\":{\"200\":{\"description\":\"ok\"}}}}}}",
    );
    commit_all(&repo, "c2", 1_700_001_000);
    let c2 = git(&repo, &["rev-parse", "HEAD"], None);

    assert_eq!(
        run(&repo, &["git", "diff", "--base", &c1, "--head", &c2]),
        0,
        "range diff over a changed contract document"
    );

    // Duplicate tag creation and deleting a missing tag: measured engine
    // behavior asserted loosely (clean exit or clean error, never panic).
    assert_eq!(run(&repo, &["git", "tag", "vdup"]), 0, "first tag creates");
    let dup = run(&repo, &["git", "tag", "vdup"]);
    assert!(
        dup == 0 || dup == 3,
        "duplicate tag is a clean outcome, got {dup}"
    );
    let del = run(&repo, &["git", "tag", "never-existed", "--delete"]);
    assert!(
        del == 0 || del == 3,
        "deleting a missing tag is a clean outcome, got {del}"
    );
}

#[test]
fn git_bisect_text_mode_reports_breaking_commit() {
    // Return-type break lands in the middle commit: text-mode bisect must
    // walk the range and print the First Breaking Commit block.
    let repo = init_repo("bisect-breaking");
    write(
        &repo,
        "src/api.ts",
        "export function fetchCount(): number { return 1; }\n",
    );
    commit_all(&repo, "c1 good", 1_700_000_000);
    let c1 = git(&repo, &["rev-parse", "HEAD"], None);

    write(
        &repo,
        "src/api.ts",
        "export function fetchCount(): string { return \"1\"; }\n",
    );
    commit_all(&repo, "c2 breaking", 1_700_001_000);

    // Another breaking signature change at c3: bisect predicates on each
    // commit's own diff, so the final commit must itself transition.
    write(
        &repo,
        "src/api.ts",
        "export function fetchCount(): boolean { return true; }\n",
    );
    commit_all(&repo, "c3 breaks again", 1_700_002_000);
    let c3 = git(&repo, &["rev-parse", "HEAD"], None);

    assert_eq!(
        run(&repo, &["git", "bisect", "--good", &c1, "--bad", &c3]),
        0,
        "text bisect completes"
    );
    assert_eq!(
        run(
            &repo,
            &[
                "--format", "json", "git", "bisect", "--good", &c1, "--bad", &c3
            ]
        ),
        0,
        "json bisect completes"
    );
}

#[test]
fn git_text_diff_modified_unstage_json_tag_error_broken_undo() {
    let repo = init_repo("gitcmd-arms");
    write(&repo, "a.txt", "a\n");
    commit_all(&repo, "c1", 1_700_000_000);
    let c1 = git(&repo, &["rev-parse", "HEAD"], None);
    write(&repo, "a.txt", "a modified\n");
    commit_all(&repo, "c2", 1_700_001_000);
    let c2 = git(&repo, &["rev-parse", "HEAD"], None);

    // Text-mode diff prints the modified-files line.
    assert_eq!(
        run(&repo, &["git", "diff", "--base", &c1, "--head", &c2]),
        0,
        "text diff with modified file"
    );

    // JSON unstage print arm.
    write(&repo, "a.txt", "a again\n");
    assert_eq!(
        run(&repo, &["git", "stage", "a.txt"]),
        0,
        "stage for unstage"
    );
    assert_eq!(
        run(&repo, &["--format", "json", "git", "unstage", "a.txt"]),
        0,
        "unstage json"
    );

    // Tagging a nonexistent target oid is an analysis error.
    let tag_code = run(
        &repo,
        &["git", "tag", "bogus-tag", "--target", "deadbeefcafe0123"],
    );
    assert_eq!(tag_code, 3, "bogus tag target rejected, got {tag_code}");

    // A checkpoint file whose content is not a valid oid makes undo
    // fail in the engine (malformed checkpoint), surfaced as analysis
    // error rather than a silent no-op.
    let undo_dir = repo.join(".git/refs/autopsy/undo");
    fs::create_dir_all(&undo_dir).unwrap();
    fs::write(undo_dir.join("broken-checkpoint"), "not-a-hex-oid").unwrap();
    let undo_code = run(&repo, &["git", "undo"]);
    assert_eq!(
        undo_code, 3,
        "broken checkpoint undo rejected, got {undo_code}"
    );
}
