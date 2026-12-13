//! Coverage-gap tests for `autopsy-repo` (llvm-cov all-targets:
//! lib.rs 88.63% before this batch): config validation matrix,
//! invariants validation, language/path helpers, snapshot creators,
//! and scan bounds (traversal limit, missing roots, bad globs).

use autopsy_domain::FileUnit;
use autopsy_repo::{
    AutopsyConfig, InvariantsConfig, classify_language, compute_file_set_digest,
    compute_snapshot_id, create_snapshot, create_snapshot_with_scan_state,
    create_snapshot_with_skipped, is_generated_code, is_safe_relative_path, is_text_language,
    normalize_line_endings, sanitize_relative_path, scan_repository,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-repo-cov-{}-{id}-{name}",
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

const VALID_TOML: &str = r#"
config_version = "0.0.1"

[repository]
roots = ["."]
exclude = ["**/target/**"]

[analysis]
default_profile = "pr"
max_traversal_nodes = 1000
max_file_bytes = 1048576

[cache]
directory = ".autopsy/cache"
"#;

fn load_toml(root: &Path, content: &str) -> Result<AutopsyConfig, autopsy_repo::RepoError> {
    let path = root.join("autopsy.toml");
    fs::write(&path, content).unwrap();
    AutopsyConfig::load_from_file(&path)
}

#[test]
fn config_validation_matrix() {
    let root = scratch("config-valid");

    // Missing file is a typed error, not a panic.
    let missing = root.join("nope.toml");
    let err = AutopsyConfig::load_from_file(&missing).expect_err("missing config");
    assert!(
        matches!(err, autopsy_repo::RepoError::ConfigNotFound(_)),
        "{err}"
    );

    // Malformed TOML is a parse error naming the file.
    let err = load_toml(&root, "this is [not").expect_err("malformed toml");
    assert!(
        matches!(err, autopsy_repo::RepoError::ConfigParseError { .. }),
        "{err}"
    );

    // Valid file loads.
    let ok = load_toml(&root, VALID_TOML).expect("valid config loads");
    assert_eq!(ok.config_version, "0.0.1");
    assert_eq!(ok.content_hash().len(), 64);
    assert_eq!(
        ok.content_hash(),
        ok.content_hash(),
        "hash is deterministic"
    );
    let mut changed = ok.clone();
    changed.cache.directory = "other-cache".to_string();
    assert_ne!(
        changed.content_hash(),
        ok.content_hash(),
        "hash covers cache dir"
    );

    // Each validation guard fires.
    let cases: Vec<(&str, &str)> = vec![
        ("'config_version' cannot be empty", "config_version = \"\""),
        ("'repository.roots' must contain", "roots = []"),
        (
            "'analysis.max_traversal_nodes' must be greater",
            "max_traversal_nodes = 0",
        ),
        (
            "'analysis.max_file_bytes' must be greater",
            "max_file_bytes = 0",
        ),
    ];
    for (needle, broken) in cases {
        let (good_field, bad_value) = broken.split_once('=').unwrap();
        let text = VALID_TOML.replace(
            &format!(
                "{} ={}",
                good_field.trim(),
                if good_field.contains("roots") {
                    " [\".\"]"
                } else if good_field.contains("config_version") {
                    " \"0.0.1\""
                } else if good_field.contains("max_traversal") {
                    " 1000"
                } else {
                    " 1048576"
                }
            ),
            &format!("{} ={}", good_field.trim(), bad_value),
        );
        let err = load_toml(&root, &text).expect_err("validation must fire");
        assert!(
            err.to_string().contains(needle.trim_matches('\'')),
            "{needle}: {err} (toml={text})"
        );
    }

    // Path traversal in roots and cache directory are refused distinctly.
    let text = VALID_TOML.replace("roots = [\".\"]", "roots = [\"../escape\"]");
    let err = load_toml(&root, &text).expect_err("traversal root");
    assert!(
        matches!(err, autopsy_repo::RepoError::PathTraversal { .. }),
        "{err}"
    );
    let text = VALID_TOML.replace(
        "directory = \".autopsy/cache\"",
        "directory = \"../outside\"",
    );
    let err = load_toml(&root, &text).expect_err("traversal cache");
    assert!(
        matches!(err, autopsy_repo::RepoError::PathTraversal { .. }),
        "{err}"
    );

    // Invalid exclude glob pattern refused at load.
    let text = VALID_TOML.replace("\"**/target/**\"", "\"[invalid\"");
    let err = load_toml(&root, &text).expect_err("bad glob");
    assert!(
        matches!(err, autopsy_repo::RepoError::InvalidGlobPattern { .. }),
        "{err}"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn invariants_config_validation() {
    let root = scratch("invariants-valid");
    let path = root.join("invariants.yml");

    let missing =
        InvariantsConfig::load_from_file(root.join("nope.yml")).expect_err("missing invariants");
    assert!(
        matches!(missing, autopsy_repo::RepoError::ConfigNotFound(_)),
        "{missing}"
    );

    fs::write(&path, "invariants: [unclosed\n").unwrap();
    assert!(
        InvariantsConfig::load_from_file(&path).is_err(),
        "malformed YAML refused"
    );

    let load = |body: &str| {
        fs::write(&path, body).unwrap();
        InvariantsConfig::load_from_file(&path)
    };
    let err = load("version: \"0.1\"\ninvariants:\n  - id: \"\"\n    description: x\n    kind: layers\n    severity: error\n")
        .expect_err("empty id");
    assert!(err.to_string().contains("id cannot be empty"), "{err}");
    let err = load("version: \"0.1\"\ninvariants:\n  - id: \"bad id!\"\n    description: x\n    kind: layers\n    severity: error\n")
        .expect_err("invalid id chars");
    assert!(err.to_string().contains("invalid characters"), "{err}");
    let err = load("version: \"0.1\"\ninvariants:\n  - id: \"ok-id\"\n    description: x\n    kind: layers\n    severity: critical\n")
        .expect_err("unknown severity");
    assert!(err.to_string().contains("unknown severity"), "{err}");

    let ok = load("version: \"0.1\"\ninvariants:\n  - id: \"ok-id_1\"\n    description: x\n    kind: layers\n    severity: warning\n")
        .expect("valid invariants load");
    assert_eq!(ok.invariants.len(), 1);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn language_and_path_helpers() {
    for (path, expected) in [
        ("a.ts", "typescript"),
        ("a.tsx", "typescript"),
        ("a.mts", "typescript"),
        ("a.cts", "typescript"),
        ("a.js", "javascript"),
        ("a.jsx", "javascript"),
        ("a.mjs", "javascript"),
        ("a.cjs", "javascript"),
        ("a.rs", "rust"),
        ("a.py", "python"),
        ("a.go", "go"),
        ("a.java", "java"),
        ("a.kt", "kotlin"),
        ("a.kts", "kotlin"),
        ("a.cs", "csharp"),
        ("a.json", "json"),
        ("a.toml", "toml"),
        ("a.yaml", "yaml"),
        ("a.yml", "yaml"),
        ("a.md", "markdown"),
        ("a.html", "html"),
        ("a.css", "css"),
        ("a.RS", "rs"),
        ("a.weirdext", "weirdext"),
        ("noext", "unknown"),
    ] {
        assert_eq!(classify_language(Path::new(path)), expected, "{path}");
    }
    for lang in [
        "typescript",
        "javascript",
        "rust",
        "go",
        "python",
        "java",
        "kotlin",
        "csharp",
        "json",
        "toml",
        "yaml",
        "markdown",
        "html",
        "css",
    ] {
        assert!(is_text_language(lang), "{lang} is text");
    }
    for lang in ["binary", "unknown", ""] {
        assert!(!is_text_language(lang), "{lang} is not text");
    }

    assert_eq!(normalize_line_endings(b"a\r\nb\r\nc\n"), b"a\nb\nc\n");
    assert_eq!(normalize_line_endings(b"a\nb\n"), b"a\nb\n", "LF untouched");
    assert_eq!(
        normalize_line_endings(b"a\rb"),
        b"a\rb",
        "lone CR preserved"
    );
    assert_eq!(normalize_line_endings(b""), b"");

    for unsafe_path in [
        "",
        "  ",
        "/abs/path",
        "\\win\\abs",
        "C:\\abs",
        "C:rel",
        "../escape",
        "a/../b",
        "a\\..\\b",
    ] {
        assert!(
            !is_safe_relative_path(unsafe_path),
            "{unsafe_path:?} unsafe"
        );
    }
    for safe in ["src/a.rs", "./a.rs", "a/b/c.ts", "file-name_1.txt"] {
        assert!(is_safe_relative_path(safe), "{safe:?} safe");
    }
    assert_eq!(
        sanitize_relative_path(Path::new("src\\a.rs")).unwrap(),
        "src/a.rs"
    );
    assert!(sanitize_relative_path(Path::new("/abs")).is_err());
    assert!(sanitize_relative_path(Path::new("../up")).is_err());
    assert!(sanitize_relative_path(Path::new("a/../b")).is_err());

    assert!(is_generated_code(b"// @generated by tool\ncode"));
    assert!(is_generated_code(b"/* @auto-generated */"));
    assert!(is_generated_code(b"// DO NOT EDIT"));
    assert!(is_generated_code(b"<auto-generated>"));
    assert!(!is_generated_code(b"normal source"));
    assert!(
        !is_generated_code(&[0xff_u8, 0xfe, 0xfd]),
        "invalid utf8 is not generated-flagged"
    );
}

#[test]
fn snapshot_creators_determinism() {
    let files: BTreeMap<String, FileUnit> =
        [("b.rs", "hb", "rust", false), ("a.rs", "ha", "rust", true)]
            .into_iter()
            .map(|(p, h, l, g)| {
                (
                    p.to_string(),
                    FileUnit {
                        path: p.to_string(),
                        language: l.to_string(),
                        content_hash: h.to_string(),
                        is_generated: g,
                    },
                )
            })
            .collect();

    let digest = compute_file_set_digest(&files);
    assert_eq!(digest.len(), 64);
    assert_eq!(digest, compute_file_set_digest(&files));
    assert_eq!(
        compute_snapshot_id(&digest, "cfg", "1.0"),
        compute_snapshot_id(&digest, "cfg", "1.0")
    );
    assert_ne!(
        compute_snapshot_id(&digest, "cfg", "1.0"),
        compute_snapshot_id(&digest, "cfg", "2.0")
    );

    let snap = create_snapshot(files.clone(), "HEAD", "cfg", "1.0");
    assert_eq!(snap.revision, "HEAD");
    assert!(snap.skipped_oversize_files.is_empty());
    assert!(!snap.traversal_limit_reached);

    let skipped = create_snapshot_with_skipped(
        files.clone(),
        vec!["z.rs".to_string(), "a-big.rs".to_string()],
        "HEAD",
        "cfg",
        "1.0",
    );
    assert_eq!(
        skipped.skipped_oversize_files,
        ["a-big.rs", "z.rs"],
        "skipped list sorted"
    );
    assert_eq!(
        skipped.snapshot_id, snap.snapshot_id,
        "skipped list does not affect identity"
    );

    let bounded = create_snapshot_with_scan_state(files, vec![], true, "rev", "cfg", "1.0");
    assert!(bounded.traversal_limit_reached);
    assert_eq!(bounded.revision, "rev");
}

fn config_with(root: &Path, mutate: impl Fn(&mut AutopsyConfig)) -> AutopsyConfig {
    let path = root.join("autopsy.toml");
    let _ = path;
    let mut cfg = load_toml(root, VALID_TOML).expect("valid config");
    mutate(&mut cfg);
    cfg
}

#[test]
fn scan_repository_bounds_and_bad_inputs() {
    let root = scratch("scan-bounds");
    write(&root, "src/a.rs", "pub fn a() {}\n");
    write(&root, "src/b.rs", "pub fn b() {}\n");
    write(&root, "src/c.rs", "pub fn c() {}\n");
    write(&root, "notes.md", "# hi\n");

    // Traversal node bound: tiny budget truncates honestly.
    let cfg = config_with(&root, |c| c.analysis.max_traversal_nodes = 2);
    let snap = scan_repository(&root, &cfg, "0.1.0", None).expect("bounded scan completes");
    assert!(snap.traversal_limit_reached, "bound flag set");
    assert!(
        snap.files.len() < 4,
        "walk stopped early: {}",
        snap.files.len()
    );

    // Full scan sees everything (minus excluded patterns).
    let cfg = config_with(&root, |_c| {});
    let snap = scan_repository(&root, &cfg, "0.1.0", None).expect("full scan");
    // 4 fixtures + the autopsy.toml written by config_with.
    assert_eq!(
        snap.files.len(),
        5,
        "all fixture files scanned: {:?}",
        snap.files.keys().collect::<Vec<_>>()
    );
    assert!(!snap.traversal_limit_reached);

    // Missing scan root entries are skipped, not fatal.
    let cfg = config_with(&root, |c| {
        c.repository.roots = vec!["missing-dir".to_string(), ".".to_string()]
    });
    let snap = scan_repository(&root, &cfg, "0.1.0", None).expect("missing root skipped");
    assert_eq!(snap.files.len(), 5);

    // A root path that is a file: walker yields just it.
    let cfg = config_with(&root, |c| c.repository.roots = vec!["notes.md".to_string()]);
    let snap = scan_repository(&root, &cfg, "0.1.0", None).expect("file root scan");
    assert!(
        snap.files.contains_key("notes.md"),
        "{:?}",
        snap.files.keys().collect::<Vec<_>>()
    );

    // Invalid exclude glob reaches scan as a typed error (bypassing validate).
    let cfg = config_with(&root, |c| {
        c.repository.exclude = vec!["[invalid".to_string()]
    });
    let err = scan_repository(&root, &cfg, "0.1.0", None).expect_err("bad glob in scan");
    assert!(
        matches!(err, autopsy_repo::RepoError::InvalidGlobPattern { .. }),
        "{err}"
    );

    // Revision label is carried through.
    let cfg = config_with(&root, |_| {});
    let snap = scan_repository(&root, &cfg, "0.1.0", Some("deadbeef")).expect("revision scan");
    assert_eq!(snap.revision, "deadbeef");

    let _ = fs::remove_dir_all(&root);
}
