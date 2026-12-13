//! Round-2 singles for `GitGalaxyReader`/`resolve_revision`: HEAD shape
//! arms (detached, garbage, unreadable), ref-read Io errors, packed-refs
//! branch discovery, nested branch names, merge lanes, max-commits
//! cutoffs (incl. the uncached-parent arm), deleted-file forensics, and
//! short-hex revision resolution.

use autopsy_git_engine::reader::{GitGalaxyReader, resolve_revision};
use autopsy_temporal::git::GitError;
use autopsy_temporal::git::GitObjectStore;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-gitengine-r2-{}-{id}-{name}",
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
fn galaxy_limit_one_cutoff_and_uncached_parent() {
    let repo = init_repo("galaxy-limit");
    write(&repo, "a.txt", "one\n");
    commit_all(&repo, "c1");
    write(&repo, "a.txt", "two\n");
    commit_all(&repo, "c2");

    let reader = GitGalaxyReader::new(&repo);
    let galaxy = reader.read_galaxy(1).expect("limit 1 reads");
    assert_eq!(
        galaxy.commits.len(),
        1,
        "max_commits cutoff: {:?}",
        galaxy.commits.len()
    );
}

#[test]
fn galaxy_detached_head_and_nested_branch() {
    let repo = init_repo("galaxy-detached");
    write(&repo, "a.txt", "one\n");
    let head = commit_all(&repo, "c1");
    git(&repo, &["branch", "feature/deep"]);
    git(&repo, &["checkout", &head]);

    let galaxy = GitGalaxyReader::new(&repo)
        .read_galaxy(10)
        .expect("detached galaxy");
    assert_eq!(galaxy.active_branch, None, "detached HEAD has no branch");
    assert_eq!(galaxy.head_oid.as_deref(), Some(head.as_str()));
    assert!(
        galaxy.branches.iter().any(|b| b.name == "feature/deep"),
        "nested branch name joined: {:?}",
        galaxy.branches.iter().map(|b| &b.name).collect::<Vec<_>>()
    );
}

#[test]
fn galaxy_merge_commit_gets_lane_and_garbage_head_errors() {
    let repo = init_repo("galaxy-merge");
    write(&repo, "base.txt", "base\n");
    commit_all(&repo, "base");
    git(&repo, &["checkout", "-b", "side"]);
    write(&repo, "side.txt", "side\n");
    commit_all(&repo, "side work");
    git(&repo, &["checkout", "main"]);
    write(&repo, "main.txt", "main\n");
    commit_all(&repo, "main work");
    git(&repo, &["merge", "--no-ff", "-m", "merge side", "side"]);
    // A commit after the merge pushes it off idx 0, where the lane
    // assignment (idx==0 -> lane 0) no longer applies.
    write(&repo, "after.txt", "after\n");
    commit_all(&repo, "after merge");

    let galaxy = GitGalaxyReader::new(&repo)
        .read_galaxy(20)
        .expect("merge galaxy");
    assert!(
        galaxy.commits.iter().any(|c| c.lane >= 1),
        "merge commit takes a non-zero lane: {:?}",
        galaxy
            .commits
            .iter()
            .map(|c| (c.summary.clone(), c.lane))
            .collect::<Vec<_>>()
    );

    // Garbage HEAD content: honest Malformed, never a fabricated galaxy.
    let repo2 = init_repo("galaxy-bad-head");
    write(&repo2, "a.txt", "one\n");
    commit_all(&repo2, "c1");
    fs::write(repo2.join(".git/HEAD"), "banana\n").unwrap();
    let err = GitGalaxyReader::new(&repo2)
        .read_galaxy(10)
        .expect_err("garbage HEAD");
    assert!(matches!(err, GitError::Malformed(_)), "{err:?}");
}

#[test]
fn galaxy_head_as_directory_and_packed_refs_as_directory_error() {
    // HEAD replaced by a directory: read_to_string fails -> Io.
    let repo = init_repo("head-is-dir");
    write(&repo, "a.txt", "one\n");
    commit_all(&repo, "c1");
    let head_path = repo.join(".git/HEAD");
    fs::remove_file(&head_path).unwrap();
    fs::create_dir_all(&head_path).unwrap();
    let err = GitGalaxyReader::new(&repo)
        .read_galaxy(10)
        .expect_err("HEAD dir unreadable");
    assert!(matches!(err, GitError::Io { .. }), "{err:?}");

    // packed-refs replaced by a directory: branch discovery read fails -> Io.
    let repo2 = init_repo("packed-refs-dir");
    write(&repo2, "a.txt", "one\n");
    commit_all(&repo2, "c1");
    fs::create_dir_all(repo2.join(".git/packed-refs")).unwrap();
    let err = GitGalaxyReader::new(&repo2)
        .read_galaxy(10)
        .expect_err("packed-refs dir unreadable");
    assert!(matches!(err, GitError::Io { .. }), "{err:?}");
}

#[test]
fn galaxy_packed_refs_branch_discovery() {
    let repo = init_repo("galaxy-packed-refs");
    write(&repo, "a.txt", "one\n");
    commit_all(&repo, "c1");
    git(&repo, &["branch", "packed-br"]);
    git(&repo, &["gc", "--quiet", "--prune=now"]);
    // gc packs refs and prunes loose ones.
    assert!(
        repo.join(".git/packed-refs").exists(),
        "packed-refs written"
    );

    let galaxy = GitGalaxyReader::new(&repo)
        .read_galaxy(10)
        .expect("packed galaxy");
    assert!(
        galaxy.branches.iter().any(|b| b.name == "packed-br"),
        "branch recovered from packed-refs: {:?}",
        galaxy.branches.iter().map(|b| &b.name).collect::<Vec<_>>()
    );
}

#[test]
fn galaxy_deleted_files_warn_heuristic() {
    let repo = init_repo("galaxy-deletions");
    for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
        write(&repo, name, "content\n");
    }
    commit_all(&repo, "c1 all");
    // Delete three of the four files in c2.
    for name in ["b.txt", "c.txt", "d.txt"] {
        fs::remove_file(repo.join(name)).unwrap();
    }
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c2 delete three"]);

    let galaxy = GitGalaxyReader::new(&repo)
        .read_galaxy(10)
        .expect("galaxy reads");
    let encoded = serde_json::to_string(&galaxy).unwrap();
    assert!(
        encoded.contains("WARN"),
        "deleted>2 warns: {:.300}",
        encoded
    );
}

#[test]
fn resolve_revision_short_hex_and_empty() {
    let repo = init_repo("resolve-rev");
    write(&repo, "a.txt", "one\n");
    let head = commit_all(&repo, "c1");

    let mut store = GitObjectStore::discover(&repo).expect("store");
    let git_dir = store.git_dir().to_path_buf();
    let short = &head[..8];
    let resolved = resolve_revision(&mut store, &git_dir, short).expect("short hex resolves");
    assert_eq!(resolved.to_hex(), head);

    let by_branch = resolve_revision(&mut store, &git_dir, "main").expect("branch resolves");
    assert_eq!(by_branch.to_hex(), head);

    assert!(
        resolve_revision(&mut store, &git_dir, "").is_err(),
        "empty revision errors"
    );
    assert!(
        resolve_revision(&mut store, &git_dir, "deadbeefcafe").is_err(),
        "unknown short hex errors"
    );
}
