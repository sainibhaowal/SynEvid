//! Round-2 coverage gaps for `autopsy-temporal`: `io_err` construction
//! via a missing pack index, tag-to-non-commit `NotACommit` arms,
//! `LineageEventKind::as_str` vocabulary, and the timeline size bound.

use autopsy_temporal::git::{GitError, GitObjectStore};
use autopsy_temporal::lineage::LineageEventKind;
use autopsy_temporal::timeline::Timeline;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-temporal-r2-{}-{id}-{name}",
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

#[test]
fn lineage_kind_vocabulary_is_total() {
    assert_eq!(LineageEventKind::Renamed.as_str(), "renamed");
    assert_eq!(LineageEventKind::Moved.as_str(), "moved");
    assert_eq!(LineageEventKind::Modified.as_str(), "modified");
    assert_eq!(LineageEventKind::Added.as_str(), "added");
    assert_eq!(LineageEventKind::Removed.as_str(), "removed");
}

#[test]
fn tag_to_blob_and_blob_direct_are_not_commits() {
    let repo = init_repo("tag-blob");
    write(&repo, "a.txt", "hello\n");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c1"]);
    let blob_sha = git(&repo, &["rev-parse", "HEAD:a.txt"]);
    git(
        &repo,
        &["tag", "-a", "-m", "points at a blob", "tblob", &blob_sha],
    );
    let tag_sha = git(&repo, &["rev-parse", "tblob"]);

    let store = GitObjectStore::discover(&repo).expect("store");
    let blob_oid = autopsy_temporal::git::ObjectId::from_hex(&blob_sha).expect("blob id");
    let tag_oid = autopsy_temporal::git::ObjectId::from_hex(&tag_sha).expect("tag id");

    // Annotated tag resolving to a blob: NotACommit via the tag arm.
    let err = store
        .commit(tag_oid)
        .expect_err("tag to blob is not a commit");
    assert!(matches!(err, GitError::NotACommit(_)), "{err:?}");
    assert!(err.to_string().contains("resolves to"), "{err}");

    // Blob oid used directly as a commit: NotACommit via the direct arm.
    let err = store.commit(blob_oid).expect_err("blob is not a commit");
    assert!(matches!(err, GitError::NotACommit(_)), "{err:?}");
    assert!(err.to_string().contains("is a"), "{err}");
}

#[test]
fn missing_pack_index_surfaces_io_error() {
    let repo = init_repo("pack-idx-missing");
    let big_body = "repeated content line\n".repeat(200);
    write(&repo, "big.txt", &big_body);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c1"]);
    git(&repo, &["gc", "--quiet", "--prune=now"]);

    let pack_dir = repo.join(".git/objects/pack");
    let idx_file = fs::read_dir(&pack_dir)
        .expect("pack dir")
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "idx"))
        .expect("an .idx file exists after gc");
    // Replace the .idx file with a directory of the same name: reading it
    // as a file must surface the io_err-constructed Io variant.
    fs::remove_file(&idx_file).unwrap();
    fs::create_dir_all(&idx_file).unwrap();

    // Discovery/reading must surface the io_err-constructed Io variant,
    // never a panic or fabricated empty object.
    let head_hex = git(&repo, &["rev-parse", "HEAD"]);
    let result = GitObjectStore::discover(&repo).and_then(|store| {
        let head = autopsy_temporal::git::ObjectId::from_hex(&head_hex).expect("head id");
        store.commit(head)
    });
    match result {
        Err(GitError::Io { .. }) => {}
        Err(other) => panic!("expected Io error from missing .idx, got {other:?}"),
        Ok(_) => panic!("missing .idx must not fabricate a successful read"),
    }
}

#[test]
fn timeline_size_bound_is_enforced() {
    let repo = init_repo("timeline-bound");
    write(&repo, "a.txt", "one\n");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c1"]);
    write(&repo, "a.txt", "two\n");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c2"]);

    let mut store = GitObjectStore::discover(&repo).expect("store");
    let head = store.resolve_ref("HEAD").expect("head").expect("head oid");

    let err = Timeline::build(&store, head, 1).expect_err("bound of 1 over a 2-commit chain");
    assert!(
        err.to_string().contains("exceeds") || format!("{err:?}").contains("TooLarge"),
        "{err:?}"
    );

    let timeline = Timeline::build(&store, head, 10).expect("generous bound builds");
    assert_eq!(timeline.len(), 2);
}
