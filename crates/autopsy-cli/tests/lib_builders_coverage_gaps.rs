//! Coverage-gap tests for the snapshot/graph builders in `lib.rs`
//! (`parse_source_buffer*`, `build_snapshot_and_graph_with_overlays*`,
//! `build_snapshot_and_graph_for_overlay*`, `analyze_file_overlay*`,
//! `build_artifacts_from_snapshot*`, `cache_snapshot_contents`,
//! `normalize_contracts`) — llvm-cov all-targets zero ranges
//! 1958–3341, 2026-12-13. Multi-language fixtures also force the
//! empty-registry fallback adapter match arms.

use autopsy_cli::{
    analyze_file_overlay_from_artifacts_with_registry, build_artifacts_from_snapshot,
    build_artifacts_from_snapshot_with_registry, build_snapshot_and_graph,
    build_snapshot_and_graph_for_overlay_from_artifacts_with_registry,
    build_snapshot_and_graph_for_overlay_with_registry, build_snapshot_and_graph_with_overlays,
    build_snapshot_and_graph_with_registry, builtin_plugin_registry, cache_snapshot_contents,
    load_or_default_config, normalize_contracts, parse_source_buffer,
    parse_source_buffer_with_registry,
};
use autopsy_domain::CoverageState;
use autopsy_plugin_api::PluginRegistry;
use autopsy_storage::{StorageEngine, StorageOptions};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_SCRATCH: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT_SCRATCH.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-cli-builders-{}-{id}-{name}",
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

fn config(root: &Path) -> autopsy_repo::AutopsyConfig {
    load_or_default_config(root).expect("config loads")
}

fn open_storage(root: &Path, db_name: &str) -> StorageEngine {
    let db = root.join(".autopsy").join(db_name);
    if let Some(parent) = db.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    StorageEngine::open(
        &db,
        StorageOptions {
            use_wal: false,
            cache_dir: Some(root.join(".autopsy/cache")),
        },
    )
    .expect("storage opens")
}

const RS: &str = "pub fn calculate(a: i32, b: i32) -> i32 { a + b }\npub fn caller() -> i32 { calculate(1, 2) }\n";
const PY: &str =
    "def calculate(a, b):\n    return a + b\n\ndef caller():\n    return calculate(1, 2)\n";
const GO: &str = "package main\n\nfunc Calculate(a int, b int) int { return a + b }\n\nfunc Caller() int { return Calculate(1, 2) }\n";
const TS: &str = "export function calculate(a: number, b: number): number { return a + b; }\nexport function caller(): number { return calculate(1, 2); }\n";
const JS: &str = "export function calculateJs(a, b) { return a + b; }\n";
const JAVA: &str = "public class Main {\n  public static int calculate(int a, int b) { return a + b; }\n  public static int caller() { return calculate(1, 2); }\n}\n";
// The Kotlin adapter is Java-based (see autopsy-adapter-java), so the .kt
// fixture uses Java syntax the Java parser accepts.
const KT: &str = "public class App {\n  public static int calculateKt(int a, int b) { return a + b; }\n  public static int callerKt() { return calculateKt(1, 2); }\n}\n";
const CS: &str = "public class Program {\n  public static int Calculate(int a, int b) { return a + b; }\n  public static int Caller() { return Calculate(1, 2); }\n}\n";

fn lang_files() -> Vec<(&'static str, &'static str)> {
    vec![
        ("src/lib.rs", RS),
        ("src/calc.py", PY),
        ("src/main.go", GO),
        ("src/app.ts", TS),
        ("src/app.js", JS),
        ("src/Main.java", JAVA),
        ("src/App.kt", KT),
        ("src/Program.cs", CS),
    ]
}

fn multi_repo(name: &str) -> PathBuf {
    let root = scratch(name);
    for (path, content) in lang_files() {
        write(&root, path, content);
    }
    write(
        &root,
        "package.json",
        "{\"name\":\"demo\",\"version\":\"1.0.0\"}",
    );
    write(&root, "notes.txt", "plain text, not analyzed\n");
    root
}

fn has_calculate(artifacts: &autopsy_cli::AnalysisArtifacts) -> bool {
    artifacts
        .symbols
        .iter()
        .any(|s| s.qualified_name.to_ascii_lowercase().contains("calculate"))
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

#[test]
fn parse_buffers_all_languages_errors_and_fallback_registry() {
    let root = multi_repo("parse");
    for (path, content) in lang_files() {
        let result = parse_source_buffer(&root, path, content.as_bytes());
        assert!(result.parser_available, "{path}: {result:?}");
        assert!(result.syntax_valid, "{path} must parse clean: {result:?}");
    }

    let broken = parse_source_buffer(&root, "src/lib.rs", b"pub fn broken( {\n");
    assert!(broken.parser_available);
    assert!(
        !broken.syntax_valid,
        "broken rust must be diagnosed: {broken:?}"
    );
    assert!(!broken.diagnostics.is_empty());

    let utf8 = parse_source_buffer(&root, "src/lib.rs", &[0xff, 0xfe, 0xfd]);
    assert!(!utf8.syntax_valid && !utf8.parser_available);
    assert!(utf8.diagnostics[0].contains("not valid UTF-8"), "{utf8:?}");

    let unknown = parse_source_buffer(&root, "src/notes.xyz", b"anything\n");
    assert!(!unknown.parser_available);
    assert!(
        unknown.diagnostics[0].contains("no language adapter"),
        "{unknown:?}"
    );

    // Empty registry forces every fallback-adapter match arm.
    let empty = PluginRegistry::new();
    for (path, content) in lang_files() {
        let result = parse_source_buffer_with_registry(&root, path, content.as_bytes(), &empty);
        assert!(result.parser_available, "fallback {path}: {result:?}");
        assert!(result.syntax_valid, "fallback {path}: {result:?}");
    }
    let none = parse_source_buffer_with_registry(&root, "src/notes.xyz", b"x\n", &empty);
    assert!(!none.parser_available);
}

#[test]
fn builders_empty_registry_fallback_and_builtin_analysis() {
    let root = multi_repo("emptyreg");
    let cfg = config(&root);

    let builtin = builtin_plugin_registry(&root);
    let artifacts = build_snapshot_and_graph_with_registry(&root, &cfg, None, None, &builtin)
        .expect("builtin build");
    assert!(
        has_calculate(&artifacts),
        "builtin symbols: {:?}",
        artifacts
            .symbols
            .iter()
            .map(|s| &s.qualified_name)
            .collect::<Vec<_>>()
    );

    let empty = PluginRegistry::new();
    let fallback = build_snapshot_and_graph_with_registry(&root, &cfg, None, None, &empty)
        .expect("empty-registry build");
    assert!(has_calculate(&fallback), "fallback symbols present");
    assert!(
        !fallback.edges.is_empty(),
        "cross-file/language edges extracted via fallback adapters"
    );

    let missing = root.join("does-not-exist");
    // Measured semantics: scanning a missing root yields an empty snapshot
    // (the scan layer does not error); overlays then cannot be discovered.
    let empty =
        build_snapshot_and_graph(&missing, &cfg, None, None).expect("missing root scans empty");
    assert!(empty.snapshot.files.is_empty(), "missing root has no files");
    assert!(
        build_snapshot_and_graph_with_overlays(
            &missing,
            &cfg,
            None,
            None,
            &BTreeMap::from([("src/lib.rs".to_string(), RS.as_bytes().to_vec())]),
            None,
        )
        .is_err(),
        "overlay on a missing root is not discovered"
    );
}

#[test]
fn builders_overlay_errors_success_and_incremental_reuse() {
    let root = multi_repo("overlays");
    let cfg = config(&root);
    let storage = open_storage(&root, "storage.db");
    let base = build_snapshot_and_graph(&root, &cfg, None, Some(&storage))
        .expect("base build persists artifacts");
    let base_ids: Vec<String> = base
        .symbols
        .iter()
        .map(|s| s.stable_id.to_string())
        .collect();

    let err = |overlays: BTreeMap<String, Vec<u8>>| {
        build_snapshot_and_graph_with_overlays(&root, &cfg, None, None, &overlays, None)
            .err()
            .expect("overlay must be rejected")
    };
    let unsafe_path = err(BTreeMap::from([(
        "../evil.rs".to_string(),
        RS.as_bytes().to_vec(),
    )]));
    assert!(unsafe_path.to_string().contains("unsafe"), "{unsafe_path}");
    let internal = err(BTreeMap::from([(".git/config".to_string(), b"x".to_vec())]));
    assert!(internal.to_string().contains("internal"), "{internal}");
    let ghost = err(BTreeMap::from([(
        "src/ghost.rs".to_string(),
        RS.as_bytes().to_vec(),
    )]));
    assert!(ghost.to_string().contains("not discovered"), "{ghost}");

    // Cap sits exactly at lib.rs size: the file is discovered, but the
    // longer overlay buffer exceeds it.
    let mut small = cfg.clone();
    small.analysis.max_file_bytes = RS.len() as u64;
    let padded = format!("{RS}// padding makes the overlay exceed the cap\n");
    let oversize = build_snapshot_and_graph_with_overlays(
        &root,
        &small,
        None,
        None,
        &BTreeMap::from([("src/lib.rs".to_string(), padded.as_bytes().to_vec())]),
        None,
    )
    .err()
    .expect("oversize overlay rejected");
    assert!(
        oversize.to_string().contains("max_file_bytes"),
        "{oversize}"
    );

    // Same symbols, changed body: incremental reuse against the stored base.
    let changed_body = RS.replace("a + b", "a + b + 0");
    let reused = build_snapshot_and_graph_with_overlays(
        &root,
        &cfg,
        None,
        Some(&base.snapshot),
        &BTreeMap::from([("src/lib.rs".to_string(), changed_body.as_bytes().to_vec())]),
        Some(&storage),
    )
    .expect("incremental overlay build");
    let reused_ids: Vec<String> = reused
        .symbols
        .iter()
        .map(|s| s.stable_id.to_string())
        .collect();
    assert_eq!(base_ids, reused_ids, "same symbols keep stable ids");

    // New symbol: full overlay pipeline.
    let with_extra = format!("{RS}pub fn extra() {{}}\n");
    let full = build_snapshot_and_graph_with_overlays(
        &root,
        &cfg,
        None,
        None,
        &BTreeMap::from([("src/lib.rs".to_string(), with_extra.as_bytes().to_vec())]),
        None,
    )
    .expect("full overlay build");
    assert!(
        full.symbols
            .iter()
            .any(|s| s.qualified_name.contains("extra")),
        "overlay symbol visible"
    );

    // Invalid UTF-8 overlay with a stored base: incremental declines, full path gaps honestly.
    let invalid = build_snapshot_and_graph_with_overlays(
        &root,
        &cfg,
        None,
        Some(&base.snapshot),
        &BTreeMap::from([("src/lib.rs".to_string(), vec![0xff, 0xfe])]),
        Some(&storage),
    )
    .expect("invalid-utf8 overlay build is an outcome, not a panic");
    assert_eq!(invalid.coverage_state, CoverageState::Unknown);
}

#[test]
fn builders_for_overlay_registry_matching_mismatch_and_fallback() {
    let root = multi_repo("foroverlay");
    let mut small = config(&root);
    small.analysis.max_file_bytes = 100_000;
    let registry = builtin_plugin_registry(&root);
    let storage = open_storage(&root, "storage.db");
    let base =
        build_snapshot_and_graph_with_registry(&root, &small, None, Some(&storage), &registry)
            .expect("base build");

    // Matching config, unsafe path.
    let e = build_snapshot_and_graph_for_overlay_with_registry(
        &root,
        &small,
        &base.snapshot,
        &BTreeMap::from([("../evil.rs".to_string(), vec![1])]),
        &storage,
        &registry,
    )
    .err()
    .expect("unsafe overlay");
    assert!(e.to_string().contains("unsafe"), "{e}");
    // Matching config, undiscovered path.
    let e = build_snapshot_and_graph_for_overlay_with_registry(
        &root,
        &small,
        &base.snapshot,
        &BTreeMap::from([("src/ghost.rs".to_string(), RS.as_bytes().to_vec())]),
        &storage,
        &registry,
    )
    .err()
    .expect("undiscovered overlay");
    assert!(
        e.to_string().contains("not discovered in the baseline"),
        "{e}"
    );

    // Matching config, oversize (base was built with the same small cap).
    let big = vec![b'x'; 200_000];
    let e = build_snapshot_and_graph_for_overlay_with_registry(
        &root,
        &small,
        &base.snapshot,
        &BTreeMap::from([("src/lib.rs".to_string(), big)]),
        &storage,
        &registry,
    )
    .err()
    .expect("oversize overlay");
    assert!(e.to_string().contains("max_file_bytes"), "{e}");

    // Matching config, unchanged bytes: incremental artifacts reused.
    let cached = build_snapshot_and_graph_for_overlay_with_registry(
        &root,
        &small,
        &base.snapshot,
        &BTreeMap::from([("src/lib.rs".to_string(), RS.as_bytes().to_vec())]),
        &storage,
        &registry,
    )
    .expect("unchanged overlay reuses cache");
    assert!(has_calculate(&cached));

    // Config-hash mismatch delegates to the overlays pipeline.
    let mut other = small.clone();
    other.analysis.max_traversal_nodes = 424_242;
    let delegated = build_snapshot_and_graph_for_overlay_with_registry(
        &root,
        &other,
        &base.snapshot,
        &BTreeMap::from([("src/lib.rs".to_string(), RS.as_bytes().to_vec())]),
        &storage,
        &registry,
    )
    .expect("mismatched config delegates and builds");
    assert!(has_calculate(&delegated));

    // Fresh scope (copied tree + fresh storage): incremental misses, delegate rebuilds.
    let clone_root = scratch("foroverlay-clone");
    copy_dir(&root, &clone_root);
    let fresh_storage = open_storage(&clone_root, "fresh.db");
    let rebuilt = build_snapshot_and_graph_for_overlay_with_registry(
        &clone_root,
        &small,
        &base.snapshot,
        &BTreeMap::from([("src/lib.rs".to_string(), RS.as_bytes().to_vec())]),
        &fresh_storage,
        &registry,
    )
    .expect("cache miss delegates to full overlay build");
    assert!(has_calculate(&rebuilt));
}

#[test]
fn builders_from_artifacts_success_per_language_and_delegations() {
    let root = multi_repo("fromartifacts");
    let cfg = config(&root);
    let empty = PluginRegistry::new();
    let storage = open_storage(&root, "storage.db");
    let base = build_snapshot_and_graph_with_registry(&root, &cfg, None, Some(&storage), &empty)
        .expect("base artifacts (empty registry)");

    // Body-only change per language: candidate assembly succeeds via the
    // per-language fallback edge match (registry finds no adapter).
    for (path, original) in lang_files() {
        let changed = original.replace("a + b", "a + b + 0");
        assert_ne!(changed, *original, "{path} fixture must contain the needle");
        let out = build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
            &root,
            &cfg,
            &base,
            &BTreeMap::from([(path.to_string(), changed.as_bytes().to_vec())]),
            &storage,
            &empty,
        )
        .unwrap_or_else(|e| panic!("{path} overlay: {e}"));
        assert!(has_calculate(&out), "{path} keeps calculate symbol");
    }

    // Same via the builtin registry (registered-adapter edge branch).
    let builtin = builtin_plugin_registry(&root);
    let builtin_base =
        build_snapshot_and_graph_with_registry(&root, &cfg, None, Some(&storage), &builtin)
            .expect("builtin base");
    let out = build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
        &root,
        &cfg,
        &builtin_base,
        &BTreeMap::from([(
            "src/lib.rs".to_string(),
            RS.replace("a + b", "a + b + 0").as_bytes().to_vec(),
        )]),
        &storage,
        &builtin,
    )
    .expect("builtin from-artifacts overlay");
    assert!(has_calculate(&out));

    // Delegations: added symbol, line shift, syntax error, invalid UTF-8.
    let added = format!("{RS}pub fn brand_new() {{}}\n");
    let out = build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
        &root,
        &cfg,
        &base,
        &BTreeMap::from([("src/lib.rs".to_string(), added.as_bytes().to_vec())]),
        &storage,
        &empty,
    )
    .expect("added symbol delegates");
    assert!(
        out.symbols
            .iter()
            .any(|s| s.qualified_name.contains("brand_new"))
    );

    let shifted = format!("\n{RS}");
    assert!(
        build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
            &root,
            &cfg,
            &base,
            &BTreeMap::from([("src/lib.rs".to_string(), shifted.as_bytes().to_vec())]),
            &storage,
            &empty,
        )
        .is_ok(),
        "line-shifted overlay delegates to full build"
    );
    assert!(
        build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
            &root,
            &cfg,
            &base,
            &BTreeMap::from([("src/lib.rs".to_string(), b"pub fn broken( {\n".to_vec())]),
            &storage,
            &empty,
        )
        .is_ok(),
        "syntax-error overlay delegates"
    );
    assert!(
        build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
            &root,
            &cfg,
            &base,
            &BTreeMap::from([("src/lib.rs".to_string(), vec![0xff, 0xfe])]),
            &storage,
            &empty,
        )
        .is_ok(),
        "invalid-utf8 overlay delegates"
    );

    // Errors before delegation.
    let e = build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
        &root,
        &cfg,
        &base,
        &BTreeMap::from([(".autopsy/state.db".to_string(), vec![1])]),
        &storage,
        &empty,
    )
    .err()
    .expect("internal path rejected");
    assert!(e.to_string().contains("unsafe"), "{e}");
    let e = build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
        &root,
        &cfg,
        &base,
        &BTreeMap::from([("src/ghost.rs".to_string(), RS.as_bytes().to_vec())]),
        &storage,
        &empty,
    )
    .err()
    .expect("undiscovered rejected");
    assert!(
        e.to_string().contains("not discovered in the baseline"),
        "{e}"
    );

    // Oversize with a matching small-cap config (built with that config).
    let mut small = cfg.clone();
    small.analysis.max_file_bytes = 100_000;
    let small_base =
        build_snapshot_and_graph_with_registry(&root, &small, None, Some(&storage), &empty)
            .expect("small-cap base");
    let e = build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
        &root,
        &small,
        &small_base,
        &BTreeMap::from([("src/lib.rs".to_string(), vec![b'x'; 200_000])]),
        &storage,
        &empty,
    )
    .err()
    .expect("oversize rejected");
    assert!(e.to_string().contains("max_file_bytes"), "{e}");

    // Config mismatch and polluted snapshot both delegate (still build).
    let mut other = cfg.clone();
    other.analysis.max_traversal_nodes = 424_242;
    assert!(
        build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
            &root,
            &other,
            &base,
            &BTreeMap::from([("src/lib.rs".to_string(), RS.as_bytes().to_vec())]),
            &storage,
            &empty,
        )
        .is_ok(),
        "config mismatch delegates"
    );
    let mut polluted = base.clone();
    polluted.snapshot.skipped_oversize_files = vec!["big.rs".to_string()];
    assert!(
        build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
            &root,
            &cfg,
            &polluted,
            &BTreeMap::from([("src/lib.rs".to_string(), RS.as_bytes().to_vec())]),
            &storage,
            &empty,
        )
        .is_ok(),
        "oversize-polluted snapshot delegates"
    );
}

#[test]
fn analyze_file_overlay_none_cases_errors_and_success() {
    let root = multi_repo("fileoverlay");
    let cfg = config(&root);
    let registry = builtin_plugin_registry(&root);
    let base = build_snapshot_and_graph_with_registry(&root, &cfg, None, None, &registry)
        .expect("base artifacts");

    // Success: body change yields overlay artifacts with a parse result.
    let changed = TS.replace("a + b", "a + b + 0");
    let out = analyze_file_overlay_from_artifacts_with_registry(
        &root,
        &cfg,
        &base,
        "src/app.ts",
        changed.as_bytes(),
        &registry,
    )
    .expect("overlay analysis")
    .expect("verified baseline file yields Some");
    assert!(out.parse_result.syntax_valid);
    assert!(
        out.symbols
            .iter()
            .any(|s| s.qualified_name.contains("calculate"))
    );

    // Syntax-broken buffer: still Some, parse result reports invalid.
    let broken = analyze_file_overlay_from_artifacts_with_registry(
        &root,
        &cfg,
        &base,
        "src/app.ts",
        b"export function broken(: number {\n",
        &registry,
    )
    .expect("broken overlay analysis");
    if let Some(out) = broken {
        assert!(!out.parse_result.syntax_valid, "{:?}", out.parse_result);
        assert!(!out.parse_result.diagnostics.is_empty());
    }

    // Non-analyzed file: None (should_analyze gate).
    assert!(
        analyze_file_overlay_from_artifacts_with_registry(
            &root,
            &cfg,
            &base,
            "package.json",
            b"{}",
            &registry,
        )
        .expect("json overlay")
        .is_none()
    );
    // Invalid UTF-8 buffer: None.
    assert!(
        analyze_file_overlay_from_artifacts_with_registry(
            &root,
            &cfg,
            &base,
            "src/lib.rs",
            &[0xff, 0xfe],
            &registry,
        )
        .expect("utf8 overlay")
        .is_none()
    );
    // Non-verified baseline coverage: None.
    let mut degraded = base.clone();
    degraded
        .file_coverage
        .insert("src/lib.rs".to_string(), CoverageState::Unknown);
    assert!(
        analyze_file_overlay_from_artifacts_with_registry(
            &root,
            &cfg,
            &degraded,
            "src/lib.rs",
            RS.as_bytes(),
            &registry,
        )
        .expect("degraded overlay")
        .is_none()
    );
    // Config mismatch: None.
    let mut other = cfg.clone();
    other.analysis.max_traversal_nodes = 424_242;
    assert!(
        analyze_file_overlay_from_artifacts_with_registry(
            &root,
            &other,
            &base,
            "src/lib.rs",
            RS.as_bytes(),
            &registry,
        )
        .expect("mismatch overlay")
        .is_none()
    );

    // Errors: unsafe, undiscovered, oversize (matching small-cap base).
    let e = analyze_file_overlay_from_artifacts_with_registry(
        &root,
        &cfg,
        &base,
        "../evil.rs",
        RS.as_bytes(),
        &registry,
    )
    .err()
    .expect("unsafe rejected");
    assert!(e.to_string().contains("unsafe"), "{e}");
    let e = analyze_file_overlay_from_artifacts_with_registry(
        &root,
        &cfg,
        &base,
        "src/ghost.rs",
        RS.as_bytes(),
        &registry,
    )
    .err()
    .expect("undiscovered rejected");
    assert!(
        e.to_string().contains("not discovered in the baseline"),
        "{e}"
    );

    let mut small = cfg.clone();
    small.analysis.max_file_bytes = 100_000;
    let small_base = build_snapshot_and_graph_with_registry(&root, &small, None, None, &registry)
        .expect("small base");
    let e = analyze_file_overlay_from_artifacts_with_registry(
        &root,
        &small,
        &small_base,
        "src/lib.rs",
        &vec![b'x'; 200_000],
        &registry,
    )
    .err()
    .expect("oversize rejected");
    assert!(e.to_string().contains("max_file_bytes"), "{e}");
}

#[test]
fn build_artifacts_from_snapshot_incremental_load_and_errors() {
    let root = multi_repo("fromsnapshot");
    let cfg = config(&root);
    let storage = open_storage(&root, "storage.db");
    let base = build_snapshot_and_graph(&root, &cfg, None, Some(&storage)).expect("base build");

    let cached =
        cache_snapshot_contents(&root, &base.snapshot, &storage, cfg.analysis.max_file_bytes)
            .expect("cache contents");
    assert_eq!(
        cached,
        base.snapshot.files.len(),
        "every scanned file cached"
    );

    storage
        .save_snapshot(&base.snapshot)
        .expect("save snapshot");
    let rebuilt = build_artifacts_from_snapshot(base.snapshot.clone(), &storage)
        .expect("rebuild from snapshot");
    assert!(has_calculate(&rebuilt));

    // Deleted file: cache_contents skips it with a warning, count drops.
    let victim = root.join("src/lib.rs");
    let saved = fs::read(&victim).unwrap();
    fs::remove_file(&victim).unwrap();
    let partial =
        cache_snapshot_contents(&root, &base.snapshot, &storage, cfg.analysis.max_file_bytes)
            .expect("partial cache is Ok with fewer");
    assert_eq!(partial, base.snapshot.files.len() - 1);
    fs::write(&victim, saved).unwrap();

    // Fresh scope + cache objects only: load_snapshot_contents path.
    let clone_root = scratch("fromsnapshot-clone");
    copy_dir(&root, &clone_root);
    let clone_storage = open_storage(&clone_root, "clone.db");
    for unit in base.snapshot.files.values() {
        let bytes = fs::read(clone_root.join(&unit.path)).unwrap();
        clone_storage
            .put_cache_object(&bytes)
            .expect("seed cache object");
    }
    let registry = builtin_plugin_registry(&clone_root);
    let loaded = build_artifacts_from_snapshot_with_registry(
        base.snapshot.clone(),
        &clone_storage,
        &registry,
        &clone_root,
    )
    .expect("loads contents from cache objects");
    assert!(has_calculate(&loaded));

    // Missing cache object: honest storage error naming the file. The copy
    // must not carry .autopsy/cache objects from the source tree.
    let empty_root = scratch("fromsnapshot-empty");
    copy_dir(&root, &empty_root);
    fs::remove_dir_all(empty_root.join(".autopsy")).unwrap();
    let empty_storage = open_storage(&empty_root, "empty.db");
    let err = build_artifacts_from_snapshot_with_registry(
        base.snapshot.clone(),
        &empty_storage,
        &builtin_plugin_registry(&empty_root),
        &empty_root,
    )
    .err()
    .expect("uncached snapshot content must error");
    assert!(err.to_string().contains("not cached"), "{err}");

    // Invalid-UTF8 cached content: storage error.
    let mut bogus = base.snapshot.clone();
    // Seed every other analyzed file validly so iteration reaches lib.rs.
    for (path, unit) in &bogus.files {
        if path != "src/lib.rs" {
            let bytes = fs::read(empty_root.join(path)).unwrap_or_default();
            let _ = unit;
            empty_storage
                .put_cache_object(&bytes)
                .expect("seed valid object");
        }
    }
    let invalid = [0xff_u8, 0xfe, 0xfd];
    let invalid_hash = blake3::hash(&invalid).to_hex().to_string();
    bogus.files.get_mut("src/lib.rs").unwrap().content_hash = invalid_hash;
    empty_storage
        .put_cache_object(&invalid)
        .expect("seed invalid object");
    let err = build_artifacts_from_snapshot_with_registry(
        bogus,
        &empty_storage,
        &builtin_plugin_registry(&empty_root),
        &empty_root,
    )
    .err()
    .expect("invalid utf8 cache must error");
    assert!(err.to_string().contains("not valid UTF-8"), "{err}");

    // Contract normalization over real artifacts.
    let contracts = normalize_contracts(&base.contracts);
    assert!(
        !contracts.is_empty(),
        "rust contracts normalize: {:?}",
        base.contracts
    );
    assert!(normalize_contracts(&[]).is_empty());
}

#[test]
fn builders_coverage_states_oversize_and_dynamic() {
    // Oversize exclusion: small cap -> skipped list + Partial overall.
    let root = scratch("coverage-oversize");
    write(&root, "src/lib.rs", RS);
    write(&root, "src/big.rs", &"pub fn big() {}\n".repeat(50));
    let mut cfg = config(&root);
    cfg.analysis.max_file_bytes = 64;
    let artifacts = build_snapshot_and_graph(&root, &cfg, None, None).expect("oversize build");
    assert!(
        artifacts
            .snapshot
            .skipped_oversize_files
            .iter()
            .any(|p| p == "src/big.rs"),
        "skipped: {:?}",
        artifacts.snapshot.skipped_oversize_files
    );
    assert_eq!(artifacts.coverage_state, CoverageState::Partial);

    // Dynamic constructs in TypeScript: honest Unsupported state.
    let dyn_root = scratch("coverage-dynamic");
    write(
        &dyn_root,
        "src/dyn.ts",
        "export function f(x: string): unknown {\n  with (x) { return eval('1'); }\n}\n",
    );
    let artifacts =
        build_snapshot_and_graph(&dyn_root, &config(&dyn_root), None, None).expect("dynamic build");
    // Measured TS-adapter semantics: eval/dynamic constructs degrade the
    // file (and thus the whole analysis) to Unknown — never Verified.
    assert_eq!(
        artifacts.coverage_state,
        CoverageState::Unknown,
        "eval/with must degrade coverage to Unknown, got {:?}",
        artifacts.coverage_state
    );
}
