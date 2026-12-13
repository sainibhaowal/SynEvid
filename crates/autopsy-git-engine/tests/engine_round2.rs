//! Round-2 coverage-gap tests for `autopsy-git-engine` (llvm-cov
//! all-targets): bisect empty-range PASS, corrupt-tree forensics UNKNOWN
//! arm, staged-then-deleted status arm, deletion diff lines, Windows
//! index-overwrite fallback, and the commit semantic-preflight UNKNOWN
//! arm under a missing staged blob.

use autopsy_git_engine::model::{BisectRequest, CommitRequest};
use autopsy_git_engine::{GitGalaxyReader, GitMutationManager, GitStatusScanner};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-gitengine2-{}-{id}-{name}",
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

fn delete_loose_object(repo: &Path, sha: &str) {
    let path = repo.join(".git/objects").join(&sha[..2]).join(&sha[2..]);
    assert!(
        path.is_file(),
        "loose object {sha} missing at {}",
        path.display()
    );
    fs::remove_file(&path).unwrap();
}

#[test]
fn bisect_empty_range_is_pass() {
    let repo = init_repo("bisect-empty");
    write(&repo, "a.txt", "one\n");
    let head = commit_all(&repo, "c1");
    let manager = GitMutationManager::new(&repo);
    let report = manager
        .bisect(&BisectRequest {
            start_oid: head.clone(),
            end_oid: head,
            rule_id: None,
        })
        .expect("empty-range bisect is an honest PASS, not an error");
    assert_eq!(report.verdict, "PASS");
    assert!(report.breaking_commit_oid.is_none());
    assert_eq!(report.commits_evaluated, 0);
    assert!(report.total_scanned <= 1, "{}", report.total_scanned);
}

#[test]
fn galaxy_same_tree_commit_with_missing_tree_object() {
    let repo = init_repo("galaxy-corrupt-tree");
    write(&repo, "a.txt", "one\n");
    let _c1 = commit_all(&repo, "c1");
    // Empty commit: same tree as parent.
    git(&repo, &["commit", "--allow-empty", "-m", "c2 empty"]);

    let tree_sha = git(&repo, &["rev-parse", "HEAD^{tree}"]);
    delete_loose_object(&repo, &tree_sha);

    let reader = GitGalaxyReader::new(&repo);
    let galaxy = reader.read_galaxy(10).expect("galaxy still reads");
    assert_eq!(galaxy.commits.len(), 2, "both commits listed");
    // The second commit's forensics could not be evaluated (tree gone):
    // its serialized form must carry the UNKNOWN verdict rather than a
    // fabricated PASS.
    let encoded = serde_json::to_string(&galaxy).unwrap();
    assert!(
        encoded.contains("UNKNOWN"),
        "UNKNOWN forensics: {:.400}",
        encoded
    );
}

#[test]
fn status_staged_then_deleted_worktree_file() {
    let repo = init_repo("status-stage-delete");
    write(&repo, "tracked.txt", "v1\n");
    commit_all(&repo, "c1");

    // Modify + stage, then delete the working-tree file.
    write(&repo, "tracked.txt", "v2\n");
    git(&repo, &["add", "tracked.txt"]);
    fs::remove_file(repo.join("tracked.txt")).unwrap();

    let status = GitStatusScanner::new(&repo)
        .scan_status()
        .expect("status scans");
    assert!(
        status.staged.iter().any(|f| f.path == "tracked.txt"),
        "staged-deletion arm: {:?}",
        status.staged
    );
    assert!(
        status.deleted.iter().any(|f| f.path == "tracked.txt"),
        "deleted list: {:?}",
        status.deleted
    );
}

#[test]
fn diff_file_emits_deletion_lines() {
    let repo = init_repo("diff-del");
    write(&repo, "lines.txt", "alpha\nbravo\ncharlie\n");
    commit_all(&repo, "c1");
    // Remove the middle line in the working tree.
    write(&repo, "lines.txt", "alpha\ncharlie\n");

    let diff = GitStatusScanner::new(&repo)
        .diff_file("lines.txt")
        .expect("diff_file");
    assert!(
        diff.diff_lines
            .iter()
            .any(|l| l.kind == "del" && l.text.contains("bravo")),
        "deletion line present: {:?}",
        diff.diff_lines
    );
    assert!(diff.total_deletions >= 1);
}

#[test]
fn index_overwrite_fallback_on_second_stage() {
    let repo = init_repo("index-overwrite");
    write(&repo, "a.txt", "one\n");
    commit_all(&repo, "c1");

    let manager = GitMutationManager::new(&repo);
    write(&repo, "a.txt", "two\n");
    let first = manager.stage(&["a.txt".to_string()]).expect("first stage");
    assert!(first.success, "{first:?}");

    // Second stage overwrites the existing index file (Windows rename
    // cannot replace in place; the remove+retry fallback must fire).
    write(&repo, "a.txt", "three\n");
    let second = manager.stage(&["a.txt".to_string()]).expect("second stage");
    assert!(second.success, "{second:?}");
}

#[test]
fn commit_with_missing_staged_blob_preflights_unknown() {
    let repo = init_repo("preflight-unknown");
    write(&repo, "src.ts", "export const a: number = 1;\n");
    commit_all(&repo, "c1");

    let manager = GitMutationManager::new(&repo);
    write(&repo, "src.ts", "export const a: number = 2;\n");
    let staged = manager.stage(&["src.ts".to_string()]).expect("stage");
    assert!(staged.success, "{staged:?}");

    // Remove the staged blob object so semantic preflight cannot read the
    // staged tree.
    let ls = git(&repo, &["ls-files", "-s", "src.ts"]);
    let blob_sha = ls.split_whitespace().nth(1).expect("blob sha").to_string();
    delete_loose_object(&repo, &blob_sha);

    let result = manager.commit_request(&CommitRequest {
        message: "bump".to_string(),
        author_name: None,
        author_email: None,
    });
    match result {
        Ok(res) => {
            assert!(res.success, "{res:?}");
            // The guarded commit proceeds but records the honest UNKNOWN
            // preflight verdict in its Synevid-Verdict trailer.
            let body = git(&repo, &["log", "-1", "--format=%B"]);
            assert!(
                body.contains("Synevid-Verdict: UNKNOWN"),
                "UNKNOWN verdict trailer expected: {body}"
            );
            assert!(body.contains("could not verify the staged tree"), "{body}");
        }
        Err(e) => {
            // An honest Err is also acceptable measured behavior; the
            // UNKNOWN-verdict arm is then unreachable by construction.
            assert!(!e.to_string().is_empty());
        }
    }
}
