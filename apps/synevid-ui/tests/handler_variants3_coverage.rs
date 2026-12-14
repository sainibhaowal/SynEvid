//! Round-2 variant arms for `DashboardServer`: oversize-file verify
//! gate, simulate fallback when the registered TS analyzer fails, and
//! OTLP double-ingest idempotence.

use autopsy_adapter_api::{
    AdapterCapabilities, AdapterError, LanguageAdapter, ParseContext, ParsedFile,
};
use autopsy_domain::{CoverageState, FileUnit};
use autopsy_plugin_api::{LanguageAdapterPlugin, PluginDescriptor};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use synevid_ui::server::DashboardServer;

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "synevid-ui-variants3-{}-{id}-{name}",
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

fn git(repo: &Path, args: &[&str]) {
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
}

fn j(s: &str) -> Value {
    serde_json::from_str(s).unwrap_or_else(|e| panic!("handler returned non-JSON ({e}): {s}"))
}

fn canonical(p: &Path) -> String {
    let c = p
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/");
    c.strip_prefix("//?/").unwrap_or(&c).to_string()
}

fn project_repo(name: &str) -> PathBuf {
    let repo = scratch(name);
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.name", "Test User"]);
    git(&repo, &["config", "user.email", "test@test.com"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    write(
        &repo,
        "src/main.ts",
        "import { helper } from './util';\nexport function entryPoint(): number { return helper() + 1; }\n",
    );
    write(
        &repo,
        "src/util.ts",
        "export function helper(): number { return 41; }\n",
    );
    write(
        &repo,
        "package.json",
        "{\"name\":\"demo\",\"version\":\"1.0.0\"}",
    );
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c1"]);
    repo
}

fn fresh_server(name: &str) -> (DashboardServer, PathBuf) {
    let data_root = scratch(name);
    let server =
        DashboardServer::new_managed_runtime(data_root.clone(), "127.0.0.1".to_string(), 0);
    (server, data_root)
}

// NOTE (measured 2026-12-13): overwriting an open WAL-mode SQLite file
// does not surface register/remove/graph errors — the open connection's
// page cache + WAL keep serving writes, so the ERR-STORAGE-102/103 and
// ERR-ANALYTICS-500 arms have no honest black-box trigger and remain
// documented gaps rather than corruption theatre.

#[test]
fn verify_warns_on_oversize_skipped_files() {
    let repo = project_repo("verify-oversize");
    let (server, _data) = fresh_server("verify-oversize-data");
    let connected =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    assert!(connected["repo_id"].is_string(), "{connected}");

    // >10 MiB default per-file bound: traversal must skip it on reindex.
    let big = "// padding comment line\n".repeat(600_000);
    assert!(big.len() > 10_485_760);
    write(&repo, "src/big.ts", &big);

    let verify = j(&server.handle_verify());
    let text = verify.to_string();
    assert!(
        text.contains("scan_completeness"),
        "scan gate present: {:.300}",
        text
    );
    assert!(text.contains("WARN"), "oversize skip warns: {:.300}", text);
    assert!(text.contains("big.ts"), "skipped file named: {:.300}", text);
}

/// TS adapter whose parse always fails (registered over the builtin one).
struct ErrTsAdapter;

impl LanguageAdapter for ErrTsAdapter {
    fn language_id(&self) -> &str {
        "typescript"
    }

    fn version(&self) -> &str {
        "0.0.0"
    }

    fn capabilities(&self) -> &AdapterCapabilities {
        static CAPS: std::sync::OnceLock<AdapterCapabilities> = std::sync::OnceLock::new();
        CAPS.get_or_init(|| AdapterCapabilities {
            language_id: "typescript".to_string(),
            adapter_version: "0.0.0".to_string(),
            supported_extensions: vec![".ts".to_string()],
            supports_ast_parsing: true,
            supports_symbol_extraction: true,
            supports_edge_extraction: true,
            supports_contract_extraction: true,
            supports_type_resolution: false,
            unsupported_constructs: Vec::new(),
        })
    }

    fn discover(&self, path: &Path) -> bool {
        path.extension().is_some_and(|e| e == "ts")
    }

    fn parse(
        &self,
        _context: &ParseContext,
        _file: &FileUnit,
        _content: &str,
    ) -> Result<ParsedFile, AdapterError> {
        Err(AdapterError::ParseFailed(
            "stub TS parser exploded".to_string(),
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
        _index: &std::collections::BTreeMap<String, autopsy_domain::SymbolId>,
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

/// TS adapter that fails its FIRST parse, then delegates to the real
/// TypeScript adapter: drives the simulate overlay fallback with real
/// candidate symbols for the filter arms.
struct FailOnceTsAdapter {
    inner: autopsy_adapter_typescript::TypeScriptAdapter,
    failed: Arc<std::sync::atomic::AtomicBool>,
}

impl LanguageAdapter for FailOnceTsAdapter {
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
        if !self.failed.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return Err(AdapterError::ParseFailed(
                "first parse fails by design".to_string(),
            ));
        }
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
        parsed: &ParsedFile,
        index: &std::collections::BTreeMap<String, autopsy_domain::SymbolId>,
    ) -> Result<Vec<autopsy_domain::Edge>, AdapterError> {
        self.inner.extract_edges(parsed, index)
    }

    fn extract_contracts(
        &self,
        parsed: &ParsedFile,
    ) -> Result<Vec<autopsy_domain::Contract>, AdapterError> {
        self.inner.extract_contracts(parsed)
    }
}

struct FailOnceTsPlugin {
    failed: Arc<std::sync::atomic::AtomicBool>,
}

impl PluginDescriptor for FailOnceTsPlugin {
    fn plugin_id(&self) -> &'static str {
        "lang.stub-ts-failonce"
    }

    fn version(&self) -> &'static str {
        "0.0.0"
    }

    fn display_name(&self) -> &'static str {
        "Stub TS (fail once)"
    }

    fn description(&self) -> &'static str {
        "Test double: first parse fails, then delegates to the real adapter"
    }
}

impl LanguageAdapterPlugin for FailOnceTsPlugin {
    fn file_extensions(&self) -> &'static [&'static str] {
        &[".ts"]
    }

    fn language_name(&self) -> &'static str {
        "TypeScript"
    }

    fn estimate_coverage(&self, _source: &[u8]) -> CoverageState {
        CoverageState::Unknown
    }

    fn analyzer_for_root(&self, root: &Path) -> Option<Arc<dyn LanguageAdapter>> {
        Some(Arc::new(FailOnceTsAdapter {
            inner: autopsy_adapter_typescript::TypeScriptAdapter::with_root_dir(root),
            failed: self.failed.clone(),
        }))
    }
}

struct ErrTsPlugin;

impl PluginDescriptor for ErrTsPlugin {
    fn plugin_id(&self) -> &'static str {
        "lang.stub-ts-err"
    }

    fn version(&self) -> &'static str {
        "0.0.0"
    }

    fn display_name(&self) -> &'static str {
        "Stub TS (failing)"
    }

    fn description(&self) -> &'static str {
        "Test double whose TS parse always fails"
    }
}

impl LanguageAdapterPlugin for ErrTsPlugin {
    fn file_extensions(&self) -> &'static [&'static str] {
        &[".ts"]
    }

    fn language_name(&self) -> &'static str {
        "TypeScript"
    }

    fn estimate_coverage(&self, _source: &[u8]) -> CoverageState {
        CoverageState::Unknown
    }

    fn analyzer(&self) -> Option<Arc<dyn LanguageAdapter>> {
        Some(Arc::new(ErrTsAdapter))
    }
}

#[test]
fn simulate_falls_back_when_registered_ts_adapter_fails() {
    let repo = project_repo("simulate-err-adapter");
    let (server, _data) = fresh_server("simulate-err-data");
    let connected =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    assert!(connected["repo_id"].is_string(), "{connected}");

    // Register the failing TS plugin AFTER connect (baseline is indexed).
    server.registry.register_language(Arc::new(ErrTsPlugin));

    let simulated = j(&server.handle_simulate_edit(&json!({
        "file_path": "src/main.ts",
        "unsaved_buffer": "import { helper } from './util';\nexport function entryPoint(): number { return helper() + 99; }\n"
    }).to_string()));
    assert!(
        simulated.get("verdict").is_some(),
        "fallback overlay build still answers: {simulated}"
    );
}

#[test]
fn otlp_double_ingest_is_idempotent() {
    // SAFETY: only this test in this binary touches SYNEVID_TELEMETRY_SALT.
    let prev = std::env::var("SYNEVID_TELEMETRY_SALT").ok();
    unsafe {
        std::env::set_var("SYNEVID_TELEMETRY_SALT", "cd".repeat(32));
    }

    let repo = project_repo("otlp-double");
    let (server, _data) = fresh_server("otlp-double-data");
    let connected =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    let snapshot_id = {
        let repos = server.connected_repos.lock().unwrap();
        let repo_id = connected["repo_id"].as_str().unwrap();
        repos[repo_id].latest_snap_id.clone().expect("snapshot")
    };
    let body = json!({
        "snapshot_id": snapshot_id,
        "otlp_export": {
            "resourceSpans": [{
                "resource": {},
                "scopeSpans": [{
                    "scope": {},
                    "spans": [{
                        "traceId": "0123456789abcdef0123456789abcdef",
                        "spanId": "0123456789abcdef",
                        "name": "helper",
                        "startTimeUnixNano": "1700000000000000000",
                        "endTimeUnixNano": "1700000001000000000"
                    }]
                }]
            }]
        }
    })
    .to_string();

    let first = j(&server.handle_otlp_ingest(&body));
    assert_eq!(first["status"], "STORED", "{first}");
    // Identical second ingest: deterministic window/ingestion ids make it
    // an idempotent re-store of the same window (measured behaviour), not
    // a duplicate row.
    let second = j(&server.handle_otlp_ingest(&body));
    assert_eq!(second["status"], "STORED", "{second}");
    assert_eq!(
        second["window_id"], first["window_id"],
        "same window id: {second}"
    );
    assert_eq!(
        second["ingestion_id"], first["ingestion_id"],
        "same ingestion id: {second}"
    );

    // Analytics state filter over stored runtime windows executes its
    // runtime-section retain arms without erroring.
    let filtered = j(&server.handle_analytics_report("?state=unknown&severity=high"));
    assert!(
        filtered.get("error_code").is_none(),
        "state filter runs: {filtered}"
    );

    // A genuinely complete observation: three windows, Static dispatch,
    // a declared route + symbols, spans placed on both. entryPoint is
    // never observed, so it becomes a dead-code finding; helper is placed
    // in every window. (Measured: a single OTLP export can never complete
    // observation — windows_observed counts TraceRecords and completeness
    // is a caller assertion — so this goes through the runtime-ingest
    // gate with a real telemetry-engine report.)
    let span_window = |span_id: &str| {
        let export = json!({
            "resourceSpans": [{
                "resource": {},
                "scopeSpans": [{
                    "scope": {},
                    "spans": [{
                        "traceId": "0123456789abcdef0123456789abcdef",
                        "spanId": span_id,
                        "name": "helper",
                        "kind": 1,
                        "startTimeUnixNano": "1700000000000000000",
                        "endTimeUnixNano": "1700000001000000000",
                        "attributes": [
                            {"key":"code.function","value":{"stringValue":"helper"}},
                            {"key":"code.filepath","value":{"stringValue":"src/util.ts"}},
                            {"key":"http.route","value":{"stringValue":"/api/helper"}},
                            {"key":"http.request.method","value":{"stringValue":"GET"}}
                        ]
                    }]
                }]
            }]
        });
        let request = autopsy_telemetry::parse_otlp_traces("<test>", &export.to_string())
            .expect("parse window");
        autopsy_telemetry::sanitize_traces(
            &request,
            &autopsy_telemetry::IngestOptions::with_salt([9u8; 32]),
        )
        .expect("sanitize window")
    };
    let records = vec![
        span_window("0123456789abcde0"),
        span_window("0123456789abcde1"),
        span_window("0123456789abcde2"),
    ];
    let surface = autopsy_telemetry::DeclaredSurface {
        routes: vec![autopsy_telemetry::DeclaredRoute::new(
            Some("GET"),
            "/api/helper",
        )],
        symbols: vec![
            autopsy_telemetry::DeclaredSymbol::new(
                "src/util.ts#fn:helper",
                "src/util.ts",
                "helper",
            ),
            autopsy_telemetry::DeclaredSymbol::new(
                "src/main.ts#fn:entryPoint",
                "src/main.ts",
                "entryPoint",
            ),
        ],
    };
    let report = autopsy_telemetry::correlate_topology(
        &records,
        &surface,
        &autopsy_telemetry::TopologyOptions::new(std::num::NonZeroU32::new(3).unwrap())
            .with_complete_observation(true)
            .with_dispatch_model(autopsy_telemetry::DispatchModel::Static),
    );
    assert!(
        autopsy_telemetry::verify_topology_report_digest(&report),
        "engine digest verifies"
    );
    assert_eq!(
        report.dead_code.len(),
        1,
        "only entryPoint is unobserved: {:?}",
        report.dead_code
    );
    let stored = j(&server.handle_runtime_observation_ingest(
        &json!({
            "snapshot_id": snapshot_id,
            "report": serde_json::to_value(&report).expect("report value")
        })
        .to_string(),
    ));
    assert_eq!(
        stored["status"], "STORED",
        "complete report stored: {stored}"
    );
    assert_eq!(stored["coverage_state"], "verified", "{stored}");

    let unfiltered = j(&server.handle_analytics_report(""));
    let findings = unfiltered["report"]["runtime_unobserved"]["findings"]
        .as_array()
        .expect("runtime findings array");
    assert!(
        !findings.is_empty(),
        "complete window yields findings: {unfiltered}"
    );
    assert_eq!(findings[0]["finding_state"], "candidate", "{findings:?}");
    let retained = j(&server.handle_analytics_report("?state=candidate"));
    let retained_findings = retained["report"]["runtime_unobserved"]["findings"]
        .as_array()
        .expect("retained findings");
    assert!(
        !retained_findings.is_empty(),
        "state filter retains matching findings: {retained}"
    );

    unsafe {
        match &prev {
            Some(v) => std::env::set_var("SYNEVID_TELEMETRY_SALT", v),
            None => std::env::remove_var("SYNEVID_TELEMETRY_SALT"),
        }
    }
}

#[test]
fn simulate_fallback_filters_run_after_first_parse_failure() {
    // Fail-once TS adapter: the overlay analysis gets None, so simulate
    // takes the full-build fallback whose symbol/edge filters (by file
    // path) must run over real candidate artifacts.
    let repo = project_repo("simulate-failonce");
    let (server, _data) = fresh_server("simulate-failonce-data");
    let connected =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    assert!(connected["repo_id"].is_string(), "{connected}");

    server
        .registry
        .register_language(Arc::new(FailOnceTsPlugin {
            failed: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }));

    let simulated = j(&server.handle_simulate_edit(&json!({
        "file_path": "src/main.ts",
        "unsaved_buffer": "import { helper } from './util';\nexport function entryPoint(): number { return helper() + 99; }\n"
    }).to_string()));
    assert!(
        simulated.get("verdict").is_some(),
        "fallback overlay build still answers: {simulated}"
    );
}
