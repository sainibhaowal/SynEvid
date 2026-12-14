//! Round-7 singles for `autopsy-git-engine` mutation paths: checkout
//! Io arms (remove/write/mkdir blocked by directories/files), unsafe
//! historical tree paths, commit/revert WARN preflight trailers,
//! tag-dir blockage, branch-switch HEAD/ref write failures, undo
//! branch-restore failures, and revert conflict results.

use autopsy_git_engine::GitMutationManager;
use autopsy_git_engine::model::{RevertRequest, TagRequest};
use autopsy_temporal::git::GitError;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-gitengine7-{}-{id}-{name}",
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

fn manager(repo: &Path) -> GitMutationManager {
    GitMutationManager::new(repo)
}

fn write_checkpoint(repo: &Path, name: &str, json: &str) {
    let dir = repo.join(".git/refs/autopsy/undo");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(name), json).unwrap();
}

fn assert_io(err: &GitError) {
    assert!(
        format!("{err:?}").contains("Io"),
        "expected Io git error, got {err:?}"
    );
}

#[test]
fn commit_with_breaking_change_gets_warn_trailer() {
    let repo = init_repo("commit-warn");
    write(
        &repo,
        "src/api.ts",
        "export function fetchCount(): string { return \"1\"; }\n",
    );
    commit_all(&repo, "c1");
    write(
        &repo,
        "src/api.ts",
        "export function fetchCount(): boolean { return true; }\n",
    );
    let m = manager(&repo);
    m.stage(&["src/api.ts".to_string()]).expect("stage");
    let res = m.commit("break it", None, None).expect("commit succeeds");
    assert!(res.success, "{res:?}");
    let body = git(&repo, &["log", "-1", "--format=%B"]);
    assert!(
        body.contains("Synevid-Verdict: WARN"),
        "WARN preflight trailer: {body}"
    );
    assert!(body.contains("broken contracts"), "{body}");
}

#[test]
fn revert_to_breaking_state_gets_warn_trailer() {
    // c1 good (string), c2 breaks (boolean, committed via raw git),
    // c3 fixes (string). Reverting c3 re-breaks: WARN trailer.
    let repo = init_repo("revert-warn");
    write(
        &repo,
        "src/api.ts",
        "export function fetchCount(): string { return \"1\"; }\n",
    );
    commit_all(&repo, "c1 good");
    write(
        &repo,
        "src/api.ts",
        "export function fetchCount(): boolean { return true; }\n",
    );
    commit_all(&repo, "c2 broken");
    write(
        &repo,
        "src/api.ts",
        "export function fetchCount(): string { return \"2\"; }\n",
    );
    let c3 = commit_all(&repo, "c3 fixed");
    let res = manager(&repo)
        .revert(&RevertRequest { commit_oid: c3 })
        .expect("revert succeeds");
    assert!(res.success, "{res:?}");
    let body = git(&repo, &["log", "-1", "--format=%B"]);
    assert!(
        body.contains("Synevid-Verdict: WARN") || body.contains("broken contracts"),
        "revert WARN trailer: {body}"
    );
}

#[test]
fn revert_conflict_result_is_reported_not_error() {
    let repo = init_repo("revert-conflict");
    write(&repo, "a.txt", "one\n");
    commit_all(&repo, "c1");
    write(&repo, "a.txt", "two\n");
    let c2 = commit_all(&repo, "c2");
    // Working tree diverges from c2 on the same lines.
    write(&repo, "a.txt", "three\n");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c3 diverged"]);
    let res = manager(&repo)
        .revert(&RevertRequest { commit_oid: c2 })
        .expect("conflict is a result, not an error");
    assert!(!res.success, "{res:?}");
    assert_eq!(res.status, "conflict", "{res:?}");
}

#[test]
fn checkout_write_blocked_by_directory_is_io() {
    // Undo to c2 whose tree has a.txt; working a.txt replaced by a dir.
    let repo = init_repo("checkout-write-blocked");
    write(&repo, "a.txt", "one\n");
    commit_all(&repo, "c1");
    write(&repo, "a.txt", "two\n");
    let c2 = commit_all(&repo, "c2");
    fs::remove_file(repo.join("a.txt")).unwrap();
    fs::create_dir_all(repo.join("a.txt")).unwrap();
    write_checkpoint(
        &repo,
        "crafted1",
        &format!(
            r#"{{"target_oid":"{c2}","head_ref":"refs/heads/main","branch_path":null,"branch_oid":null}}"#
        ),
    );
    let err = manager(&repo).undo().expect_err("checkout write must fail");
    assert_io(&err);
}

#[test]
fn checkout_mkdir_blocked_by_file_is_io() {
    // Undo to c2 whose tree has sub/b.txt; working `sub` is a file.
    let repo = init_repo("checkout-mkdir-blocked");
    write(&repo, "a.txt", "one\n");
    commit_all(&repo, "c1");
    write(&repo, "sub/b.txt", "nested\n");
    let c2 = commit_all(&repo, "c2");
    fs::remove_dir_all(repo.join("sub")).unwrap();
    fs::write(repo.join("sub"), "blocker").unwrap();
    write_checkpoint(
        &repo,
        "crafted1",
        &format!(
            r#"{{"target_oid":"{c2}","head_ref":"refs/heads/main","branch_path":null,"branch_oid":null}}"#
        ),
    );
    let err = manager(&repo).undo().expect_err("checkout mkdir must fail");
    assert_io(&err);
}

#[test]
fn checkout_remove_blocked_by_directory_is_io() {
    // Undo to c1 (no a.txt) while HEAD is c2 (has a.txt as a directory).
    let repo = init_repo("checkout-remove-blocked");
    write(&repo, "keep.txt", "keep\n");
    let c1 = commit_all(&repo, "c1");
    write(&repo, "a.txt", "new\n");
    commit_all(&repo, "c2");
    fs::remove_file(repo.join("a.txt")).unwrap();
    fs::create_dir_all(repo.join("a.txt")).unwrap();
    write_checkpoint(
        &repo,
        "crafted1",
        &format!(
            r#"{{"target_oid":"{c1}","head_ref":"refs/heads/main","branch_path":null,"branch_oid":null}}"#
        ),
    );
    let err = manager(&repo)
        .undo()
        .expect_err("checkout remove must fail");
    assert_io(&err);
}

#[test]
fn unsafe_historical_tree_path_is_rejected_on_checkout() {
    let repo = init_repo("unsafe-tree");
    write(&repo, "a.txt", "one\n");
    commit_all(&repo, "c1");
    let blob = git(&repo, &["rev-parse", "HEAD:a.txt"]);
    let blob_bytes: Vec<u8> = (0..40)
        .step_by(2)
        .map(|i| u8::from_str_radix(&blob[i..i + 2], 16).unwrap())
        .collect();
    assert_eq!(blob_bytes.len(), 20);
    // Hand-built tree object with a traversal entry name.
    let mut tree_bytes: Vec<u8> = b"100644 ../evil\0".to_vec();
    tree_bytes.extend_from_slice(&blob_bytes);
    let mut child = Command::new("git")
        .args(["hash-object", "-t", "tree", "-w", "--literally", "--stdin"])
        .current_dir(&repo)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("hash-object runnable");
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(&tree_bytes)
        .unwrap();
    let out = child.wait_with_output().expect("hash-object wait");
    assert!(out.status.success(), "tree written");
    let tree_oid = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let evil_commit = git(&repo, &["commit-tree", &tree_oid, "-m", "evil tree"]);
    write_checkpoint(
        &repo,
        "crafted1",
        &format!(
            r#"{{"target_oid":"{evil_commit}","head_ref":"refs/heads/main","branch_path":null,"branch_oid":null}}"#
        ),
    );
    let err = manager(&repo)
        .undo()
        .expect_err("unsafe tree path rejected");
    match &err {
        GitError::Malformed(m) => {
            assert!(m.contains("unsafe"), "unsafe path named: {m}");
        }
        other => panic!("expected Malformed unsafe path, got {other:?}"),
    }
}

#[test]
fn tag_with_tags_dir_blocked_by_file_is_io() {
    let repo = init_repo("tag-blocked");
    write(&repo, "a.txt", "one\n");
    commit_all(&repo, "c1");
    let tags_dir = repo.join(".git/refs/tags");
    let _ = fs::remove_dir_all(&tags_dir);
    fs::write(&tags_dir, "blocker").unwrap();
    let err = manager(&repo)
        .tag(&TagRequest {
            tag_name: "v1".to_string(),
            target_oid: None,
            message: None,
            action: Some("create".to_string()),
        })
        .expect_err("tags dir blocked");
    assert_io(&err);
}

#[test]
fn branch_switch_head_and_ref_write_failures() {
    // HEAD as a directory: update_head's symbolic-ref write fails.
    let repo = init_repo("switch-head-blocked");
    write(&repo, "a.txt", "one\n");
    commit_all(&repo, "c1");
    git(&repo, &["checkout", "-b", "feature"]);
    git(&repo, &["checkout", "main"]);
    let head = repo.join(".git/HEAD");
    fs::remove_file(&head).unwrap();
    fs::create_dir_all(&head).unwrap();
    match manager(&repo).branch("feature", "switch") {
        Err(e) => assert_io(&e),
        Ok(res) => panic!("switch with HEAD dir must fail, got {res:?}"),
    }

    // Target branch ref as a directory: update_head's ref write fails.
    let repo = init_repo("switch-ref-blocked");
    write(&repo, "a.txt", "one\n");
    commit_all(&repo, "c1");
    git(&repo, &["checkout", "-b", "feature"]);
    git(&repo, &["checkout", "main"]);
    let feature_ref = repo.join(".git/refs/heads/feature");
    fs::remove_file(&feature_ref).unwrap();
    fs::create_dir_all(&feature_ref).unwrap();
    match manager(&repo).branch("feature", "switch") {
        Err(e) => assert_io(&e),
        Ok(res) => panic!("switch with ref dir must fail, got {res:?}"),
    }
}

#[test]
fn undo_branch_restore_write_and_parent_failures() {
    // branch_oid present but branch_file is a directory: write fails.
    let repo = init_repo("undo-branch-write");
    write(&repo, "a.txt", "one\n");
    let c1 = commit_all(&repo, "c1");
    let branch_file = repo.join(".git/refs/heads/restore-me");
    fs::create_dir_all(&branch_file).unwrap();
    write_checkpoint(
        &repo,
        "crafted1",
        &format!(
            r#"{{"target_oid":"{c1}","head_ref":"refs/heads/main","branch_path":"refs/heads/restore-me","branch_oid":"{c1}"}}"#
        ),
    );
    let err = manager(&repo)
        .undo()
        .expect_err("branch restore write fails");
    assert_io(&err);

    // branch parent components blocked by a regular file: mkdir fails.
    let repo = init_repo("undo-branch-parent");
    write(&repo, "a.txt", "one\n");
    let c1 = commit_all(&repo, "c1");
    fs::write(repo.join(".git/refs/heads/blocked"), "blocker").unwrap();
    write_checkpoint(
        &repo,
        "crafted1",
        &format!(
            r#"{{"target_oid":"{c1}","head_ref":"refs/heads/main","branch_path":"refs/heads/blocked/sub","branch_oid":"{c1}"}}"#
        ),
    );
    let err = manager(&repo)
        .undo()
        .expect_err("branch restore mkdir fails");
    assert_io(&err);

    // branch_oid null and branch_file is a directory: remove fails.
    let repo = init_repo("undo-branch-remove");
    write(&repo, "a.txt", "one\n");
    let c1 = commit_all(&repo, "c1");
    let branch_file = repo.join(".git/refs/heads/restore-me");
    fs::create_dir_all(&branch_file).unwrap();
    write_checkpoint(
        &repo,
        "crafted1",
        &format!(
            r#"{{"target_oid":"{c1}","head_ref":"refs/heads/main","branch_path":"refs/heads/restore-me","branch_oid":null}}"#
        ),
    );
    let err = manager(&repo)
        .undo()
        .expect_err("branch restore remove fails");
    assert_io(&err);
}
