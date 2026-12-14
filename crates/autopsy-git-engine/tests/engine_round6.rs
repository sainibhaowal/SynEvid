//! Round-6 singles for `autopsy-git-engine`: hand-corrupted index
//! files, galaxy reader ref/HEAD arms, per-language semantic adapter
//! dispatch, status staged-deletion and diff_file modified/missing-
//! blob arms, virtual-tree root frames, hunk staging without a
//! trailing newline or index file, and build_git_tree blob/dir
//! collision handling.

use autopsy_git_engine::GitGalaxyReader;
use autopsy_git_engine::index::{
    IndexEntry, clean_worktree_bytes, index_digest, is_safe_index_path, read_index, write_index,
};
use autopsy_git_engine::model::StageHunk;
use autopsy_git_engine::model::{MergeRequest, RevertRequest};
use autopsy_git_engine::semantic::{analyze_tree, impacted_boundary};
use autopsy_git_engine::{GitDiffEngine, GitMutationManager, GitStatusScanner, VirtualTreeBuilder};
use autopsy_temporal::git::{GitError, GitObjectStore, ObjectId};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-gitengine6-{}-{id}-{name}",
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

/* ---------------- index.rs ---------------- */

fn oid(hexpair: &str) -> ObjectId {
    ObjectId::from_hex(&hexpair.repeat(20)).expect("oid")
}

fn entry(path: &str) -> IndexEntry {
    IndexEntry {
        mode: 0o100644,
        oid: oid("11"),
        path: path.to_string(),
        size: 3,
    }
}

fn raw_index(count: u32, body: &[u8]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(b"DIRC");
    b.extend_from_slice(&2u32.to_be_bytes());
    b.extend_from_slice(&count.to_be_bytes());
    b.extend_from_slice(body);
    b.extend_from_slice(&[0u8; 20]); // placeholder checksum (errors fire first)
    b
}

fn raw_entry(path_bytes: &[u8], flags: u16, terminate: bool) -> Vec<u8> {
    let mut e = vec![0u8; 62];
    e[24..28].copy_from_slice(&0o100644u32.to_be_bytes());
    e[60..62].copy_from_slice(&flags.to_be_bytes());
    e.extend_from_slice(path_bytes);
    if terminate {
        e.push(0);
    }
    e
}

#[test]
fn index_roundtrip_and_corruption_arms() {
    let dir = scratch("index-corrupt");
    let entries = BTreeMap::from([("a.txt".to_string(), entry("a.txt"))]);
    write_index(&dir, &entries).expect("write valid index");
    let read = read_index(&dir).expect("read back");
    assert_eq!(read, entries);

    let index_file = dir.join("index");
    let valid = fs::read(&index_file).unwrap();

    // Bad magic and short file: same invalid-header arm.
    let mut bad = valid.clone();
    bad[0] = b'X';
    fs::write(&index_file, &bad).unwrap();
    assert!(
        read_index(&dir)
            .unwrap_err()
            .to_string()
            .contains("invalid Git index header")
    );

    fs::write(&index_file, b"DIRC").unwrap();
    assert!(
        read_index(&dir)
            .unwrap_err()
            .to_string()
            .contains("invalid Git index header")
    );

    // Unsupported version fires before the checksum is consulted.
    let mut bad = valid.clone();
    bad[4..8].copy_from_slice(&9u32.to_be_bytes());
    fs::write(&index_file, &bad).unwrap();
    assert!(
        read_index(&dir)
            .unwrap_err()
            .to_string()
            .contains("version 9")
    );

    // Checksum mismatch: flip a mode byte, structure still parses.
    let mut bad = valid.clone();
    bad[24] ^= 0xff;
    fs::write(&index_file, &bad).unwrap();
    assert!(
        read_index(&dir)
            .unwrap_err()
            .to_string()
            .contains("checksum mismatch"),
        "checksum arm"
    );

    // Truncated entry: count says 1, no entry bytes follow the header.
    fs::write(&index_file, raw_index(1, &[])).unwrap();
    assert!(
        read_index(&dir)
            .unwrap_err()
            .to_string()
            .contains("truncated")
    );

    // Unterminated path: no NUL before content_end.
    fs::write(&index_file, raw_index(1, &raw_entry(b"abc", 3, false))).unwrap();
    assert!(
        read_index(&dir)
            .unwrap_err()
            .to_string()
            .contains("unterminated")
    );

    // Non-UTF-8 path bytes.
    fs::write(&index_file, raw_index(1, &raw_entry(&[0xff], 1, true))).unwrap();
    assert!(
        read_index(&dir)
            .unwrap_err()
            .to_string()
            .contains("non-UTF-8")
    );

    // Unsafe index path.
    fs::write(&index_file, raw_index(1, &raw_entry(b"../evil", 7, true))).unwrap();
    assert!(
        read_index(&dir)
            .unwrap_err()
            .to_string()
            .contains("unsafe Git index path")
    );

    // Unmerged (conflict-stage) entry flags.
    fs::write(
        &index_file,
        raw_index(1, &raw_entry(b"a.txt", 0x2000, true)),
    )
    .unwrap();
    assert!(
        read_index(&dir)
            .unwrap_err()
            .to_string()
            .contains("unmerged")
    );
}

#[test]
fn index_write_guards_digest_and_clean_bytes() {
    let dir = scratch("index-write-guards");

    // Map key != entry.path is refused.
    let entries = BTreeMap::from([("a.txt".to_string(), entry("b.txt"))]);
    assert!(
        write_index(&dir, &entries)
            .unwrap_err()
            .to_string()
            .contains("unsafe or inconsistent")
    );
    // Unsafe path refused even when key and entry agree.
    let entries = BTreeMap::from([("../x".to_string(), entry("../x"))]);
    assert!(
        write_index(&dir, &entries)
            .unwrap_err()
            .to_string()
            .contains("unsafe or inconsistent")
    );

    // Absent index digests as the empty-index constant; present index
    // digests as its raw bytes.
    let absent = index_digest(&dir).expect("absent digest");
    assert_eq!(
        absent,
        blake3::hash(b"empty-git-index").to_hex().to_string()
    );
    let entries = BTreeMap::from([("a.txt".to_string(), entry("a.txt"))]);
    write_index(&dir, &entries).expect("write");
    let bytes = fs::read(dir.join("index")).unwrap();
    assert_eq!(
        index_digest(&dir).expect("present digest"),
        blake3::hash(&bytes).to_hex().to_string()
    );

    // Safe-path predicate edges.
    for bad in [
        "", "/abs", "a\\b", "a//b", "a/./b", "../x", "a/../b", "a\0b",
    ] {
        assert!(!is_safe_index_path(bad), "{bad:?} must be unsafe");
    }
    assert!(is_safe_index_path("ok/path.txt"));
    assert!(is_safe_index_path("a.txt"));
    assert!(is_safe_index_path("a..b/c...d"));

    // CRLF cleaning applies to classified text languages only; other
    // extensions keep bytes exact (measured current semantics).
    assert_eq!(
        clean_worktree_bytes("a.ts", b"one\r\ntwo\r\n"),
        b"one\ntwo\n".to_vec()
    );
    assert_eq!(
        clean_worktree_bytes("a.dat", b"one\r\ntwo\r\n"),
        b"one\r\ntwo\r\n".to_vec()
    );
    assert_eq!(
        clean_worktree_bytes("a.txt", b"one\r\ntwo\r\n"),
        b"one\r\ntwo\r\n".to_vec(),
        ".txt is not a classified text language: bytes stay exact"
    );
}

/* ---------------- reader.rs galaxy arms ---------------- */

#[test]
fn galaxy_garbage_refs_and_head_arms() {
    let repo = init_repo("galaxy-garbage-refs");
    write(&repo, "a.ts", "export function a(): number { return 1; }\n");
    commit_all(&repo, "c1");

    fs::write(repo.join(".git/refs/heads/badref"), "garbage\n").unwrap();
    assert!(
        GitGalaxyReader::new(&repo).read_galaxy(10).is_err(),
        "non-hex branch ref must error, not be skipped silently"
    );
    fs::remove_file(repo.join(".git/refs/heads/badref")).unwrap();

    fs::write(repo.join(".git/refs/tags/badtag"), "garbage\n").unwrap();
    assert!(GitGalaxyReader::new(&repo).read_galaxy(10).is_err());
    fs::remove_file(repo.join(".git/refs/tags/badtag")).unwrap();

    // HEAD pointing at a non-heads symbolic ref is malformed here.
    fs::write(repo.join(".git/HEAD"), "ref: refs/weird/x\n").unwrap();
    let err = GitGalaxyReader::new(&repo)
        .read_galaxy(10)
        .expect_err("weird HEAD ref");
    assert!(err.to_string().contains("invalid symbolic"), "{err}");
}

#[test]
fn galaxy_missing_head_packed_refs_and_preload() {
    let repo = init_repo("galaxy-packed");
    write(&repo, "a.ts", "export function a(): number { return 1; }\n");
    commit_all(&repo, "c1");
    git(&repo, &["tag", "v1"]);
    git(&repo, &["pack-refs", "--all"]);

    // Loose-only discovery with a large bound exercises the preload arm.
    let galaxy = GitGalaxyReader::new(&repo)
        .read_galaxy(1000)
        .expect("galaxy");
    assert!(
        galaxy.branches.iter().any(|b| b.name == "main"),
        "{:?}",
        galaxy.branches
    );
    assert!(
        galaxy.tags.iter().any(|t| t.name == "v1"),
        "{:?}",
        galaxy.tags
    );

    // Missing HEAD file: no active branch / head oid, DAG still walks
    // from the branch tips.
    let repo2 = init_repo("galaxy-nohead");
    write(
        &repo2,
        "a.ts",
        "export function a(): number { return 1; }\n",
    );
    commit_all(&repo2, "c1");
    fs::remove_file(repo2.join(".git/HEAD")).unwrap();
    let galaxy = GitGalaxyReader::new(&repo2)
        .read_galaxy(10)
        .expect("galaxy without HEAD file");
    assert_eq!(galaxy.head_oid, None);
    assert_eq!(galaxy.active_branch, None);
    assert!(!galaxy.commits.is_empty(), "branch tips still walked");
}

#[test]
fn galaxy_same_tree_empty_commit_and_revision_edges() {
    let repo = init_repo("galaxy-empty-commit");
    write(&repo, "a.ts", "export function a(): number { return 1; }\n");
    commit_all(&repo, "c1");
    git(&repo, &["commit", "--allow-empty", "-m", "empty"]);
    let galaxy = GitGalaxyReader::new(&repo).read_galaxy(10).expect("galaxy");
    let head = &galaxy.commits[0];
    assert_eq!(head.summary, "empty", "{galaxy:?}");
    assert_eq!(
        head.heuristic_verdict, "PASS",
        "identical-tree commit with a readable tree is a heuristic PASS"
    );

    // Uppercase 40-hex: the strict lowercase parse fails, but ref
    // resolution still resolves it to the same object (measured).
    let mut store = GitObjectStore::discover(&repo).expect("store");
    let git_dir = store.git_dir().to_path_buf();
    let head_hex = git(&repo, &["rev-parse", "HEAD"]);
    let resolved = autopsy_git_engine::reader::resolve_revision(
        &mut store,
        &git_dir,
        &head_hex.to_uppercase(),
    )
    .expect("uppercase revision resolves via ref path");
    assert_eq!(resolved.to_hex(), head_hex);

    // A 38-char non-hex loose-object filename matching the short prefix
    // must not resolve (and must not panic); resolution reports NotFound.
    let dir_ff = repo.join(".git/objects/ff");
    fs::create_dir_all(&dir_ff).unwrap();
    let junk_name = format!("ee{}", "z".repeat(36));
    assert_eq!(junk_name.len(), 38);
    fs::write(dir_ff.join(&junk_name), b"junk").unwrap();
    let err = autopsy_git_engine::reader::resolve_revision(&mut store, &git_dir, "ffee")
        .expect_err("non-hex short-prefix candidate");
    assert!(err.to_string().contains("not found"), "{err}");
}

/* ---------------- semantic.rs ---------------- */

fn analyze_head(repo: &Path) -> autopsy_git_engine::semantic::SemanticState {
    let store = GitObjectStore::discover(repo).expect("store");
    let head = git(repo, &["rev-parse", "HEAD^{tree}"]);
    let tree = ObjectId::from_hex(&head).expect("tree id");
    analyze_tree(repo, &store, tree, "git:round6").expect("analyze")
}

#[test]
fn semantic_dispatches_every_supported_language() {
    let repo = init_repo("semantic-langs");
    write(&repo, "greet.py", "def greet():\n    return 'hi'\n");
    write(
        &repo,
        "Greeter.java",
        "public class Greeter { public String greet() { return \"hi\"; } }\n",
    );
    write(
        &repo,
        "Greeter.cs",
        "public class Greeter { public string Greet() { return \"hi\"; } }\n",
    );
    write(&repo, "greet.kt", "fun greet(): String { return \"hi\" }\n");
    write(&repo, "greet.js", "function greet() { return 'hi'; }\n");
    write(
        &repo,
        "main.go",
        "package main\n\nfunc greet() string { return \"hi\" }\n",
    );
    write(
        &repo,
        "lib.rs",
        "pub fn greet() -> &'static str { \"hi\" }\n",
    );
    commit_all(&repo, "c1 all languages");
    let state = analyze_head(&repo);
    for f in [
        "greet.py",
        "Greeter.java",
        "Greeter.cs",
        "greet.kt",
        "greet.js",
        "main.go",
        "lib.rs",
    ] {
        assert!(state.files.contains_key(f), "{f} inventoried");
    }
    // Measured: Kotlin is dispatched to the Java adapter, whose parse
    // reports Unknown coverage for .kt sources, so the whole tree
    // degrades to Unknown even though symbols are still extracted.
    assert_eq!(
        state.coverage_state,
        autopsy_domain::CoverageState::Unknown,
        "kotlin-via-java-adapter reports Unknown coverage"
    );
    let ids: Vec<String> = state
        .graph
        .all_symbols_sorted()
        .iter()
        .map(|s| s.stable_id.to_string())
        .collect();
    assert!(
        ids.iter()
            .any(|i| i.contains("greet") || i.contains("Greet")),
        "greet symbols from every adapter: {ids:?}"
    );
}

#[test]
fn semantic_unknown_language_partial_and_impacted_boundary() {
    let repo = init_repo("semantic-boundary");
    write(
        &repo,
        "src/main.ts",
        "import { helper } from './util';\nexport function entryPoint(): number { return helper(); }\n",
    );
    write(
        &repo,
        "src/util.ts",
        "export function helper(): number { return 1; }\n",
    );
    write(&repo, "notes.xyz", "plain text\n");
    commit_all(&repo, "c1");
    let state = analyze_head(&repo);
    assert_eq!(
        state.coverage_state,
        autopsy_domain::CoverageState::Partial,
        "unmodelled .xyz file degrades coverage to Partial"
    );
    let helper_id = state
        .graph
        .all_symbols_sorted()
        .iter()
        .find(|s| s.stable_id.to_string().contains("helper"))
        .expect("helper symbol")
        .stable_id
        .clone();
    let boundary = impacted_boundary(&state.graph, &BTreeSet::from([helper_id]));
    assert!(
        boundary
            .iter()
            .any(|s| s.to_string().contains("entryPoint")),
        "caller is the impacted boundary: {boundary:?}"
    );
    let empty = impacted_boundary(&state.graph, &BTreeSet::new());
    assert!(empty.is_empty());
}

#[test]
fn semantic_file_dir_collision_tree_is_io_error() {
    let repo = init_repo("semantic-collide");
    write(&repo, "a.ts", "export function a(): number { return 1; }\n");
    commit_all(&repo, "c1");
    let blob_hex = git(&repo, &["rev-parse", "HEAD:a.ts"]);
    let blob = ObjectId::from_hex(&blob_hex).expect("blob");
    // Inner tree "a" containing b.ts, plus a loose blob also named "a".
    let mut inner = b"100644 b.ts\0".to_vec();
    inner.extend_from_slice(&blob.0);
    let inner_hex = hash_object_literal(&repo, "tree", &inner);
    let inner_oid = ObjectId::from_hex(&inner_hex).expect("inner tree");
    let mut outer = b"100644 a\0".to_vec();
    outer.extend_from_slice(&blob.0);
    outer.extend_from_slice(b"40000 a\0");
    outer.extend_from_slice(&inner_oid.0);
    let outer_hex = hash_object_literal(&repo, "tree", &outer);
    let outer_oid = ObjectId::from_hex(&outer_hex).expect("outer tree");

    let store = GitObjectStore::discover(&repo).expect("store");
    let result = analyze_tree(&repo, &store, outer_oid, "git:collide");
    match result {
        Err(GitError::Io { .. }) => {}
        Err(other) => panic!("file/dir collision must surface Io, got {other:?}"),
        Ok(_) => panic!("file/dir collision must not succeed"),
    }
}

/* ---------------- status.rs ---------------- */

#[test]
fn status_staged_deletion_ignored_and_diff_modified() {
    let repo = init_repo("status-r6");
    write(&repo, "tracked.ts", "export const x = 1;\n");
    commit_all(&repo, "c1");
    git(&repo, &["rm", "tracked.ts"]);
    fs::write(repo.join(".DS_Store"), b"junk").unwrap();
    let status = GitStatusScanner::new(&repo).scan_status().expect("scan");
    assert!(
        status
            .staged
            .iter()
            .any(|f| f.path == "tracked.ts" && f.status == "staged"),
        "index-vs-HEAD deletion is staged: {status:?}"
    );
    assert!(
        status.ignored.iter().any(|p| p == ".DS_Store"),
        "top-level ignore-pattern file listed: {:?}",
        status.ignored
    );

    // diff_file on a modified file reports both sides.
    let repo2 = init_repo("status-diff-modified");
    write(&repo2, "f.ts", "one\ntwo\nthree\n");
    commit_all(&repo2, "c1");
    write(&repo2, "f.ts", "one\nTWO\nthree\nfour\n");
    let diff = GitStatusScanner::new(&repo2)
        .diff_file("f.ts")
        .expect("diff_file");
    assert_eq!(diff.status, "modified", "{diff:?}");
    assert_eq!(diff.total_additions, 2, "{diff:?}");
    assert_eq!(diff.total_deletions, 1, "{diff:?}");
}

#[test]
fn status_scan_with_missing_head_commit_object() {
    let repo = init_repo("status-missing-head");
    write(&repo, "a.ts", "export function a(): number { return 1; }\n");
    commit_all(&repo, "c1");
    let fake = "a".repeat(40);
    fs::write(repo.join(".git/refs/heads/main"), format!("{fake}\n")).unwrap();
    let status = GitStatusScanner::new(&repo)
        .scan_status()
        .expect("scan runs against an unresolvable HEAD commit");
    assert_eq!(status.head_oid.as_deref(), Some(fake.as_str()));
    assert_eq!(status.branch, "main");
}

#[test]
fn diff_file_with_missing_blob_object_reads_as_empty_old() {
    let repo = init_repo("diff-missing-blob");
    write(&repo, "x.ts", "export const x = 1;\n");
    commit_all(&repo, "c1");
    let blob_hex = git(&repo, &["rev-parse", "HEAD:x.ts"]);
    let obj = repo.join(format!(
        ".git/objects/{}/{}",
        &blob_hex[..2],
        &blob_hex[2..]
    ));
    fs::remove_file(&obj).unwrap();
    let diff = GitStatusScanner::new(&repo)
        .diff_file("x.ts")
        .expect("diff_file tolerates the missing blob");
    assert_eq!(
        diff.old_content, "",
        "unreadable HEAD blob reads as empty old side"
    );
    assert_eq!(diff.status, "untracked", "{diff:?}");
}

/* ---------------- virtual_tree.rs ---------------- */

#[test]
fn virtual_tree_root_frame_added_symbols_and_edges() {
    let repo = init_repo("vt-root");
    write(
        &repo,
        "src/main.ts",
        "import { helper } from './util';\nexport function entryPoint(): number { return helper(); }\n",
    );
    write(
        &repo,
        "src/util.ts",
        "export function helper(): number { return 1; }\n",
    );
    let c1 = commit_all(&repo, "root");
    let builder = VirtualTreeBuilder::new(&repo);
    let frame = builder.build_frame(&c1, false).expect("root frame");
    assert_eq!(frame.oid, c1);
    assert_eq!(frame.dimensions, "2D");
    assert!(
        frame.added_files.iter().any(|p| p == "src/main.ts"),
        "root commit: every file added: {:?}",
        frame.added_files
    );
    assert!(frame.deleted_files.is_empty());
    assert!(
        frame.nodes.iter().all(|n| n.diff_status == "added"),
        "no previous frame -> every symbol added: {:?}",
        frame
            .nodes
            .iter()
            .map(|n| &n.diff_status)
            .collect::<Vec<_>>()
    );
    assert!(
        frame.edges.iter().any(|e| e.source.contains("entryPoint")),
        "call edge present: {:?}",
        frame.edges
    );

    let frame3d = builder.build_frame(&c1, true).expect("3d frame");
    assert_eq!(frame3d.dimensions, "3D");
    assert_eq!(frame3d.result_digest.len(), 64);
}

/* ---------------- stage_hunks / build_git_tree ---------------- */

#[test]
fn stage_hunks_without_index_falls_back_to_head_and_keeps_no_trailing_newline() {
    let repo = init_repo("hunks-noindex");
    write(&repo, "f.txt", "alpha\nbravo"); // no trailing newline
    commit_all(&repo, "c1");
    fs::remove_file(repo.join(".git/index")).unwrap();
    let m = GitMutationManager::new(&repo);
    let hunks = BTreeMap::from([(
        "f.txt".to_string(),
        vec![StageHunk {
            old_start: 2,
            old_lines: 1,
            new_start: 2,
            new_lines: 1,
            lines: vec!["-bravo".to_string(), "+BRAVO".to_string()],
        }],
    )]);
    let res = m
        .stage_hunks(&hunks)
        .expect("hunk stage without index file");
    assert!(res.success, "{res:?}");
    let staged = {
        let out = Command::new("git")
            .args(["show", ":f.txt"])
            .current_dir(&repo)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    assert_eq!(
        staged, "alpha\nBRAVO",
        "base had no trailing newline, staged keeps none"
    );
}

#[test]
fn commit_with_blob_dir_collision_in_index_drops_shadowed_entry() {
    let repo = init_repo("commit-collision");
    write(&repo, "a.txt", "loose\n");
    commit_all(&repo, "c1");
    let head_blob = git(&repo, &["rev-parse", "HEAD:a.txt"]);
    let m = GitMutationManager::new(&repo);
    m.stage(&["a.txt".to_string()]).expect("stage");

    // Hand-write an index containing both "a" (blob) and "a/b.txt":
    // building the tree must stop at the blob/directory collision
    // instead of panicking, and the shadowed path is dropped.
    write(&repo, "b.txt", "nested\n");
    let blob_oid = ObjectId::from_hex(&head_blob).expect("blob");
    let _ = blob_oid;
    let entries = BTreeMap::from([
        (
            "a".to_string(),
            IndexEntry {
                mode: 0o100644,
                oid: ObjectId::from_hex(&head_blob).unwrap(),
                path: "a".to_string(),
                size: 6,
            },
        ),
        (
            "a/b.txt".to_string(),
            IndexEntry {
                mode: 0o100644,
                oid: ObjectId::from_hex(&head_blob).unwrap(),
                path: "a/b.txt".to_string(),
                size: 6,
            },
        ),
    ]);
    write_index(&repo.join(".git"), &entries).expect("write colliding index");
    let res = m
        .commit("collision commit", None, None)
        .expect("commit runs");
    assert!(res.success, "{res:?}");
    let tree_listing = git(&repo, &["ls-tree", "-r", "--name-only", "HEAD"]);
    assert_eq!(
        tree_listing, "a",
        "shadowed a/b.txt dropped behind the blob entry"
    );
}

#[test]
fn differ_on_missing_tree_object_errors_honestly() {
    // diff_commits surfaces object-store errors instead of inventing
    // an empty diff when a commit's tree cannot be read.
    let repo = init_repo("differ-missing-tree");
    write(&repo, "a.ts", "export function a(): number { return 1; }\n");
    commit_all(&repo, "c1");
    let head = git(&repo, &["rev-parse", "HEAD"]);
    let tree_hex = git(&repo, &["rev-parse", "HEAD^{tree}"]);
    let obj = repo.join(format!(
        ".git/objects/{}/{}",
        &tree_hex[..2],
        &tree_hex[2..]
    ));
    if obj.is_file() {
        fs::remove_file(&obj).unwrap();
    }
    let result = GitDiffEngine::new(&repo).diff_commits(&head, &head);
    assert!(
        result.is_err(),
        "missing tree object must error: {result:?}"
    );
}

/* ---------------- ref-write Io arms (commit / merge / revert) ---------------- */

fn block_branch_ref(repo: &Path) {
    let ref_path = repo.join(".git/refs/heads/main");
    fs::remove_file(&ref_path).unwrap();
    fs::create_dir_all(&ref_path).unwrap();
}

#[test]
fn ref_write_failures_surface_as_errors() {
    // Commit: staged change, branch ref replaced by a directory.
    let repo = init_repo("refwrite-commit");
    write(&repo, "a.txt", "a\n");
    commit_all(&repo, "c1");
    write(&repo, "a.txt", "a2\n");
    let m = GitMutationManager::new(&repo);
    m.stage(&["a.txt".to_string()]).expect("stage");
    block_branch_ref(&repo);
    let err = m.commit("c2", None, None).expect_err("commit must fail");
    assert!(format!("{err:?}").contains("Io"), "{err:?}");

    // Merge: feature branch ready, main ref blocked.
    let repo = init_repo("refwrite-merge");
    write(&repo, "a.txt", "a\n");
    commit_all(&repo, "c1");
    git(&repo, &["checkout", "-b", "feature"]);
    write(&repo, "b.txt", "b\n");
    commit_all(&repo, "feature c");
    git(&repo, &["checkout", "main"]);
    block_branch_ref(&repo);
    let err = GitMutationManager::new(&repo)
        .merge(&MergeRequest {
            source_branch: "feature".to_string(),
            strategy: None,
        })
        .expect_err("merge must fail");
    assert!(format!("{err:?}").contains("Io"), "{err:?}");

    // Revert: HEAD~1 revert with main ref blocked.
    let repo = init_repo("refwrite-revert");
    write(&repo, "a.txt", "a\n");
    commit_all(&repo, "c1");
    write(&repo, "a.txt", "a2\n");
    commit_all(&repo, "c2");
    let c2 = git(&repo, &["rev-parse", "HEAD"]);
    block_branch_ref(&repo);
    let err = GitMutationManager::new(&repo)
        .revert(&RevertRequest { commit_oid: c2 })
        .expect_err("revert must fail");
    assert!(format!("{err:?}").contains("Io"), "{err:?}");
}
