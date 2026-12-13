//! Coverage-gap tests round 3 for remaining reachable `lib.rs` branches
//! (llvm-cov all-targets, 2026-12-13): snapshot content loading after a
//! genuine cache miss, incremental reparse of cached files (registered +
//! fallback adapters), content-cache error surfacing, empty-registry
//! file-overlay fallback per language, non-text overlays, invalid-UTF-8
//! analysis gaps, impact file seeds, verify default-invariants errors and
//! debt fingerprint matching, doctor cache-write failure, map projection
//! with dangling edges, persist with poisoned storage.

use autopsy_cli::{
    analyze_file_overlay_from_artifacts_with_registry, build_artifacts_from_snapshot_with_registry,
    build_snapshot_and_graph, build_snapshot_and_graph_with_overlays_and_registry,
    build_snapshot_and_graph_with_registry, builtin_plugin_registry, cache_snapshot_contents,
    load_or_default_config, map_projection, run_cli,
};
use autopsy_domain::CoverageState;
use autopsy_plugin_api::PluginRegistry;
use autopsy_storage::{StorageEngine, StorageOptions};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_SCRATCH: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT_SCRATCH.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-cli-leftovers-{}-{id}-{name}",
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

fn run(repo: &Path, tail: &[&str]) -> i32 {
    let mut args: Vec<String> = vec![
        "autopsy".to_string(),
        "--offline".to_string(),
        "--repo-root".to_string(),
        repo.to_string_lossy().replace('\\', "/"),
    ];
    args.extend(tail.iter().map(|s| s.to_string()));
    run_cli(&args)
}

fn open_storage(root: &Path, db_name: &str, cache_dir: Option<PathBuf>) -> StorageEngine {
    fs::create_dir_all(root.join(".autopsy")).unwrap();
    StorageEngine::open(
        root.join(".autopsy").join(db_name),
        StorageOptions {
            use_wal: false,
            cache_dir,
        },
    )
    .expect("storage opens")
}

fn copy_dir(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let target = dst.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

const RS: &str = "pub fn calculate(a: i32, b: i32) -> i32 { a + b }\npub fn caller() -> i32 { calculate(1, 2) }\n";
const PY: &str =
    "def calculate(a, b):\n    return a + b\n\ndef caller():\n    return calculate(1, 2)\n";
const GO: &str = "package main\n\nfunc Calculate(a int, b int) int { return a + b }\n\nfunc Caller() int { return Calculate(1, 2) }\n";
const TS: &str = "export function calculate(a: number, b: number): number { return a + b; }\nexport function caller(): number { return calculate(1, 2); }\n";
const JAVA: &str = "public class Main {\n  public static int calculate(int a, int b) { return a + b; }\n  public static int caller() { return calculate(1, 2); }\n}\n";
const CS: &str = "public class Program {\n  public static int Calculate(int a, int b) { return a + b; }\n  public static int Caller() { return Calculate(1, 2); }\n}\n";

fn multi_repo(name: &str) -> PathBuf {
    let root = scratch(name);
    write(&root, "src/lib.rs", RS);
    write(&root, "src/calc.py", PY);
    write(&root, "src/main.go", GO);
    write(&root, "src/app.ts", TS);
    write(
        &root,
        "src/app.js",
        "export function calculateJs(a, b) { return a + b; }\n",
    );
    write(&root, "src/Main.java", JAVA);
    write(&root, "src/Program.cs", CS);
    write(
        &root,
        "package.json",
        "{\"name\":\"demo\",\"version\":\"1.0.0\"}",
    );
    root
}

#[test]
fn snapshot_contents_load_after_genuine_miss() {
    let root = multi_repo("load-contents");
    let cfg = load_or_default_config(&root).unwrap();
    let storage = open_storage(&root, "storage.db", Some(root.join(".autopsy/cache")));
    let base = build_snapshot_and_graph(&root, &cfg, None, Some(&storage)).expect("base build");
    cache_snapshot_contents(&root, &base.snapshot, &storage, cfg.analysis.max_file_bytes)
        .expect("cache contents");

    // Cloned tree WITHOUT .autopsy: no memory-cache scope hits (new root),
    // no stored artifacts — only the content-addressed cache objects,
    // seeded by hand. try_incremental must miss and load_snapshot_contents
    // must carry the rebuild.
    let clone_root = scratch("load-contents-clone");
    copy_dir(&root, &clone_root);
    fs::remove_dir_all(clone_root.join(".autopsy")).unwrap();
    let clone_storage = open_storage(
        &clone_root,
        "clone.db",
        Some(clone_root.join(".autopsy/cache")),
    );
    for unit in base.snapshot.files.values() {
        let bytes = fs::read(clone_root.join(&unit.path)).unwrap();
        clone_storage.put_cache_object(&bytes).expect("seed object");
    }
    let registry = builtin_plugin_registry(&clone_root);
    let loaded = build_artifacts_from_snapshot_with_registry(
        base.snapshot.clone(),
        &clone_storage,
        &registry,
        &clone_root,
    )
    .expect("rebuild from cache objects only");
    assert!(
        loaded
            .symbols
            .iter()
            .any(|s| s.qualified_name.to_ascii_lowercase().contains("calculate")),
        "symbols rebuilt from loaded contents"
    );
}

#[test]
fn snapshot_contents_load_errors_with_file_blocked_cache() {
    let root = multi_repo("load-contents-err");
    let cfg = load_or_default_config(&root).unwrap();
    let storage = open_storage(&root, "storage.db", Some(root.join(".autopsy/cache")));
    let base = build_snapshot_and_graph(&root, &cfg, None, Some(&storage)).expect("base build");

    let clone_root = scratch("load-contents-err-clone");
    copy_dir(&root, &clone_root);
    fs::remove_dir_all(clone_root.join(".autopsy")).unwrap();
    // Open with a valid cache dir, then replace it with a regular file:
    // subsequent cache reads/writes fail at the filesystem layer.
    let blocked = open_storage(
        &clone_root,
        "blocked.db",
        Some(clone_root.join(".autopsy/cache")),
    );
    fs::remove_dir_all(clone_root.join(".autopsy/cache")).unwrap();
    fs::write(clone_root.join(".autopsy/cache"), "i am a file").unwrap();
    let err = build_artifacts_from_snapshot_with_registry(
        base.snapshot.clone(),
        &blocked,
        &builtin_plugin_registry(&clone_root),
        &clone_root,
    )
    .err()
    .expect("blocked cache must error");
    assert!(err.to_string().contains("Storage error"), "{err}");

    // cache_snapshot_contents against the same blocked storage errors too.
    let err = cache_snapshot_contents(&root, &base.snapshot, &blocked, cfg.analysis.max_file_bytes)
        .expect_err("put into a blocked cache must error");
    assert!(err.to_string().contains("Storage error"), "{err}");
}

#[test]
fn incremental_reparse_registered_and_fallback_adapters() {
    let root = multi_repo("reparse");
    let cfg = load_or_default_config(&root).unwrap();

    // Registered adapters: base persisted, overlay adds a symbol, so the
    // global symbol set changes and unchanged files are re-parsed.
    let storage = open_storage(&root, "storage.db", Some(root.join(".autopsy/cache")));
    let base = build_snapshot_and_graph(&root, &cfg, None, Some(&storage)).expect("base");
    let with_extra = format!("{RS}pub fn extra() {{}}\n");
    let registry = builtin_plugin_registry(&root);
    let out = build_snapshot_and_graph_with_overlays_and_registry(
        &root,
        &cfg,
        None,
        Some(&base.snapshot),
        &BTreeMap::from([("src/lib.rs".to_string(), with_extra.as_bytes().to_vec())]),
        Some(&storage),
        &registry,
    )
    .expect("registered reparse overlay");
    assert!(
        out.symbols
            .iter()
            .any(|s| s.qualified_name.contains("extra"))
    );
    assert!(
        out.symbols
            .iter()
            .any(|s| s.qualified_name.to_ascii_lowercase().contains("calculate")),
        "unchanged files survive reparse"
    );

    // Body-only change with the same symbol set: incremental reuse path
    // (fresh artifact persisted for the changed file).
    let changed_body = RS.replace("a + b", "a + b + 0");
    let reused = build_snapshot_and_graph_with_overlays_and_registry(
        &root,
        &cfg,
        None,
        Some(&base.snapshot),
        &BTreeMap::from([("src/lib.rs".to_string(), changed_body.as_bytes().to_vec())]),
        Some(&storage),
        &registry,
    )
    .expect("body-change incremental overlay");
    assert!(
        reused
            .symbols
            .iter()
            .any(|s| s.qualified_name.contains("calculate"))
    );

    // Fallback adapters (empty registry): unchanged files of every
    // language are re-parsed through the fallback match arms.
    let root2 = multi_repo("reparse-fallback");
    let cfg2 = load_or_default_config(&root2).unwrap();
    let empty = PluginRegistry::new();
    let storage2 = open_storage(&root2, "storage.db", Some(root2.join(".autopsy/cache")));
    let base2 =
        build_snapshot_and_graph_with_registry(&root2, &cfg2, None, Some(&storage2), &empty)
            .expect("fallback base");
    let with_extra2 = format!("{RS}pub fn extra2() {{}}\n");
    let out2 = build_snapshot_and_graph_with_overlays_and_registry(
        &root2,
        &cfg2,
        None,
        Some(&base2.snapshot),
        &BTreeMap::from([("src/lib.rs".to_string(), with_extra2.as_bytes().to_vec())]),
        Some(&storage2),
        &empty,
    )
    .expect("fallback reparse overlay");
    assert!(
        out2.symbols
            .iter()
            .any(|s| s.qualified_name.contains("extra2"))
    );
    assert!(
        out2.symbols
            .iter()
            .any(|s| s.qualified_name.to_ascii_lowercase().contains("calculate")),
        "fallback reparse keeps all languages"
    );
}

#[test]
fn analyze_file_overlay_empty_registry_fallback_per_language() {
    let root = multi_repo("file-overlay-fallback");
    write(
        &root,
        "src/App.kt",
        "public class App {\n  public static int calculateKt(int a, int b) { return a + b; }\n}\n",
    );
    let cfg = load_or_default_config(&root).unwrap();
    let builtin = builtin_plugin_registry(&root);
    let base =
        build_snapshot_and_graph_with_registry(&root, &cfg, None, None, &builtin).expect("base");
    let empty = PluginRegistry::new();

    let cases: Vec<(&str, &str)> = vec![
        ("src/lib.rs", RS),
        ("src/calc.py", PY),
        ("src/main.go", GO),
        ("src/app.ts", TS),
        (
            "src/app.js",
            "export function calculateJs(a, b) { return a + b; }\n",
        ),
        ("src/Main.java", JAVA),
        (
            "src/App.kt",
            "public class App {\n  public static int calculateKt(int a, int b) { return a + b; }\n}\n",
        ),
        ("src/Program.cs", CS),
    ];
    for (path, original) in cases {
        let changed = original.replace("a + b", "a + b + 0");
        let out = analyze_file_overlay_from_artifacts_with_registry(
            &root,
            &cfg,
            &base,
            path,
            changed.as_bytes(),
            &empty,
        )
        .unwrap_or_else(|e| panic!("{path}: {e}"));
        assert!(out.is_some(), "{path} fallback overlay yields artifacts");
    }
}

#[test]
fn overlay_non_text_and_invalid_utf8_analysis_gap() {
    let root = multi_repo("overlay-misc");
    fs::write(root.join("data.bin"), [0xff_u8, 0xfe, 0x00, 0x01]).unwrap();
    let cfg = load_or_default_config(&root).unwrap();

    // Non-text overlay content passes through un-normalized.
    let out = autopsy_cli::build_snapshot_and_graph_with_overlays(
        &root,
        &cfg,
        None,
        None,
        &BTreeMap::from([("data.bin".to_string(), vec![0xff_u8, 0x10, 0x20])]),
        None,
    )
    .expect("non-text overlay builds");
    assert!(out.snapshot.files.contains_key("data.bin"));

    // Invalid UTF-8 in an analyzed .rs file: contents skipped, honest gap.
    let root2 = scratch("invalid-utf8-gap");
    write(&root2, "src/good.rs", RS);
    fs::write(root2.join("src/bad.rs"), [0xff_u8, 0xfe, 0xfd, 0x80]).unwrap();
    let cfg2 = load_or_default_config(&root2).unwrap();
    let artifacts = build_snapshot_and_graph(&root2, &cfg2, None, None).expect("gap build");
    assert_eq!(
        artifacts.coverage_state,
        CoverageState::Unknown,
        "unreadable analyzed file must degrade coverage honestly"
    );
}

#[test]
fn impact_file_seed_and_verify_debt_fingerprint() {
    let root = scratch("impact-file-seed");
    write(&root, "src/lib.rs", RS);
    write(
        &root,
        "Cargo.toml",
        "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    let code = run(&root, &["impact", "--symbol", "src/lib.rs"]);
    assert!(
        code == 0 || code == 3,
        "file seed resolves or fails cleanly (never panics), got {code}"
    );

    // Debt entry whose fingerprint matches neither the finding id nor "*":
    // the entities scan runs and the finding stands.
    write(
        &root,
        ".autopsy/invariants.yml",
        "version: \"0.0.1\"\ninvariants:\n  - id: \"no-any-dep\"\n    kind: \"forbidden_dependency\"\n    description: \"none\"\n    severity: \"error\"\n    scope:\n      source: \"*\"\n      target: \"*\"\n",
    );
    write(
        &root,
        ".autopsy/baseline.json",
        "{\"version\":\"0.0.1\",\"accepted_debt\":[{\"fingerprint\":\"no-such-fingerprint\",\"rule_id\":\"no-any-dep\"}]}",
    );
    assert_eq!(
        run(&root, &["verify"]),
        2,
        "non-matching fingerprint does not waive"
    );

    // Invalid default invariants YAML: load error at the default path.
    write(&root, ".autopsy/invariants.yml", "invariants: [unclosed\n");
    fs::remove_file(root.join(".autopsy/baseline.json")).unwrap();
    assert_eq!(
        run(&root, &["verify"]),
        3,
        "invalid default invariants file is a config error"
    );
}

#[test]
fn doctor_cache_objects_blocked_and_map_dangling_edges() {
    let root = scratch("doctor-cache-objects");
    write(&root, "src/lib.rs", RS);
    fs::create_dir_all(root.join(".autopsy/cache")).unwrap();
    fs::write(root.join(".autopsy/cache/objects"), "i am a file").unwrap();
    assert_eq!(
        run(&root, &["doctor"]),
        3,
        "cache write failure degrades the doctor"
    );

    // map_projection with dangling edges (unknown source and target).
    let cfg = load_or_default_config(&root).unwrap();
    let artifacts = build_snapshot_and_graph(&root, &cfg, None, None).expect("build");
    let mut edges = artifacts.edges.clone();
    assert!(!edges.is_empty(), "fixture produces edges");
    edges[0].source = autopsy_domain::SymbolId::new("bogus-source".to_string());
    let mut e2 = edges[0].clone();
    e2.source = artifacts.symbols[0].stable_id.clone();
    e2.target = autopsy_domain::SymbolId::new("bogus-target".to_string());
    edges.push(e2);
    let report = map_projection(&artifacts.symbols, &edges, "snap", 10, None);
    assert_eq!(report.symbols_total, artifacts.symbols.len());
    assert!(
        report.edges_total < edges.len(),
        "dangling edges excluded from totals: {} of {}",
        report.edges_total,
        edges.len()
    );
}

#[test]
fn persist_temporal_with_poisoned_storage_still_succeeds() {
    let repo = scratch("persist-poisoned");
    let git = |args: &[&str], ts: i64| {
        let mut cmd = Command::new("git");
        cmd.args(args).current_dir(&repo);
        let date = format!("@{ts} +0000");
        cmd.env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_DATE", &date);
        let out = cmd.output().expect("git runnable");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-b", "main"], 0);
    git(&["config", "user.name", "Test User"], 0);
    git(&["config", "user.email", "test@test.com"], 0);
    git(&["config", "commit.gpgsign", "false"], 0);
    write(&repo, "a.txt", "v1\n");
    git(&["add", "-A"], 0);
    git(&["commit", "-m", "c1"], 1_700_000_000);
    // Storage db is a directory: get_storage fails inside the persist
    // write-back, which must degrade silently (analysis result is primary).
    fs::create_dir_all(repo.join(".autopsy/storage.db")).unwrap();
    assert_eq!(
        run(&repo, &["--persist", "temporal"]),
        0,
        "persist failure does not change the analysis exit code"
    );
}
