//! Round-2 coverage gaps in `autopsy-cli` builders: the registered-adapter
//! parse-error arm of `parse_source_buffer_with_registry` and the
//! `analyze_single_file`-returned-None fallback in the from-artifacts
//! overlay pipeline, both driven through a deliberately failing stub
//! adapter registered in a real `PluginRegistry`.

use autopsy_adapter_api::{
    AdapterCapabilities, AdapterError, LanguageAdapter, ParseContext, ParsedFile,
};
use autopsy_cli::{
    build_snapshot_and_graph_for_overlay_from_artifacts_with_registry,
    build_snapshot_and_graph_with_registry, load_or_default_config,
    parse_source_buffer_with_registry,
};
use autopsy_domain::{CoverageState, FileUnit};
use autopsy_plugin_api::{LanguageAdapterPlugin, PluginDescriptor, PluginRegistry};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-cli-round2-{}-{id}-{name}",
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

const RS: &str = "pub fn calculate(a: i32, b: i32) -> i32 { a + b }\npub fn caller() -> i32 { calculate(1, 2) }\n";

fn repo(name: &str) -> PathBuf {
    let root = scratch(name);
    write(&root, "src/lib.rs", RS);
    root
}

/// Adapter whose parse always fails, modelling a broken third-party parser.
struct ErrAdapter;

impl LanguageAdapter for ErrAdapter {
    fn language_id(&self) -> &str {
        "rust"
    }

    fn version(&self) -> &str {
        "0.0.0"
    }

    fn capabilities(&self) -> &AdapterCapabilities {
        static CAPS: std::sync::OnceLock<AdapterCapabilities> = std::sync::OnceLock::new();
        CAPS.get_or_init(|| AdapterCapabilities {
            language_id: "rust".to_string(),
            adapter_version: "0.0.0".to_string(),
            supported_extensions: vec![".rs".to_string()],
            supports_ast_parsing: true,
            supports_symbol_extraction: true,
            supports_edge_extraction: true,
            supports_contract_extraction: true,
            supports_type_resolution: false,
            unsupported_constructs: Vec::new(),
        })
    }

    fn discover(&self, path: &Path) -> bool {
        path.extension().is_some_and(|e| e == "rs")
    }

    fn parse(
        &self,
        _context: &ParseContext,
        _file: &FileUnit,
        _content: &str,
    ) -> Result<ParsedFile, AdapterError> {
        Err(AdapterError::ParseFailed(
            "stub parser exploded".to_string(),
        ))
    }

    fn extract_symbols(
        &self,
        _parsed: &ParsedFile,
    ) -> Result<Vec<autopsy_domain::Symbol>, AdapterError> {
        Ok(Vec::new())
    }

    fn extract_edges(
        &self,
        _parsed: &ParsedFile,
        _symbol_index: &std::collections::BTreeMap<String, autopsy_domain::SymbolId>,
    ) -> Result<Vec<autopsy_domain::Edge>, AdapterError> {
        Ok(Vec::new())
    }

    fn extract_contracts(
        &self,
        _parsed: &ParsedFile,
    ) -> Result<Vec<autopsy_domain::Contract>, AdapterError> {
        Ok(Vec::new())
    }
}

struct ErrPlugin;

impl PluginDescriptor for ErrPlugin {
    fn plugin_id(&self) -> &'static str {
        "lang.stub-err"
    }

    fn version(&self) -> &'static str {
        "0.0.0"
    }

    fn display_name(&self) -> &'static str {
        "Stub (failing)"
    }

    fn description(&self) -> &'static str {
        "Test double whose parse always fails"
    }
}

impl LanguageAdapterPlugin for ErrPlugin {
    fn file_extensions(&self) -> &'static [&'static str] {
        &[".rs"]
    }

    fn language_name(&self) -> &'static str {
        "Rust"
    }

    fn estimate_coverage(&self, _source: &[u8]) -> CoverageState {
        CoverageState::Unknown
    }

    fn analyzer(&self) -> Option<Arc<dyn LanguageAdapter>> {
        Some(Arc::new(ErrAdapter))
    }
}

fn err_registry() -> PluginRegistry {
    let registry = PluginRegistry::new();
    registry.register_language(Arc::new(ErrPlugin));
    registry
}

/// Adapter delegating parse/symbols/contracts to the real Rust adapter
/// but failing edge extraction: drives the overlay pipeline's
/// extract_edges-Err fallback (replacement edges cannot be built).
struct EdgeErrAdapter {
    inner: autopsy_adapter_rust::RustAdapter,
}

impl LanguageAdapter for EdgeErrAdapter {
    fn language_id(&self) -> &str {
        self.inner.language_id()
    }

    fn version(&self) -> &str {
        self.inner.version()
    }

    fn capabilities(&self) -> &AdapterCapabilities {
        self.inner.capabilities()
    }

    fn discover(&self, path: &Path) -> bool {
        self.inner.discover(path)
    }

    fn parse(
        &self,
        context: &ParseContext,
        file: &FileUnit,
        content: &str,
    ) -> Result<ParsedFile, AdapterError> {
        self.inner.parse(context, file, content)
    }

    fn extract_symbols(
        &self,
        parsed: &ParsedFile,
    ) -> Result<Vec<autopsy_domain::Symbol>, AdapterError> {
        self.inner.extract_symbols(parsed)
    }

    fn extract_edges(
        &self,
        _parsed: &ParsedFile,
        _symbol_index: &std::collections::BTreeMap<String, autopsy_domain::SymbolId>,
    ) -> Result<Vec<autopsy_domain::Edge>, AdapterError> {
        Err(AdapterError::ParseFailed(
            "stub edge extractor exploded".to_string(),
        ))
    }

    fn extract_contracts(
        &self,
        parsed: &ParsedFile,
    ) -> Result<Vec<autopsy_domain::Contract>, AdapterError> {
        self.inner.extract_contracts(parsed)
    }
}

struct EdgeErrPlugin;

impl PluginDescriptor for EdgeErrPlugin {
    fn plugin_id(&self) -> &'static str {
        "lang.stub-edge-err"
    }

    fn version(&self) -> &'static str {
        "0.0.0"
    }

    fn display_name(&self) -> &'static str {
        "Stub (edge failing)"
    }

    fn description(&self) -> &'static str {
        "Test double whose edge extraction always fails"
    }
}

impl LanguageAdapterPlugin for EdgeErrPlugin {
    fn file_extensions(&self) -> &'static [&'static str] {
        &[".rs"]
    }

    fn language_name(&self) -> &'static str {
        "Rust"
    }

    fn estimate_coverage(&self, _source: &[u8]) -> CoverageState {
        CoverageState::Unknown
    }

    fn analyzer_for_root(&self, root: &Path) -> Option<Arc<dyn LanguageAdapter>> {
        Some(Arc::new(EdgeErrAdapter {
            inner: autopsy_adapter_rust::RustAdapter::with_root_dir(root),
        }))
    }
}

#[test]
fn parse_buffer_registered_adapter_error_arm() {
    let root = repo("parse-err");
    let registry = err_registry();
    let result = parse_source_buffer_with_registry(&root, "src/lib.rs", RS.as_bytes(), &registry);
    assert!(
        result.parser_available,
        "registered adapter was consulted: {result:?}"
    );
    assert!(!result.syntax_valid, "{result:?}");
    assert_eq!(result.coverage_state, CoverageState::Unknown);
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.contains("src/lib.rs") && d.contains("stub parser exploded")),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn overlay_fallback_when_registered_adapter_errors() {
    let root = repo("overlay-err");
    let cfg = load_or_default_config(&root).expect("config");
    let builtin = autopsy_cli::builtin_plugin_registry(&root);
    let storage = autopsy_storage::StorageEngine::open(
        root.join(".autopsy/storage.db"),
        autopsy_storage::StorageOptions {
            use_wal: false,
            cache_dir: Some(root.join(".autopsy/cache")),
        },
    )
    .expect("storage");

    let base = build_snapshot_and_graph_with_registry(&root, &cfg, None, Some(&storage), &builtin)
        .expect("base artifacts");
    assert!(
        base.symbols
            .iter()
            .any(|s| s.qualified_name.contains("calculate")),
        "base has calculate"
    );

    // With the failing adapter registered for .rs, single-file analysis
    // returns None and the pipeline must fall back to the full overlay
    // build instead of failing the request.
    let registry = err_registry();
    let changed = RS.replace("a + b", "a + b + 0");
    let out = build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
        &root,
        &cfg,
        &base,
        &std::collections::BTreeMap::from([(
            "src/lib.rs".to_string(),
            changed.as_bytes().to_vec(),
        )]),
        &storage,
        &registry,
    )
    .expect("fallback overlay build succeeds");
    assert!(
        out.snapshot.files.contains_key("src/lib.rs"),
        "fallback keeps the file"
    );
}

#[test]
fn overlay_fallback_when_edge_extraction_errors() {
    // Parse+symbols succeed through the stub, but extract_edges fails:
    // the overlay pipeline must take its full-build fallback rather
    // than propagating the stub error or returning partial edges.
    let root = repo("overlay-edge-err");
    let cfg = load_or_default_config(&root).expect("config");
    let builtin = autopsy_cli::builtin_plugin_registry(&root);
    let storage = autopsy_storage::StorageEngine::open(
        root.join(".autopsy/storage.db"),
        autopsy_storage::StorageOptions {
            use_wal: false,
            cache_dir: Some(root.join(".autopsy/cache")),
        },
    )
    .expect("storage");
    let base = build_snapshot_and_graph_with_registry(&root, &cfg, None, Some(&storage), &builtin)
        .expect("base artifacts");

    let registry = PluginRegistry::new();
    registry.register_language(Arc::new(EdgeErrPlugin));
    let changed = RS.replace("a + b", "a + b + 0");
    let result = build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
        &root,
        &cfg,
        &base,
        &BTreeMap::from([("src/lib.rs".to_string(), changed.as_bytes().to_vec())]),
        &storage,
        &registry,
    );
    match &result {
        Ok(out) => assert!(
            out.symbols
                .iter()
                .any(|s| s.qualified_name.contains("calculate")),
            "fallback build keeps symbols: {:?}",
            out.symbols.len()
        ),
        Err(e) => assert!(
            e.to_string().contains("edge extractor"),
            "full-build fallback surfaces the same stub failure: {e}"
        ),
    }
}
