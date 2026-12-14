//! Coverage-gap tests for `extensions.rs` handler paths not exercised by
//! step44 (llvm-cov all-targets zero lines, 2026-12-13): git_dir worktree/
//! commondir resolution (266–296), discover_test_files walk (342–411 via
//! test_select), temporal at-revision/too-large/empty branches
//! (426–557), lineage validation + root-commit + revision errors
//! (689–741), test_select handler end-to-end (1055–1154).

use autopsy_cli::extensions;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_SCRATCH: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT_SCRATCH.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-cli-ext-gaps-{}-{id}-{name}",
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

fn cli_for(repo_root: &Path) -> autopsy_cli::Cli {
    use clap::Parser;
    autopsy_cli::Cli::try_parse_from([
        "autopsy",
        "--repo-root",
        &repo_root.display().to_string(),
        "version",
    ])
    .expect("test cli must parse")
}

fn git(repo: &Path, args: &[&str], ts: Option<i64>) -> String {
    let mut cmd = Command::new("git");
    cmd.args(args).current_dir(repo);
    if let Some(ts) = ts {
        let date = format!("@{ts} +0000");
        cmd.env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_DATE", &date);
    }
    let out = cmd.output().expect("git must be runnable");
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

// ---------------------------------------------------------------------------
// compact_projection / resolve_top_k (pure)
// ---------------------------------------------------------------------------

#[test]
fn compact_projection_truncates_only_top_level_arrays() {
    let value = serde_json::json!({
        "items": [1, 2, 3, 4, 5],
        "small": [1, 2],
        "nested": {"deep": [9, 9, 9, 9]},
        "count": 5
    });
    let out = extensions::compact_projection(&value, 2);
    assert_eq!(out["items"], serde_json::json!([1, 2]));
    assert_eq!(out["items_omitted"], serde_json::json!(3));
    assert_eq!(out["compact"], serde_json::json!(true));
    assert_eq!(
        out["small"],
        serde_json::json!([1, 2]),
        "at/below top-k untouched"
    );
    assert_eq!(
        out["nested"]["deep"],
        serde_json::json!([9, 9, 9, 9]),
        "nested arrays are not sliced"
    );
    assert_eq!(out["count"], serde_json::json!(5));

    // Exactly top_k elements: not truncated, no omitted marker.
    let exact = extensions::compact_projection(&serde_json::json!({"a": [1, 2]}), 2);
    assert_eq!(exact["a"], serde_json::json!([1, 2]));
    assert!(exact.get("a_omitted").is_none());

    // Bare top-level array wraps explicitly.
    let bare = extensions::compact_projection(&serde_json::json!([1, 2, 3]), 2);
    assert_eq!(bare["items"], serde_json::json!([1, 2]));
    assert_eq!(bare["items_omitted"], serde_json::json!(1));
    assert_eq!(bare["compact"], serde_json::json!(true));

    // Scalars pass through untouched.
    assert_eq!(
        extensions::compact_projection(&serde_json::json!(42), 2),
        serde_json::json!(42)
    );

    assert_eq!(extensions::resolve_top_k(None), 20);
    assert_eq!(extensions::resolve_top_k(Some(7)), 7);
    assert_eq!(extensions::resolve_top_k(Some(0)), 1, "clamped to floor 1");
    assert_eq!(
        extensions::resolve_top_k(Some(99_999)),
        1000,
        "clamped to ceiling 1000"
    );
}

// ---------------------------------------------------------------------------
// test_select end-to-end (discover_test_files + selection + fallbacks)
// ---------------------------------------------------------------------------

fn select_repo(name: &str) -> PathBuf {
    let root = scratch(name);
    write(
        &root,
        "src/a.ts",
        "export function a(): number { return 1; }\n",
    );
    write(
        &root,
        "src/b.ts",
        "export function b(): number { return 2; }\n",
    );
    write(
        &root,
        "src/c.ts",
        "export function c(): number { return 3; }\n",
    );
    write(
        &root,
        "src/a.test.ts",
        "import { describe, it, expect } from 'vitest';\nimport { a } from './a';\ndescribe('a', () => { it('works', () => { expect(a()).toBe(1); }); });\n",
    );
    write(
        &root,
        "src/b.test.ts",
        "import { describe, it, expect } from 'vitest';\nimport { b } from './b';\ndescribe('b', () => { it('works', () => { expect(b()).toBe(2); }); });\n",
    );
    root
}

#[test]
fn test_select_picks_static_importers_and_normalises_paths() {
    let root = select_repo("select-static");
    let cli = cli_for(&root);
    let outcome = extensions::test_select(&cli, &["./src/a.ts".to_string()], &[], false, false)
        .expect("test_select builds");
    assert_eq!(outcome.exit_code, 0, "text: {}", outcome.text);
    let selected = outcome.envelope.payload["selected_suites"].to_string();
    assert!(selected.contains("src/a.test.ts"), "payload: {selected}");
    assert!(!selected.contains("src/b.test.ts"), "payload: {selected}");
    assert!(
        outcome.text.contains("test-select:"),
        "text: {}",
        outcome.text
    );

    // Windows separators normalise to the same POSIX inventory path.
    let outcome2 = extensions::test_select(&cli, &["src\\a.ts".to_string()], &[], false, false)
        .expect("backslash path normalises");
    assert_eq!(outcome2.exit_code, 0);
}

#[test]
fn test_select_unmapped_change_forces_run_all_and_policy_gate() {
    let root = select_repo("select-fallback");
    let cli = cli_for(&root);

    let lenient = extensions::test_select(&cli, &["src/c.ts".to_string()], &[], false, false)
        .expect("builds");
    assert_eq!(
        lenient.exit_code, 4,
        "Unknown coverage on full run -> unsupported: {}",
        lenient.text
    );
    assert!(
        lenient.text.contains("everything must run"),
        "text: {}",
        lenient.text
    );

    let gated =
        extensions::test_select(&cli, &["src/c.ts".to_string()], &[], true, false).expect("builds");
    assert_eq!(
        gated.exit_code, 2,
        "fail-if-all-required must outrank coverage exit: {}",
        gated.text
    );
}

#[test]
fn test_select_missing_lcov_file_is_an_error() {
    let root = select_repo("select-lcov");
    let cli = cli_for(&root);
    let missing = root.join("nope.lcov");
    let err = extensions::test_select(
        &cli,
        &["src/a.ts".to_string()],
        std::slice::from_ref(&missing),
        false,
        false,
    )
    .expect_err("missing lcov must fail");
    assert!(err.to_string().contains("nope.lcov"), "{err}");
}

// ---------------------------------------------------------------------------
// temporal handler branches
// ---------------------------------------------------------------------------

#[test]
fn temporal_at_revision_too_large_empty_and_nonrepo() {
    let repo = init_repo("temporal");
    write(&repo, "a.txt", "v1\n");
    commit_all(&repo, "c1", 1_700_000_000);
    let c2 = {
        write(&repo, "a.txt", "v2\n");
        commit_all(&repo, "c2", 1_700_001_000);
        git(&repo, &["rev-parse", "HEAD"], None)
    };
    let _ = c2.clone();

    let cli = cli_for(&repo);
    let journal = extensions::temporal(&cli, None, 100, false).expect("journal builds");
    assert_eq!(journal.exit_code, 0, "{}", journal.text);
    assert!(journal.text.contains("temporal:"), "{}", journal.text);

    let at = extensions::temporal(&cli, Some(&c2), 100, false).expect("reconstruct at c2");
    assert!(at.text.contains("temporal at"), "{}", at.text);
    assert!(at.text.contains("entities,"), "{}", at.text);

    let bad = extensions::temporal(
        &cli,
        Some("0000000000000000000000000000000000000000"),
        100,
        false,
    )
    .expect_err("unknown revision must error");
    assert!(
        bad.to_string()
            .contains("0000000000000000000000000000000000000000"),
        "{bad}"
    );

    let too_large =
        extensions::temporal(&cli, None, 1, false).expect("too-large is an outcome, not Err");
    assert_eq!(
        too_large.exit_code, 4,
        "topology too large -> unsupported: {}",
        too_large.text
    );
    assert!(
        too_large.text.contains("does not fit"),
        "{}",
        too_large.text
    );

    // Empty repository: HEAD does not resolve -> exit 4 outcome, not Err.
    let empty = init_repo("temporal-empty");
    let cli = cli_for(&empty);
    let outcome = extensions::temporal(&cli, None, 100, false).expect("empty repo is an outcome");
    assert_eq!(outcome.exit_code, 4, "{}", outcome.text);
    assert!(outcome.text.contains("no commits"), "{}", outcome.text);

    // Not a repository at all: git_dir resolution errors.
    let plain = scratch("temporal-plain");
    let cli = cli_for(&plain);
    assert!(
        extensions::temporal(&cli, None, 100, false).is_err(),
        "non-repo must error"
    );
}

#[test]
fn temporal_resolves_worktree_gitdir_and_commondir() {
    // Real repo with one commit.
    let main_repo = init_repo("wt-main");
    write(&main_repo, "a.txt", "v1\n");
    commit_all(&main_repo, "c1", 1_700_000_000);

    // Worktree layout: wt/.git file -> main/.git/worktrees/wt + commondir -> main/.git
    let wt = scratch("wt-view");
    let wt_git = main_repo.join(".git/worktrees/wt");
    fs::create_dir_all(&wt_git).expect("worktree gitdir");
    fs::write(wt_git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(wt_git.join("commondir"), "../..\n").unwrap();
    fs::write(wt.join(".git"), format!("gitdir: {}\n", wt_git.display())).unwrap();

    let cli = cli_for(&wt);
    let outcome =
        extensions::temporal(&cli, None, 100, false).expect("worktree resolves via commondir");
    assert_eq!(outcome.exit_code, 0, "{}", outcome.text);

    // Malformed .git file is a config error naming the pointer problem.
    let bad = scratch("wt-bad");
    fs::write(bad.join(".git"), "garbage\n").unwrap();
    let cli = cli_for(&bad);
    let err =
        extensions::temporal(&cli, None, 100, false).expect_err("malformed gitdir must error");
    assert!(err.to_string().contains("gitdir:"), "{err}");
}

// ---------------------------------------------------------------------------
// lineage validation + root-commit + revision errors
// ---------------------------------------------------------------------------

#[test]
fn lineage_validation_rejects_bad_bounds_before_touching_git() {
    let root = scratch("lineage-validation");
    let cli = cli_for(&root);

    let args = extensions::LineageArgs {
        threshold: Some(1.5),
        ..Default::default()
    };
    let e = extensions::lineage(&cli, &args).expect_err("threshold >1");
    assert!(e.to_string().contains("--threshold"), "{e}");

    let args = extensions::LineageArgs {
        margin: Some(f64::NAN),
        ..Default::default()
    };
    let e = extensions::lineage(&cli, &args).expect_err("NaN margin");
    assert!(e.to_string().contains("--margin"), "{e}");

    let args = extensions::LineageArgs {
        max_files: 0,
        ..Default::default()
    };
    let e = extensions::lineage(&cli, &args).expect_err("zero max_files");
    assert!(e.to_string().contains("--max-files"), "{e}");

    let args = extensions::LineageArgs {
        max_file_bytes: 0,
        ..Default::default()
    };
    let e = extensions::lineage(&cli, &args).expect_err("zero max_file_bytes");
    assert!(e.to_string().contains("--max-file-bytes"), "{e}");
}

#[test]
fn lineage_root_commit_and_bad_revisions() {
    let repo = init_repo("lineage");
    write(&repo, "a.txt", "hello world\n");
    commit_all(&repo, "root", 1_700_000_000);
    let cli = cli_for(&repo);

    // Root commit as `to` with no `from`: before = empty tree, all files added.
    let outcome = extensions::lineage(&cli, &extensions::LineageArgs::default())
        .expect("root lineage builds");
    assert_eq!(outcome.exit_code, 0, "{}", outcome.text);

    // Unresolvable `to`.
    let args = extensions::LineageArgs {
        to: Some("no-such-ref".to_string()),
        ..Default::default()
    };
    let e = extensions::lineage(&cli, &args).expect_err("bad to revision");
    assert!(e.to_string().contains("does not resolve"), "{e}");

    // `~` with a non-numeric suffix is refused rather than guessed.
    let args = extensions::LineageArgs {
        from: Some("HEAD~x".to_string()),
        ..Default::default()
    };
    let e = extensions::lineage(&cli, &args).expect_err("bad tilde selector refused");
    assert!(e.to_string().contains("not a supported revision"), "{e}");

    // Bare `HEAD^` has no `~`, so it is treated as a (missing) ref name.
    let args = extensions::LineageArgs {
        from: Some("HEAD^".to_string()),
        ..Default::default()
    };
    let e = extensions::lineage(&cli, &args).expect_err("caret name does not resolve");
    assert!(e.to_string().contains("does not resolve"), "{e}");

    // HEAD~1 on a root-only history walks past the root -> does not resolve.
    let args = extensions::LineageArgs {
        from: Some("HEAD~1".to_string()),
        ..Default::default()
    };
    let e = extensions::lineage(&cli, &args).expect_err("walk past root");
    assert!(e.to_string().contains("does not resolve"), "{e}");
}

#[test]
fn temporal_replay_errors_on_missing_objects_and_gitlinks() {
    // TreeExtractor only ever emits Verified facts, so the journal
    // unknown/partial coverage branches in extensions::temporal are
    // unreachable through this path; unreadable history instead surfaces
    // as a replay error. Pin that honest behaviour:
    // (a) a deleted blob object makes replay fail.
    let repo = init_repo("temporal-unknown");
    write(&repo, "a.txt", "v1\n");
    commit_all(&repo, "c1", 1_700_000_000);
    write(&repo, "gone.txt", "v2\n");
    commit_all(&repo, "c2", 1_700_001_000);
    let blob_sha = git(&repo, &["rev-parse", "HEAD:gone.txt"], None);
    let blob_path = repo
        .join(".git/objects")
        .join(&blob_sha[..2])
        .join(&blob_sha[2..]);
    assert!(blob_path.is_file(), "loose blob present before removal");
    fs::remove_file(&blob_path).unwrap();

    let cli = cli_for(&repo);
    let err = extensions::temporal(&cli, None, 100, false).expect_err("missing blob replay fails");
    assert!(
        err.to_string().contains("history could not be replayed"),
        "{err}"
    );

    // (b) a gitlink (submodule) entry likewise fails replay: the extractor
    // tries to read the gitlink target as a blob.
    let sub = init_repo("temporal-gitlink-subsrc");
    write(&sub, "s.txt", "sub\n");
    commit_all(&sub, "sub c1", 1_700_000_000);

    let repo2 = init_repo("temporal-gitlink");
    write(&repo2, "a.txt", "v1\n");
    commit_all(&repo2, "c1", 1_700_000_000);
    let mut cmd = Command::new("git");
    cmd.args([
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "--quiet",
    ])
    .arg(sub.display().to_string())
    .arg("sub")
    .current_dir(&repo2);
    let out = cmd.output().expect("submodule add runnable");
    assert!(
        out.status.success(),
        "submodule add: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    commit_all(&repo2, "c2 add submodule", 1_700_001_000);

    let cli2 = cli_for(&repo2);
    let err = extensions::temporal(&cli2, None, 100, false).expect_err("gitlink replay fails");
    assert!(
        err.to_string().contains("history could not be replayed"),
        "{err}"
    );
}

#[test]
fn temporal_head_directory_and_objects_file_error() {
    // HEAD replaced by a directory: resolve_ref fails -> mapped Err.
    let repo = init_repo("temporal-head-dir");
    write(&repo, "a.txt", "v1\n");
    commit_all(&repo, "c1", 1_700_000_000);
    let head_path = repo.join(".git/HEAD");
    fs::remove_file(&head_path).unwrap();
    fs::create_dir_all(&head_path).unwrap();
    let cli = cli_for(&repo);
    let err = extensions::temporal(&cli, None, 100, false).expect_err("HEAD dir errors");
    assert!(
        err.to_string().contains("HEAD could not be resolved"),
        "{err}"
    );

    // .git/objects replaced by a file: store open fails -> mapped Err.
    let repo2 = init_repo("temporal-objects-file");
    write(&repo2, "a.txt", "v1\n");
    commit_all(&repo2, "c1", 1_700_000_000);
    let objects = repo2.join(".git/objects");
    fs::remove_dir_all(&objects).unwrap();
    fs::write(&objects, "not a directory").unwrap();
    let cli2 = cli_for(&repo2);
    assert!(
        extensions::temporal(&cli2, None, 100, false).is_err(),
        "objects-as-file must error"
    );
}

#[test]
fn test_select_walk_skips_binary_files() {
    let repo = init_repo("testselect-binary");
    write(
        &repo,
        "src/main.ts",
        "import { helper } from './util';\nexport function main(): number { return helper(); }\n",
    );
    write(
        &repo,
        "src/util.ts",
        "export function helper(): number { return 1; }\n",
    );
    write(
        &repo,
        "src/main.test.ts",
        "import { main } from './main';\nmain();\n",
    );
    // Invalid UTF-8 file inside the walked tree: skipped, not fatal.
    fs::write(repo.join("src/blob.dat"), [0xff_u8, 0xfe, 0x00]).unwrap();
    commit_all(&repo, "c1", 1_700_000_000);

    let cli = cli_for(&repo);
    let outcome = extensions::test_select(&cli, &["./src/main.ts".to_string()], &[], false, false)
        .expect("selection builds despite binary neighbour");
    assert_eq!(outcome.exit_code, 0, "{}", outcome.text);
}

#[test]
fn lineage_revision_error_arms() {
    // Store open failure: .git/objects replaced by a regular file.
    let repo = init_repo("lineage-store-err");
    write(&repo, "a.txt", "v1\n");
    commit_all(&repo, "c1", 1_700_000_000);
    let objects = repo.join(".git/objects");
    fs::remove_dir_all(&objects).unwrap();
    fs::write(&objects, "not a directory").unwrap();
    let cli = cli_for(&repo);
    assert!(
        extensions::lineage(&cli, &extensions::LineageArgs::default()).is_err(),
        "objects-as-file must error at store open"
    );

    // Walk past the root with steps to spare (HEAD~5 on 2 commits):
    // resolves to None inside the walk, surfaced as "does not resolve".
    let repo2 = init_repo("lineage-walk-past-root");
    write(&repo2, "a.txt", "v1\n");
    commit_all(&repo2, "c1", 1_700_000_000);
    write(&repo2, "a.txt", "v2\n");
    commit_all(&repo2, "c2", 1_700_001_000);
    let cli2 = cli_for(&repo2);
    let args = extensions::LineageArgs {
        from: Some("HEAD~5".to_string()),
        ..Default::default()
    };
    let err = extensions::lineage(&cli2, &args).expect_err("walk past root errors");
    assert!(err.to_string().contains("does not resolve"), "{err}");

    // Blob oid as revision: existence check via commit() rejects it.
    let blob_sha = git(&repo2, &["rev-parse", "HEAD:a.txt"], None);
    let args = extensions::LineageArgs {
        from: Some(blob_sha.clone()),
        ..Default::default()
    };
    let err = extensions::lineage(&cli2, &args).expect_err("blob revision rejected");
    assert!(err.to_string().contains(&blob_sha), "{err}");

    // Deleted parent object mid-walk (HEAD~2 needs commit(c1)).
    let c1 = git(&repo2, &["rev-parse", "HEAD~1"], None);
    let c1_path = repo2.join(".git/objects").join(&c1[..2]).join(&c1[2..]);
    assert!(c1_path.is_file(), "parent loose object present");
    fs::remove_file(&c1_path).unwrap();
    let args = extensions::LineageArgs {
        from: Some("HEAD~2".to_string()),
        ..Default::default()
    };
    let err = extensions::lineage(&cli2, &args).expect_err("missing parent errors");
    assert!(err.to_string().contains("HEAD~2"), "{err}");
}

#[test]
fn temporal_and_cochange_store_open_errors() {
    // .git/objects replaced by a regular file: GitObjectStore::open
    // fails in both temporal (432) and cochange (1468).
    let repo = init_repo("ext-store-open");
    write(&repo, "a.txt", "v1\n");
    commit_all(&repo, "c1", 1_700_000_000);
    let objects = repo.join(".git/objects");
    fs::remove_dir_all(&objects).unwrap();
    fs::write(&objects, "not a directory").unwrap();
    let cli = cli_for(&repo);
    assert!(
        extensions::temporal(&cli, None, 100, false).is_err(),
        "temporal store open must error"
    );
    assert!(
        extensions::cochange(&repo, 3600, 100, 100, 1, false).is_err(),
        "cochange store open must error"
    );

    // HEAD as a directory: cochange's resolve_ref errors (not None).
    let repo2 = init_repo("cochange-head-dir");
    write(&repo2, "a.txt", "v1\n");
    commit_all(&repo2, "c1", 1_700_000_000);
    let head = repo2.join(".git/HEAD");
    fs::remove_file(&head).unwrap();
    fs::create_dir_all(&head).unwrap();
    assert!(
        extensions::cochange(&repo2, 3600, 100, 100, 1, false).is_err(),
        "cochange HEAD-as-directory must error"
    );
}

#[test]
fn lineage_head_ref_error_and_missing_slash_name() {
    // HEAD replaced by a directory: resolve_ref("HEAD") errors (not
    // None) inside resolve_revision_base.
    let repo = init_repo("lineage-head-dir");
    write(&repo, "a.txt", "v1\n");
    commit_all(&repo, "c1", 1_700_000_000);
    let head = repo.join(".git/HEAD");
    fs::remove_file(&head).unwrap();
    fs::create_dir_all(&head).unwrap();
    let cli = cli_for(&repo);
    assert!(
        extensions::lineage(&cli, &extensions::LineageArgs::default()).is_err(),
        "HEAD-as-directory must error"
    );

    // Slash-bearing name with no match: prefix search skipped, Ok(None)
    // base case surfaces as "does not resolve".
    let repo2 = init_repo("lineage-missing-slash");
    write(&repo2, "a.txt", "v1\n");
    commit_all(&repo2, "c1", 1_700_000_000);
    let cli2 = cli_for(&repo2);
    let args = extensions::LineageArgs {
        from: Some("missing/branch".to_string()),
        ..Default::default()
    };
    let err = extensions::lineage(&cli2, &args).expect_err("missing slash name errors");
    assert!(err.to_string().contains("does not resolve"), "{err}");
}

#[test]
fn catalog_and_blast_radius_missing_root_errors() {
    let repo = init_repo("catalog-missing");
    let cli = cli_for(&repo);
    let missing = repo.join("does-not-exist");
    assert!(
        extensions::catalog(&cli, Some(&missing), None, false).is_err(),
        "catalog scan of missing root errors"
    );
    assert!(
        extensions::blast_radius(&cli, "team/app", Some(&missing), None, false).is_err(),
        "blast-radius scan of missing root errors"
    );
}

#[test]
fn contract_dist_asyncapi_flows_parse_error_and_strict_partial() {
    let root = scratch("contract-flows");
    let invalid = root.join("bad.json");
    fs::write(&invalid, "{}").unwrap();
    let err = extensions::contract_dist(
        &invalid,
        &invalid,
        extensions::ContractProtocol::AsyncapiFlows,
        None,
        false,
    )
    .expect_err("invalid AsyncAPI document rejected");
    assert!(err.to_string().contains("bad.json"), "{err}");

    // Valid document, one operation whose message ref does not resolve:
    // unchecked flow -> Partial coverage -> strict exits unsupported.
    let doc = root.join("flows.json");
    fs::write(
        &doc,
        r##"{
          "asyncapi": "3.0.0",
          "info": {"title": "t", "version": "1"},
          "channels": {
            "userSignedup": {
              "address": "user/signedup",
              "messages": {
                "UserSignedUp": {"$ref": "#/components/messages/Missing"}
              }
            }
          },
          "operations": {
            "onUserSignedUp": {
              "action": "receive",
              "channel": {"$ref": "#/channels/userSignedup"}
            }
          },
          "components": {"messages": {}}
        }"##,
    )
    .unwrap();
    let outcome = extensions::contract_dist(
        &doc,
        &doc,
        extensions::ContractProtocol::AsyncapiFlows,
        None,
        true,
    )
    .expect("flows verify builds");
    assert_eq!(
        outcome.exit_code, 4,
        "strict Partial flows exit unsupported: {}",
        outcome.text
    );
}

#[test]
fn telemetry_topology_strict_partial_and_insufficient_evidence() {
    // One window observed of three required: the declared-but-unseen
    // symbol lands in insufficient_evidence (printed), the unmatched
    // span makes coverage Partial, and strict exits unsupported.
    let root = scratch("telemetry-topology");
    let input = root.join("export.json");
    fs::write(
        &input,
        r#"{
          "resourceSpans": [{
            "resource": {},
            "scopeSpans": [{
              "scope": {},
              "spans": [{
                "traceId": "0123456789abcdef0123456789abcdef",
                "spanId": "0123456789abcdef",
                "name": "ghost",
                "kind": 1,
                "startTimeUnixNano": "1700000000000000000",
                "endTimeUnixNano": "1700000001000000000",
                "attributes": [
                  {"key":"code.function","value":{"stringValue":"ghost"}},
                  {"key":"code.filepath","value":{"stringValue":"src/ghost.ts"}}
                ]
              }]
            }]
          }]
        }"#,
    )
    .unwrap();
    let surface = root.join("surface.json");
    fs::write(
        &surface,
        r#"{
          "routes": [{"method": "GET", "template": "/api/helper", "operation_id": null}],
          "symbols": [{
            "id": "src/util.ts#fn:helper",
            "name": "helper",
            "path": "src/util.ts",
            "kind": "function"
          }]
        }"#,
    )
    .unwrap();
    let args = extensions::TelemetryArgs {
        salt_hex: Some("ab".repeat(32)),
        surface: Some(surface),
        windows: 3,
        strict: true,
        ..Default::default()
    };
    let outcome = extensions::telemetry(&input, &args).expect("topology builds");
    assert_eq!(
        outcome.exit_code, 4,
        "strict Partial topology exits unsupported: {}",
        outcome.text
    );
    assert!(
        outcome.text.contains("insufficient evidence"),
        "unseen symbol reported as insufficient evidence: {}",
        outcome.text
    );
}
