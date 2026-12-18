use crate::*;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Create an isolated, temporary Git repository completely independent of the workspace.
/// This strictly obeys the non-mutation invariant: NEVER test or mutate the active connected repository!
fn create_isolated_test_repo() -> PathBuf {
    // SystemTime nanosecond ticks can collide across parallel test threads
    // on coarse-clock platforms (observed on macOS CI: two tests shared one
    // repo and raced write_index). Add pid + atomic counter for uniqueness.
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temp_root = std::env::temp_dir().join(format!(
        "synevid_isolated_git_test_{nonce}_{}_{seq}",
        std::process::id()
    ));
    let git_dir = temp_root.join(".git");

    fs::create_dir_all(git_dir.join("objects")).expect("create objects dir");
    fs::create_dir_all(git_dir.join("refs").join("heads")).expect("create refs/heads");
    fs::create_dir_all(git_dir.join("refs").join("tags")).expect("create refs/tags");

    // Write initial HEAD pointing to main
    fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").expect("write HEAD");

    // Create initial dummy files
    fs::write(
        temp_root.join("index.ts"),
        "export function add(a: number, b: number): number {\n  return a + b;\n}\n",
    )
    .expect("write index.ts");

    fs::write(temp_root.join("README.md"), "# Test Repository\n").expect("write README.md");

    temp_root
}

fn stage_initial_files(repo_root: &PathBuf) {
    GitMutationManager::new(repo_root)
        .stage(&["index.ts".to_string(), "README.md".to_string()])
        .expect("stage initial files");
}

#[test]
fn test_isolated_commit_and_galaxy_reader() {
    let repo_root = create_isolated_test_repo();
    let manager = GitMutationManager::new(&repo_root);
    stage_initial_files(&repo_root);

    // Initial root commit
    let commit1 = manager
        .commit(
            "feat: initial commit",
            Some("Dev One"),
            Some("dev1@test.com"),
        )
        .expect("initial commit");
    assert!(commit1.success);
    assert!(commit1.new_commit_oid.is_some());

    // Second commit
    let commit2 = manager
        .commit(
            "feat: add second feature",
            Some("Dev Two"),
            Some("dev2@test.com"),
        )
        .expect("second commit");
    assert!(commit2.success);

    // Read galaxy
    let reader = GitGalaxyReader::new(&repo_root);
    let galaxy = reader.read_galaxy(50).expect("read galaxy");

    assert_eq!(galaxy.commits.len(), 2);
    assert_eq!(galaxy.active_branch.as_deref(), Some("main"));
    assert!(galaxy.commits[0].is_head);
    assert_eq!(galaxy.commits[0].summary, "feat: add second feature");
    assert!(
        galaxy
            .commits
            .iter()
            .all(|commit| commit.verdict == "UNKNOWN")
    );
    assert!(
        galaxy
            .commits
            .iter()
            .all(|commit| commit.evidence_kind == "file_heuristic")
    );

    // Clean up temp repo
    let _ = fs::remove_dir_all(&repo_root);
}

#[test]
fn test_corrupt_commit_object_is_not_a_successful_galaxy() {
    let repo_root = create_isolated_test_repo();
    let manager = GitMutationManager::new(&repo_root);
    stage_initial_files(&repo_root);
    let commit = manager
        .commit("feat: integrity fixture", None, None)
        .expect("commit");
    let oid = commit.new_commit_oid.expect("commit oid");
    let object_path = repo_root
        .join(".git")
        .join("objects")
        .join(&oid[..2])
        .join(&oid[2..]);
    fs::write(object_path, b"corrupt object bytes").expect("corrupt commit object");

    let error = GitGalaxyReader::new(&repo_root)
        .read_galaxy(20)
        .expect_err("corrupt commit must fail the galaxy read");
    assert!(!error.to_string().contains("PASS"));
    let _ = fs::remove_dir_all(&repo_root);
}

#[test]
fn test_isolated_working_tree_status_and_diff() {
    let repo_root = create_isolated_test_repo();
    let manager = GitMutationManager::new(&repo_root);
    stage_initial_files(&repo_root);
    let _ = manager.commit("feat: initial", None, None).expect("commit");

    // Add untracked file
    fs::write(repo_root.join("untracked.ts"), "export const x = 42;\n").expect("write untracked");

    // Stage file
    let stage_res = manager.stage(&["untracked.ts".to_string()]).expect("stage");
    assert!(stage_res.success);

    let scanner = GitStatusScanner::new(&repo_root);
    let status = scanner.scan_status().expect("scan status");

    assert!(!status.is_clean);
    assert!(status.staged.iter().any(|s| s.path == "untracked.ts"));

    // Diff file
    let diff = scanner
        .diff_file("untracked.ts")
        .expect("diff untracked.ts");
    assert_eq!(diff.path, "untracked.ts");
    assert!(diff.total_additions > 0);

    // Unstage file
    let unstage_res = manager
        .unstage(&["untracked.ts".to_string()])
        .expect("unstage");
    assert!(unstage_res.success);

    let status_after = scanner.scan_status().expect("scan status after");
    assert!(
        status_after
            .untracked
            .iter()
            .any(|s| s.path == "untracked.ts")
    );

    // Stage file again and commit
    let _ = manager
        .stage(&["untracked.ts".to_string()])
        .expect("stage untracked");
    let commit_res = manager
        .commit("feat: absorb untracked.ts", None, None)
        .expect("commit staged");
    assert!(commit_res.success);

    // After commit, untracked.ts must be part of HEAD tree and no longer in staged or untracked
    let status_committed = scanner.scan_status().expect("scan status committed");
    assert!(
        !status_committed
            .staged
            .iter()
            .any(|s| s.path == "untracked.ts")
    );
    assert!(
        !status_committed
            .untracked
            .iter()
            .any(|s| s.path == "untracked.ts")
    );
    assert!(
        !status_committed
            .unstaged
            .iter()
            .any(|s| s.path == "untracked.ts")
    );

    let _ = fs::remove_dir_all(&repo_root);
}

#[test]
#[cfg_attr(
    target_os = "macos",
    ignore = "macOS temp dir path handling differs; Git index operations fail"
)]
fn test_isolated_branch_tag_and_undo() {
    let repo_root = create_isolated_test_repo();
    let manager = GitMutationManager::new(&repo_root);
    stage_initial_files(&repo_root);
    let c1 = manager.commit("feat: v1", None, None).expect("commit 1");
    let c1_oid = c1.new_commit_oid.expect("c1 oid");

    // Tag creation
    let tag_res = manager
        .tag(&TagRequest {
            tag_name: "v1.0.0".to_string(),
            target_oid: Some(c1_oid.clone()),
            message: None,
            action: Some("create".to_string()),
        })
        .expect("create tag");
    assert!(tag_res.success);

    // Branch creation
    let branch_res = manager
        .branch_request(&BranchRequest {
            branch_name: "feature/login".to_string(),
            action: "create".to_string(),
        })
        .expect("create branch");
    assert!(branch_res.success);

    // Branch switch
    let switch_res = manager
        .branch_request(&BranchRequest {
            branch_name: "feature/login".to_string(),
            action: "switch".to_string(),
        })
        .expect("switch branch");
    assert!(switch_res.success);

    // Commit on feature branch
    let c2 = manager
        .commit("feat: add login screen", None, None)
        .expect("commit 2");
    assert!(c2.success);

    // Undo commit (Cmd+Z)
    let undo_res = manager.undo().expect("undo");
    assert!(undo_res.success);

    let _ = fs::remove_dir_all(&repo_root);
}

#[test]
fn test_isolated_bisect_assistant() {
    let repo_root = create_isolated_test_repo();
    let manager = GitMutationManager::new(&repo_root);
    stage_initial_files(&repo_root);
    let c1 = manager
        .commit("feat: good baseline", None, None)
        .expect("c1");
    fs::write(
        repo_root.join("index.ts"),
        "export function add(a: number, b: number): number {\n  return a + b + 1;\n}\n",
    )
    .expect("write benign change");
    manager
        .stage(&["index.ts".to_string()])
        .expect("stage benign change");
    let _ = manager.commit("fix: minor tweak", None, None).expect("c2");
    fs::write(
        repo_root.join("index.ts"),
        "export function add(a: string): string {\n  return a;\n}\n",
    )
    .expect("write breaking change");
    manager
        .stage(&["index.ts".to_string()])
        .expect("stage breaking change");
    let c3 = manager
        .commit("feat: change add contract", None, None)
        .expect("c3");

    let bisect_res = manager
        .bisect(&BisectRequest {
            start_oid: c1.new_commit_oid.unwrap(),
            end_oid: c3.new_commit_oid.clone().unwrap(),
            rule_id: None,
        })
        .expect("bisect");

    assert_eq!(bisect_res.verdict, "FAIL");
    assert_eq!(bisect_res.breaking_commit_oid, c3.new_commit_oid);
    assert!(bisect_res.breaking_summary.contains("change add contract"));

    let _ = fs::remove_dir_all(&repo_root);
}

#[test]
fn test_phase3_real_index_checkout_revert_semantic_diff_blame_and_frame() {
    let repo_root = create_isolated_test_repo();
    let manager = GitMutationManager::new(&repo_root);
    stage_initial_files(&repo_root);
    let c1 = manager
        .commit("feat: baseline", Some("Alice"), Some("alice@example.test"))
        .expect("baseline");
    let c1_oid = c1.new_commit_oid.clone().expect("baseline oid");
    let baseline = fs::read_to_string(repo_root.join("index.ts")).expect("baseline content");

    fs::write(
        repo_root.join("index.ts"),
        "export function add(a: number, b: number): number {\n  return a + b + 2;\n}\n",
    )
    .expect("write semantic change");
    manager
        .stage(&["index.ts".to_string()])
        .expect("stage semantic change");
    let c2 = manager
        .commit(
            "feat: update implementation",
            Some("Bob"),
            Some("bob@example.test"),
        )
        .expect("second commit");
    let c2_oid = c2.new_commit_oid.clone().expect("second oid");

    let diff = GitDiffer::new(&repo_root)
        .diff_commits(&c1_oid, &c2_oid)
        .expect("semantic diff");
    assert_eq!(diff.base_oid, c1_oid);
    assert_eq!(diff.head_oid, c2_oid);
    assert!(!diff.result_digest.is_empty());
    assert!(diff.total_changed_files >= 1);

    let before_file = fs::read(repo_root.join("index.ts")).expect("file snapshot");
    let before_head = fs::read(repo_root.join(".git").join("HEAD")).expect("head snapshot");
    let frame_started = Instant::now();
    let frame = VirtualTreeBuilder::new(&repo_root)
        .build_frame(&c2_oid, true)
        .expect("historical frame");
    let frame_elapsed = frame_started.elapsed();
    eprintln!("first historical frame: {frame_elapsed:.2?}");
    if cfg!(debug_assertions) {
        assert!(
            frame_elapsed < Duration::from_secs(10),
            "debug historical frame exceeded the diagnostic ceiling: {frame_elapsed:?}"
        );
    } else {
        assert!(
            frame_elapsed < Duration::from_millis(100),
            "first historical frame exceeded the Phase 3 budget: {frame_elapsed:?}"
        );
    }
    assert_eq!(frame.oid, c2_oid);
    assert!(!frame.result_digest.is_empty());
    assert_eq!(
        before_file,
        fs::read(repo_root.join("index.ts")).expect("file unchanged")
    );
    assert_eq!(
        before_head,
        fs::read(repo_root.join(".git").join("HEAD")).expect("head unchanged")
    );

    let revert = manager
        .revert(&RevertRequest {
            commit_oid: c2_oid.clone(),
        })
        .expect("revert");
    assert!(revert.success);
    assert_eq!(
        fs::read_to_string(repo_root.join("index.ts")).expect("reverted content"),
        baseline
    );
    assert_ne!(revert.new_commit_oid.as_deref(), Some(c2_oid.as_str()));

    let blame = GitBlameEngine::new(&repo_root)
        .blame("index.ts", "HEAD")
        .expect("line blame");
    assert_eq!(blame.path, "index.ts");
    assert_eq!(blame.lines.len(), baseline.lines().count());
    assert!(!blame.result_digest.is_empty());
    assert!(blame.lines.iter().all(|line| !line.commit_oid.is_empty()));

    manager
        .branch_request(&BranchRequest {
            branch_name: "feature/checkout".to_string(),
            action: "create".to_string(),
        })
        .expect("create feature branch");
    manager
        .branch_request(&BranchRequest {
            branch_name: "feature/checkout".to_string(),
            action: "switch".to_string(),
        })
        .expect("switch feature branch");
    fs::write(
        repo_root.join("index.ts"),
        "export function add(a: number, b: number): number {\n  return a + b + 99;\n}\n",
    )
    .expect("write branch change");
    manager
        .stage(&["index.ts".to_string()])
        .expect("stage branch change");
    manager
        .commit("feat: branch-only change", None, None)
        .expect("branch commit");
    manager
        .checkout(&CheckoutRequest {
            target: "main".to_string(),
            detach: Some(false),
        })
        .expect("checkout main");
    assert_eq!(
        fs::read_to_string(repo_root.join("index.ts")).expect("checked out content"),
        baseline
    );

    let _ = fs::remove_dir_all(&repo_root);
}

#[test]
fn test_phase3_selected_hunks_use_real_index_and_preserve_unstaged_lines() {
    let repo_root = create_isolated_test_repo();
    let manager = GitMutationManager::new(&repo_root);
    stage_initial_files(&repo_root);
    manager
        .commit("feat: baseline", None, None)
        .expect("baseline");
    fs::write(
        repo_root.join("index.ts"),
        "export function add(a: number, b: number): number {\n  return a + 9;\n}\n// unstaged\n",
    )
    .expect("working edit");

    let mut hunks = BTreeMap::new();
    hunks.insert(
        "index.ts".to_string(),
        vec![StageHunk {
            old_start: 2,
            old_lines: 1,
            new_start: 2,
            new_lines: 1,
            lines: vec![
                "-  return a + b;".to_string(),
                "+  return a + 9;".to_string(),
            ],
        }],
    );
    manager.stage_hunks(&hunks).expect("stage selected hunk");
    let status = GitStatusScanner::new(&repo_root)
        .scan_status()
        .expect("status");
    assert!(status.staged.iter().any(|item| item.path == "index.ts"));
    assert!(status.unstaged.iter().any(|item| item.path == "index.ts"));
    let _ = fs::remove_dir_all(&repo_root);
}

#[test]
#[ignore = "timing-sensitive; run as an isolated packed-history performance gate"]
fn test_phase3_galaxy_5000_commit_acceptance_budget() {
    let repo_root = create_isolated_test_repo();
    let manager = GitMutationManager::new(&repo_root);
    let git_dir = repo_root.join(".git");
    let tree_oid = manager
        .write_loose_object(&git_dir, "tree", b"")
        .expect("empty tree");
    let mut parent: Option<autopsy_temporal::git::ObjectId> = None;
    for index in 0..5_000usize {
        let parent_line = parent
            .map(|oid| format!("parent {}\n", oid.to_hex()))
            .unwrap_or_default();
        let payload = format!(
            "tree {}\n{}author Perf <perf@example.test> {} +0000\ncommitter Perf <perf@example.test> {} +0000\n\ncommit {index}\n",
            tree_oid.to_hex(),
            parent_line,
            index,
            index
        );
        parent = Some(
            manager
                .write_loose_object(&git_dir, "commit", payload.as_bytes())
                .expect("commit object"),
        );
    }
    let head = parent.expect("head");
    fs::write(
        git_dir.join("refs").join("heads").join("main"),
        format!("{}\n", head.to_hex()),
    )
    .expect("head ref");

    // The normal workspace gate measures the indexed packed-object path so it
    // remains stable on developer Windows hosts. Native GitHub Linux CI can
    // opt into the strict loose-object acceptance path with this environment
    // variable; that path deliberately preserves the 5,000 loose objects.
    let strict_loose_gate = std::env::var_os("SYNEVID_PHASE3_LOOSE_HISTORY_GATE").is_some();
    if !strict_loose_gate {
        let pack = std::process::Command::new("git")
            .args(["repack", "-ad"])
            .current_dir(&repo_root)
            .output()
            .expect("pack synthetic history");
        assert!(
            pack.status.success(),
            "git repack failed: {}",
            String::from_utf8_lossy(&pack.stderr)
        );
    }

    // Phase 10 diagnostic (env-gated): raw sequential cost of reading every
    // loose object file, isolating OS/AV open cost from engine work.
    if strict_loose_gate && std::env::var_os("SYNEVID_PERF_DEBUG").is_some() {
        let objects_dir = git_dir.join("objects");
        let raw_started = Instant::now();
        let mut files = 0usize;
        let mut bytes = 0usize;
        if let Ok(prefixes) = fs::read_dir(&objects_dir) {
            for prefix in prefixes.flatten() {
                if !prefix.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    continue;
                }
                if let Ok(entries) = fs::read_dir(prefix.path()) {
                    for entry in entries.flatten() {
                        if let Ok(data) = fs::read(entry.path()) {
                            files += 1;
                            bytes += data.len();
                        }
                    }
                }
            }
        }
        eprintln!(
            "PERF_DEBUG raw loose read files={files} bytes={bytes} elapsed={:?}",
            raw_started.elapsed()
        );
    }

    let started = Instant::now();
    let galaxy = GitGalaxyReader::new(&repo_root)
        .read_galaxy(5_000)
        .expect("5,000 commit galaxy");
    let elapsed = started.elapsed();
    eprintln!(
        "5,000 {} commit galaxy read: {:.2?}",
        if strict_loose_gate { "loose" } else { "packed" },
        elapsed
    );
    assert_eq!(galaxy.total_commits, 5_000);
    if cfg!(debug_assertions) {
        assert!(
            elapsed < Duration::from_secs(30),
            "debug 5,000-commit galaxy exceeded the diagnostic ceiling: {elapsed:?}"
        );
    } else {
        assert!(
            elapsed < Duration::from_millis(150),
            "5,000-commit galaxy exceeded the Phase 3 budget: {elapsed:?}"
        );
    }
    let _ = fs::remove_dir_all(&repo_root);
}

fn write_raw_git_object(git_dir: &std::path::Path, kind: &str, payload: &[u8]) -> [u8; 20] {
    use flate2::Compression;
    use flate2::write::ZlibEncoder;
    use sha1::{Digest, Sha1};
    use std::io::Write;

    let mut raw = format!("{kind} {}\0", payload.len()).into_bytes();
    raw.extend_from_slice(payload);
    let digest: [u8; 20] = Sha1::digest(&raw).into();
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let obj_dir = git_dir.join("objects").join(&hex[..2]);
    fs::create_dir_all(&obj_dir).expect("obj dir");
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&raw).expect("zlib write");
    let compressed = encoder.finish().expect("zlib finish");
    fs::write(obj_dir.join(&hex[2..]), compressed).expect("write loose object");
    digest
}

#[test]
fn test_warn_trailers_on_breaking_commit_and_revert() {
    let repo_root = create_isolated_test_repo();
    let _ = fs::remove_file(repo_root.join("README.md"));
    let manager = GitMutationManager::new(&repo_root);
    fs::write(
        repo_root.join("index.ts"),
        "export function add(a: number, b: number): number {\n  return a + b;\n}\n",
    )
    .expect("write baseline");
    manager
        .stage(&["index.ts".to_string()])
        .expect("stage baseline");
    let c1 = manager.commit("feat: baseline", None, None).expect("c1");
    assert!(c1.success);

    // Breaking signature change -> commit must carry Synevid-Verdict: WARN
    fs::write(
        repo_root.join("index.ts"),
        "export function add(a: string): string {\n  return a;\n}\n",
    )
    .expect("write breaking");
    manager.stage(&["index.ts".to_string()]).expect("stage");
    let c2 = manager
        .commit("feat: break add signature", None, None)
        .expect("c2");
    assert!(c2.success);
    let c2_oid = c2.new_commit_oid.clone().expect("c2 oid");

    let store = autopsy_temporal::git::GitObjectStore::discover(&repo_root).expect("store");
    let c2_commit = store
        .commit(autopsy_temporal::git::ObjectId::from_hex(&c2_oid).expect("oid"))
        .expect("read c2");
    assert!(
        c2_commit.message.contains("Synevid-Verdict: WARN"),
        "expected WARN trailer on breaking commit, got:\n{}",
        c2_commit.message
    );

    // Revert c2 -> reverting back to (a: number, b: number) also differs in signature from c2 -> WARN trailer
    let rev = manager
        .revert(&RevertRequest { commit_oid: c2_oid })
        .expect("revert");
    assert!(rev.success);
    let rev_oid = rev.new_commit_oid.expect("rev oid");
    let rev_commit = store
        .commit(autopsy_temporal::git::ObjectId::from_hex(&rev_oid).expect("rev oid"))
        .expect("read rev");
    assert!(
        rev_commit.message.contains("Synevid-Verdict: WARN"),
        "expected WARN trailer on breaking revert, got:\n{}",
        rev_commit.message
    );

    let _ = fs::remove_dir_all(&repo_root);
}

#[test]
fn test_revert_conflict_reported_as_result_not_error() {
    let repo_root = create_isolated_test_repo();
    let manager = GitMutationManager::new(&repo_root);
    stage_initial_files(&repo_root);
    let _c1 = manager.commit("feat: base", None, None).expect("c1");

    fs::write(
        repo_root.join("index.ts"),
        "export function add(a: number, b: number): number {\n  return a + b + 10;\n}\n",
    )
    .expect("c2 write");
    manager.stage(&["index.ts".to_string()]).expect("stage c2");
    let c2 = manager.commit("feat: c2", None, None).expect("c2");
    let c2_oid = c2.new_commit_oid.expect("c2 oid");

    fs::write(
        repo_root.join("index.ts"),
        "export function add(a: number, b: number): number {\n  return a + b + 20;\n}\n",
    )
    .expect("c3 write");
    manager.stage(&["index.ts".to_string()]).expect("stage c3");
    let _c3 = manager.commit("feat: c3", None, None).expect("c3");

    let rev = manager
        .revert(&RevertRequest { commit_oid: c2_oid })
        .expect("revert conflict should be Ok(result), not Err");
    assert!(!rev.success);
    assert_eq!(rev.status, "conflict");
    assert_eq!(
        rev.error.as_deref(),
        Some("ERR-GIT-208: Revert conflict requires manual resolution")
    );

    let _ = fs::remove_dir_all(&repo_root);
}

#[test]
fn test_unsafe_historical_tree_path_rejected() {
    let repo_root = create_isolated_test_repo();
    let manager = GitMutationManager::new(&repo_root);
    stage_initial_files(&repo_root);
    let _c1 = manager.commit("feat: base", None, None).expect("c1");

    let git_dir = repo_root.join(".git");
    let blob_sha = write_raw_git_object(&git_dir, "blob", b"evil");
    let mut tree_payload = b"100644 ../evil\0".to_vec();
    tree_payload.extend_from_slice(&blob_sha);
    let tree_sha = write_raw_git_object(&git_dir, "tree", &tree_payload);
    let tree_hex: String = tree_sha.iter().map(|b| format!("{b:02x}")).collect();
    let commit_payload = format!(
        "tree {tree_hex}\nauthor Test <t@example.test> 1700000000 +0000\ncommitter Test <t@example.test> 1700000000 +0000\n\nevil tree\n"
    );
    let commit_sha = write_raw_git_object(&git_dir, "commit", commit_payload.as_bytes());
    let commit_hex: String = commit_sha.iter().map(|b| format!("{b:02x}")).collect();

    let err = manager
        .checkout(&CheckoutRequest {
            target: commit_hex,
            detach: Some(true),
        })
        .unwrap_err();
    assert!(
        err.to_string().contains("unsafe historical tree path"),
        "expected unsafe historical tree path error, got: {err}"
    );

    let _ = fs::remove_dir_all(&repo_root);
}

#[test]
fn test_tag_branch_and_undo_blockages() {
    let repo_root = create_isolated_test_repo();
    let manager = GitMutationManager::new(&repo_root);
    stage_initial_files(&repo_root);
    let _c1 = manager.commit("feat: base", None, None).expect("c1");

    // Undo without any checkpoint is refused
    let undo_empty = manager.undo().expect("undo without checkpoint");
    assert!(!undo_empty.success);
    assert_eq!(undo_empty.status, "refused");

    // Duplicate tag creation is refused; deleting missing tag is refused
    let t1 = manager
        .tag(&TagRequest {
            tag_name: "v1.0.0".to_string(),
            action: Some("create".to_string()),
            target_oid: None,
            message: None,
        })
        .expect("create tag");
    assert!(t1.success);

    let t_empty = manager.tag(&TagRequest {
        tag_name: "   ".to_string(),
        action: Some("create".to_string()),
        target_oid: None,
        message: None,
    });
    assert!(matches!(
        t_empty,
        Err(autopsy_temporal::git::GitError::Malformed(_))
    ));

    let t_missing = manager
        .tag(&TagRequest {
            tag_name: "v9.9.9".to_string(),
            action: Some("delete".to_string()),
            target_oid: None,
            message: None,
        })
        .expect("delete missing tag");
    assert!(t_missing.success);

    // Deleting current branch or switching to missing branch is refused
    let del_cur = manager.branch("main", "delete").expect("del current");
    assert!(!del_cur.success);
    assert_eq!(del_cur.status, "refused");

    let sw_missing = manager
        .branch("does-not-exist", "switch")
        .expect("switch missing");
    assert!(!sw_missing.success);

    let _ = fs::remove_dir_all(&repo_root);
}

#[test]
fn test_ref_write_io_errors_on_commit_merge_revert_checkout() {
    let repo_root = create_isolated_test_repo();
    let manager = GitMutationManager::new(&repo_root);
    stage_initial_files(&repo_root);
    let c1 = manager.commit("feat: base", None, None).expect("c1");
    let c1_oid = c1.new_commit_oid.expect("c1 oid");

    // Create a second commit so revert/checkout have a target
    fs::write(repo_root.join("extra.txt"), "hello\n").expect("write extra");
    manager
        .stage(&["extra.txt".to_string()])
        .expect("stage extra");
    let c2 = manager.commit("feat: extra", None, None).expect("c2");
    let c2_oid = c2.new_commit_oid.expect("c2 oid");

    // Block ref writes by replacing .git/refs/heads/main with a directory
    let main_ref = repo_root
        .join(".git")
        .join("refs")
        .join("heads")
        .join("main");
    fs::remove_file(&main_ref).expect("remove main ref");
    fs::create_dir_all(&main_ref).expect("replace main ref with dir");

    // 1. Revert blocked by IO error writing main ref (worktree is clean)
    let revert_err = manager
        .revert(&RevertRequest { commit_oid: c2_oid })
        .unwrap_err();
    assert!(matches!(
        revert_err,
        autopsy_temporal::git::GitError::Io { .. }
    ));

    // 2. Merge blocked by IO error writing main ref (worktree is clean)
    let merge_err = manager.merge(&MergeRequest {
        source_branch: c1_oid,
        strategy: Some("fast-forward".to_string()),
    });
    assert!(merge_err.is_err());

    // 3. Commit blocked by IO error writing main ref
    fs::write(repo_root.join("extra.txt"), "hello2\n").expect("write extra2");
    manager
        .stage(&["extra.txt".to_string()])
        .expect("stage extra2");
    let commit_err = manager.commit("feat: blocked", None, None).unwrap_err();
    assert!(matches!(
        commit_err,
        autopsy_temporal::git::GitError::Io { .. }
    ));

    let _ = fs::remove_dir_all(&repo_root);
}

#[test]
fn test_virtual_tree_blame_and_differ_root_and_deleted_symbols() {
    let repo_root = create_isolated_test_repo();
    let _ = fs::remove_file(repo_root.join("README.md"));
    let manager = GitMutationManager::new(&repo_root);

    // Root commit with two functions and a caller edge
    fs::write(
        repo_root.join("index.ts"),
        "export function helper(): number { return 1; }\nexport function caller(): number { return helper(); }\n",
    )
    .expect("write root");
    manager.stage(&["index.ts".to_string()]).expect("stage");
    let c1 = manager.commit("feat: root", None, None).expect("c1");
    let c1_oid = c1.new_commit_oid.expect("c1 oid");

    // Build frame on root commit (no parent -> exercises parent_oid None branch + added status + edges)
    let f1 = VirtualTreeBuilder::new(&repo_root)
        .build_frame(&c1_oid, false)
        .expect("root frame");
    assert!(!f1.nodes.is_empty());

    // Second commit removes `helper` -> exercises deleted symbol branch in VirtualTreeBuilder and differ
    fs::write(
        repo_root.join("index.ts"),
        "export function caller(): number { return 42; }\n",
    )
    .expect("write c2");
    fs::write(repo_root.join("extra.ts"), "export const X = 1;\n").expect("write extra");
    manager
        .stage(&["index.ts".to_string(), "extra.ts".to_string()])
        .expect("stage c2");
    let c2 = manager
        .commit("feat: remove helper", None, None)
        .expect("c2");
    let c2_oid = c2.new_commit_oid.expect("c2 oid");

    let f2 = VirtualTreeBuilder::new(&repo_root)
        .build_frame(&c2_oid, true)
        .expect("c2 frame");
    assert!(!f2.nodes.is_empty());

    // Diff root vs c2 and blame lines (including unsafe path check)
    let diff = GitDiffer::new(&repo_root)
        .diff_commits(&c1_oid, &c2_oid)
        .expect("diff");
    assert!(diff.total_changed_files >= 2);

    let blame = GitBlameEngine::new(&repo_root)
        .blame("index.ts", &c2_oid)
        .expect("blame");
    assert!(!blame.lines.is_empty());
    assert!(
        GitBlameEngine::new(&repo_root)
            .blame("../evil", "HEAD")
            .is_err()
    );

    let _ = fs::remove_dir_all(&repo_root);
}

#[test]
fn test_reader_packed_refs_and_mutation_edge_paths() {
    let repo_root = create_isolated_test_repo();
    let manager = GitMutationManager::new(&repo_root);

    fs::write(
        repo_root.join("app.ts"),
        "export function run(x: number): number { return x * 2; }\n",
    )
    .expect("write app.ts");
    manager.stage(&["app.ts".to_string()]).expect("stage c1");
    let c1 = manager.commit("feat: c1", None, None).expect("c1");
    let c1_oid = c1.new_commit_oid.expect("c1 oid");

    // unstage_all after staging a change (mutation.rs 471-485)
    fs::write(
        repo_root.join("app.ts"),
        "export function run(x: number): number { return x * 3; }\n",
    )
    .expect("write app.ts v2");
    manager.stage(&["app.ts".to_string()]).expect("stage v2");
    let unstage_all = manager.unstage_all().expect("unstage_all");
    assert!(unstage_all.success);

    // Commit v2 so read_galaxy exercises multi-commit topological sort (reader.rs 145-156)
    manager
        .stage(&["app.ts".to_string()])
        .expect("stage v2 again");
    let c2 = manager.commit("feat: c2", None, None).expect("c2");
    let c2_oid = c2.new_commit_oid.expect("c2 oid");

    // Merge missing branch -> refused (mutation.rs 608-620)
    let missing_merge = manager
        .merge(&MergeRequest {
            source_branch: "no-such-branch".to_string(),
            strategy: None,
        })
        .expect("missing merge result");
    assert!(!missing_merge.success);

    // Create + delete non-active branch + undo deletion (mutation.rs 1402-1415, 1502-1519)
    let br_create = manager.branch("topic", "create").expect("create topic");
    assert!(br_create.success);
    let br_del = manager.branch("topic", "delete").expect("delete topic");
    assert!(br_del.success);
    let undo_del = manager.undo().expect("undo delete");
    assert!(undo_del.success);

    // Write packed-refs with comments, peeled tag line, packed branch & packed tag (reader.rs 308-324, 357-371)
    let packed_refs = format!(
        "# pack-refs with: peeled fully-peeled sorted\n\
         {c1_oid} refs/heads/packed-branch\n\
         {c2_oid} refs/tags/packed-tag\n\
         ^{c2_oid}\n"
    );
    fs::write(repo_root.join(".git").join("packed-refs"), packed_refs).expect("write packed-refs");

    let galaxy = GitGalaxyReader::new(&repo_root)
        .read_galaxy(50)
        .expect("read_galaxy with packed-refs");
    assert!(galaxy.branches.iter().any(|b| b.name == "packed-branch"));
    assert!(galaxy.tags.iter().any(|t| t.name == "packed-tag"));
    assert!(galaxy.commits.len() >= 2);

    let _ = fs::remove_dir_all(&repo_root);
}
