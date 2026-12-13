//! Coverage-gap tests round 2 for `extensions.rs` (llvm-cov zero ranges
//! 69–1645, 2026-12-13): Outcome verdict mapping, git_dir pointer forms,
//! bounded-walk skips, temporal/lineage revision resolution and file-gap
//! accounting, contract protocols, telemetry salt/surface validation,
//! cochange/catalog/blast-radius branches, persist_outcome.

use autopsy_cli::OutputFormat;
use autopsy_cli::extensions::{self, ContractProtocol, LineageArgs, TelemetryArgs};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_SCRATCH: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT_SCRATCH.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-cli-ext2-{}-{id}-{name}",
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

fn cli_for(root: &Path, extra: &[&str]) -> autopsy_cli::Cli {
    use clap::Parser;
    let mut argv: Vec<String> = vec![
        "autopsy".to_string(),
        "--repo-root".to_string(),
        root.to_string_lossy().replace('\\', "/"),
    ];
    argv.extend(extra.iter().map(|s| s.to_string()));
    argv.push("version".to_string());
    autopsy_cli::Cli::try_parse_from(&argv).expect("test cli must parse")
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

fn commit_all(repo: &Path, message: &str, ts: i64) -> String {
    git(repo, &["add", "-A"], None);
    git(repo, &["commit", "-m", message], Some(ts));
    git(repo, &["rev-parse", "HEAD"], None)
}

fn delete_loose_object(repo: &Path, sha: &str) {
    let path = repo.join(".git/objects").join(&sha[..2]).join(&sha[2..]);
    assert!(
        path.is_file(),
        "loose object {sha} at {} must exist",
        path.display()
    );
    fs::remove_file(&path).unwrap();
}

struct BadSerialize;
impl serde::Serialize for BadSerialize {
    fn serialize<S: serde::Serializer>(&self, _s: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("intentionally unserializable"))
    }
}

#[test]
fn outcome_verdict_mapping_and_serialize_error() {
    let err = extensions::Outcome::new(0, &BadSerialize, "t".to_string(), "cmd", "0.6.0")
        .expect_err("unserializable report must error");
    assert!(err.to_string().contains("not serializable"), "{err}");

    for (exit, verdict, coverage) in [
        (0, "Pass", "Verified"),
        (2, "Fail", "Partial"),
        (3, "Error", "Partial"),
        (4, "Unknown", "Unknown"),
        (99, "Error", "Partial"),
    ] {
        let outcome = extensions::Outcome::new(
            exit,
            &serde_json::json!({"a": 1}),
            "t".to_string(),
            "cmd",
            "0.6.0",
        )
        .expect("outcome builds");
        assert_eq!(
            format!("{:?}", outcome.envelope.verdict()),
            verdict,
            "exit {exit}"
        );
        assert_eq!(
            format!("{:?}", outcome.envelope.coverage_state()),
            coverage,
            "exit {exit}"
        );
        outcome.print(OutputFormat::Text).unwrap();
        outcome.print(OutputFormat::Json).unwrap();
        let sarif = outcome
            .print(OutputFormat::Sarif)
            .expect_err("sarif refused");
        assert!(sarif.to_string().contains("sarif"), "{sarif}");
    }
}

#[test]
fn git_dir_pointer_variants_via_temporal() {
    // .git file with invalid UTF-8 -> read error naming the pointer.
    let bad = scratch("gitdir-utf8");
    fs::write(bad.join(".git"), [0xff_u8, 0xfe]).unwrap();
    let cli = cli_for(&bad, &[]);
    let err = extensions::temporal(&cli, None, 100, false)
        .expect_err("invalid-utf8 gitdir pointer must error");
    assert!(err.to_string().contains(".git"), "{err}");

    // Relative gitdir pointer + absolute commondir.
    let base = scratch("gitdir-relative");
    let main_repo = base.join("main");
    fs::create_dir_all(&main_repo).unwrap();
    git(&main_repo, &["init", "-b", "main"], None);
    git(&main_repo, &["config", "user.name", "Test User"], None);
    git(&main_repo, &["config", "user.email", "test@test.com"], None);
    git(&main_repo, &["config", "commit.gpgsign", "false"], None);
    write(&main_repo, "a.txt", "v1\n");
    commit_all(&main_repo, "c1", 1_700_000_000);

    let wt_git = main_repo.join(".git/worktrees/wt");
    fs::create_dir_all(&wt_git).unwrap();
    fs::write(wt_git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    let common_abs = main_repo.join(".git").to_string_lossy().replace('\\', "/");
    fs::write(wt_git.join("commondir"), format!("{common_abs}\n")).unwrap();
    let view = base.join("view");
    fs::create_dir_all(&view).unwrap();
    fs::write(view.join(".git"), "gitdir: ../main/.git/worktrees/wt\n").unwrap();

    let cli = cli_for(&view, &[]);
    let outcome = extensions::temporal(&cli, None, 100, false)
        .expect("relative gitdir + absolute commondir resolves");
    assert_eq!(outcome.exit_code, 0, "{}", outcome.text);
}

#[test]
fn test_select_walk_skips_and_lcov_errors() {
    // Missing root: bounded walk read_dir error.
    let missing = scratch("select-missing-base").join("nope");
    let cli = cli_for(&missing, &[]);
    let err = extensions::test_select(&cli, &["src/a.ts".to_string()], &[], false, false)
        .expect_err("missing root must error");
    assert!(err.to_string().contains("nope"), "{err}");

    // Repository with a binary (non-UTF-8) file and a file below the walk
    // depth bound: both are skipped and the skip note is printed.
    let root = scratch("select-skips");
    write(
        &root,
        "src/a.ts",
        "export function a(): number { return 1; }\n",
    );
    write(
        &root,
        "src/a.test.ts",
        "import { describe, it, expect } from 'vitest';\nimport { a } from './a';\ndescribe('a', () => { it('works', () => { expect(a()).toBe(1); }); });\n",
    );
    fs::write(root.join("src/blob.bin"), [0xff_u8, 0xfe, 0x00, 0x01]).unwrap();
    let mut deep = root.clone();
    for _ in 0..26 {
        deep = deep.join("d");
    }
    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("deep.ts"), "export const x = 1;\n").unwrap();

    let cli = cli_for(&root, &[]);
    let outcome = extensions::test_select(&cli, &["src/a.ts".to_string()], &[], false, false)
        .expect("selection builds despite skips");
    assert!(
        outcome.text.contains("skipped by the bounded walk"),
        "skip note must be printed: {}",
        outcome.text
    );

    // Malformed lcov content is an analysis error naming the file.
    let bad_lcov = root.join("bad.lcov");
    fs::write(&bad_lcov, "TN:\nSF:\nDA:xyz,1\nend_of_record\n").unwrap();
    let err = extensions::test_select(
        &cli,
        &["src/a.ts".to_string()],
        std::slice::from_ref(&bad_lcov),
        false,
        false,
    )
    .expect_err("malformed lcov must error");
    assert!(err.to_string().contains("bad.lcov"), "{err}");

    // Valid lcov is accepted and merged.
    let good_lcov = root.join("good.lcov");
    fs::write(&good_lcov, "TN:\nSF:src/a.ts\nDA:1,1\nend_of_record\n").unwrap();
    let outcome = extensions::test_select(
        &cli,
        &["src/a.ts".to_string()],
        std::slice::from_ref(&good_lcov),
        false,
        false,
    )
    .expect("valid lcov accepted");
    assert_eq!(outcome.exit_code, 0, "{}", outcome.text);
}

#[test]
fn temporal_and_lineage_store_open_and_corrupt_history_errors() {
    // gitdir pointer to a regular file: object store open fails.
    let view = scratch("store-open-err");
    let fake_gitdir = scratch("store-open-empty").join("not-a-dir");
    fs::write(&fake_gitdir, "not a git directory").unwrap();
    fs::write(
        view.join(".git"),
        format!(
            "gitdir: {}\n",
            fake_gitdir.to_string_lossy().replace('\\', "/")
        ),
    )
    .unwrap();
    let cli = cli_for(&view, &[]);
    // Measured semantics: GitObjectStore::open is lazy (it stores the path);
    // a bogus gitdir fails at HEAD resolution, not at open.
    let err = extensions::lineage(&cli, &LineageArgs::default())
        .expect_err("bogus gitdir must fail lineage");
    assert!(err.to_string().contains("does not resolve"), "{err}");
    // Temporal treats an unresolvable HEAD as an empty history (exit 4),
    // unlike lineage which errors — measured asymmetry, asserted as-is.
    let outcome =
        extensions::temporal(&cli, None, 100, false).expect("temporal empty-history outcome");
    assert_eq!(outcome.exit_code, 4, "{}", outcome.text);

    // Corrupt history: parent commit object deleted -> temporal build error.
    let repo = init_repo("temporal-corrupt");
    write(&repo, "a.txt", "v1\n");
    let c1 = commit_all(&repo, "c1", 1_700_000_000);
    write(&repo, "a.txt", "v2\n");
    let c2 = commit_all(&repo, "c2", 1_700_001_000);
    delete_loose_object(&repo, &c1);
    let cli = cli_for(&repo, &[]);
    let err = extensions::temporal(&cli, None, 100, false).expect_err("corrupt history must error");
    assert!(
        err.to_string().contains("history could not be replayed"),
        "{err}"
    );

    // First-parent read failure in lineage (default from = first parent),
    // addressed by full hex id so HEAD resolution itself is not the failure.
    let args = LineageArgs {
        to: Some(c2),
        ..Default::default()
    };
    let err = extensions::lineage(&cli, &args).expect_err("missing first parent must error");
    assert!(err.to_string().contains("first parent"), "{err}");
}

#[test]
fn lineage_revision_resolution_matrix() {
    let repo = init_repo("lineage-resolve");
    write(&repo, "a.txt", "hello world\n");
    write(&repo, "b.txt", "second file\n");
    let _c1 = commit_all(&repo, "c1", 1_700_000_000);
    git(&repo, &["tag", "v1"], None);
    write(&repo, "a.txt", "hello brave new world\n");
    let _c2 = commit_all(&repo, "c2", 1_700_001_000);
    let tree = git(&repo, &["rev-parse", "HEAD^{tree}"], None);
    git(&repo, &["tag", "treetag", &tree], None);

    let cli = cli_for(&repo, &[]);
    let lineage_from = |from: &str| {
        extensions::lineage(
            &cli,
            &LineageArgs {
                from: Some(from.to_string()),
                ..Default::default()
            },
        )
    };

    // Bare branch and bare tag names resolve.
    assert!(lineage_from("main").is_ok(), "bare branch resolves");
    assert!(lineage_from("v1").is_ok(), "bare tag resolves");

    // Tilde overflow parse error names the expression.
    let e = lineage_from("HEAD~99999999999999999999999").expect_err("overflow must error");
    assert!(
        e.to_string().contains("HEAD~99999999999999999999999"),
        "{e}"
    );

    // Empty base before ~.
    let e = lineage_from("~2").expect_err("empty base must error");
    assert!(e.to_string().contains("no revision name"), "{e}");

    // Full zero id: parses, missing object is a hard error naming it.
    let zero = "0".repeat(40);
    let e = lineage_from(&zero).expect_err("zero id must error");
    assert!(e.to_string().contains(&zero), "{e}");

    // Tree-tagged refs resolve to a non-commit object.
    let args = LineageArgs {
        to: Some("treetag".to_string()),
        ..Default::default()
    };
    let e = extensions::lineage(&cli, &args).expect_err("tree as `to` must error");
    assert!(
        e.to_string().contains("could not be read as a commit"),
        "{e}"
    );
    let e = lineage_from("treetag").expect_err("tree as `from` must error");
    assert!(
        e.to_string().contains("could not be read as a commit"),
        "{e}"
    );

    // Corrupt ref file content.
    fs::write(repo.join(".git/refs/heads/brokenref"), "zzzz\n").unwrap();
    assert!(lineage_from("brokenref").is_err(), "corrupt ref must error");
}

fn two_file_repo(name: &str) -> PathBuf {
    let repo = init_repo(name);
    write(&repo, "a.txt", "hello world\n");
    write(&repo, "b.txt", "second file\n");
    commit_all(&repo, "c1", 1_700_000_000);
    repo
}

#[test]
fn lineage_events_gaps_and_empty_answer() {
    // Rename + move with identical contents.
    let repo = two_file_repo("lineage-events");
    fs::rename(repo.join("a.txt"), repo.join("a2.txt")).unwrap();
    fs::create_dir_all(repo.join("sub")).unwrap();
    fs::rename(repo.join("b.txt"), repo.join("sub/b.txt")).unwrap();
    commit_all(&repo, "c2", 1_700_001_000);
    let cli = cli_for(&repo, &[]);
    let outcome = extensions::lineage(&cli, &LineageArgs::default()).expect("lineage builds");
    assert_eq!(outcome.exit_code, 0, "{}", outcome.text);
    // Unique byte-identical counterparts classify as Renamed (Verified);
    // Moved is the ambiguous-candidate outcome (exercised below).
    assert!(outcome.text.contains("2 renamed"), "{}", outcome.text);

    // Ambiguous identical contents: two removed, one added with the same
    // bytes -> similarity candidates, reported as Moved/Partial.
    let amb = init_repo("lineage-ambiguous");
    write(&amb, "a.txt", "same content\n");
    write(&amb, "b.txt", "same content\n");
    commit_all(&amb, "c1", 1_700_000_000);
    fs::remove_file(amb.join("a.txt")).unwrap();
    fs::remove_file(amb.join("b.txt")).unwrap();
    write(&amb, "c.txt", "same content\n");
    commit_all(&amb, "c2", 1_700_001_000);
    let cli = cli_for(&amb, &[]);
    let outcome =
        extensions::lineage(&cli, &LineageArgs::default()).expect("ambiguous lineage builds");
    assert!(outcome.text.contains("moved"), "{}", outcome.text);
    assert!(
        outcome.text.contains("coverage: partial"),
        "{}",
        outcome.text
    );

    // Empty both revisions (allow-empty root commit).
    let empty = init_repo("lineage-empty");
    git(
        &empty,
        &["commit", "--allow-empty", "-m", "empty"],
        Some(1_700_000_000),
    );
    let cli = cli_for(&empty, &[]);
    let outcome = extensions::lineage(&cli, &LineageArgs::default()).expect("empty lineage builds");
    assert_eq!(outcome.exit_code, 4, "{}", outcome.text);
    assert!(
        outcome.text.contains("coverage: unsupported"),
        "{}",
        outcome.text
    );
    assert!(
        outcome.text.contains("no identity transition"),
        "{}",
        outcome.text
    );

    // Oversize gaps degrade coverage and are noted. (An empty file keeps
    // the answer non-empty, so coverage is Partial rather than Unsupported.)
    let repo2 = two_file_repo("lineage-oversize");
    write(&repo2, "a.txt", "hello brave new world\n");
    write(&repo2, "empty.txt", "");
    commit_all(&repo2, "c2", 1_700_001_000);
    let cli = cli_for(&repo2, &[]);
    let args = LineageArgs {
        max_file_bytes: 1,
        ..Default::default()
    };
    let outcome = extensions::lineage(&cli, &args).expect("oversize lineage builds");
    assert!(
        outcome.text.contains("coverage: partial"),
        "{}",
        outcome.text
    );
    assert!(outcome.text.contains("were skipped"), "{}", outcome.text);

    // File-count truncation is noted.
    let args = LineageArgs {
        max_files: 1,
        ..Default::default()
    };
    let outcome = extensions::lineage(&cli, &args).expect("truncated lineage builds");
    assert!(
        outcome.text.contains("truncated at 1 paths"),
        "{}",
        outcome.text
    );
}

#[test]
fn lineage_gitlink_blob_and_tree_corruption() {
    // Gitlink entry in the `to` revision is skipped with a note.
    let repo = two_file_repo("lineage-gitlink");
    let c1 = git(&repo, &["rev-parse", "HEAD"], None);
    git(
        &repo,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{c1},submod"),
        ],
        None,
    );
    git(&repo, &["commit", "-m", "add gitlink"], Some(1_700_001_000));
    let cli = cli_for(&repo, &[]);
    let outcome =
        extensions::lineage(&cli, &LineageArgs::default()).expect("gitlink lineage builds");
    assert!(
        outcome.text.contains("gitlink/submodule"),
        "{}",
        outcome.text
    );

    // Missing blob object in the `to` tree.
    let repo2 = two_file_repo("lineage-blob-missing");
    write(&repo2, "a.txt", "changed content here\n");
    commit_all(&repo2, "c2", 1_700_001_000);
    let blob_line = git(&repo2, &["ls-tree", "HEAD", "a.txt"], None);
    let blob_sha = blob_line
        .split_whitespace()
        .nth(2)
        .expect("blob sha")
        .to_string();
    delete_loose_object(&repo2, &blob_sha);
    let cli = cli_for(&repo2, &[]);
    let err =
        extensions::lineage(&cli, &LineageArgs::default()).expect_err("missing blob must error");
    assert!(err.to_string().contains("a.txt"), "{err}");

    // Missing tree object in the `to` revision.
    let repo3 = two_file_repo("lineage-tree-missing");
    write(&repo3, "a.txt", "changed content here\n");
    commit_all(&repo3, "c2", 1_700_001_000);
    let tree = git(&repo3, &["rev-parse", "HEAD^{tree}"], None);
    delete_loose_object(&repo3, &tree);
    let cli = cli_for(&repo3, &[]);
    let err =
        extensions::lineage(&cli, &LineageArgs::default()).expect_err("missing tree must error");
    assert!(err.to_string().contains("could not be enumerated"), "{err}");
}

const OPENAPI_V1: &str = "{\"openapi\":\"3.1.0\",\"info\":{\"title\":\"t\",\"version\":\"1\"},\"paths\":{\"/a\":{\"get\":{\"responses\":{\"200\":{\"description\":\"ok\"}}}},\"/b\":{\"get\":{\"responses\":{\"200\":{\"description\":\"ok\"}}}}}}";
const OPENAPI_V2: &str = "{\"openapi\":\"3.1.0\",\"info\":{\"title\":\"t\",\"version\":\"1\"},\"paths\":{\"/a\":{\"get\":{\"responses\":{\"200\":{\"description\":\"ok\"}}}}}}";
const ASYNCAPI_MIN: &str = "{\"asyncapi\":\"3.1.0\",\"info\":{\"title\":\"Account\",\"version\":\"1.0.0\"},\"channels\":{\"userSignedUp\":{\"address\":\"user/signedup\",\"messages\":{\"UserSignedUp\":{\"name\":\"UserSignedUp\",\"payload\":{\"type\":\"object\",\"properties\":{\"email\":{\"type\":\"string\"}},\"required\":[\"email\"]}}}}},\"operations\":{\"sendUserSignedUp\":{\"action\":\"send\",\"channel\":{\"$ref\":\"#/channels/userSignedUp\"},\"messages\":[{\"$ref\":\"#/channels/userSignedUp/messages/UserSignedUp\"}]}}}";
const PACT_MIN: &str = "{\"consumer\":{\"name\":\"ConsumerA\"},\"provider\":{\"name\":\"ProviderB\"},\"interactions\":[{\"description\":\"a request\",\"request\":{\"method\":\"get\",\"path\":\"/a\"},\"response\":{\"status\":200}}],\"metadata\":{\"pactSpecification\":{\"version\":\"3.0.0\"}}}";
const OPENAPI_PACT_PROVIDER: &str = "{\"openapi\":\"3.1.0\",\"info\":{\"title\":\"t\",\"version\":\"1\"},\"paths\":{\"/a\":{\"get\":{\"responses\":{\"200\":{\"description\":\"ok\"}}}}}}";

#[test]
fn contract_dist_protocols_errors_and_breaking() {
    let root = scratch("contract-dist2");
    write(&root, "a.json", OPENAPI_V1);
    write(&root, "b.json", OPENAPI_V2);

    // OpenAPI: removing /b is breaking -> policy fail exit 2.
    let breaking = extensions::contract_dist(
        &root.join("a.json"),
        &root.join("b.json"),
        ContractProtocol::Openapi,
        None,
        false,
    )
    .expect("openapi diff builds");
    assert_eq!(breaking.exit_code, 2, "{}", breaking.text);
    assert!(
        breaking.text.contains("contract-dist (openapi)"),
        "{}",
        breaking.text
    );

    // Reverse direction (adding a path) is compatible.
    let compatible = extensions::contract_dist(
        &root.join("b.json"),
        &root.join("a.json"),
        ContractProtocol::Openapi,
        None,
        false,
    )
    .expect("openapi reverse diff builds");
    assert_eq!(compatible.exit_code, 0, "{}", compatible.text);

    // AsyncAPI diff + flows verification.
    write(&root, "async-a.json", ASYNCAPI_MIN);
    let async_diff = extensions::contract_dist(
        &root.join("async-a.json"),
        &root.join("async-a.json"),
        ContractProtocol::Asyncapi,
        None,
        false,
    )
    .expect("asyncapi diff builds");
    assert!(
        async_diff.text.contains("contract-dist (asyncapi"),
        "{}",
        async_diff.text
    );
    let flows = extensions::contract_dist(
        &root.join("async-a.json"),
        &root.join("async-a.json"),
        ContractProtocol::AsyncapiFlows,
        None,
        false,
    )
    .expect("asyncapi flows builds");
    assert!(flows.text.contains("asyncapi flows"), "{}", flows.text);

    // Pact with explicit pact path and with pact defaulting to `from`.
    write(&root, "pact.json", PACT_MIN);
    write(&root, "provider.json", OPENAPI_PACT_PROVIDER);
    let explicit = extensions::contract_dist(
        &root.join("provider.json"),
        &root.join("provider.json"),
        ContractProtocol::Pact,
        Some(&root.join("pact.json")),
        false,
    )
    .expect("pact explicit builds");
    assert!(
        explicit.text.contains("contract-dist (pact)"),
        "{}",
        explicit.text
    );
    let defaulted = extensions::contract_dist(
        &root.join("pact.json"),
        &root.join("provider.json"),
        ContractProtocol::Pact,
        None,
        false,
    )
    .expect("pact default builds");
    assert!(
        defaulted.text.contains("contract-dist (pact)"),
        "{}",
        defaulted.text
    );

    // Parse errors name the offending document.
    write(&root, "empty.json", "{}");
    let e = extensions::contract_dist(
        &root.join("empty.json"),
        &root.join("b.json"),
        ContractProtocol::Openapi,
        None,
        false,
    )
    .expect_err("non-openapi from must error");
    assert!(e.to_string().contains("empty.json"), "{e}");
    let e = extensions::contract_dist(
        &root.join("a.json"),
        &root.join("empty.json"),
        ContractProtocol::Openapi,
        None,
        false,
    )
    .expect_err("non-openapi to must error");
    assert!(e.to_string().contains("empty.json"), "{e}");

    // Missing input file.
    let e = extensions::contract_dist(
        &root.join("missing.json"),
        &root.join("b.json"),
        ContractProtocol::Openapi,
        None,
        false,
    )
    .expect_err("missing from must error");
    assert!(e.to_string().contains("could not be read"), "{e}");

    // YAML documents parse through the format-sniffing path.
    write(
        &root,
        "a.yaml",
        "openapi: 3.1.0\ninfo:\n  title: t\n  version: \"1\"\npaths:\n  /a:\n    get:\n      responses:\n        '200':\n          description: ok\n",
    );
    write(
        &root,
        "b.yml",
        "openapi: 3.1.0\ninfo:\n  title: t\n  version: \"1\"\npaths:\n  /a:\n    get:\n      responses:\n        '200':\n          description: ok\n  /b:\n    get:\n      responses:\n        '200':\n          description: ok\n",
    );
    let yaml = extensions::contract_dist(
        &root.join("a.yaml"),
        &root.join("b.yml"),
        ContractProtocol::Openapi,
        None,
        false,
    )
    .expect("yaml openapi diff builds");
    assert_eq!(yaml.exit_code, 0, "{}", yaml.text);

    // >50 changes truncate the text list with an explicit residual note.
    let many_paths: Vec<String> = (0..60).map(|i| format!("/p{i}")).collect();
    let get_ok = "{\"get\":{\"responses\":{\"200\":{\"description\":\"ok\"}}}}";
    let from_doc = format!(
        "{{\"openapi\":\"3.1.0\",\"info\":{{\"title\":\"t\",\"version\":\"1\"}},\"paths\":{{{}}}}}",
        many_paths
            .iter()
            .map(|p| format!("\"{p}\":{get_ok}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    write(&root, "many.json", &from_doc);
    let truncated = extensions::contract_dist(
        &root.join("many.json"),
        &root.join("b.json"),
        ContractProtocol::Openapi,
        None,
        false,
    )
    .expect("many-changes diff builds");
    assert!(
        truncated.text.contains("more change(s) in the JSON report"),
        "{}",
        truncated.text
    );
}

const TRACES: &str = "{\"resourceSpans\":[{\"resource\":{\"attributes\":[{\"key\":\"service.name\",\"value\":{\"stringValue\":\"svc\"}}]},\"scopeSpans\":[{\"scope\":{\"name\":\"s\"},\"spans\":[{\"traceId\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"spanId\":\"bbbbbbbbbbbbbbbb\",\"name\":\"op\",\"kind\":2,\"startTimeUnixNano\":\"100\",\"endTimeUnixNano\":\"200\",\"status\":{\"code\":1}}]}]}]}";

#[test]
fn telemetry_salt_and_surface_validation() {
    let root = scratch("telemetry2");
    write(&root, "traces.json", TRACES);
    let traces = root.join("traces.json");
    let salt64 = "a".repeat(64);

    // No salt at all.
    let e = extensions::telemetry(&traces, &TelemetryArgs::default()).expect_err("salt required");
    assert!(e.to_string().contains("salt is required"), "{e}");

    // Both salt forms.
    let salt_file = root.join("salt.txt");
    fs::write(&salt_file, format!("{salt64}\n")).unwrap();
    let args = TelemetryArgs {
        salt_hex: Some(salt64.clone()),
        salt_file: Some(salt_file.clone()),
        ..Default::default()
    };
    let e = extensions::telemetry(&traces, &args).expect_err("both salts rejected");
    assert!(e.to_string().contains("not both"), "{e}");

    // Salt via file (with trailing newline) works.
    let args = TelemetryArgs {
        salt_file: Some(salt_file.clone()),
        ..Default::default()
    };
    let outcome = extensions::telemetry(&traces, &args).expect("salt file accepted");
    assert_eq!(outcome.exit_code, 0, "{}", outcome.text);
    assert!(outcome.text.contains("telemetry:"), "{}", outcome.text);

    // Missing salt file and garbage traces.
    let args = TelemetryArgs {
        salt_file: Some(root.join("no-salt.txt")),
        ..Default::default()
    };
    let e = extensions::telemetry(&traces, &args).expect_err("missing salt file errors");
    assert!(e.to_string().contains("no-salt.txt"), "{e}");
    write(&root, "garbage.json", "not traces");
    let args = TelemetryArgs {
        salt_hex: Some(salt64.clone()),
        ..Default::default()
    };
    assert!(extensions::telemetry(&root.join("garbage.json"), &args).is_err());

    // Surface validation: invalid JSON, zero windows, then valid topology.
    write(&root, "surface-bad.json", "not json");
    let args = TelemetryArgs {
        salt_hex: Some(salt64.clone()),
        surface: Some(root.join("surface-bad.json")),
        ..Default::default()
    };
    let e = extensions::telemetry(&traces, &args).expect_err("bad surface JSON errors");
    assert!(e.to_string().contains("not valid JSON"), "{e}");

    write(&root, "surface.json", "{\"routes\":[],\"symbols\":[]}");
    let args = TelemetryArgs {
        salt_hex: Some(salt64.clone()),
        surface: Some(root.join("surface.json")),
        windows: 0,
        ..Default::default()
    };
    let e = extensions::telemetry(&traces, &args).expect_err("zero windows rejected");
    assert!(e.to_string().contains("--windows"), "{e}");

    let args = TelemetryArgs {
        salt_hex: Some(salt64.clone()),
        surface: Some(root.join("surface.json")),
        windows: 1,
        ..Default::default()
    };
    let outcome = extensions::telemetry(&traces, &args).expect("topology builds");
    assert!(
        outcome.text.contains("telemetry (topology)"),
        "{}",
        outcome.text
    );
}

#[test]
fn cochange_empty_strict_many_edges_and_corrupt() {
    // Empty repository: no commits to mine -> unsupported outcome.
    let empty = init_repo("cochange-empty");
    let outcome = extensions::cochange(&empty, 86_400, 100, 100, 2, false)
        .expect("empty cochange is an outcome");
    assert_eq!(outcome.exit_code, 4, "{}", outcome.text);
    assert!(outcome.text.contains("no commits"), "{}", outcome.text);

    // Two-file history: strict upgrades Partial coverage to unsupported.
    let repo = two_file_repo("cochange-strict");
    write(&repo, "a.txt", "changed a\n");
    write(&repo, "b.txt", "changed b\n");
    commit_all(&repo, "c2", 1_700_001_000);
    let strict = extensions::cochange(&repo, 315_360_000, 100, 100, 2, true)
        .expect("strict cochange builds");
    assert_eq!(strict.exit_code, 4, "{}", strict.text);

    // Many edges: 8 files changed together in 3 commits -> 28 pairs.
    let many = init_repo("cochange-many");
    for i in 0..8 {
        write(&many, &format!("f{i}.txt"), "v1\n");
    }
    commit_all(&many, "c1", 1_700_000_000);
    for round in 2..=3 {
        for i in 0..8 {
            write(&many, &format!("f{i}.txt"), &format!("v{round}\n"));
        }
        commit_all(&many, &format!("c{round}"), 1_700_000_000 + round * 1000);
    }
    let outcome = extensions::cochange(&many, 315_360_000, 100, 100, 2, false)
        .expect("many-edge cochange builds");
    assert!(
        outcome.text.contains("more edge(s) in the JSON report"),
        "{}",
        outcome.text
    );

    // Corrupt history: parent object deleted -> mining error.
    let corrupt = two_file_repo("cochange-corrupt");
    let c1 = git(&corrupt, &["rev-parse", "HEAD"], None);
    write(&corrupt, "a.txt", "changed a\n");
    commit_all(&corrupt, "c2", 1_700_001_000);
    delete_loose_object(&corrupt, &c1);
    let e = extensions::cochange(&corrupt, 315_360_000, 100, 100, 2, false)
        .expect_err("corrupt history must error");
    assert!(e.to_string().contains("could not be mined"), "{e}");
}

#[test]
fn catalog_and_blast_radius_branches() {
    let root = scratch("catalog2");
    write(
        &root,
        "catalog-info.yaml",
        "apiVersion: backstage.io/v1alpha1\nkind: Component\nmetadata:\n  name: checkout\nspec:\n  type: service\n  owner: group:default/team-payments\n  dependsOn:\n    - component:default/ghost-dep\n",
    );
    let cli = cli_for(&root, &[]);

    // max_file_bytes + strict over a partial scan (tiny cap excludes files).
    let outcome = extensions::catalog(&cli, None, Some(10), true).expect("catalog builds");
    assert_eq!(
        outcome.exit_code, 4,
        "strict partial catalog: {}",
        outcome.text
    );
    let outcome = extensions::catalog(&cli, None, None, false).expect("catalog builds");
    assert!(outcome.text.contains("catalog:"), "{}", outcome.text);
    assert!(
        outcome.text.contains("owns"),
        "ownership listed: {}",
        outcome.text
    );

    // Blast radius with an unresolved dependency.
    let radius = extensions::blast_radius(
        &cli,
        "component:default/checkout",
        None,
        Some(100_000),
        false,
    )
    .expect("blast radius builds");
    assert!(radius.text.contains("unresolved:"), "{}", radius.text);
    assert!(radius.text.contains("ghost-dep"), "{}", radius.text);

    // Component not in the catalog: honest not-found text, still Ok.
    let missing = extensions::blast_radius(&cli, "component:default/ghost", None, None, false)
        .expect("missing component is an outcome");
    assert!(
        missing.text.contains("not in the catalog"),
        "{}",
        missing.text
    );

    // Unusable reference shapes are errors.
    let e = extensions::blast_radius(&cli, "a:b:c:d:e", None, None, false)
        .expect_err("over-segmented name is not a catalog reference");
    assert!(
        e.to_string().contains("not a usable component reference"),
        "{e}"
    );
}

#[test]
fn persist_outcome_direct_contract() {
    let root = scratch("persist-direct");
    let cli = cli_for(&root, &[]);
    assert_eq!(
        extensions::persist_outcome(&cli, "cmd", 0, &serde_json::json!({"a": 1})).unwrap(),
        "",
        "no --persist: empty note, no storage touched"
    );
    assert!(!root.join(".autopsy/storage.db").exists());

    let cli = cli_for(&root, &["--persist"]);
    let note = extensions::persist_outcome(&cli, "cmd", 0, &serde_json::json!({"a": 1})).unwrap();
    assert!(note.contains("persist: saved"), "{note}");
    assert!(
        root.join(".autopsy/storage.db").is_file(),
        "storage created by persist"
    );
}

#[test]
fn commondir_invalid_utf8_and_contract_format_inference() {
    // commondir file with invalid UTF-8: git_dir resolution errors.
    let base = scratch("commondir-utf8");
    let wt_git = base.join("wt");
    fs::create_dir_all(&wt_git).unwrap();
    fs::write(wt_git.join("commondir"), [0xff_u8, 0xfe]).unwrap();
    fs::write(base.join(".git"), format!("gitdir: {}\n", wt_git.display())).unwrap();
    let cli = cli_for(&base, &[]);
    let err = extensions::temporal(&cli, None, 100, false)
        .expect_err("invalid-utf8 commondir must error");
    assert!(err.to_string().contains("commondir"), "{err}");

    // Contract documents: inferred (.txt) and upper-case (.JSON) formats.
    let root = scratch("contract-formats");
    write(&root, "a.txt", OPENAPI_V1);
    write(&root, "b.JSON", OPENAPI_V1);
    let inferred = extensions::contract_dist(
        &root.join("a.txt"),
        &root.join("a.txt"),
        ContractProtocol::Openapi,
        None,
        false,
    )
    .expect("inferred-format openapi diff builds");
    assert_eq!(inferred.exit_code, 0, "{}", inferred.text);
    let upper = extensions::contract_dist(
        &root.join("b.JSON"),
        &root.join("b.JSON"),
        ContractProtocol::Openapi,
        None,
        false,
    )
    .expect("upper-case extension openapi diff builds");
    assert_eq!(upper.exit_code, 0, "{}", upper.text);

    // AsyncAPI parse errors name the offending document (from and to).
    let e = extensions::contract_dist(
        &root.join("b.JSON"),
        &root.join("b.JSON"),
        ContractProtocol::Asyncapi,
        None,
        false,
    )
    .expect_err("openapi doc as asyncapi from must error");
    assert!(e.to_string().contains("b.JSON"), "{e}");

    write(&root, "async.json", ASYNCAPI_MIN);
    let e = extensions::contract_dist(
        &root.join("async.json"),
        &root.join("b.JSON"),
        ContractProtocol::Asyncapi,
        None,
        false,
    )
    .expect_err("openapi doc as asyncapi to must error");
    assert!(e.to_string().contains("b.JSON"), "{e}");

    // Pact provider parse error names the provider document.
    write(&root, "pact.json", PACT_MIN);
    let e = extensions::contract_dist(
        &root.join("pact.json"),
        &root.join("async.json"),
        ContractProtocol::Pact,
        None,
        false,
    )
    .expect_err("asyncapi doc as pact provider must error");
    assert!(e.to_string().contains("async.json"), "{e}");
}

#[test]
fn telemetry_topology_static_dispatch_and_insufficient_evidence() {
    let root = scratch("telemetry-topology2");
    write(&root, "traces.json", TRACES);
    write(&root, "surface.json", "{\"routes\":[],\"symbols\":[]}");
    let salt64 = "a".repeat(64);

    // Static dispatch + complete observation asserted, 1 window observed
    // of 3 required: insufficient-evidence notes are emitted.
    let args = TelemetryArgs {
        salt_hex: Some(salt64.clone()),
        surface: Some(root.join("surface.json")),
        windows: 3,
        complete_observation: true,
        dispatch_static: true,
        ..Default::default()
    };
    let outcome = extensions::telemetry(&root.join("traces.json"), &args).expect("topology builds");
    assert!(
        outcome.text.contains("telemetry (topology)"),
        "{}",
        outcome.text
    );
    assert!(
        outcome.text.contains("insufficient evidence") || outcome.exit_code == 4,
        "window shortfall must surface: {}",
        outcome.text
    );

    // Strict mode over the same partial topology: unsupported.
    let args = TelemetryArgs {
        salt_hex: Some(salt64),
        surface: Some(root.join("surface.json")),
        windows: 3,
        strict: true,
        ..Default::default()
    };
    let outcome =
        extensions::telemetry(&root.join("traces.json"), &args).expect("strict topology builds");
    assert_eq!(outcome.exit_code, 4, "{}", outcome.text);
}

#[test]
fn temporal_gitlink_journal_and_lineage_walk_error() {
    // Gitlink entry in history: temporal journal still builds.
    let repo = two_file_repo("temporal-gitlink");
    let c1 = git(&repo, &["rev-parse", "HEAD"], None);
    git(
        &repo,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{c1},submod"),
        ],
        None,
    );
    git(&repo, &["commit", "-m", "add gitlink"], Some(1_700_001_000));
    let cli = cli_for(&repo, &[]);
    // Measured engine limitation: TreeExtractor tries to read the gitlink
    // target as a blob, so journal replay fails on submodule entries.
    let err = extensions::temporal(&cli, None, 100, false)
        .expect_err("gitlink journal replay must error");
    assert!(err.to_string().contains("could not be replayed"), "{err}");

    // First-parent walk past a deleted middle commit: resolve_revision
    // reads each stepped commit, so HEAD~2 fails naming the expression.
    let repo2 = init_repo("lineage-walk-missing");
    write(&repo2, "a.txt", "v1\n");
    let c1 = commit_all(&repo2, "c1", 1_700_000_000);
    write(&repo2, "a.txt", "v2\n");
    commit_all(&repo2, "c2", 1_700_001_000);
    write(&repo2, "a.txt", "v3\n");
    commit_all(&repo2, "c3", 1_700_002_000);
    delete_loose_object(&repo2, &c1);
    let cli = cli_for(&repo2, &[]);
    let args = LineageArgs {
        from: Some("HEAD~2".to_string()),
        ..Default::default()
    };
    let e = extensions::lineage(&cli, &args).expect_err("walk into a deleted commit must error");
    assert!(e.to_string().contains("HEAD~2"), "{e}");
}

#[test]
fn catalog_refused_doc_strict_and_blast_strict() {
    let root = scratch("catalog-strict");
    write(&root, "bad.yaml", "foo: bar\n");
    write(
        &root,
        "catalog-info.yaml",
        "apiVersion: backstage.io/v1alpha1\nkind: Component\nmetadata:\n  name: checkout\nspec:\n  type: service\n  owner: group:default/team-payments\n  dependsOn:\n    - component:default/ghost-dep\n",
    );
    let cli = cli_for(&root, &[]);

    // Refused document degrades catalog coverage to Partial; strict -> 4.
    let strict = extensions::catalog(&cli, None, None, true).expect("catalog builds");
    assert_eq!(strict.exit_code, 4, "{}", strict.text);
    assert!(strict.text.contains("coverage Partial"), "{}", strict.text);

    // Blast radius over an unresolved dependency is Partial; strict -> 4.
    let radius = extensions::blast_radius(&cli, "component:default/checkout", None, None, true)
        .expect("blast builds");
    assert_eq!(radius.exit_code, 4, "{}", radius.text);
}

#[test]
fn discover_walk_symlink_and_unreadable_entries() {
    let root = scratch("select-symlink");
    write(
        &root,
        "src/a.ts",
        "export function a(): number { return 1; }\n",
    );
    write(
        &root,
        "src/a.test.ts",
        "import { describe, it, expect } from 'vitest';\nimport { a } from './a';\ndescribe('a', () => { it('works', () => { expect(a()).toBe(1); }); });\n",
    );
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("src/a.ts"), root.join("src/link.ts")).unwrap();
    #[cfg(windows)]
    let _ = std::os::windows::fs::symlink_file(root.join("src/a.ts"), root.join("src/link.ts"));

    let cli = cli_for(&root, &[]);
    let outcome = extensions::test_select(&cli, &["src/a.ts".to_string()], &[], false, false)
        .expect("selection builds with a symlink present");
    assert_eq!(outcome.exit_code, 0, "{}", outcome.text);
}
