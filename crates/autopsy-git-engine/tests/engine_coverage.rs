//! Coverage-gap tests for `autopsy-git-engine` (llvm-cov all-targets:
//! mutation.rs ~63%, reader.rs ~57% per-crate before this batch):
//! hunk staging validation, tag/merge/checkout/revert refusal paths,
//! branch lifecycle, undo checkpoint variants, bisect ancestry, galaxy
//! packed-refs and corrupt-tree handling, revision resolution.

use autopsy_git_engine::model::{
    BisectRequest, BranchRequest, CheckoutRequest, CommitRequest, MergeRequest, RevertRequest,
    StageHunk, TagRequest,
};
use autopsy_git_engine::reader::resolve_revision;
use autopsy_git_engine::{GitGalaxyReader, GitMutationManager, GitStatusScanner};
use autopsy_temporal::git::{GitObjectStore, ObjectId};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-gitengine-{}-{id}-{name}",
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

fn git(repo: &Path, args: &[&str], ts: Option<i64>) -> String {
    let mut cmd = Command::new("git");
    cmd.args(args).current_dir(repo);
    if let Some(ts) = ts {
        let d = format!("@{ts} +0000");
        cmd.env("GIT_AUTHOR_DATE", &d).env("GIT_COMMITTER_DATE", &d);
    }
    let out = cmd.output().expect("git runnable");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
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

fn commit_all(repo: &Path, msg: &str, ts: i64) -> String {
    git(repo, &["add", "-A"], None);
    git(repo, &["commit", "-m", msg], Some(ts));
    git(repo, &["rev-parse", "HEAD"], None)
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

fn manager(repo: &Path) -> GitMutationManager {
    GitMutationManager::new(repo)
}

fn tag_req(name: &str, target: Option<String>, action: Option<&str>) -> TagRequest {
    TagRequest {
        tag_name: name.to_string(),
        target_oid: target,
        message: None,
        action: action.map(str::to_string),
    }
}

#[test]
fn stage_paths_and_hunks_validation() {
    let repo = init_repo("stage-hunks");
    write(&repo, "a.txt", "one\ntwo\nthree\n");
    write(&repo, "b.txt", "bee\n");
    commit_all(&repo, "c1", 1_700_000_000);
    let m = manager(&repo);

    let err = m
        .stage(&["../evil.txt".to_string()])
        .expect_err("unsafe stage path");
    assert!(err.to_string().contains("unsafe"), "{err}");
    write(&repo, "src/code.rs", "pub fn f() {}\n");
    let err = m
        .stage(&["src".to_string()])
        .expect_err("staging a directory");
    assert!(err.to_string().contains("non-file"), "{err}");
    let missing = m
        .stage(&["ghost.txt".to_string()])
        .expect("missing path is a staged deletion no-op");
    assert!(missing.success, "{missing:?}");

    // Hunk staging: replace line 2 only.
    write(&repo, "a.txt", "one\nTWO\nthree\n");
    let hunks = BTreeMap::from([(
        "a.txt".to_string(),
        vec![StageHunk {
            old_start: 2,
            old_lines: 1,
            new_start: 2,
            new_lines: 1,
            lines: vec!["-two".to_string(), "+TWO".to_string()],
        }],
    )]);
    let res = m.stage_hunks(&hunks).expect("hunk stage applies");
    assert!(res.success, "{res:?}");
    let staged = git(&repo, &["show", ":a.txt"], None);
    assert_eq!(
        staged, "one\nTWO\nthree",
        "index holds the hunk-applied content"
    );

    // Validation errors (each against the same staged base).
    let bad = |hunk: StageHunk| {
        let map = BTreeMap::from([("a.txt".to_string(), vec![hunk])]);
        m.stage_hunks(&map).expect_err("hunk must be rejected")
    };
    let mk = |lines: Vec<&str>, old_start: usize, old_lines: usize, new_lines: usize| StageHunk {
        old_start,
        old_lines,
        new_start: old_start,
        new_lines,
        lines: lines.into_iter().map(str::to_string).collect(),
    };
    assert!(bad(mk(vec![""], 1, 0, 0)).to_string().contains("empty"));
    assert!(
        bad(mk(vec!["!two"], 2, 1, 1))
            .to_string()
            .contains("begin with")
    );
    assert!(
        bad(mk(vec![" wrong"], 1, 1, 1))
            .to_string()
            .contains("context")
    );
    assert!(
        bad(mk(vec!["-wrong"], 1, 1, 0))
            .to_string()
            .contains("deletion")
    );
    assert!(
        bad(mk(vec!["-one", "+ONE"], 1, 2, 1))
            .to_string()
            .contains("counts")
    );
    assert!(
        bad(mk(vec!["+x"], 99, 0, 1))
            .to_string()
            .contains("does not match")
    );

    // Unsafe hunk path and binary base.
    let unsafe_map = BTreeMap::from([("../evil".to_string(), vec![mk(vec!["+x"], 1, 0, 1)])]);
    let err = m.stage_hunks(&unsafe_map).expect_err("unsafe hunk path");
    assert!(err.to_string().contains("unsafe"), "{err}");

    fs::write(repo.join("bin.dat"), [0xff_u8, 0x00, 0xfe]).unwrap();
    git(&repo, &["add", "bin.dat"], None);
    git(&repo, &["commit", "-m", "binary"], Some(1_700_001_000));
    let bin_map = BTreeMap::from([("bin.dat".to_string(), vec![mk(vec!["+x"], 1, 0, 1)])]);
    let err = m.stage_hunks(&bin_map).expect_err("binary hunk base");
    assert!(err.to_string().contains("binary"), "{err}");
}

#[test]
fn tag_refusals_and_delete() {
    // Empty repository: tag create is a refused result, not an error.
    let empty = init_repo("tag-empty");
    let res = manager(&empty)
        .tag(&tag_req("v1", None, Some("create")))
        .expect("refusal is an outcome");
    assert!(!res.success, "{res:?}");
    assert!(
        res.error
            .as_deref()
            .unwrap_or("")
            .contains("ERR-GIT-TAG-001"),
        "{res:?}"
    );

    let repo = init_repo("tag-errors");
    write(&repo, "a.txt", "a\n");
    commit_all(&repo, "c1", 1_700_000_000);
    let m = manager(&repo);

    let err = m
        .tag(&tag_req("v1", Some("zz".to_string()), Some("create")))
        .expect_err("bad hex target");
    assert!(err.to_string().contains("ERR-GIT-TAG-002"), "{err}");
    let tree = git(&repo, &["rev-parse", "HEAD^{tree}"], None);
    let err = m
        .tag(&tag_req("v1", Some(tree), Some("create")))
        .expect_err("tree target");
    assert!(err.to_string().contains("ERR-GIT-TAG-003"), "{err}");
    let err = m
        .tag(&tag_req("../evil", None, Some("create")))
        .expect_err("unsafe tag name");
    assert!(err.to_string().contains("unsafe"), "{err}");

    let created = m
        .tag(&tag_req("v1", None, Some("create")))
        .expect("tag creates");
    assert!(
        created.success && created.undo_checkpoint_id.is_some(),
        "{created:?}"
    );
    let deleted = m
        .tag(&tag_req("v1", None, Some("delete")))
        .expect("tag deletes");
    assert!(deleted.success, "{deleted:?}");
    let deleted_missing = m
        .tag(&tag_req("ghost", None, Some("delete")))
        .expect("missing delete is an outcome");
    assert!(deleted_missing.success, "{deleted_missing:?}");
}

#[test]
fn merge_refusals_up_to_date_and_conflict() {
    let empty = init_repo("merge-empty");
    let res = manager(&empty)
        .merge(&MergeRequest {
            source_branch: "main".to_string(),
            strategy: None,
        })
        .expect("empty merge is a refusal outcome");
    assert!(
        !res.success && res.error.as_deref().unwrap_or("").contains("MERGE-001"),
        "{res:?}"
    );

    let repo = init_repo("merge-refusals");
    write(&repo, "a.txt", "base\n");
    commit_all(&repo, "c1", 1_700_000_000);
    let m = manager(&repo);

    let res = m
        .merge(&MergeRequest {
            source_branch: "ghost".to_string(),
            strategy: None,
        })
        .expect("missing source outcome");
    assert!(
        !res.success && res.error.as_deref().unwrap_or("").contains("MERGE-002"),
        "{res:?}"
    );

    fs::write(repo.join(".git/refs/heads/bad"), "zzzz\n").unwrap();
    let err = m
        .merge(&MergeRequest {
            source_branch: "bad".to_string(),
            strategy: None,
        })
        .expect_err("corrupt branch oid");
    assert!(
        err.to_string().contains("Invalid branch commit OID"),
        "{err}"
    );

    let same = m
        .merge(&MergeRequest {
            source_branch: "main".to_string(),
            strategy: None,
        })
        .expect("self merge");
    assert!(
        same.success && same.message.contains("Already up to date"),
        "{same:?}"
    );

    // Conflicting merge: same line changed on both branches.
    git(&repo, &["branch", "feature"], None);
    git(&repo, &["checkout", "feature"], None);
    write(&repo, "a.txt", "feature\n");
    commit_all(&repo, "feat", 1_700_001_000);
    git(&repo, &["checkout", "main"], None);
    write(&repo, "a.txt", "mainline\n");
    commit_all(&repo, "mainwork", 1_700_002_000);
    let err = m
        .merge(&MergeRequest {
            source_branch: "feature".to_string(),
            strategy: None,
        })
        .expect_err("conflicting merge must error");
    assert!(
        err.to_string().contains("MERGE-003") || err.to_string().contains("conflict"),
        "{err}"
    );
}

#[test]
fn checkout_detach_dirty_and_missing() {
    let repo = init_repo("checkout-cases");
    write(&repo, "a.txt", "v1\n");
    let c1 = commit_all(&repo, "c1", 1_700_000_000);
    write(&repo, "a.txt", "v2\n");
    commit_all(&repo, "c2", 1_700_001_000);
    let m = manager(&repo);

    // Detach at c1: HEAD becomes the raw oid, worktree restored.
    let res = m
        .checkout(&CheckoutRequest {
            target: c1.clone(),
            detach: Some(true),
        })
        .expect("detach checkout");
    assert!(res.success && res.action == "checkout_commit", "{res:?}");
    let head = fs::read_to_string(repo.join(".git/HEAD")).unwrap();
    assert_eq!(head.trim(), c1);
    assert_eq!(fs::read_to_string(repo.join("a.txt")).unwrap(), "v1\n");

    // Dirty worktree refuses checkout.
    write(&repo, "a.txt", "dirty\n");
    let err = m
        .checkout(&CheckoutRequest {
            target: "main".to_string(),
            detach: None,
        })
        .expect_err("dirty checkout refused");
    assert!(err.to_string().contains("ERR-GIT-204"), "{err}");
    write(&repo, "a.txt", "v1\n");

    // Back to branch form, then a missing target errors.
    let back = m
        .checkout(&CheckoutRequest {
            target: "main".to_string(),
            detach: None,
        })
        .expect("branch checkout");
    assert_eq!(back.action, "checkout_branch");
    let err = m
        .checkout(&CheckoutRequest {
            target: "no-such-ref".to_string(),
            detach: None,
        })
        .expect_err("missing checkout target");
    assert!(err.to_string().contains("not found"), "{err}");
}

#[test]
fn revert_refusals_conflict_and_happy() {
    let empty = init_repo("revert-empty");
    let res = manager(&empty)
        .revert(&RevertRequest {
            commit_oid: "0".repeat(40),
        })
        .expect("empty revert is a refusal outcome");
    assert!(
        !res.success && res.error.as_deref().unwrap_or("").contains("REVERT-001"),
        "{res:?}"
    );

    let repo = init_repo("revert-cases");
    write(&repo, "a.txt", "1\n");
    let _c1 = commit_all(&repo, "c1", 1_700_000_000);
    write(&repo, "a.txt", "2\n");
    let c2 = commit_all(&repo, "c2", 1_700_001_000);
    let m = manager(&repo);

    let err = m
        .revert(&RevertRequest {
            commit_oid: "zz".to_string(),
        })
        .expect_err("bad revert oid");
    assert!(
        err.to_string().contains("Invalid target commit OID"),
        "{err}"
    );

    // Happy revert of c2 restores a.txt to "1".
    let res = m
        .revert(&RevertRequest {
            commit_oid: c2.clone(),
        })
        .expect("revert applies");
    assert!(res.success, "{res:?}");
    assert_eq!(fs::read_to_string(repo.join("a.txt")).unwrap(), "1\n");

    // Conflict: change a.txt after the target commit, then revert it.
    let repo2 = init_repo("revert-conflict");
    write(&repo2, "a.txt", "1\n");
    commit_all(&repo2, "c1", 1_700_000_000);
    write(&repo2, "a.txt", "2\n");
    let target = commit_all(&repo2, "c2", 1_700_001_000);
    write(&repo2, "a.txt", "3\n");
    commit_all(&repo2, "c3", 1_700_002_000);
    let res = manager(&repo2)
        .revert(&RevertRequest { commit_oid: target })
        .expect("conflict is an outcome");
    assert!(!res.success, "{res:?}");
    assert!(
        res.error.as_deref().unwrap_or("").contains("ERR-GIT-208"),
        "{res:?}"
    );
}

#[test]
fn branch_lifecycle_refusals() {
    let empty = init_repo("branch-empty");
    let err = manager(&empty)
        .branch("x", "create")
        .expect_err("empty repo branch");
    assert!(err.to_string().contains("HEAD does not resolve"), "{err}");

    let repo = init_repo("branch-cases");
    write(&repo, "a.txt", "a\n");
    commit_all(&repo, "c1", 1_700_000_000);
    let m = manager(&repo);

    let dup = m
        .branch("main", "create")
        .expect("duplicate create is an outcome");
    assert!(
        !dup.success && dup.error.as_deref().unwrap_or("").contains("ERR-GIT-203"),
        "{dup:?}"
    );

    let del_active = m
        .branch("main", "delete")
        .expect("delete active is an outcome");
    assert!(
        !del_active.success
            && del_active
                .error
                .as_deref()
                .unwrap_or("")
                .contains("ERR-GIT-207"),
        "{del_active:?}"
    );

    let bogus = m
        .branch("main", "bogus")
        .expect("bogus action is an outcome");
    assert!(
        !bogus.success && bogus.error.as_deref().unwrap_or("").contains("ERR-GIT-205"),
        "{bogus:?}"
    );

    let err = m
        .branch("../evil", "create")
        .expect_err("unsafe branch name");
    assert!(err.to_string().contains("unsafe"), "{err}");

    let created = m
        .branch_request(&BranchRequest {
            branch_name: "via-request".to_string(),
            action: "create".to_string(),
        })
        .expect("branch_request wrapper");
    assert!(created.success, "{created:?}");
    let deleted = m.branch("via-request", "delete").expect("delete branch");
    assert!(deleted.success, "{deleted:?}");
    let del_missing = m
        .branch("ghost", "delete")
        .expect("delete missing is an outcome");
    assert!(del_missing.success, "{del_missing:?}");

    let switch_missing = m
        .branch("ghost", "switch")
        .expect("switch missing is an outcome");
    assert!(
        !switch_missing.success
            && switch_missing
                .error
                .as_deref()
                .unwrap_or("")
                .contains("not found"),
        "{switch_missing:?}"
    );

    // Dirty switch refused by the clean-worktree guard.
    m.branch("feature", "create").expect("create feature");
    write(&repo, "a.txt", "dirty\n");
    let err = m.branch("feature", "switch").expect_err("dirty switch");
    assert!(err.to_string().contains("ERR-GIT-204"), "{err}");
}

#[test]
fn undo_stack_variants() {
    // No undo dir at all, then an empty undo dir: both refused outcomes.
    let repo = init_repo("undo-variants");
    write(&repo, "a.txt", "v1\n");
    let c1 = commit_all(&repo, "c1", 1_700_000_000);
    let m = manager(&repo);
    let res = m.undo().expect("empty stack outcome");
    assert!(
        !res.success && res.error.as_deref().unwrap_or("").contains("ERR-GIT-206"),
        "{res:?}"
    );
    fs::create_dir_all(repo.join(".git/refs/autopsy/undo")).unwrap();
    let res = m.undo().expect("empty dir outcome");
    assert!(!res.success, "{res:?}");

    // Corrupt checkpoint content.
    fs::write(repo.join(".git/refs/autopsy/undo/badcp"), "zzzz\n").unwrap();
    let err = m.undo().expect_err("corrupt checkpoint");
    assert!(err.to_string().contains("Invalid undo checkpoint"), "{err}");
    fs::remove_file(repo.join(".git/refs/autopsy/undo/badcp")).unwrap();

    write(&repo, "a.txt", "v2\n");
    let _c2 = commit_all(&repo, "c2", 1_700_001_000);
    // Legacy plain-hex checkpoint (no JSON): restores HEAD to c1.
    fs::write(
        repo.join(".git/refs/autopsy/undo/legacy1"),
        format!("{c1}\n"),
    )
    .unwrap();
    let res = m.undo().expect("legacy checkpoint undo");
    assert!(res.success, "{res:?}");
    assert_eq!(git(&repo, &["rev-parse", "HEAD"], None), c1);

    // Branch-create checkpoint: undo removes the created branch ref.
    let m = manager(&repo);
    m.branch("featx", "create").expect("create featx");
    assert!(repo.join(".git/refs/heads/featx").is_file());
    let res = m.undo().expect("undo branch create");
    assert!(res.success, "{res:?}");
    assert!(
        !repo.join(".git/refs/heads/featx").exists(),
        "branch ref removed by undo"
    );

    // Tag-delete checkpoint: undo restores the tag ref.
    let m = manager(&repo);
    m.tag(&tag_req("keepme", None, Some("create")))
        .expect("tag create");
    let tag_oid = fs::read_to_string(repo.join(".git/refs/tags/keepme")).unwrap();
    m.tag(&tag_req("keepme", None, Some("delete")))
        .expect("tag delete");
    assert!(!repo.join(".git/refs/tags/keepme").exists());
    let res = m.undo().expect("undo tag delete");
    assert!(res.success, "{res:?}");
    assert_eq!(
        fs::read_to_string(repo.join(".git/refs/tags/keepme")).unwrap(),
        tag_oid
    );
}

#[test]
fn bisect_ancestry_and_breaking_detection() {
    let repo = init_repo("bisect-cases");
    write(
        &repo,
        "src.ts",
        "export function add(a: number): number { return a; }\n",
    );
    let c1 = commit_all(&repo, "c1", 1_700_000_000);
    write(
        &repo,
        "src.ts",
        "export function add(a: number, b: number): number { return a + b; }\n",
    );
    let c2 = commit_all(&repo, "c2 signature change", 1_700_001_000);
    write(
        &repo,
        "src.ts",
        "export function add(a: number, b: number): number { return a + b + 0; }\n",
    );
    let c3 = commit_all(&repo, "c3", 1_700_002_000);
    let m = manager(&repo);

    // Orphan history is not an ancestor.
    git(&repo, &["checkout", "--orphan", "orphan"], None);
    git(&repo, &["rm", "-rf", "."], None);
    write(&repo, "orphan.txt", "orphan\n");
    let orphan = commit_all(&repo, "orphan root", 1_700_003_000);
    git(&repo, &["checkout", "main"], None);
    let err = m
        .bisect(&BisectRequest {
            start_oid: orphan.clone(),
            end_oid: c3.clone(),
            rule_id: None,
        })
        .expect_err("non-ancestor bisect start");
    assert!(err.to_string().contains("not an ancestor"), "{err}");

    // The bad end itself carries the signature drift vs its parent: the
    // bisect evaluation flags that commit as the breaking transition.
    let report = m
        .bisect(&BisectRequest {
            start_oid: c1,
            end_oid: c2.clone(),
            rule_id: None,
        })
        .expect("bisect runs");
    assert!(report.commits_evaluated >= 1, "{report:?}");
    assert_eq!(
        report.breaking_commit_oid.as_deref(),
        Some(c2.as_str()),
        "{report:?}"
    );
    let _ = c3;
}

#[test]
fn commit_request_wrapper() {
    let repo = init_repo("commit-request");
    write(&repo, "a.txt", "a\n");
    commit_all(&repo, "c1", 1_700_000_000);
    write(&repo, "a.txt", "a2\n");
    let m = manager(&repo);
    m.stage(&["a.txt".to_string()]).expect("stage");
    let res = m
        .commit_request(&CommitRequest {
            message: "via request".to_string(),
            author_name: Some("A U Thor".to_string()),
            author_email: Some("a@b.c".to_string()),
        })
        .expect("commit_request commits");
    assert!(res.success && res.new_commit_oid.is_some(), "{res:?}");
    assert_eq!(git(&repo, &["log", "-1", "--format=%an"], None), "A U Thor");
}

#[test]
fn galaxy_packed_refs_preload_and_corrupt_trees() {
    let repo = init_repo("galaxy-packed");
    write(&repo, "a.txt", "1\n");
    commit_all(&repo, "c1", 1_700_000_000);
    git(&repo, &["tag", "v1"], None);
    git(&repo, &["branch", "feature"], None);
    write(&repo, "a.txt", "2\n");
    let c2 = commit_all(&repo, "c2", 1_700_001_000);
    git(&repo, &["pack-refs", "--all"], None);
    git(&repo, &["gc", "--quiet"], None);

    let reader = GitGalaxyReader::new(&repo);
    let galaxy = reader.read_galaxy(2000).expect("packed galaxy reads");
    assert_eq!(
        galaxy.commits.len(),
        2,
        "packed history walked via preload path"
    );
    assert_eq!(galaxy.commits[0].short_oid, c2[..7].to_string());
    assert!(
        galaxy.branches.iter().any(|b| b.name == "feature"),
        "packed branch discovered: {:?}",
        galaxy.branches
    );
    assert!(
        galaxy.tags.iter().any(|t| t.name == "v1"),
        "packed tag discovered: {:?}",
        galaxy.tags
    );

    // Loose-object preload path (max >= 1000, no packs).
    let loose = init_repo("galaxy-loose");
    write(&loose, "a.txt", "1\n");
    commit_all(&loose, "c1", 1_700_000_000);
    let reader = GitGalaxyReader::new(&loose);
    let galaxy = reader.read_galaxy(5000).expect("loose preload reads");
    assert_eq!(galaxy.commits.len(), 1);

    // Empty (same-tree) commit: forensics early-return branch.
    let repo2 = init_repo("galaxy-empty-commit");
    write(&repo2, "a.txt", "1\n");
    commit_all(&repo2, "c1", 1_700_000_000);
    git(
        &repo2,
        &["commit", "--allow-empty", "-m", "empty"],
        Some(1_700_001_000),
    );
    let galaxy = GitGalaxyReader::new(&repo2)
        .read_galaxy(10)
        .expect("empty commit galaxy");
    assert_eq!(galaxy.commits.len(), 2);

    // Deleted HEAD tree: forensics degrade to UNKNOWN instead of erroring.
    let repo3 = init_repo("galaxy-missing-tree");
    write(&repo3, "a.txt", "1\n");
    commit_all(&repo3, "c1", 1_700_000_000);
    let tree = git(&repo3, &["rev-parse", "HEAD^{tree}"], None);
    delete_loose_object(&repo3, &tree);
    let galaxy = GitGalaxyReader::new(&repo3)
        .read_galaxy(10)
        .expect("missing tree degrades");
    assert_eq!(
        galaxy.commits[0].verdict, "UNKNOWN",
        "{:?}",
        galaxy.commits[0]
    );

    // Deleted parent tree: parent-side forensics also degrade.
    let repo4 = init_repo("galaxy-missing-parent-tree");
    write(&repo4, "a.txt", "1\n");
    commit_all(&repo4, "c1", 1_700_000_000);
    let parent_tree = git(&repo4, &["rev-parse", "HEAD^{tree}"], None);
    write(&repo4, "a.txt", "2\n");
    commit_all(&repo4, "c2", 1_700_001_000);
    delete_loose_object(&repo4, &parent_tree);
    let galaxy = GitGalaxyReader::new(&repo4)
        .read_galaxy(10)
        .expect("missing parent tree degrades");
    assert_eq!(galaxy.commits.len(), 2);
}

#[test]
fn resolve_revision_forms() {
    let repo = init_repo("resolve-forms");
    write(&repo, "a.txt", "1\n");
    let c1 = commit_all(&repo, "c1", 1_700_000_000);
    git(&repo, &["tag", "v9"], None);
    let mut store = GitObjectStore::discover(&repo).expect("store discovers");
    let git_dir = store.git_dir().to_path_buf();
    let head = ObjectId::from_hex(&c1).unwrap();

    assert_eq!(
        resolve_revision(&mut store, &git_dir, "HEAD").unwrap(),
        head
    );
    assert_eq!(
        resolve_revision(&mut store, &git_dir, "main").unwrap(),
        head
    );
    assert_eq!(
        resolve_revision(&mut store, &git_dir, "refs/heads/main").unwrap(),
        head
    );
    assert_eq!(
        resolve_revision(&mut store, &git_dir, "v9").unwrap(),
        head,
        "tag falls through to tags ref"
    );
    assert_eq!(resolve_revision(&mut store, &git_dir, &c1).unwrap(), head);
    assert_eq!(
        resolve_revision(&mut store, &git_dir, &c1.to_uppercase()).unwrap(),
        head,
        "upper-case hex parses"
    );
    assert_eq!(
        resolve_revision(&mut store, &git_dir, &c1[..7]).unwrap(),
        head,
        "short hex prefix scans the object directory"
    );

    let err = resolve_revision(&mut store, &git_dir, "   ").expect_err("empty revision");
    assert!(err.to_string().contains("empty"), "{err}");
    let err =
        resolve_revision(&mut store, &git_dir, "no-such-rev-xyz").expect_err("unknown revision");
    assert!(err.to_string().contains("not found"), "{err}");
}

#[test]
fn status_gitignore_and_semantic_boundary() {
    let repo = init_repo("status-ignore");
    write(&repo, "a.txt", "a\n");
    commit_all(&repo, "c1", 1_700_000_000);
    write(
        &repo,
        ".gitignore",
        "# comment\n\nignored-dir/\n*.log\n/rooted.txt\n",
    );
    write(&repo, "ignored-dir/x.txt", "x\n");
    write(&repo, "a.log", "log\n");
    write(&repo, "rooted.txt", "r\n");
    write(&repo, "visible.txt", "v\n");

    let status = GitStatusScanner::new(&repo)
        .scan_status()
        .expect("status scans");
    let untracked: Vec<&str> = status.untracked.iter().map(|f| f.path.as_str()).collect();
    assert!(untracked.contains(&"visible.txt"), "{untracked:?}");
    assert!(untracked.contains(&".gitignore"), "{untracked:?}");
    // Directory-prefix patterns and rooted literal patterns are honored.
    for ignored in ["ignored-dir/x.txt", "rooted.txt"] {
        assert!(
            !untracked.contains(&ignored),
            "{ignored} must be ignored: {untracked:?}"
        );
    }
    // Measured engine semantics: glob patterns are matched literally, so
    // "*.log" does not ignore a.log (only exact/prefix names are honored).
    assert!(
        untracked.contains(&"a.log"),
        "glob pattern is literal: {untracked:?}"
    );

    // semantic impacted_boundary: direct callers only, excluding directs.
    let a = autopsy_domain::SymbolId::new("a");
    let b = autopsy_domain::SymbolId::new("b");
    let c = autopsy_domain::SymbolId::new("c");
    let mk = |id: &str| autopsy_domain::Symbol {
        stable_id: autopsy_domain::SymbolId::new(id),
        language_id: "rust".to_string(),
        kind: "function".to_string(),
        qualified_name: format!("pkg::{id}"),
        range: None,
        normalized_signature: None,
        visibility: autopsy_domain::Visibility::Public,
    };
    let mut g = autopsy_graph::DependencyGraph::new();
    for s in [mk("a"), mk("b"), mk("c")] {
        g.add_node(s);
    }
    let edge =
        |src: &autopsy_domain::SymbolId, tgt: &autopsy_domain::SymbolId| autopsy_domain::Edge {
            source: src.clone(),
            target: tgt.clone(),
            kind: autopsy_domain::EdgeKind::Calls,
            coverage: autopsy_domain::CoverageState::Verified,
            location: None,
            provenance: "test".to_string(),
        };
    g.add_edge(edge(&a, &b));
    g.add_edge(edge(&b, &c));
    let direct: std::collections::BTreeSet<_> = [b.clone()].into_iter().collect();
    let boundary = autopsy_git_engine::semantic::impacted_boundary(&g, &direct);
    assert_eq!(
        boundary,
        [a.clone()]
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
    );
    assert!(
        autopsy_git_engine::semantic::impacted_boundary(&g, &std::collections::BTreeSet::new())
            .is_empty()
    );
}
