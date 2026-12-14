//! Round-5 mutation-manager gaps: successful merges (PASS/UNKNOWN
//! preflight trailers, detached HEAD), checkout file deletion and
//! unsafe-tree refusal, branch-switch happy path and ref Io arms,
//! revert-of-root, bisect PASS/coverage-rule arms, commit trailer
//! verdicts (WARN), no-index and detached commits, tag/unstage arms,
//! and undo checkpoint restore variants (branch_oid, index snapshot,
//! legacy no-snapshot, stale snapshot cleanup).

use autopsy_git_engine::GitMutationManager;
use autopsy_git_engine::model::{
    BisectRequest, BranchRequest, CheckoutRequest, CommitRequest, MergeRequest, RevertRequest,
    TagRequest,
};
use autopsy_temporal::git::{GitError, ObjectId};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-gitengine5-{}-{id}-{name}",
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

fn git_raw(repo: &Path, args: &[&str]) -> String {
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
    String::from_utf8_lossy(&out.stdout).into_owned()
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

/* ---------------- merge ---------------- */

#[test]
fn merge_happy_path_pass_trailer_and_detached_head() {
    let repo = init_repo("merge-happy");
    write(
        &repo,
        "src/main.ts",
        "import { helper } from './util';\nexport function entry(): number { return helper(); }\n",
    );
    // util must exist in base for the import to be meaningful, but the
    // merged-in file is a second new TS file added only on the branch.
    write(
        &repo,
        "src/util.ts",
        "export function helper(): number { return 1; }\n",
    );
    commit_all(&repo, "base");
    git(&repo, &["checkout", "-b", "feature"]);
    write(
        &repo,
        "src/extra.ts",
        "export function extra(): number { return 2; }\n",
    );
    commit_all(&repo, "feature work");
    git(&repo, &["checkout", "main"]);

    let m = manager(&repo);
    let res = m
        .merge(&MergeRequest {
            source_branch: "feature".to_string(),
            strategy: None,
        })
        .expect("merge succeeds");
    assert!(res.success, "{res:?}");
    assert!(res.undo_checkpoint_id.is_some(), "{res:?}");
    assert!(
        repo.join("src/extra.ts").is_file(),
        "merged file materialized"
    );
    let parents = git(&repo, &["rev-list", "--parents", "-n", "1", "HEAD"]);
    assert_eq!(
        parents.split_whitespace().count(),
        3,
        "merge commit has 2 parents: {parents}"
    );
    let msg = git_raw(&repo, &["log", "-1", "--format=%B"]);
    assert!(msg.contains("Merge branch 'feature'"), "{msg}");
    assert!(msg.contains("Synevid-Verdict: PASS"), "{msg}");

    // Detached-HEAD merge: HEAD file itself is advanced.
    let repo2 = init_repo("merge-detached");
    write(
        &repo2,
        "a.ts",
        "export function a(): number { return 1; }\n",
    );
    let base = commit_all(&repo2, "base");
    git(&repo2, &["checkout", "-b", "feature"]);
    write(
        &repo2,
        "b.ts",
        "export function b(): number { return 2; }\n",
    );
    commit_all(&repo2, "feat");
    git(&repo2, &["checkout", &base]); // detach at base
    let res = manager(&repo2)
        .merge(&MergeRequest {
            source_branch: "refs/heads/feature".to_string(),
            strategy: None,
        })
        .expect("detached merge");
    assert!(res.success, "{res:?}");
    let head_file = fs::read_to_string(repo2.join(".git/HEAD")).unwrap();
    assert_eq!(
        head_file.trim(),
        res.new_commit_oid.as_deref().unwrap(),
        "detached HEAD advanced in place"
    );
    assert!(repo2.join("b.ts").is_file());
}

#[test]
fn merge_unknown_preflight_trailer_and_dirty_refusal() {
    let repo = init_repo("merge-unknown");
    write(&repo, "a.ts", "export function a(): number { return 1; }\n");
    commit_all(&repo, "base");
    git(&repo, &["checkout", "-b", "feature"]);
    write(&repo, "notes.xyz", "plain text payload\n");
    commit_all(&repo, "add xyz");
    git(&repo, &["checkout", "main"]);
    let m = manager(&repo);
    let res = m
        .merge(&MergeRequest {
            source_branch: "feature".to_string(),
            strategy: None,
        })
        .expect("merge runs");
    assert!(res.success, "{res:?}");
    let msg = git_raw(&repo, &["log", "-1", "--format=%B"]);
    assert!(
        msg.contains("Synevid-Verdict: UNKNOWN"),
        "unmodelled .xyz file must not claim PASS: {msg}"
    );

    // Dirty worktree refuses a merge (after the undo checkpoint is taken).
    let repo2 = init_repo("merge-dirty");
    write(
        &repo2,
        "a.ts",
        "export function a(): number { return 1; }\n",
    );
    commit_all(&repo2, "base");
    git(&repo2, &["checkout", "-b", "feature"]);
    write(
        &repo2,
        "b.ts",
        "export function b(): number { return 2; }\n",
    );
    commit_all(&repo2, "feat");
    git(&repo2, &["checkout", "main"]);
    write(
        &repo2,
        "a.ts",
        "export function a(): number { return 99; }\n",
    );
    let err = manager(&repo2)
        .merge(&MergeRequest {
            source_branch: "feature".to_string(),
            strategy: None,
        })
        .expect_err("dirty merge refused");
    assert!(err.to_string().contains("ERR-GIT-204"), "{err}");
}

/* ---------------- checkout ---------------- */

#[test]
fn checkout_deletes_removed_files_and_refuses_unsafe_tree() {
    let repo = init_repo("checkout-rm");
    write(&repo, "a.txt", "a\n");
    let c1 = commit_all(&repo, "c1");
    write(&repo, "b.txt", "b\n");
    commit_all(&repo, "c2 adds b");
    let m = manager(&repo);
    let res = m
        .checkout(&CheckoutRequest {
            target: c1.clone(),
            detach: Some(true),
        })
        .expect("checkout c1");
    assert!(res.success, "{res:?}");
    assert!(
        !repo.join("b.txt").exists(),
        "file absent in target tree is removed"
    );
    assert_eq!(fs::read_to_string(repo.join("a.txt")).unwrap(), "a\n");

    // Hand-built tree whose single entry is named "..": checkout must
    // refuse it as unsafe instead of writing outside the worktree.
    let repo2 = init_repo("checkout-unsafe");
    write(&repo2, "a.txt", "a\n");
    let c1 = commit_all(&repo2, "c1");
    let blob_hex = git(&repo2, &["rev-parse", "HEAD:a.txt"]);
    let blob = ObjectId::from_hex(&blob_hex).expect("blob id");
    let mut tree_bytes = b"100644 ..\0".to_vec();
    tree_bytes.extend_from_slice(&blob.0);
    let evil_tree = hash_object_literal(&repo2, "tree", &tree_bytes);
    let content = format!(
        "tree {evil_tree}\nparent {c1}\nauthor T <t@t> 1700000000 +0000\ncommitter T <t@t> 1700000000 +0000\n\nevil\n"
    );
    let evil_commit = hash_object_literal(&repo2, "commit", content.as_bytes());
    let err = manager(&repo2)
        .checkout(&CheckoutRequest {
            target: evil_commit,
            detach: Some(true),
        })
        .expect_err("unsafe tree checkout refused");
    assert!(
        err.to_string().contains("unsafe historical tree path"),
        "{err}"
    );
}

#[test]
fn checkout_ref_io_and_garbage_oid_arms() {
    let repo = init_repo("checkout-ref-arms");
    write(&repo, "a.txt", "a\n");
    commit_all(&repo, "c1");
    let m = manager(&repo);

    // Branch path exists as a directory: reading it surfaces Io.
    fs::create_dir_all(repo.join(".git/refs/heads/blockedbr")).unwrap();
    let err = m
        .checkout(&CheckoutRequest {
            target: "blockedbr".to_string(),
            detach: None,
        })
        .expect_err("dir-as-branch-ref");
    assert!(matches!(err, GitError::Io { .. }), "{err:?}");

    // Branch file with non-hex content: Malformed Invalid branch OID.
    fs::write(repo.join(".git/refs/heads/badbr"), "zzzz\n").unwrap();
    let err = m
        .checkout(&CheckoutRequest {
            target: "badbr".to_string(),
            detach: None,
        })
        .expect_err("garbage branch oid");
    assert!(err.to_string().contains("Invalid branch OID"), "{err}");
}

#[test]
fn checkout_with_no_head_has_no_undo_checkpoint() {
    let repo = init_repo("checkout-nohead");
    write(&repo, "a.txt", "v1\n");
    let c1 = commit_all(&repo, "c1");
    // Unborn HEAD + no index + empty worktree: clean per the scanner,
    // and there is no HEAD oid to snapshot an undo checkpoint from.
    let _ = fs::remove_file(repo.join(".git/index"));
    fs::remove_file(repo.join("a.txt")).unwrap();
    fs::write(repo.join(".git/HEAD"), "ref: refs/heads/unborn\n").unwrap();
    let res = manager(&repo)
        .checkout(&CheckoutRequest {
            target: c1.clone(),
            detach: Some(true),
        })
        .expect("checkout from unborn HEAD");
    assert!(res.success, "{res:?}");
    assert_eq!(res.undo_checkpoint_id, None, "{res:?}");
    assert_eq!(fs::read_to_string(repo.join("a.txt")).unwrap(), "v1\n");
    assert_eq!(
        fs::read_to_string(repo.join(".git/HEAD")).unwrap().trim(),
        c1
    );
}

fn hash_object_literal(repo: &Path, kind: &str, bytes: &[u8]) -> String {
    let mut proc = Command::new("git")
        .args(["hash-object", "-w", "-t", kind, "--literally", "--stdin"])
        .current_dir(repo)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("hash-object");
    proc.stdin.as_mut().unwrap().write_all(bytes).unwrap();
    let out = proc.wait_with_output().expect("wait");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/* ---------------- revert ---------------- */

#[test]
fn revert_root_commit_and_ref_write_io() {
    let repo = init_repo("revert-root");
    write(&repo, "a.txt", "only\n");
    let c1 = commit_all(&repo, "root only");
    let res = manager(&repo)
        .revert(&RevertRequest { commit_oid: c1 })
        .expect("revert root");
    assert!(res.success, "{res:?}");
    assert!(
        !repo.join("a.txt").exists(),
        "reverting the root removes its file"
    );

    // Ref path replaced by a directory: revert computes and checks out,
    // then advancing the branch ref surfaces Io.
    let repo2 = init_repo("revert-ref-io");
    write(&repo2, "a.txt", "1\n");
    commit_all(&repo2, "c1");
    write(&repo2, "a.txt", "2\n");
    let c2 = commit_all(&repo2, "c2");
    let ref_path = repo2.join(".git/refs/heads/main");
    fs::remove_file(&ref_path).unwrap();
    fs::create_dir_all(&ref_path).unwrap();
    let err = manager(&repo2)
        .revert(&RevertRequest { commit_oid: c2 })
        .expect_err("ref write Io");
    assert!(matches!(err, GitError::Io { .. }), "{err:?}");
}

/* ---------------- bisect ---------------- */

#[test]
fn bisect_final_commit_clean_is_pass_and_coverage_rule_flags_binary() {
    let repo = init_repo("bisect-pass");
    write(
        &repo,
        "src.ts",
        "export function add(a: number): number { return a; }\n",
    );
    let c1 = commit_all(&repo, "c1");
    write(
        &repo,
        "src.ts",
        "export function add(a: number, b: number): number { return a + b; }\n",
    );
    commit_all(&repo, "c2 signature");
    write(
        &repo,
        "src.ts",
        "export function add(a: number, b: number): number { return a + b + 1; }\n",
    );
    let c3 = commit_all(&repo, "c3 body only");
    let report = manager(&repo)
        .bisect(&BisectRequest {
            start_oid: c1,
            end_oid: c3,
            rule_id: None,
        })
        .expect("bisect runs");
    assert_eq!(report.verdict, "PASS", "{report:?}");
    assert_eq!(report.breaking_commit_oid, None, "{report:?}");

    let repo2 = init_repo("bisect-coverage");
    write(
        &repo2,
        "src.ts",
        "export function a(): number { return 1; }\n",
    );
    let c1 = commit_all(&repo2, "c1");
    fs::write(repo2.join("bin.dat"), [0xff_u8, 0xfe, 0x00]).unwrap();
    let c2 = commit_all(&repo2, "c2 binary appears");
    write(
        &repo2,
        "src.ts",
        "export function a(): number { return 2; }\n",
    );
    let c3 = commit_all(&repo2, "c3 body");
    let report = manager(&repo2)
        .bisect(&BisectRequest {
            start_oid: c1,
            end_oid: c3,
            rule_id: Some("coverage".to_string()),
        })
        .expect("coverage bisect runs");
    assert_eq!(
        report.breaking_commit_oid.as_deref(),
        Some(c2.as_str()),
        "first coverage-degrading commit: {report:?}"
    );
    assert_eq!(report.verdict, "FAIL", "{report:?}");
}

/* ---------------- commit ---------------- */

#[test]
fn commit_warn_trailer_on_breaking_staged_change() {
    let repo = init_repo("commit-warn");
    write(
        &repo,
        "api.ts",
        "export function fetchCount(): number { return 1; }\n",
    );
    commit_all(&repo, "c1");
    write(
        &repo,
        "api.ts",
        "export function fetchCount(): string { return \"1\"; }\n",
    );
    let m = manager(&repo);
    m.stage(&["api.ts".to_string()]).expect("stage");
    let res = m
        .commit_request(&CommitRequest {
            message: "break the contract".to_string(),
            author_name: None,
            author_email: None,
        })
        .expect("commit runs");
    assert!(res.success, "{res:?}");
    let msg = git_raw(&repo, &["log", "-1", "--format=%B"]);
    assert!(msg.contains("Synevid-Verdict: WARN"), "{msg}");
}

#[test]
fn commit_no_index_paths_and_detached_head() {
    // Existing HEAD, no index file: tree falls back to the parent tree.
    let repo = init_repo("commit-noindex");
    write(&repo, "a.txt", "a\n");
    commit_all(&repo, "c1");
    let tree_before = git(&repo, &["rev-parse", "HEAD^{tree}"]);
    fs::remove_file(repo.join(".git/index")).unwrap();
    let res = manager(&repo)
        .commit("empty-tree commit", None, None)
        .expect("commit without index");
    assert!(res.success, "{res:?}");
    assert_eq!(git(&repo, &["rev-parse", "HEAD^{tree}"]), tree_before);

    // No HEAD and no index: initial root commit over the empty tree.
    let repo2 = init_repo("commit-root-noindex");
    write(
        &repo2,
        "a.ts",
        "export function a(): number { return 1; }\n",
    );
    let _ = fs::remove_file(repo2.join(".git/index"));
    let res = manager(&repo2)
        .commit("root via manager", None, None)
        .expect("root commit");
    assert!(res.success, "{res:?}");
    assert_eq!(
        git(&repo2, &["ls-tree", "HEAD"]),
        "",
        "nothing staged, empty tree"
    );
    let msg = git_raw(&repo2, &["log", "-1", "--format=%B"]);
    assert!(msg.contains("initial repository commit"), "{msg}");

    // Detached HEAD: the HEAD file itself advances, main does not move.
    let repo3 = init_repo("commit-detached");
    write(&repo3, "a.txt", "1\n");
    let c1 = commit_all(&repo3, "c1");
    git(&repo3, &["checkout", &c1]);
    write(&repo3, "a.txt", "2\n");
    let m = manager(&repo3);
    m.stage(&["a.txt".to_string()]).expect("stage");
    let res = m.commit("detached commit", None, None).expect("commit");
    assert!(res.success, "{res:?}");
    assert_eq!(
        fs::read_to_string(repo3.join(".git/HEAD")).unwrap().trim(),
        res.new_commit_oid.as_deref().unwrap()
    );
    assert_eq!(git(&repo3, &["rev-parse", "main"]), c1);
}

/* ---------------- stage / unstage / tag ---------------- */

#[test]
fn stage_unchanged_directory_and_deleted_paths() {
    let repo = init_repo("stage-paths");
    write(&repo, "a.txt", "a\n");
    write(&repo, "src/code.ts", "export const x = 1;\n");
    commit_all(&repo, "c1");
    let m = manager(&repo);

    // Staging an unchanged tracked file reuses the existing blob object.
    let res = m.stage(&["a.txt".to_string()]).expect("stage unchanged");
    assert!(res.success, "{res:?}");

    // A directory path is refused, not silently skipped.
    let err = m.stage(&["src".to_string()]).expect_err("stage directory");
    assert!(err.to_string().contains("cannot stage non-file"), "{err}");

    // A vanished tracked path stages its deletion (index entry removed).
    fs::remove_file(repo.join("a.txt")).unwrap();
    let res = m.stage(&["a.txt".to_string()]).expect("stage deletion");
    assert!(res.success, "{res:?}");
    assert_eq!(git(&repo, &["ls-files"]), "src/code.ts");
}

#[test]
fn unstage_restores_head_and_unstage_all() {
    let repo = init_repo("unstage-restore");
    write(&repo, "a.txt", "head\n");
    write(&repo, "b.txt", "head-b\n");
    commit_all(&repo, "c1");
    let m = manager(&repo);

    let err = m
        .unstage(&["../evil".to_string()])
        .expect_err("unsafe unstage path");
    assert!(err.to_string().contains("unsafe"), "{err}");

    write(&repo, "a.txt", "staged\n");
    m.stage(&["a.txt".to_string()]).expect("stage a");
    assert_eq!(git(&repo, &["show", ":a.txt"]), "staged");
    m.unstage(&["a.txt".to_string()]).expect("unstage a");
    assert_eq!(
        git(&repo, &["show", ":a.txt"]),
        "head",
        "unstage restores the HEAD index entry, worktree untouched"
    );
    assert_eq!(fs::read_to_string(repo.join("a.txt")).unwrap(), "staged\n");

    m.stage(&["a.txt".to_string(), "b.txt".to_string()])
        .expect("stage both");
    let res = m.unstage_all().expect("unstage all");
    assert!(res.success && res.action == "unstage_all", "{res:?}");
    assert_eq!(git(&repo, &["diff", "--cached", "--name-only"]), "");
}

#[test]
fn tag_delete_on_empty_repo_and_tag_write_io() {
    let empty = init_repo("tag-delete-empty");
    let res = manager(&empty)
        .tag(&TagRequest {
            tag_name: "ghost".to_string(),
            target_oid: None,
            message: None,
            action: Some("delete".to_string()),
        })
        .expect("delete outcome on empty repo");
    assert!(res.success && res.action == "tag_delete", "{res:?}");
    assert_eq!(res.undo_checkpoint_id, None, "{res:?}");

    let repo = init_repo("tag-write-io");
    write(&repo, "a.txt", "a\n");
    commit_all(&repo, "c1");
    fs::create_dir_all(repo.join(".git/refs/tags/blockedtag")).unwrap();
    let err = manager(&repo)
        .tag(&TagRequest {
            tag_name: "blockedtag".to_string(),
            target_oid: None,
            message: None,
            action: Some("create".to_string()),
        })
        .expect_err("tag ref is a directory");
    assert!(matches!(err, GitError::Io { .. }), "{err:?}");
}

/* ---------------- branch switch ---------------- */

#[test]
fn branch_switch_happy_and_ref_arms() {
    let repo = init_repo("branch-switch-happy");
    write(&repo, "a.ts", "export function v(): number { return 1; }\n");
    commit_all(&repo, "c1");
    git(&repo, &["checkout", "-b", "feature"]);
    write(&repo, "a.ts", "export function v(): number { return 2; }\n");
    commit_all(&repo, "c2");
    git(&repo, &["checkout", "main"]);
    let m = manager(&repo);
    let pre = autopsy_git_engine::GitStatusScanner::new(&repo)
        .scan_status()
        .expect("pre-switch scan");
    assert!(pre.is_clean, "pre-switch status must be clean: {pre:?}");
    let res = m.branch("feature", "switch").expect("switch");
    assert!(res.success && res.action == "branch_switch", "{res:?}");
    assert_eq!(
        fs::read_to_string(repo.join("a.ts")).unwrap(),
        "export function v(): number { return 2; }\n"
    );
    assert_eq!(
        fs::read_to_string(repo.join(".git/HEAD")).unwrap().trim(),
        "ref: refs/heads/feature"
    );

    m.branch("main", "switch").expect("switch back");

    // Garbage OID in the branch ref file.
    fs::write(repo.join(".git/refs/heads/badsw"), "zzzz\n").unwrap();
    let err = m.branch("badsw", "switch").expect_err("garbage branch oid");
    assert!(err.to_string().contains("Invalid branch OID"), "{err}");

    // Branch ref path is a directory.
    fs::create_dir_all(repo.join(".git/refs/heads/blockedsw")).unwrap();
    let err = m.branch("blockedsw", "switch").expect_err("dir branch ref");
    assert!(matches!(err, GitError::Io { .. }), "{err:?}");

    // Nested branch creation makes parent directories.
    let res = manager(&repo)
        .branch("deep/nested", "create")
        .expect("nested create");
    assert!(res.success, "{res:?}");
    assert!(repo.join(".git/refs/heads/deep/nested").is_file());
}

/* ---------------- undo variants ---------------- */

#[test]
fn undo_switch_restores_head_branch_and_index_snapshot() {
    let repo = init_repo("undo-switch");
    write(&repo, "a.ts", "export function v(): number { return 1; }\n");
    let c1 = commit_all(&repo, "c1");
    git(&repo, &["checkout", "-b", "feature"]);
    write(&repo, "a.ts", "export function v(): number { return 2; }\n");
    let c2 = commit_all(&repo, "c2");
    git(&repo, &["checkout", "main"]);
    let m = manager(&repo);
    m.branch("feature", "switch").expect("switch to feature");
    assert_eq!(
        fs::read_to_string(repo.join("a.ts")).unwrap(),
        "export function v(): number { return 2; }\n"
    );

    let res = m.undo().expect("undo switch");
    assert!(res.success, "{res:?}");
    assert_eq!(
        fs::read_to_string(repo.join(".git/HEAD")).unwrap().trim(),
        "ref: refs/heads/main",
        "HEAD ref restored"
    );
    assert_eq!(
        fs::read_to_string(repo.join("a.ts")).unwrap(),
        "export function v(): number { return 1; }\n"
    );
    assert_eq!(
        fs::read_to_string(repo.join(".git/refs/heads/main"))
            .unwrap()
            .trim(),
        c1
    );
    assert_eq!(
        fs::read_to_string(repo.join(".git/refs/heads/feature"))
            .unwrap()
            .trim(),
        c2,
        "branch_oid in the checkpoint re-writes the feature ref"
    );

    // Index snapshot restore: stage a change, then undo a branch create;
    // the index must go back to the checkpointed bytes.
    let repo2 = init_repo("undo-index-snapshot");
    write(&repo2, "a.txt", "v1\n");
    commit_all(&repo2, "c1");
    let m2 = manager(&repo2);
    m2.branch("featundo", "create").expect("create");
    write(&repo2, "a.txt", "v2-staged\n");
    m2.stage(&["a.txt".to_string()]).expect("stage v2");
    assert_eq!(git(&repo2, &["show", ":a.txt"]), "v2-staged");
    let res = m2.undo().expect("undo branch create");
    assert!(res.success, "{res:?}");
    assert!(!repo2.join(".git/refs/heads/featundo").exists());
    assert_eq!(
        git(&repo2, &["show", ":a.txt"]),
        "v1",
        "checkpointed index snapshot restored"
    );
}

#[test]
fn undo_legacy_checkpoint_without_snapshot_removes_index() {
    let repo = init_repo("undo-legacy-noindex");
    write(&repo, "a.txt", "v1\n");
    let c1 = commit_all(&repo, "c1");
    write(&repo, "a.txt", "v2\n");
    commit_all(&repo, "c2");
    // Hand-written legacy plain-hex checkpoint, no .index snapshot beside it.
    let undo_dir = repo.join(".git/refs/autopsy/undo");
    fs::create_dir_all(&undo_dir).unwrap();
    fs::write(undo_dir.join("legacy9"), format!("{c1}\n")).unwrap();
    assert!(repo.join(".git/index").exists());
    let res = manager(&repo).undo().expect("legacy undo");
    assert!(res.success, "{res:?}");
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]), c1);
    assert!(
        !repo.join(".git/index").exists(),
        "no snapshot beside a legacy checkpoint -> index removed"
    );
}

#[test]
fn undo_checkpoint_creation_removes_stale_index_snapshot() {
    let repo = init_repo("undo-stale-snapshot");
    write(&repo, "a.txt", "v1\n");
    let c1 = commit_all(&repo, "c1");
    fs::remove_file(repo.join(".git/index")).unwrap();
    // Deterministic checkpoint id for (HEAD=c1, ref=main, empty index).
    let index_hash = blake3::hash(b"empty-git-index").to_hex().to_string();
    let id = blake3::hash(format!("undo\0{c1}\0refs/heads/main\0{index_hash}\0\0").as_bytes())
        .to_hex()
        .chars()
        .take(24)
        .collect::<String>();
    let undo_dir = repo.join(".git/refs/autopsy/undo");
    fs::create_dir_all(&undo_dir).unwrap();
    let stale = undo_dir.join(format!("{id}.index"));
    fs::write(&stale, b"stale-junk").unwrap();

    let res = manager(&repo)
        .commit("trigger checkpoint", None, None)
        .expect("commit runs");
    assert!(res.success, "{res:?}");
    assert!(
        !stale.exists(),
        "stale snapshot for the same checkpoint id is removed when no index exists"
    );
    let _ = BTreeMap::<String, String>::new();
    let _ = ObjectId::from_hex(&c1).unwrap();
    let _ = BranchRequest {
        branch_name: "x".to_string(),
        action: "create".to_string(),
    };
}
