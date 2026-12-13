//! Coverage-gap tests for `autopsy-cli` lib.rs pure surfaces
//! (llvm-cov all-targets zero lines, 2026-12-13): `CliError::repair`
//! every arm (lib.rs 322–434) and the builtin plugin registry
//! registration/descriptor/analyzer wiring (lib.rs 86–245).

use autopsy_cli::{CliError, builtin_plugin_registry, open_storage_engine_with_registry};
use autopsy_domain::CoverageState;
use autopsy_plugin_api::StorageEngineConfig;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_SCRATCH: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT_SCRATCH.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-cli-lib-gaps-{}-{id}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch directory");
    dir
}

#[test]
fn cli_error_repair_covers_every_arm() {
    let cases: Vec<(CliError, &str)> = vec![
        (
            CliError::Config("open failed: No such file or directory (os error 2)".to_string()),
            "config_repo_root_missing",
        ),
        (
            CliError::Config("missing field `version` in autopsy.toml".to_string()),
            "config_field_missing",
        ),
        (
            CliError::Config("unknown field `bogus`".to_string()),
            "config_field_unknown",
        ),
        (
            CliError::Config("failed to parse autopsy.toml at line 3".to_string()),
            "config_parse",
        ),
        (
            CliError::Config("invalid SYNEVID_DAEMON_PORT: not-a-port".to_string()),
            "config_invalid",
        ),
        (
            CliError::Analysis("snapshot abc123 not found in storage".to_string()),
            "analysis_snapshot_missing",
        ),
        (
            CliError::Analysis("symbol nosuch::fn was not found".to_string()),
            "analysis_symbol_missing",
        ),
        (
            CliError::Analysis("input is empty".to_string()),
            "analysis_empty_input",
        ),
        (
            CliError::Analysis("invalid revision HEAD~99".to_string()),
            "analysis_revision_invalid",
        ),
        (CliError::Analysis("boom".to_string()), "analysis_failed"),
        (
            CliError::Storage("database is locked".to_string()),
            "storage_busy",
        ),
        (
            CliError::Storage("database file is busy".to_string()),
            "storage_busy",
        ),
        (
            CliError::Storage("disk full".to_string()),
            "storage_unavailable",
        ),
        (
            CliError::Io(std::io::Error::new(std::io::ErrorKind::NotFound, "gone")),
            "io_failure",
        ),
        (
            CliError::Invariant("coverage is Partial, cannot pass".to_string()),
            "invariant_coverage_gated",
        ),
        (
            CliError::Invariant("layering violated".to_string()),
            "invariant_violated",
        ),
    ];
    for (err, expected_tag) in cases {
        let repair = err.repair();
        assert_eq!(repair.what_failed, expected_tag, "error: {err}");
        assert!(
            !repair.why.is_empty() && !repair.next_action.is_empty(),
            "{repair:?}"
        );
    }

    let ser_err = serde_json::from_str::<serde_json::Value>("{").unwrap_err();
    let repair = CliError::Serialization(ser_err).repair();
    assert_eq!(repair.what_failed, "serialization_failed");

    let repair =
        CliError::Report(autopsy_report::ReportError::Validation("bad shape".into())).repair();
    assert_eq!(repair.what_failed, "report_render_failed");

    // Case-insensitivity: upper-case triggers must still match (lowercased).
    let repair = CliError::Analysis("SNAPSHOT missing".to_string()).repair();
    assert_eq!(repair.what_failed, "analysis_snapshot_missing");
    let repair = CliError::Storage("LOCKED".to_string()).repair();
    assert_eq!(repair.what_failed, "storage_busy");
}

#[test]
fn builtin_registry_exposes_languages_storage_and_analyzers() {
    let root = scratch("registry");
    let registry = builtin_plugin_registry(&root);

    for (ext, plugin_id, language) in [
        (".ts", "lang.typescript", "TypeScript"),
        (".py", "lang.python", "Python"),
        (".go", "lang.go", "Go"),
        (".rs", "lang.rust", "Rust"),
        (".java", "lang.java", "Java / Kotlin"),
        (".kt", "lang.java", "Java / Kotlin"),
        (".cs", "lang.csharp", "C#"),
    ] {
        let plugin = registry
            .find_language_for_extension(ext)
            .unwrap_or_else(|| panic!("no plugin for extension {ext}"));
        assert_eq!(plugin.plugin_id(), plugin_id, "extension {ext}");
        assert_eq!(plugin.language_name(), language, "extension {ext}");
        assert_eq!(plugin.version(), "0.1.0");
        assert!(!plugin.display_name().is_empty());
        assert!(!plugin.description().is_empty());
        assert!(plugin.file_extensions().contains(&ext));
        assert!(plugin.analyzer_available());
        assert_eq!(plugin.estimate_coverage(&[]), CoverageState::Unknown);
        assert!(
            plugin.analyzer().is_some(),
            "default-root analyzer for {ext}"
        );
        assert!(
            plugin.analyzer_for_root(&root).is_some(),
            "rooted analyzer for {ext}"
        );
    }
    assert!(
        registry
            .find_language_for_extension(".unknown-ext")
            .is_none()
    );

    // Path-based analyzer resolution (extension extracted by the registry).
    assert!(
        registry
            .find_language_analyzer_for_path(std::path::Path::new("src/main.rs"), &root)
            .is_some()
    );
    assert!(
        registry
            .find_language_analyzer_for_path(std::path::Path::new("notes.txt"), &root)
            .is_none()
    );

    // Capabilities list the storage engine and the languages.
    let caps = registry.list_capabilities();
    let ids: Vec<&str> = caps.iter().map(|c| c.plugin_id.as_str()).collect();
    for expected in [
        "storage.sqlite",
        "lang.rust",
        "lang.typescript",
        "lang.python",
    ] {
        assert!(
            ids.contains(&expected),
            "capabilities missing {expected}: {ids:?}"
        );
    }

    // Storage: open via the CLI helper, both plain and corruption-recovery modes.
    let db = root.join("storage.db");
    let engine = open_storage_engine_with_registry(
        &registry,
        &StorageEngineConfig {
            database_path: db.clone(),
            cache_dir: Some(root.clone()),
            use_wal: false,
            recover_corruption: false,
        },
    )
    .expect("sqlite storage opens");
    drop(engine);

    let engine = open_storage_engine_with_registry(
        &registry,
        &StorageEngineConfig {
            database_path: db,
            cache_dir: None,
            use_wal: true,
            recover_corruption: true,
        },
    )
    .expect("sqlite storage reopens with recovery + WAL");
    drop(engine);

    let _ = std::fs::remove_dir_all(&root);
}
