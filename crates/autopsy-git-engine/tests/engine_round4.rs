//! Round-4 singles for `autopsy-git-engine`: differ contract-surface and
//! verdict arms, status scanner HEAD/index arms, blame edge cases
//! (unsafe path, binary blob, greedy matching, email-less authors), and
//! virtual-tree deletions.

use autopsy_git_engine::semantic::analyze_tree;
use autopsy_git_engine::{GitBlameEngine, GitDiffEngine, GitStatusScanner, VirtualTreeBuilder};
use autopsy_temporal::git::GitObjectStore;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-gitengine4-{}-{id}-{name}",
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
fn differ_contract_surface_and_verdict_arms() {
    let repo = init_repo("differ-kinds");
    write(
        &repo,
        "src/api.ts",
        "export function fetchCount(): number { return 1; }\n",
    );
    write(
        &repo,
        "src/plain.ts",
        "export function plain(): number { return 1; }\n",
    );
    let c1 = commit_all(&repo, "c1");

    // Identical endpoints: PASS verdict.
    let same = GitDiffEngine::new(&repo)
        .diff_commits(&c1, &c1)
        .expect("self diff");
    assert_eq!(same.verdict, "PASS", "{same:?}");

    // Added contract surface (new api.ts-named file) + symbol delta: WARN.
    write(
        &repo,
        "src/api_extra.ts",
        "export function extra(): number { return 2; }\n",
    );
    let c2 = commit_all(&repo, "c2 add api file");
    let added = GitDiffEngine::new(&repo)
        .diff_commits(&c1, &c2)
        .expect("added diff");
    assert!(
        added
            .drifted_contracts
            .iter()
            .any(|d| d.contains("Added contract surface")),
        "{:?}",
        added.drifted_contracts
    );
    assert_eq!(added.verdict, "WARN", "{added:?}");

    // Modified contract definition (api-named path, blob changed).
    write(
        &repo,
        "src/api.ts",
        "export function fetchCount(seed?: number): number { return seed ?? 1; }\n",
    );
    let c3 = commit_all(&repo, "c3 modify api file");
    let modified = GitDiffEngine::new(&repo)
        .diff_commits(&c2, &c3)
        .expect("modified diff");
    assert!(
        modified
            .drifted_contracts
            .iter()
            .any(|d| d.contains("Modified contract definition")),
        "{:?}",
        modified.drifted_contracts
    );

    // Removed contract surface.
    fs::remove_file(repo.join("src/api.ts")).unwrap();
    let c4 = commit_all(&repo, "c4 remove api file");
    let removed = GitDiffEngine::new(&repo)
        .diff_commits(&c3, &c4)
        .expect("removed diff");
    assert!(
        removed
            .drifted_contracts
            .iter()
            .any(|d| d.contains("Removed contract definition")),
        "{:?}",
        removed.drifted_contracts
    );
}

#[test]
fn status_head_and_index_arms() {
    let repo = init_repo("status-arms");
    write(&repo, "tracked.txt", "one\ntwo\n");
    let head = commit_all(&repo, "c1");

    // Detached HEAD scan.
    git(&repo, &["checkout", &head]);
    let detached = GitStatusScanner::new(&repo)
        .scan_status()
        .expect("detached scan");
    assert_eq!(detached.branch, "HEAD (detached)", "{detached:?}");
    git(&repo, &["checkout", "main"]);

    // HEAD manually pointed at a tags ref: branch string is the raw ref.
    git(&repo, &["tag", "v1"]);
    fs::write(repo.join(".git/HEAD"), "ref: refs/tags/v1\n").unwrap();
    let tagged = GitStatusScanner::new(&repo)
        .scan_status()
        .expect("tag-ref scan");
    assert_eq!(tagged.branch, "ref: refs/tags/v1", "{tagged:?}");
    git(&repo, &["checkout", "main"]);

    // rm --cached + worktree modification: index entry gone, HEAD compares.
    git(&repo, &["rm", "--cached", "tracked.txt"]);
    write(&repo, "tracked.txt", "one\nTWO\n");
    let status = GitStatusScanner::new(&repo)
        .scan_status()
        .expect("rm-cached scan");
    let all_paths: Vec<&str> = status
        .staged
        .iter()
        .chain(status.unstaged.iter())
        .chain(status.untracked.iter())
        .chain(status.deleted.iter())
        .map(|f| f.path.as_str())
        .collect();
    assert!(
        all_paths.contains(&"tracked.txt"),
        "rm-cached path reported: {all_paths:?}"
    );

    // diff_file status words: untracked and deleted.
    git(&repo, &["reset", "--hard", "HEAD"]);
    write(&repo, "brand-new.txt", "fresh\n");
    let untracked = GitStatusScanner::new(&repo)
        .diff_file("brand-new.txt")
        .expect("diff untracked");
    assert_eq!(untracked.status, "untracked", "{untracked:?}");

    fs::remove_file(repo.join("tracked.txt")).unwrap();
    let deleted = GitStatusScanner::new(&repo)
        .diff_file("tracked.txt")
        .expect("diff deleted");
    assert_eq!(deleted.status, "deleted", "{deleted:?}");
}

#[test]
fn status_gitignore_slash_only_line_tolerated() {
    let repo = init_repo("status-gitignore");
    write(&repo, ".gitignore", "/\nignored.txt\n# comment\n\n");
    write(&repo, "ignored.txt", "x\n");
    write(&repo, "kept.txt", "y\n");
    commit_all(&repo, "c1");
    let status = GitStatusScanner::new(&repo)
        .scan_status()
        .expect("scan with slash gitignore");
    assert!(
        status.untracked.iter().all(|f| f.path != "ignored.txt"),
        "slash-cleaned ignore pattern applies: {:?}",
        status.untracked
    );
}

#[test]
fn blame_edge_cases() {
    let repo = init_repo("blame-edges");
    write(&repo, "lines.txt", "alpha\nbravo\n");
    commit_all(&repo, "c1");

    // Unsafe path rejected before any object work.
    let err = GitBlameEngine::new(&repo)
        .blame("../escape.txt", "HEAD")
        .expect_err("unsafe");
    assert!(err.to_string().contains("unsafe blame path"), "{err}");

    // Binary (non-UTF8) blob at the blamed path: Unknown coverage, no lines.
    fs::write(repo.join("bin.dat"), [0xff_u8, 0xfe, 0x00, 0x01]).unwrap();
    commit_all(&repo, "c2 binary");
    let report = GitBlameEngine::new(&repo)
        .blame("bin.dat", "HEAD")
        .expect("binary blame");
    assert_eq!(report.coverage_state, "Unknown");
    assert!(report.lines.is_empty(), "{report:?}");
}

#[test]
fn blame_greedy_fallback_on_large_files() {
    let repo = init_repo("blame-big");
    let mut body = String::new();
    for i in 0..1500 {
        body.push_str(&format!("line {i}\n"));
    }
    write(&repo, "big.txt", &body);
    let c1 = commit_all(&repo, "c1 big");
    let mut changed = body.clone();
    changed = changed.replace("line 750\n", "changed line\n");
    changed.push_str("brand new tail\n");
    write(&repo, "big.txt", &changed);
    let c2 = commit_all(&repo, "c2 tweak");

    let report = GitBlameEngine::new(&repo)
        .blame("big.txt", "HEAD")
        .expect("big blame");
    assert_eq!(report.lines.len(), 1501, "every line attributed");
    assert_eq!(
        report.lines[750].commit_oid, c2,
        "changed line is c2: {:?}",
        report.lines[750]
    );
    assert_eq!(report.lines[1500].commit_oid, c2, "appended line is c2");
    assert_eq!(
        report.lines[0].commit_oid, c1,
        "unchanged head line stays c1"
    );
}

#[test]
fn blame_author_without_email_uses_raw_fallback() {
    let repo = init_repo("blame-no-email");
    write(&repo, "a.txt", "hello\n");
    let c1 = commit_all(&repo, "c1");
    // New tree whose only line differs, so blame attributes it to c2.
    write(&repo, "a.txt", "hello from no-email author\n");
    let blob = git(&repo, &["hash-object", "-w", "a.txt"]);
    let tree = {
        let mut mktree = std::process::Command::new("git")
            .args(["mktree"])
            .current_dir(&repo)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("mktree");
        use std::io::Write as _;
        mktree
            .stdin
            .as_mut()
            .unwrap()
            .write_all(format!("100644 blob {blob}\ta.txt\n").as_bytes())
            .unwrap();
        let out = mktree.wait_with_output().expect("mktree wait");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    // Hand-build a commit object whose author line has no <email> part.
    let content = format!(
        "tree {tree}\nparent {c1}\nauthor NoEmail 1700000000 +0000\ncommitter NoEmail 1700000000 +0000\n\nno-email commit\n"
    );
    let mut child = std::process::Command::new("git")
        .args([
            "hash-object",
            "-w",
            "-t",
            "commit",
            "--literally",
            "--stdin",
        ])
        .current_dir(&repo)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("hash-object");
    use std::io::Write as _;
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(content.as_bytes())
        .unwrap();
    let out = child.wait_with_output().expect("wait");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let c2 = String::from_utf8_lossy(&out.stdout).trim().to_string();
    git(&repo, &["update-ref", "HEAD", &c2]);

    let report = GitBlameEngine::new(&repo)
        .blame("a.txt", "HEAD")
        .expect("blame runs");
    assert_eq!(report.lines.len(), 1);
    assert_eq!(report.lines[0].commit_oid, c2);
    assert!(
        report.lines[0].author.contains("NoEmail"),
        "raw author fallback: {:?}",
        report.lines[0].author
    );
}

#[test]
fn semantic_temp_root_as_file_is_io_error() {
    use autopsy_temporal::git::GitError as TemporalGitError;
    let repo = init_repo("semantic-temp-file");
    write(&repo, "a.ts", "export function f(): number { return 1; }\n");
    let head = commit_all(&repo, "c1");

    let mut store = GitObjectStore::discover(&repo).expect("store");
    let head_oid = autopsy_temporal::git::ObjectId::from_hex(&head).expect("head id");
    let commit = store.commit(head_oid).expect("commit");

    // Pre-create the deterministic temp path as a regular file:
    // analyze_tree must surface the remove_dir_all failure as Io.
    let hash16: String =
        blake3::hash(format!("{}\0{}", repo.display(), commit.tree.to_hex()).as_bytes())
            .to_hex()
            .chars()
            .take(16)
            .collect();
    let temp_root = std::env::temp_dir().join(format!(
        "synevid_phase3_semantic_{}_{}",
        std::process::id(),
        hash16
    ));
    let _ = fs::remove_dir_all(&temp_root);
    let _ = fs::remove_file(&temp_root);
    fs::write(&temp_root, "blocker").unwrap();

    let result = analyze_tree(&repo, &store, commit.tree, "git:semantic-temp-file");
    let _ = fs::remove_file(&temp_root);
    match result {
        Err(TemporalGitError::Io { .. }) => {}
        Err(other) => panic!("temp-as-file surfaces Io, got {other:?}"),
        Ok(_) => panic!("temp-as-file must not succeed"),
    }
}

#[test]
fn semantic_rejects_unsafe_tree_path() {
    use std::io::Write as _;
    let repo = init_repo("semantic-unsafe");
    write(&repo, "a.ts", "export function f(): number { return 1; }\n");
    let head = commit_all(&repo, "c1");
    let blob_hex = git(&repo, &["rev-parse", "HEAD:a.ts"]);
    let blob = autopsy_temporal::git::ObjectId::from_hex(&blob_hex).expect("blob id");

    // Hand-build a tree object whose single entry is named "..".
    let mut tree_bytes = b"100644 ..\0".to_vec();
    tree_bytes.extend_from_slice(&blob.0);
    let mut proc = std::process::Command::new("git")
        .args(["hash-object", "-w", "-t", "tree", "--literally", "--stdin"])
        .current_dir(&repo)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("hash-object tree");
    proc.stdin.as_mut().unwrap().write_all(&tree_bytes).unwrap();
    let out = proc.wait_with_output().expect("wait");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let evil_tree_hex = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let evil_tree =
        autopsy_temporal::git::ObjectId::from_hex(&evil_tree_hex).expect("evil tree id");
    let _ = head;

    let store = GitObjectStore::discover(&repo).expect("store");
    match analyze_tree(&repo, &store, evil_tree, "git:evil") {
        Err(err) => assert!(err.to_string().contains("unsafe historical"), "{err}"),
        Ok(_) => panic!("unsafe tree path must be rejected"),
    }
}

#[test]
fn semantic_binary_blob_degrades_to_partial() {
    let repo = init_repo("semantic-binary");
    fs::write(repo.join("bin.ts"), [0xff_u8, 0xfe, 0x00, 0x01]).unwrap();
    let head = commit_all(&repo, "c1 binary");

    let store = GitObjectStore::discover(&repo).expect("store");
    let head_oid = autopsy_temporal::git::ObjectId::from_hex(&head).expect("head id");
    let commit = store.commit(head_oid).expect("commit");
    let state = analyze_tree(&repo, &store, commit.tree, "git:binary").expect("analyze runs");
    assert_eq!(state.coverage_state, autopsy_domain::CoverageState::Partial);
    assert!(!state.files.is_empty(), "binary file still inventoried");
}

#[test]
fn virtual_tree_reports_deleted_symbol_and_file() {
    let repo = init_repo("vt-deleted");
    write(
        &repo,
        "gone.ts",
        "export function helper(): number { return 1; }\n",
    );
    write(
        &repo,
        "stay.ts",
        "export function keeper(): number { return 2; }\n",
    );
    commit_all(&repo, "c1");
    fs::remove_file(repo.join("gone.ts")).unwrap();
    let c2 = commit_all(&repo, "c2 remove gone");

    let builder = VirtualTreeBuilder::new(&repo);
    let frame = builder.build_frame(&c2, false).expect("frame builds");
    assert!(
        frame.deleted_files.iter().any(|p| p == "gone.ts"),
        "deleted file listed: {:?}",
        frame.deleted_files
    );
    assert!(
        frame
            .nodes
            .iter()
            .any(|s| s.id.contains("helper") && s.diff_status == "deleted"),
        "deleted symbol visual: {:?}",
        frame
            .nodes
            .iter()
            .map(|s| (&s.id, &s.diff_status))
            .collect::<Vec<_>>()
    );
}
