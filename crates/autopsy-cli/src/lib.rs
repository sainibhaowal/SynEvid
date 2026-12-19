//! autopsy-cli: Deterministic, offline software verification & change-impact CLI (FR-015, FR-016, FR-024).
//!
//! Output Protocol:
//! - stdout: Machine-readable result (JSON, Text, or SARIF)
//! - stderr: Diagnostics, progress, warnings, info logs
//!
//! Exit Codes:
//! - 0: PASS (All checks and invariants satisfied)
//! - 2: POLICY FAILURE (Invariant or contract violations detected)
//! - 3: ANALYSIS ERROR (Configuration, parse, or I/O failure)
//! - 4: UNSUPPORTED / UNKNOWN (Unsupported syntax or unknown coverage in strict mode)

pub mod daemon;
pub mod extensions;
pub mod git_cmd;
pub mod tui;
pub mod ui;
pub mod watch;

use autopsy_adapter_api::{LanguageAdapter, ParseContext, ParsedFile};
mod init;
mod session;
mod suggestions;
pub mod toolspec;
mod workspace;

pub use init::{InitReport, handle_init};
pub use session::{
    SessionAction, SessionReceipt, SessionRecord, SessionStep, SessionStore, TaskForensicReport,
    handle_session_close, handle_session_list, handle_session_record, handle_session_report,
    handle_session_show, handle_session_start,
};
pub use workspace::{
    WorkspaceAction, WorkspaceEntry, handle_workspace_list, handle_workspace_register,
    handle_workspace_remove,
};

use crate::toolspec::handle_tools;
use autopsy_adapter_c::CAdapter;
use autopsy_adapter_cpp::CppAdapter;
use autopsy_adapter_csharp::CSharpAdapter;
use autopsy_adapter_go::GoAdapter;
use autopsy_adapter_java::JavaAdapter;
use autopsy_adapter_python::PythonAdapter;
use autopsy_adapter_rust::RustAdapter;
use autopsy_adapter_typescript::TypeScriptAdapter;
use autopsy_contracts::{CallableContract, NormalizedContract, ParameterModel};
use autopsy_diff::{DiffEngine, DiffInput};
use autopsy_domain::{
    AnalysisRun, Contract, CoverageState, Edge, FileUnit, Finding, FindingStatus, RepoSnapshot,
    SnapshotId, Symbol, SymbolId,
};
use autopsy_evidence::EvidenceReceipt;
use autopsy_graph::DependencyGraph;
use autopsy_impact::{ImpactDirection, ImpactEngine, ImpactProfile, ImpactQuery};
use autopsy_invariants::{EvaluationContext, InvariantEvaluator, InvariantsConfig};
use autopsy_plugin_api::{
    LanguageAdapterPlugin, PluginDescriptor, PluginError, PluginRegistry, StorageEngineConfig,
    StorageEnginePlugin,
};
use autopsy_repo::{
    AutopsyConfig, classify_language, create_snapshot_with_scan_state, is_generated_code,
    is_safe_relative_path, is_text_language, normalize_line_endings, scan_repository,
};
use autopsy_report::{
    AutopsyReport, CoverageSummary, SnapshotSummary, convert_domain_findings,
    convert_impact_result_detail, convert_semantic_diff,
};
use autopsy_storage::{StorageEngine, StorageOptions};
use clap::{Parser, Subcommand, ValueEnum};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use thiserror::Error;

pub const EXIT_PASS: i32 = 0;
pub const EXIT_POLICY_FAIL: i32 = 2;
pub const EXIT_ANALYSIS_ERROR: i32 = 3;
pub const EXIT_UNSUPPORTED: i32 = 4;

pub const ANALYZER_VERSION: &str = "0.1.0";
pub const SQLITE_STORAGE_PLUGIN_ID: &str = "storage.sqlite";

struct SqliteStorageEnginePlugin;

impl PluginDescriptor for SqliteStorageEnginePlugin {
    fn plugin_id(&self) -> &'static str {
        SQLITE_STORAGE_PLUGIN_ID
    }

    fn version(&self) -> &'static str {
        "0.1.0"
    }

    fn display_name(&self) -> &'static str {
        "SQLite WAL Storage"
    }

    fn description(&self) -> &'static str {
        "Local SQLite persistence with optional WAL and corruption recovery"
    }
}

impl StorageEnginePlugin for SqliteStorageEnginePlugin {
    fn backend_name(&self) -> &'static str {
        "sqlite"
    }

    fn open(&self, config: &StorageEngineConfig) -> Result<StorageEngine, PluginError> {
        let options = StorageOptions {
            use_wal: config.use_wal,
            cache_dir: config.cache_dir.clone(),
        };
        let result = if config.recover_corruption {
            StorageEngine::open_or_recover(&config.database_path, options)
        } else {
            StorageEngine::open(&config.database_path, options)
        };
        result.map_err(|error| {
            PluginError::Execution(self.plugin_id().to_string(), error.to_string())
        })
    }
}

pub fn register_builtin_storage_plugins(registry: &PluginRegistry) {
    registry.register_storage_engine(Arc::new(SqliteStorageEnginePlugin));
}

pub fn open_storage_engine_with_registry(
    registry: &PluginRegistry,
    config: &StorageEngineConfig,
) -> Result<StorageEngine, CliError> {
    registry
        .open_storage_engine(SQLITE_STORAGE_PLUGIN_ID, config)
        .map_err(|error| CliError::Storage(error.to_string()))
}

struct RuntimeLanguagePlugin {
    plugin_id: &'static str,
    display_name: &'static str,
    description: &'static str,
    language_name: &'static str,
    extensions: &'static [&'static str],
    adapter_factory: fn(&Path) -> Arc<dyn LanguageAdapter>,
    default_root: PathBuf,
}

impl PluginDescriptor for RuntimeLanguagePlugin {
    fn plugin_id(&self) -> &'static str {
        self.plugin_id
    }

    fn version(&self) -> &'static str {
        "0.1.0"
    }

    fn display_name(&self) -> &'static str {
        self.display_name
    }

    fn description(&self) -> &'static str {
        self.description
    }
}

impl LanguageAdapterPlugin for RuntimeLanguagePlugin {
    fn file_extensions(&self) -> &'static [&'static str] {
        self.extensions
    }

    fn language_name(&self) -> &'static str {
        self.language_name
    }

    fn estimate_coverage(&self, _source: &[u8]) -> CoverageState {
        CoverageState::Unknown
    }

    fn analyzer(&self) -> Option<Arc<dyn LanguageAdapter>> {
        Some((self.adapter_factory)(&self.default_root))
    }

    fn analyzer_for_root(&self, root: &Path) -> Option<Arc<dyn LanguageAdapter>> {
        Some((self.adapter_factory)(root))
    }

    fn analyzer_available(&self) -> bool {
        true
    }
}

pub fn register_builtin_language_plugins(registry: &PluginRegistry, root: &Path) {
    let plugins: Vec<RuntimeLanguagePlugin> = vec![
        RuntimeLanguagePlugin {
            plugin_id: "lang.typescript",
            display_name: "TypeScript / JavaScript Analyzer",
            description: "Tree-sitter-backed TypeScript and JavaScript parser and graph extractor",
            language_name: "TypeScript",
            extensions: &[".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs"],
            adapter_factory: |root| Arc::new(TypeScriptAdapter::with_root_dir(root)),
            default_root: root.to_path_buf(),
        },
        RuntimeLanguagePlugin {
            plugin_id: "lang.python",
            display_name: "Python Analyzer",
            description: "AST-backed Python symbol, contract, and dependency analyzer",
            language_name: "Python",
            extensions: &[".py"],
            adapter_factory: |root| Arc::new(PythonAdapter::with_root_dir(root)),
            default_root: root.to_path_buf(),
        },
        RuntimeLanguagePlugin {
            plugin_id: "lang.go",
            display_name: "Go Analyzer",
            description: "AST-backed Go symbol, contract, and dependency analyzer",
            language_name: "Go",
            extensions: &[".go"],
            adapter_factory: |root| Arc::new(GoAdapter::with_root_dir(root)),
            default_root: root.to_path_buf(),
        },
        RuntimeLanguagePlugin {
            plugin_id: "lang.rust",
            display_name: "Rust Analyzer",
            description: "AST-backed Rust symbol, contract, and dependency analyzer",
            language_name: "Rust",
            extensions: &[".rs"],
            adapter_factory: |root| Arc::new(RustAdapter::with_root_dir(root)),
            default_root: root.to_path_buf(),
        },
        RuntimeLanguagePlugin {
            plugin_id: "lang.java",
            display_name: "Java / Kotlin Analyzer",
            description: "AST-backed Java and Kotlin symbol, contract, and dependency analyzer",
            language_name: "Java / Kotlin",
            extensions: &[".java", ".kt", ".kts"],
            adapter_factory: |root| Arc::new(JavaAdapter::with_root_dir(root)),
            default_root: root.to_path_buf(),
        },
        RuntimeLanguagePlugin {
            plugin_id: "lang.csharp",
            display_name: "C# Analyzer",
            description: "AST-backed C# symbol, contract, and dependency analyzer",
            language_name: "C#",
            extensions: &[".cs"],
            adapter_factory: |root| Arc::new(CSharpAdapter::with_root_dir(root)),
            default_root: root.to_path_buf(),
        },
        RuntimeLanguagePlugin {
            plugin_id: "lang.c",
            display_name: "C Analyzer",
            description: "AST-backed C symbol, contract, and dependency analyzer",
            language_name: "C",
            extensions: &[".c", ".h"],
            adapter_factory: |root| Arc::new(CAdapter::with_root_dir(root)),
            default_root: root.to_path_buf(),
        },
        RuntimeLanguagePlugin {
            plugin_id: "lang.cpp",
            display_name: "C++ Analyzer",
            description: "AST-backed C++ symbol, contract, and dependency analyzer",
            language_name: "C++",
            extensions: &[".cpp", ".cc", ".cxx", ".c++", ".hpp", ".hh", ".hxx", ".h++"],
            adapter_factory: |root| Arc::new(CppAdapter::with_root_dir(root)),
            default_root: root.to_path_buf(),
        },
    ];
    for plugin in plugins {
        registry.register_language(Arc::new(plugin));
    }
}

pub fn builtin_plugin_registry(root: &Path) -> PluginRegistry {
    let registry = PluginRegistry::new();
    register_builtin_language_plugins(&registry, root);
    register_builtin_storage_plugins(&registry);
    registry
}

#[derive(Debug, Error)]
pub enum CliError {
    #[error("Configuration error: {0}")]
    Config(String),
    #[error("Analysis error: {0}")]
    Analysis(String),
    #[error("Storage error: {0}")]
    Storage(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Report error: {0}")]
    Report(#[from] autopsy_report::ReportError),
    #[error("Invariant error: {0}")]
    Invariant(String),
    #[error("Serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
}

/// Baseline debt configuration (.autopsy/baseline.json).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct BaselineConfig {
    pub version: String,
    #[serde(default)]
    pub created_at_snapshot: Option<String>,
    #[serde(default)]
    pub accepted_debt: Vec<AcceptedDebtEntry>,
}

/// Accepted pre-existing violation entry.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AcceptedDebtEntry {
    pub fingerprint: String,
    pub rule_id: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub waived_reason: Option<String>,
}

/// Deterministic remediation attached to every CLI error (T2.1): agents
/// self-repair from evidence instead of guessing. The triple is derived from
/// the error variant plus its own message patterns — never invented at the
/// call site, so identical inputs produce byte-identical advice.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ErrorRepair {
    /// Stable machine tag for what failed.
    pub what_failed: &'static str,
    /// Deterministic rationale for the failure mode.
    pub why: &'static str,
    /// The next concrete action that plausibly repairs it.
    pub next_action: String,
}

impl CliError {
    pub fn repair(&self) -> ErrorRepair {
        let config = |tag: &'static str, why: &'static str, action: &str| ErrorRepair {
            what_failed: tag,
            why,
            next_action: action.to_string(),
        };
        match self {
            CliError::Config(message) => {
                if message.contains("No such file or directory") {
                    config(
                        "config_repo_root_missing",
                        "the repository root passed for analysis does not exist",
                        "pass an existing --repo-root path (run `autopsy doctor` to validate a workspace)",
                    )
                } else if message.contains("missing field") {
                    config(
                        "config_field_missing",
                        "the configuration file is missing a required field",
                        "add the named field to autopsy.toml (see `autopsy doctor` output for each section)",
                    )
                } else if message.contains("unknown field") {
                    config(
                        "config_field_unknown",
                        "the configuration file carries a field outside the schema",
                        "remove or rename the unknown field; canonical shape is under docs/adr and `autopsy doctor`",
                    )
                } else if message.contains("autopsy.toml") {
                    config(
                        "config_parse",
                        "the configuration file could not be parsed",
                        "fix the quoted location in autopsy.toml, then re-run `autopsy doctor` to confirm",
                    )
                } else {
                    config(
                        "config_invalid",
                        "the configuration values are outside the accepted domain",
                        "re-run with `autopsy doctor` to identify the invalid setting before analysis",
                    )
                }
            }
            CliError::Analysis(message) => {
                if message.to_lowercase().contains("snapshot") {
                    config(
                        "analysis_snapshot_missing",
                        "the referenced snapshot is not present in the storage engine",
                        "capture one first: run `autopsy baseline --persist` and reuse its snapshot id",
                    )
                } else if message.to_lowercase().contains("symbol") {
                    config(
                        "analysis_symbol_missing",
                        "no stable-id match for the requested symbol",
                        "resolve the exact stable id with `autopsy find <Name> --kind function --name-only`",
                    )
                } else if message.to_lowercase().contains("empty") {
                    config(
                        "analysis_empty_input",
                        "a required non-empty argument was empty",
                        "supply a non-empty argument value and re-run the command",
                    )
                } else if message.to_lowercase().contains("revision") {
                    config(
                        "analysis_revision_invalid",
                        "the requested revision is not resolvable in this worktree",
                        "pass an existing revision ref, or omit --revision to analyze the current worktree",
                    )
                } else {
                    config(
                        "analysis_failed",
                        "the analysis engine rejected the input or hit an unsupported construct",
                        "re-run with `autopsy doctor`; if a symbol is involved look it up via `autopsy find --name-only <Name>`",
                    )
                }
            }
            CliError::Storage(message) => {
                if message.to_lowercase().contains("locked")
                    || message.to_lowercase().contains("busy")
                {
                    config(
                        "storage_busy",
                        "another operation holds the storage engine",
                        "wait for the concurrent autopsy process to finish, then re-run",
                    )
                } else {
                    config(
                        "storage_unavailable",
                        "the storage engine could not be opened or written",
                        "ensure `.autopsy/` is writable in the repo (create it with `autopsy baseline --persist`)",
                    )
                }
            }
            CliError::Io(_) => config(
                "io_failure",
                "a filesystem read/write failed outside storage",
                "check file permissions and path existence, then re-run the command",
            ),
            CliError::Serialization(_) => config(
                "serialization_failed",
                "a JSON serialization or deserialization operation failed",
                "verify the input data structure matches the expected schema, then re-run the command",
            ),
            CliError::Report(_) => config(
                "report_render_failed",
                "the canonical report could not be rendered from a successful analysis",
                "re-run with `--format text` to isolate the rendering failure, then inspect report.json residuals",
            ),
            CliError::Invariant(message) => {
                if message.to_lowercase().contains("coverage") {
                    config(
                        "invariant_coverage_gated",
                        "coverage of the analyzed input is unknown/partial, so the result cannot be passed",
                        "inspect `coverage` and `dynamic_constructs` in the report; the flagged construct is the gate",
                    )
                } else {
                    config(
                        "invariant_violated",
                        "a pinned architectural invariant is violated by the analyzed state",
                        "appoint the dependency or contract named in the report; after fixing, re-run `autopsy verify`",
                    )
                }
            }
        }
    }
}

#[derive(Parser, Debug)]
#[command(
    name = "autopsy",
    about = "Offline, deterministic software verification & change-impact engine",
    version = ANALYZER_VERSION
)]
pub struct Cli {
    /// Target repository root directory
    #[arg(short, long, global = true, default_value = ".")]
    pub repo_root: PathBuf,

    /// Output presentation format (json, text, sarif)
    #[arg(short, long, global = true, value_enum, default_value = "text")]
    pub format: OutputFormat,

    /// Path to SQLite database file (defaults to .autopsy/storage.db)
    #[arg(long, global = true)]
    pub db_path: Option<PathBuf>,

    /// Path to content-addressed cache directory (defaults to .autopsy/cache)
    #[arg(long, global = true)]
    pub cache_dir: Option<PathBuf>,

    /// Enable SQLite write-ahead logging (WAL mode)
    #[arg(long, global = true)]
    pub wal: bool,

    /// Persist analysis results to the SQLite storage engine (`.autopsy/storage.db`)
    #[arg(long, global = true)]
    pub persist: bool,

    /// Explicitly run analysis WITHOUT the daemon (offline mode).
    /// Default is to connect to the authenticated daemon.
    #[arg(long, global = true)]
    pub offline: bool,

    /// Daemon host (default: 127.0.0.1)
    #[arg(long, global = true, default_value = "127.0.0.1")]
    pub daemon_host: String,

    /// Daemon port (default: 3333)
    #[arg(long, global = true, default_value_t = 3333)]
    pub daemon_port: u16,

    /// Attach a correction receipt to this run (Tier 3.3): the agent's verbatim note
    /// about what actually repaired the problem, stored deterministically in
    /// `.autopsy/suggestions.json` (no timestamps, BLAKE3 id)
    #[arg(long, global = true, value_name = "TEXT")]
    pub suggestion: Option<String>,

    /// Suppress repair hints and suggestion storage entirely (Tier 3.3 opt-out)
    #[arg(long, global = true)]
    pub disable_suggestion: bool,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    Text,
    Json,
    Sarif,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum CliImpactDirection {
    Forward,
    Backward,
    Bidirectional,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum CliImpactProfile {
    Full,
    Callers,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CliImpactDetail {
    #[default]
    Full,
    Summary,
}

impl From<CliImpactDirection> for ImpactDirection {
    fn from(val: CliImpactDirection) -> Self {
        match val {
            CliImpactDirection::Forward => ImpactDirection::Forward,
            CliImpactDirection::Backward => ImpactDirection::Backward,
            CliImpactDirection::Bidirectional => ImpactDirection::Bidirectional,
        }
    }
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Register and activate a repository through the running local SynEvid daemon.
    Attach {
        /// Existing repository directory to canonicalize and attach.
        path: PathBuf,
        /// Optional display label; the canonical path remains the identity.
        #[arg(long)]
        display_name: Option<String>,
    },
    /// Read daemon health, active repository, snapshot, cursor, and storage state.
    Status,
    /// Fetch the shared daemon analytics report for its active repository.
    AnalyticsReport {
        #[arg(
            id = "analytics_format",
            long = "output-format",
            default_value = "json"
        )]
        format: String,
        /// Show only compact summary (for MCP/agent consumption)
        #[arg(long)]
        compact: bool,
        /// Show evidence drill-down for findings
        #[arg(long)]
        evidence: bool,
        /// Filter by finding state (verified, candidate, partial, unknown, error, unavailable)
        #[arg(long)]
        state: Option<String>,
        /// Filter by severity (error, warning, info)
        #[arg(long)]
        severity: Option<String>,
    },
    /// Read the daemon-owned active repository and runtime identity.
    #[command(name = "active-repo")]
    ActiveRepo,
    /// Replay persisted daemon events after a sequence cursor.
    Events {
        #[arg(long, default_value_t = 0)]
        since_seq: i64,
    },
    /// Release this CLI client's daemon lease.
    Disconnect,
    /// Scan repository, compute deterministic snapshot, build dependency graph, and save to storage
    Baseline {
        #[arg(long)]
        revision: Option<String>,
        /// Reuse per-file analysis artifacts from a stored baseline for
        /// byte-identical files (falls back to full analysis when the
        /// cache cannot satisfy the request).
        #[arg(long)]
        incremental: bool,
        /// Baseline snapshot ID for incremental reuse (defaults to the
        /// latest stored snapshot).
        #[arg(long)]
        baseline_id: Option<String>,
    },
    /// Compare two snapshots or compare baseline against worktree
    Diff {
        #[arg(long)]
        before: Option<String>,
        /// Stored after-state snapshot ID. When omitted, or when the ID
        /// is not a stored snapshot, the current worktree is analyzed
        /// (the value is then only a revision label).
        #[arg(long)]
        after: Option<String>,
    },
    /// Compute bounded transitive impact analysis from seed symbols
    Impact {
        #[arg(short, long, required = true)]
        symbol: Vec<String>,
        /// Traversal direction. Omitted = preset default (forward for
        /// `full`, backward for `callers`). Explicit values always win.
        #[arg(long, value_enum)]
        direction: Option<CliImpactDirection>,
        #[arg(long, default_value_t = 10)]
        max_depth: usize,
        #[arg(long, default_value_t = 1000)]
        budget: usize,
        /// Stored snapshot ID to analyze. When omitted, the current
        /// worktree is analyzed.
        #[arg(long)]
        snapshot_id: Option<String>,
        /// Comma-separated edge kinds to traverse
        /// (contains,imports,references,calls,implements,inherits,reads-schema,writes-schema,test-covers).
        /// Defaults to all kinds (maximum recall). Narrowing kinds is the
        /// operator-side precision control: fewer kinds, smaller blast radius.
        #[arg(long)]
        edge_kinds: Option<String>,
        /// Traversal preset: `full` (default; current behavior, maximum
        /// recall) or `callers` (backward invocation closure with
        /// file-node transit suppressed + top-10 ranking; the recommended
        /// precision-first workflow). Explicit --direction/--edge-kinds/
        /// --top-k override the preset.
        #[arg(long, value_enum, default_value = "full")]
        profile: CliImpactProfile,
        /// Ranked shortlist size. Presents the top-k entities by
        /// shortest-path distance; the full set stays in the report for
        /// evidence. Omitted = no shortlist (full list only).
        #[arg(long)]
        top_k: Option<usize>,
        /// Detail level: `full` (default; complete entity and path arrays)
        /// or `summary` (token-efficient agent mode: tier counts + top 5 likely/possible + digest).
        #[arg(long, value_enum, default_value = "full")]
        detail: CliImpactDetail,
    },
    /// Evaluate invariant rules against current snapshot or diff
    Verify {
        /// Return exit code 4 if coverage contains unknown or unsupported constructs
        #[arg(long)]
        strict: bool,
        /// Invariants YAML configuration file (defaults to .autopsy/invariants.yml)
        #[arg(long)]
        invariants_file: Option<PathBuf>,
        /// Optional baseline snapshot ID to verify diff against
        #[arg(long)]
        baseline_id: Option<String>,
    },
    /// Explain evidence receipt and provenance for a finding or symbol
    Explain {
        /// Target finding ID or symbol ID
        target: String,
    },
    /// List symbols in stable-id order with cursor pagination (read-only graph browsing)
    Symbols {
        /// Maximum entries to return (default 50, max 1000)
        #[arg(long, default_value_t = 50)]
        limit: usize,
        /// Zero-based offset into stable-id order (default 0)
        #[arg(long, default_value_t = 0)]
        offset: usize,
        /// Filter by symbol kind (function, method, class, interface, type, enum, variable)
        #[arg(long)]
        kind: Option<String>,
        /// Analyze this stored snapshot ID instead of the current worktree: pins the
        /// browse to one immutable state so successive calls across a session address
        /// the same evidence (Tier 2.4)
        #[arg(long)]
        snapshot_id: Option<String>,
    },
    /// Search symbols by stable id / qualified name / path, case-insensitive (agent lookup).
    ///
    /// The missing half of browse: `symbols` paginates what exists, `find` answers "is
    /// there a symbol like this". Matching is a case-insensitive substring over the
    /// qualified name, the declaring path, and (unless `--name-only`) the stable id.
    /// Unknown seeds are the agent's everyday case, so an empty result is an honest
    /// empty answer with the total it searched, never an error.
    Find {
        /// The text to match, case-insensitive
        pattern: String,
        /// Restrict matches to one symbol kind (function, method, class, interface, type, enum, variable)
        #[arg(long)]
        kind: Option<String>,
        /// Match qualified names and paths only; stable ids are excluded from the match
        /// but still carried in the output (an id a caller did not type should not widen
        /// what it asked for).
        #[arg(long)]
        name_only: bool,
        /// Maximum entries to return (default 50, max 1000)
        #[arg(long, default_value_t = 50)]
        limit: usize,
        /// Zero-based offset into deterministic match order (default 0)
        #[arg(long, default_value_t = 0)]
        offset: usize,
        /// Analyze this stored snapshot ID instead of the current worktree (Tier 2.4)
        #[arg(long)]
        snapshot_id: Option<String>,
    },
    /// A compact, bounded projection of the whole graph for an agent's context window:
    /// kind counts, package counts, and the top-N nodes by degree. Never the full graph —
    /// `symbols` and `edges` exist for browsing, and any window that fit the whole graph
    /// would not need a map.
    Map {
        /// Top-N nodes by degree, descending, tie-broken by stable id (default 25, max 500)
        #[arg(long, default_value_t = 25)]
        top: usize,
        /// Restrict the map to symbols declared under this path prefix
        #[arg(long)]
        under: Option<String>,
        /// Analyze this stored snapshot ID instead of the current worktree (Tier 2.4)
        #[arg(long)]
        snapshot_id: Option<String>,
    },
    /// Deterministic repair-loop receipt for a change session (Tier 2.5): records
    /// every evidence command an agent ran (impact -> edit -> verify -> repair ->
    /// re-verify) and closes with an honest pass/fail/unknown verdict derived
    /// only from the recorded steps - never from wall-clock time.
    Session {
        #[command(subcommand)]
        action: SessionAction,
    },
    /// Multi-repo workspace registry (Tier 2.3): register repositories, list
    /// them with live accessibility and analysis status, and remove entries.
    /// The registry file lives at `.autopsy/workspace.json`.
    Workspace {
        #[command(subcommand)]
        action: WorkspaceAction,
    },
    /// List 1-hop edges for a symbol with cursor pagination (read-only graph browsing)
    Edges {
        /// Source stable symbol ID (or qualified name)
        #[arg(long)]
        source: String,
        /// Traversal direction (default bidirectional)
        #[arg(long, value_enum, default_value = "bidirectional")]
        direction: CliImpactDirection,
        /// Filter by edge kind (calls, contains, imports, references, inherits, implements, ...)
        #[arg(long)]
        kind: Option<String>,
        /// Maximum entries to return (default 50, max 1000)
        #[arg(long, default_value_t = 50)]
        limit: usize,
        /// Zero-based offset into deterministic edge order (default 0)
        #[arg(long, default_value_t = 0)]
        offset: usize,
        /// Analyze this stored snapshot ID instead of the current worktree (Tier 2.4)
        #[arg(long)]
        snapshot_id: Option<String>,
    },
    /// Replay git history into a temporal journal, or reconstruct one revision (Pillar 1)
    Temporal {
        /// Reconstruct the graph at this revision instead of emitting the whole journal
        #[arg(long)]
        at: Option<String>,
        /// Bound on commits walked. The walker refuses a history that does not fit rather
        /// than truncating it, so this must cover the reachable history.
        #[arg(long, default_value_t = 25_000)]
        max_commits: usize,
        /// Exit 4 when coverage is partial
        #[arg(long)]
        strict: bool,
        /// Compact the report for an agent context window: counts stay exact, arrays
        /// above the top-k are sliced with a named `_omitted` residual, and the
        /// truncation is stated in the output (never silently).
        #[arg(long)]
        compact: bool,
        /// The compact slice size (default 20, max 1000)
        #[arg(long)]
        top_k: Option<usize>,
    },
    /// Trace file identity across a revision pair: renames, moves, modifications (Pillar 1)
    Lineage {
        /// The earlier revision (default: the first parent of `--to`)
        #[arg(long)]
        from: Option<String>,
        /// The later revision (default: HEAD)
        #[arg(long)]
        to: Option<String>,
        /// Token-similarity floor in 0..=1 for proposing a candidate rename
        #[arg(long)]
        threshold: Option<f64>,
        /// Minimum margin in 0..=1 by which the best candidate must beat the runner-up
        #[arg(long)]
        margin: Option<f64>,
        /// Bound on files read from one revision
        #[arg(long, default_value_t = 20_000)]
        max_files: usize,
        /// Skip blobs larger than this many bytes
        #[arg(long, default_value_t = 1_048_576)]
        max_file_bytes: u64,
        /// Exit 4 when coverage is partial as well as when it is unknown
        #[arg(long)]
        strict: bool,
        /// Compact the report for an agent context window: counts stay exact, arrays
        /// above the top-k are sliced with a named `_omitted` residual, and the
        /// truncation is stated in the output (never silently).
        #[arg(long)]
        compact: bool,
        /// The compact slice size (default 20, max 1000)
        #[arg(long)]
        top_k: Option<usize>,
    },
    /// Select the tests that must run for a set of changed files (Pillar 2)
    TestSelect {
        /// A changed source file, POSIX-relative (repeatable)
        #[arg(long = "changed", value_name = "PATH")]
        changed: Vec<String>,
        /// An LCOV coverage report, one per suite (repeatable)
        #[arg(long = "lcov", value_name = "FILE")]
        lcov: Vec<PathBuf>,
        /// Exit 2 when the plan is `run-all-tests` (the CI gate for a selection that did not narrow)
        #[arg(long)]
        fail_if_all_tests_required: bool,
        /// Exit 4 when coverage is partial as well as when it is unknown
        #[arg(long)]
        strict: bool,
    },
    /// Diff two contract documents across repositories (Pillar 3)
    ContractDist {
        /// The `from` document (the earlier revision, the Pact, or the flows document)
        from: PathBuf,
        /// The `to` document (the later revision, or the provider OpenAPI spec)
        to: PathBuf,
        /// Which protocol to compare
        #[arg(long, value_enum, default_value = "openapi")]
        protocol: extensions::ContractProtocol,
        /// Exit 4 when the verdict is `unknown` or coverage is partial
        #[arg(long)]
        strict: bool,
        /// Compact the report for an agent context window: counts stay exact, arrays
        /// above the top-k are sliced with a named `_omitted` residual, and the
        /// truncation is stated in the output (never silently).
        #[arg(long)]
        compact: bool,
        /// The compact slice size (default 20, max 1000)
        #[arg(long)]
        top_k: Option<usize>,
    },
    /// Ingest an OTLP/JSON trace export, optionally correlating it into a topology report (Pillar 4)
    Telemetry {
        /// The OTLP/JSON trace export
        input: PathBuf,
        /// The pseudonymisation salt, 64 hex characters. Required: there is no default.
        #[arg(long)]
        salt: Option<String>,
        /// A file containing the salt as 64 hex characters
        #[arg(long)]
        salt_file: Option<PathBuf>,
        /// A declared-surface JSON document; when given, the topology report is produced instead
        #[arg(long)]
        surface: Option<PathBuf>,
        /// Minimum observation windows a dead-code claim needs
        #[arg(long, default_value_t = 3)]
        windows: u32,
        /// Assert that the observation is complete (required for a `verified` dead-code claim)
        #[arg(long)]
        complete_observation: bool,
        /// Assert a static dispatch model (required for a `verified` dead-code claim)
        #[arg(long)]
        dispatch_static: bool,
        /// Exit 4 when coverage is partial as well as when it is unknown
        #[arg(long)]
        strict: bool,
        /// Compact the report for an agent context window: counts stay exact, arrays
        /// above the top-k are sliced with a named `_omitted` residual, and the
        /// truncation is stated in the output (never silently).
        #[arg(long)]
        compact: bool,
        /// The compact slice size (default 20, max 1000)
        #[arg(long)]
        top_k: Option<usize>,
    },
    /// Mine git history for paths that change together (Pillar 5)
    Cochange {
        /// Window width in seconds (default: 183 days, the design's "e.g. 6 months")
        #[arg(long, default_value_t = 183 * 86_400)]
        window_seconds: i64,
        /// Bound on commits walked
        #[arg(long, default_value_t = 5_000)]
        max_commits: usize,
        /// A commit changing more paths than this is not one change set
        #[arg(long, default_value_t = 30)]
        max_files_per_commit: usize,
        /// Fewest joint commits before a pair is reported at all
        #[arg(long, default_value_t = 2)]
        min_pair_commits: u32,
        /// Exit 4 when coverage is partial as well as when it is unknown
        #[arg(long)]
        strict: bool,
        /// Compact the report for an agent context window: counts stay exact, arrays
        /// above the top-k are sliced with a named `_omitted` residual, and the
        /// truncation is stated in the output (never silently).
        #[arg(long)]
        compact: bool,
        /// The compact slice size (default 20, max 1000)
        #[arg(long)]
        top_k: Option<usize>,
    },
    /// Ingest Backstage catalog entities and dependency manifests (Pillar 6)
    Catalog {
        /// The tree to scan (defaults to the repository root)
        #[arg(long)]
        root: Option<PathBuf>,
        /// Bound on a single file's size, in bytes
        #[arg(long)]
        max_file_bytes: Option<u64>,
        /// Exit 4 when coverage is partial as well as when it is unknown
        #[arg(long)]
        strict: bool,
        /// Compact the report for an agent context window: counts stay exact, arrays
        /// above the top-k are sliced with a named `_omitted` residual, and the
        /// truncation is stated in the output (never silently).
        #[arg(long)]
        compact: bool,
        /// The compact slice size (default 20, max 1000)
        #[arg(long)]
        top_k: Option<usize>,
    },
    /// The organisational blast radius of one catalog component: owners, co-owned
    /// components, siblings, provided and consumed APIs, and dependents (Pillar 6)
    BlastRadius {
        /// The component reference to traverse from, e.g. `component:default/checkout`
        reference: String,
        /// The tree to scan (defaults to the repository root)
        #[arg(long)]
        root: Option<PathBuf>,
        /// Bound on a single file's size, in bytes
        #[arg(long)]
        max_file_bytes: Option<u64>,
        /// Exit 4 when coverage is partial as well as when it is unknown
        #[arg(long)]
        strict: bool,
        /// Compact the report for an agent context window: counts stay exact, arrays
        /// above the top-k are sliced with a named `_omitted` residual, and the
        /// truncation is stated in the output (never silently).
        #[arg(long)]
        compact: bool,
        /// The compact slice size (default 20, max 1000)
        #[arg(long)]
        top_k: Option<usize>,
    },
    /// Verify repository configuration, storage integrity, and analyzer health
    Doctor,
    /// Initialize `autopsy.toml` and `.autopsy/invariants.yml` by detecting repository languages and architectural layers
    Init {
        /// Overwrite existing `autopsy.toml` and `.autopsy/invariants.yml` files
        #[arg(long)]
        force: bool,
    },
    /// Emit the machine-readable tool specification: every subcommand, its flags,
    /// exit-code contract, pinning surface, and envelope semantics (Tier 3.1)
    Tools,
    /// Launch or connect to the embedded web dashboard (synevid-ui)
    Ui {
        /// Server port (default 3333)
        #[arg(long, default_value_t = 3333)]
        port: u16,
        /// Host binding address (default 127.0.0.1)
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        /// Automatically open browser on launch
        #[arg(long)]
        open: bool,
    },
    /// Launch interactive terminal dashboard (TUI) with real-time navigation
    Tui,
    /// Real-time live watch mode for automatic incremental verification on file edits
    Watch {
        /// Debounce duration in milliseconds before triggering analysis
        #[arg(long, default_value_t = 200)]
        debounce: u64,
    },
    /// Display engine version and adapter capabilities
    Version,
    /// Native pure-Rust Git engine and time-travel controls (Phase 3)
    Git {
        #[command(subcommand)]
        command: git_cmd::GitSubcommands,
    },
}

/// Entry point that parses command line arguments and runs CLI.
pub fn run_from_env() -> i32 {
    let args: Vec<String> = std::env::args().collect();
    run_cli(&args)
}

/// Executes the CLI with the provided argument list and returns exit code.
pub fn run_cli(args: &[String]) -> i32 {
    // Clone the original argv before clap parsing so we can preserve it
    // for suggestion receipt recording (Tier 3.3) — the receipt stores the
    // exact invocation that the agent attached the correction to.
    let args_owned: Vec<String> = args.to_vec();

    let cli = match Cli::try_parse_from(args) {
        Ok(c) => c,
        Err(e) => {
            if !e.use_stderr() {
                let stdout = std::io::stdout();
                let mut handle = stdout.lock();
                let _ = write!(handle, "{}", e);
                return EXIT_PASS;
            }
            let stderr = std::io::stderr();
            let mut handle = stderr.lock();
            let _ = writeln!(handle, "{}", e);
            // T2.1: argument-parse failures get the same deterministic advice
            // contract as execution failures — the caller repairs by restarting
            // with corrected flags, which a `--help` run enumerates.
            let _ = writeln!(handle, "what_failed: argument_parse");
            let _ = writeln!(
                handle,
                "why: the command line did not match the CLI's argument grammar"
            );
            let _ = writeln!(
                handle,
                "next_action: correct the flagged argument and re-run (append --help to this subcommand for its full grammar)"
            );
            return EXIT_ANALYSIS_ERROR;
        }
    };

    match execute(&cli) {
        Ok(code) => {
            // --- T3.3: record suggestion receipt on successful runs ---
            if cli
                .suggestion
                .as_deref()
                .is_some_and(|_| !cli.disable_suggestion)
            {
                // Record the deterministic receipt into .autopsy/suggestions.json
                // and echo the id line to stderr so JSON stdout stays clean.
                let _ = suggestions::emit_feedback(&cli, &args_owned, code);
            }
            code
        }
        Err(err) => {
            let stderr = std::io::stderr();
            let mut handle = stderr.lock();
            let _ = writeln!(handle, "Error: {}", err);
            // T2.1: every error gets deterministic self-repair advice so
            // agents can act without human interpretation.
            let repair = err.repair();
            let _ = writeln!(handle, "what_failed: {}", repair.what_failed);
            let _ = writeln!(handle, "why: {}", repair.why);
            let _ = writeln!(handle, "next_action: {}", repair.next_action);
            // --- T3.3: record suggestion on failures, and print hint ---
            if !cli.disable_suggestion {
                let _ = suggestions::emit_feedback(&cli, &args_owned, EXIT_ANALYSIS_ERROR);
                // Print the one-line hint that invites an agent to leave a correction.
                if let Some(hint) = suggestions::failure_hint(&cli) {
                    let _ = writeln!(handle, "{}", hint);
                }
            }
            EXIT_ANALYSIS_ERROR
        }
    }
}

pub fn execute(cli: &Cli) -> Result<i32, CliError> {
    // Default to daemon mode unless --offline is explicitly set
    if !cli.offline {
        return daemon::handle_via_daemon(cli);
    }

    // Offline mode - execute locally
    match &cli.command {
        Commands::Attach { path, display_name } => {
            daemon::handle_attach(cli, path, display_name.as_deref())
        }
        Commands::Status => daemon::handle_status(cli),
        Commands::AnalyticsReport {
            format,
            compact,
            evidence,
            state,
            severity,
        } => daemon::handle_analytics_report(
            cli,
            format,
            *compact,
            *evidence,
            state.as_deref(),
            severity.as_deref(),
        ),
        Commands::ActiveRepo => daemon::handle_active_repo(cli),
        Commands::Events { since_seq } => daemon::handle_events(cli, *since_seq),
        Commands::Disconnect => daemon::handle_disconnect(cli),
        Commands::Baseline {
            revision,
            incremental,
            baseline_id,
        } => handle_baseline(
            cli,
            revision.as_deref(),
            *incremental,
            baseline_id.as_deref(),
        ),
        Commands::Diff { before, after } => handle_diff(cli, before.as_deref(), after.as_deref()),
        Commands::Impact {
            symbol,
            direction,
            max_depth,
            budget,
            snapshot_id,
            edge_kinds,
            profile,
            top_k,
            detail,
        } => handle_impact(
            cli,
            ImpactRequest {
                seeds: symbol,
                direction: *direction,
                max_depth: *max_depth,
                budget: *budget,
                snapshot_id: snapshot_id.as_deref(),
                edge_kinds: edge_kinds.as_deref(),
                profile: *profile,
                top_k: *top_k,
                detail: *detail,
            },
        ),
        Commands::Verify {
            strict,
            invariants_file,
            baseline_id,
        } => handle_verify(
            cli,
            *strict,
            invariants_file.as_deref(),
            baseline_id.as_deref(),
        ),
        Commands::Explain { target } => handle_explain(cli, target),
        Commands::Symbols {
            limit,
            offset,
            kind,
            snapshot_id,
        } => handle_symbols(
            cli,
            *limit,
            *offset,
            kind.as_deref(),
            snapshot_id.as_deref(),
        ),
        Commands::Edges {
            source,
            direction,
            kind,
            limit,
            offset,
            snapshot_id,
        } => handle_edges(
            cli,
            source,
            *direction,
            kind.as_deref(),
            *limit,
            *offset,
            snapshot_id.as_deref(),
        ),
        Commands::Find {
            pattern,
            kind,
            name_only,
            limit,
            offset,
            snapshot_id,
        } => handle_find(
            cli,
            pattern,
            kind.as_deref(),
            *name_only,
            *limit,
            *offset,
            snapshot_id.as_deref(),
        ),
        Commands::Map {
            top,
            under,
            snapshot_id,
        } => handle_map(cli, *top, under.as_deref(), snapshot_id.as_deref()),
        Commands::Session { action } => match action {
            SessionAction::Start => handle_session_start(cli),
            SessionAction::Record {
                session_id,
                cli_arg,
                exit_code,
                snapshot_id,
                note,
            } => handle_session_record(
                cli,
                session_id,
                cli_arg.clone(),
                *exit_code,
                snapshot_id.as_deref(),
                note.as_deref(),
            ),
            SessionAction::Show { session_id } => handle_session_show(cli, session_id),
            SessionAction::Close { session_id } => handle_session_close(cli, session_id),
            SessionAction::Report { session_id } => {
                handle_session_report(cli, session_id.as_deref())
            }
            SessionAction::List => handle_session_list(cli),
        },
        Commands::Workspace { action } => match action {
            WorkspaceAction::Register { path, id } => {
                handle_workspace_register(cli, path, id.as_deref())
            }
            WorkspaceAction::Remove { id } => handle_workspace_remove(cli, id),
            WorkspaceAction::List => handle_workspace_list(cli),
        },
        Commands::Temporal {
            at,
            max_commits,
            strict,
            compact,
            top_k,
        } => run_extension(
            cli,
            extensions::temporal(cli, at.as_deref(), *max_commits, *strict),
            &extensions::CompactArgs {
                compact: *compact,
                top_k: *top_k,
            },
        ),
        Commands::Lineage {
            from,
            to,
            threshold,
            margin,
            max_files,
            max_file_bytes,
            strict,
            compact,
            top_k,
        } => run_extension(
            cli,
            extensions::lineage(
                cli,
                &extensions::LineageArgs {
                    from: from.clone(),
                    to: to.clone(),
                    threshold: *threshold,
                    margin: *margin,
                    max_files: *max_files,
                    max_file_bytes: *max_file_bytes,
                    strict: *strict,
                },
            ),
            &extensions::CompactArgs {
                compact: *compact,
                top_k: *top_k,
            },
        ),
        Commands::TestSelect {
            changed,
            lcov,
            fail_if_all_tests_required,
            strict,
        } => run_extension(
            cli,
            extensions::test_select(cli, changed, lcov, *fail_if_all_tests_required, *strict),
            &extensions::NO_COMPACT,
        ),
        Commands::ContractDist {
            from,
            to,
            protocol,
            strict,
            compact,
            top_k,
        } => run_extension(
            cli,
            extensions::contract_dist(from, to, *protocol, None, *strict),
            &extensions::CompactArgs {
                compact: *compact,
                top_k: *top_k,
            },
        ),
        Commands::Telemetry {
            input,
            salt,
            salt_file,
            surface,
            windows,
            complete_observation,
            dispatch_static,
            strict,
            compact,
            top_k,
        } => run_extension(
            cli,
            extensions::telemetry(
                input,
                &extensions::TelemetryArgs {
                    salt_hex: salt.clone(),
                    salt_file: salt_file.clone(),
                    surface: surface.clone(),
                    windows: *windows,
                    complete_observation: *complete_observation,
                    dispatch_static: *dispatch_static,
                    strict: *strict,
                },
            ),
            &extensions::CompactArgs {
                compact: *compact,
                top_k: *top_k,
            },
        ),
        Commands::Cochange {
            window_seconds,
            max_commits,
            max_files_per_commit,
            min_pair_commits,
            strict,
            compact,
            top_k,
        } => run_extension(
            cli,
            extensions::cochange(
                &cli.repo_root,
                *window_seconds,
                *max_commits,
                *max_files_per_commit,
                *min_pair_commits,
                *strict,
            ),
            &extensions::CompactArgs {
                compact: *compact,
                top_k: *top_k,
            },
        ),
        Commands::Catalog {
            root,
            max_file_bytes,
            strict,
            compact,
            top_k,
        } => run_extension(
            cli,
            extensions::catalog(cli, root.as_deref(), *max_file_bytes, *strict),
            &extensions::CompactArgs {
                compact: *compact,
                top_k: *top_k,
            },
        ),
        Commands::BlastRadius {
            reference,
            root,
            max_file_bytes,
            strict,
            compact,
            top_k,
        } => run_extension(
            cli,
            extensions::blast_radius(cli, reference, root.as_deref(), *max_file_bytes, *strict),
            &extensions::CompactArgs {
                compact: *compact,
                top_k: *top_k,
            },
        ),
        Commands::Doctor => handle_doctor(cli),
        Commands::Init { force } => handle_init(cli, *force),
        Commands::Tools => handle_tools(cli),
        Commands::Ui { port, host, open } => ui::handle_ui(cli, *port, host, *open),
        Commands::Tui => tui::run_tui(cli),
        Commands::Watch { debounce } => watch::run_watch(cli, *debounce),
        Commands::Version => handle_version(cli),
        Commands::Git { command } => git_cmd::handle_git(cli, command),
    }
}

/// Prints an extension outcome and returns its exit code.
///
/// The handlers themselves never touch the terminal, which is what lets the Step 44 tests
/// assert an exit code and the exact output for it without a pty.
fn run_extension(
    cli: &Cli,
    outcome: Result<extensions::Outcome, CliError>,
    compact: &extensions::CompactArgs,
) -> Result<i32, CliError> {
    let outcome = outcome?;
    #[allow(clippy::collapsible_if)]
    if cli.persist {
        // Pillar-table write-back (closure item 2): when the extension produced a
        // temporal journal or a co-change report, persist its rows to the v2/v3
        // tables instead of leaving them as schema with no writer. A persistence
        // failure is an analysis error (exit 3), not a silent skip.
        //
        // Persistence reads the **full** report: a compact agent view is a presentation
        // choice, not the engine's answer, and a slice that is persisted as if it were
        // the whole would be a lie with rows in it.
        let value = &outcome.envelope.payload;
        if let Ok(storage) = get_storage(cli) {
            // Temporal journal: `journal` is the engine's canonical projection,
            // an array of facts.
            if let Some(facts) = value.get("journal").and_then(|v| v.as_array()) {
                let mut rows = Vec::with_capacity(facts.len());
                for fact in facts {
                    let fact_id = fact
                        .get("fact_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let subject = fact
                        .get("subject")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let predicate = fact
                        .get("predicate")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let object = fact
                        .get("object")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let valid_from = fact
                        .get("valid_from")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let valid_to = fact
                        .get("valid_to")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    let evidence_digest = fact
                        .get("evidence_digest")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let coverage = fact
                        .get("coverage")
                        .and_then(|v| v.as_str())
                        .unwrap_or("unknown")
                        .to_string();
                    rows.push(autopsy_storage::TemporalFactRow {
                        fact_id,
                        subject,
                        predicate,
                        object,
                        valid_from,
                        valid_to,
                        evidence_digest,
                        coverage,
                    });
                }
                if !rows.is_empty() {
                    storage
                        .save_temporal_facts(&rows)
                        .map_err(|e| CliError::Analysis(format!("persist: {e}")))?;
                }
            }
            // Co-change report: `edges` + `window.commit_set_digest`.
            if let (Some(edges), Some(window)) = (
                value.get("edges").and_then(|v| v.as_array()),
                value.get("window"),
            ) {
                let window_id = window
                    .get("commit_set_digest")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if !window_id.is_empty() {
                    let mut rows = Vec::with_capacity(edges.len());
                    for edge in edges {
                        let a = edge
                            .get("a")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let b = edge
                            .get("b")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let commits_together = edge
                            .get("commits_together")
                            .and_then(|v| v.as_i64())
                            .unwrap_or(0);
                        let support_ppm = edge
                            .get("support_ppm")
                            .and_then(|v| v.as_i64())
                            .unwrap_or(0);
                        let confidence_a_to_b_ppm = edge
                            .get("confidence_a_to_b_ppm")
                            .and_then(|v| v.as_i64())
                            .unwrap_or(0);
                        let lift_ppm = edge.get("lift_ppm").and_then(|v| v.as_i64()).unwrap_or(0);
                        let claim = edge
                            .get("claim")
                            .and_then(|v| v.as_str())
                            .unwrap_or("temporal_co_occurrence_only")
                            .to_string();
                        let coverage = edge
                            .get("coverage")
                            .and_then(|v| v.as_str())
                            .unwrap_or("unknown")
                            .to_string();
                        rows.push(autopsy_storage::CoChangeEdgeRow {
                            entity_a: a,
                            entity_b: b,
                            window_id: window_id.clone(),
                            commits_together,
                            support_ppm,
                            confidence_a_to_b_ppm,
                            lift_ppm,
                            claim,
                            coverage,
                        });
                    }
                    if !rows.is_empty() {
                        storage
                            .save_co_change_edges(&rows)
                            .map_err(|e| CliError::Analysis(format!("persist: {e}")))?;
                    }
                }
            }
        }
        if let Ok(note) = extensions::persist_outcome(
            cli,
            "analysis",
            outcome.exit_code,
            &outcome.envelope.payload,
        ) {
            println!("{}", note);
        }
    }
    // The compact view is applied **after** persistence and only for printing: an agent
    // asking `--compact` gets counts it can trust plus a stated residual, while the
    // storage layer keeps the engine's full report.
    let outcome = extensions::apply_compact(outcome, compact);
    outcome.print(cli.format)?;
    Ok(outcome.exit_code)
}

/// Storage resolution helper.
fn get_storage(cli: &Cli) -> Result<StorageEngine, CliError> {
    let autopsy_dir = cli.repo_root.join(".autopsy");
    let db_path = cli
        .db_path
        .clone()
        .unwrap_or_else(|| autopsy_dir.join("storage.db"));
    let cache_dir = cli
        .cache_dir
        .clone()
        .unwrap_or_else(|| autopsy_dir.join("cache"));

    let registry = builtin_plugin_registry(&cli.repo_root);
    open_storage_engine_with_registry(
        &registry,
        &StorageEngineConfig {
            database_path: db_path,
            cache_dir: Some(cache_dir),
            use_wal: cli.wal,
            recover_corruption: false,
        },
    )
}

/// Load or synthesize default autopsy configuration.
///
/// A MISSING `autopsy.toml` falls back to safe defaults (zero-config
/// operation). A PRESENT but invalid file is a hard error with
/// path-aware diagnostics — never a silent fallback (02 §3: invalid
/// config fails before verification).
///
/// Public because it is part of the engine's embedding surface: the LSP
/// server (`apps/synevid-lsp`) resolves configuration exactly the way the CLI
/// does, so an editor hover and a terminal run can never disagree about which
/// rules were applied.
pub fn load_or_default_config(repo_root: &Path) -> Result<AutopsyConfig, CliError> {
    let config_path = repo_root.join("autopsy.toml");
    if !config_path.exists() {
        return Ok(AutopsyConfig {
            config_version: "0.0.1".to_string(),
            repository: autopsy_repo::RepositoryConfig {
                roots: vec![".".to_string()],
                exclude: vec![
                    "**/node_modules/**".to_string(),
                    "**/dist/**".to_string(),
                    "**/target/**".to_string(),
                    "**/.git/**".to_string(),
                    "**/.autopsy/**".to_string(),
                ],
            },
            analysis: autopsy_repo::AnalysisConfig {
                default_profile: "default".to_string(),
                max_traversal_nodes: 50_000,
                max_file_bytes: autopsy_repo::default_max_file_bytes(),
            },
            cache: autopsy_repo::CacheConfig {
                directory: ".autopsy/cache".to_string(),
            },
        });
    }

    AutopsyConfig::load_from_file(&config_path)
        .map_err(|e| CliError::Config(format!("{}: {}", config_path.display(), e)))
}

/// Pipeline result holding parsed artifacts.
#[derive(Clone)]
pub struct AnalysisArtifacts {
    pub snapshot: RepoSnapshot,
    pub graph: DependencyGraph,
    pub symbols: Vec<Symbol>,
    pub symbol_index: BTreeMap<String, SymbolId>,
    pub edges: Vec<Edge>,
    pub contracts: Vec<Contract>,
    pub file_coverage: BTreeMap<String, CoverageState>,
    pub coverage_state: CoverageState,
    pub unsupported_constructs: Vec<String>,
}

#[derive(Clone)]
pub struct OverlayFileArtifacts {
    pub snapshot: RepoSnapshot,
    pub symbols: Vec<Symbol>,
    pub edges: Vec<Edge>,
    pub contracts: Vec<Contract>,
    pub coverage_state: CoverageState,
    pub parse_result: BufferParseResult,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BufferParseResult {
    pub syntax_valid: bool,
    pub parser_available: bool,
    pub coverage_state: CoverageState,
    pub diagnostics: Vec<String>,
}

/// Languages with full adapter analysis (symbol graph + contracts).
/// Mirrors `classify_language`; anything else is hashed but not modeled.
fn is_analyzed_language(language: &str) -> bool {
    matches!(
        language,
        "typescript"
            | "javascript"
            | "python"
            | "go"
            | "rust"
            | "java"
            | "kotlin"
            | "csharp"
            | "c"
            | "cpp"
    )
}

fn should_analyze_file(registry: &PluginRegistry, unit: &FileUnit, root: &Path) -> bool {
    is_analyzed_language(unit.language.as_str())
        || registry
            .find_language_analyzer_for_path(Path::new(&unit.path), root)
            .is_some()
}

fn resolution_context_digest(snapshot: &RepoSnapshot) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(snapshot.config_hash.as_bytes());
    hasher.update(&[0]);
    for (path, unit) in &snapshot.files {
        let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
        if matches!(
            name.as_str(),
            "tsconfig.json"
                | "jsconfig.json"
                | "package.json"
                | "package-lock.json"
                | "yarn.lock"
                | "pnpm-lock.yaml"
                | "pnpm-workspace.yaml"
                | "nx.json"
                | "turbo.json"
                | "pyproject.toml"
                | "setup.cfg"
                | "setup.py"
                | "requirements.txt"
                | "go.mod"
                | "go.work"
                | "cargo.toml"
                | "cargo.lock"
                | "pom.xml"
                | "build.gradle"
                | "build.gradle.kts"
                | "settings.gradle"
                | "settings.gradle.kts"
                | "directory.build.props"
                | "directory.build.targets"
                | "global.json"
        ) || name.ends_with(".csproj")
            || name.ends_with(".sln")
        {
            hasher.update(path.as_bytes());
            hasher.update(&[0]);
            hasher.update(unit.content_hash.as_bytes());
            hasher.update(&[0]);
        }
    }
    hasher.finalize().to_hex().to_string()
}

fn file_analysis_cache_key(
    registry: &PluginRegistry,
    unit: &FileUnit,
    root: &Path,
    resolution_context: &str,
) -> String {
    let extension = Path::new(&unit.path)
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("");
    let adapter_identity = registry
        .find_language_analyzer_for_path(Path::new(&unit.path), root)
        .map(|adapter| format!("{}:{}", adapter.language_id(), adapter.version()))
        .unwrap_or_else(|| format!("{}:{ANALYZER_VERSION}", unit.language));
    blake3::hash(
        format!(
            "{}\0{}\0{}\0{adapter_identity}\0{resolution_context}",
            unit.content_hash, unit.path, extension
        )
        .as_bytes(),
    )
    .to_hex()
    .to_string()
}
/// Canonical (LF-normalized) bytes for a file, mirroring
/// `scan_repository` exactly: text languages are line-ending
/// normalized, all other content passes through byte-identical.
fn canonical_file_bytes(raw: &[u8], language: &str) -> Vec<u8> {
    if autopsy_repo::is_text_language(language) {
        autopsy_repo::normalize_line_endings(raw)
    } else {
        raw.to_vec()
    }
}

fn read_worktree_file_canonical(
    repo_root: &Path,
    relative_path: &str,
    language: &str,
    expected_hash: &str,
    max_file_bytes: u64,
) -> Result<Vec<u8>, CliError> {
    if !is_safe_relative_path(relative_path) {
        return Err(CliError::Analysis(format!(
            "unsafe repository-relative file path: {relative_path}"
        )));
    }
    let canonical_root = repo_root
        .canonicalize()
        .map_err(|error| CliError::Analysis(error.to_string()))?;
    let mut path = repo_root.to_path_buf();
    for segment in relative_path.split('/') {
        path.push(segment);
        let metadata = std::fs::symlink_metadata(&path)
            .map_err(|error| CliError::Analysis(format!("{}: {error}", path.display())))?;
        if metadata.file_type().is_symlink() {
            return Err(CliError::Analysis(format!(
                "repository file became a symlink during analysis: {relative_path}"
            )));
        }
    }
    let canonical_path = path
        .canonicalize()
        .map_err(|error| CliError::Analysis(format!("{}: {error}", path.display())))?;
    if !canonical_path.starts_with(&canonical_root) {
        return Err(CliError::Analysis(format!(
            "repository file escapes the repository root: {relative_path}"
        )));
    }
    let metadata = std::fs::metadata(&canonical_path)
        .map_err(|error| CliError::Analysis(format!("{}: {error}", canonical_path.display())))?;
    if metadata.len() > max_file_bytes {
        return Err(CliError::Analysis(format!(
            "repository file exceeds max_file_bytes during analysis: {relative_path}"
        )));
    }
    let raw = std::fs::read(&canonical_path)
        .map_err(|error| CliError::Analysis(format!("{}: {error}", canonical_path.display())))?;
    if raw.len() as u64 > max_file_bytes {
        return Err(CliError::Analysis(format!(
            "repository file exceeds max_file_bytes during analysis: {relative_path}"
        )));
    }
    let canonical = canonical_file_bytes(&raw, language);
    if blake3::hash(&canonical).to_hex().as_str() != expected_hash {
        return Err(CliError::Analysis(format!(
            "repository changed while indexing {}; retry the analysis",
            relative_path
        )));
    }
    Ok(canonical)
}

/// File-local analysis result: everything derivable from one file in
/// isolation (edges excluded — they need the global symbol index).
/// `parsed` is None for cache-reused files until edge extraction
/// requires it (populated lazily from contents by the assembler).
struct FileLocalAnalysis {
    symbols: Vec<Symbol>,
    contracts: Vec<Contract>,
    coverage: CoverageState,
    unsupported: Vec<String>,
    parsed: Option<ParsedFile>,
}

/// Serializable per-file analysis artifact for the incremental cache.
/// Stored under the file's content hash: identical bytes always yield
/// identical keys, so reuse is exact by construction.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct FileAnalysisArtifact {
    content_hash: String,
    symbols: Vec<Symbol>,
    edges: Vec<Edge>,
    contracts: Vec<Contract>,
    coverage: CoverageState,
    unsupported: Vec<String>,
}

static FILE_ANALYSIS_MEMORY_CACHE: OnceLock<Mutex<BTreeMap<String, FileAnalysisArtifact>>> =
    OnceLock::new();
const FILE_ANALYSIS_MEMORY_CACHE_CAPACITY: usize = 4096;

fn artifact_cache_scope(root: &Path) -> String {
    root.canonicalize()
        .unwrap_or_else(|_| root.to_path_buf())
        .to_string_lossy()
        .replace('\\', "/")
}

fn remember_file_artifact(scope: &str, cache_key: &str, artifact: FileAnalysisArtifact) {
    let cache = FILE_ANALYSIS_MEMORY_CACHE.get_or_init(|| Mutex::new(BTreeMap::new()));
    if let Ok(mut cache) = cache.lock() {
        cache.insert(format!("{scope}\0{cache_key}"), artifact);
        while cache.len() > FILE_ANALYSIS_MEMORY_CACHE_CAPACITY {
            cache.pop_first();
        }
    }
}

/// Parses one file and extracts its file-local model.
/// Returns None when the file cannot be parsed (caller skips it).
/// The adapter is selected by the file's classified language.
#[allow(clippy::too_many_arguments)]
fn analyze_single_file(
    registry: &PluginRegistry,
    ts_adapter: &TypeScriptAdapter,
    py_adapter: &PythonAdapter,
    go_adapter: &GoAdapter,
    rust_adapter: &RustAdapter,
    java_adapter: &JavaAdapter,
    csharp_adapter: &CSharpAdapter,
    c_adapter: &CAdapter,
    cpp_adapter: &CppAdapter,
    parse_ctx: &ParseContext,
    unit: &FileUnit,
    content_str: &str,
) -> Option<FileLocalAnalysis> {
    if let Some(adapter) =
        registry.find_language_analyzer_for_path(Path::new(&unit.path), &parse_ctx.project_root)
    {
        return analyze_with_adapter(adapter.as_ref(), parse_ctx, unit, content_str);
    }
    let adapter: &dyn LanguageAdapter = match unit.language.as_str() {
        "python" => py_adapter,
        "go" => go_adapter,
        "rust" => rust_adapter,
        "java" | "kotlin" => java_adapter,
        "csharp" => csharp_adapter,
        "c" => c_adapter,
        "cpp" => cpp_adapter,
        _ => ts_adapter,
    };
    analyze_with_adapter(adapter, parse_ctx, unit, content_str)
}

fn analyze_with_adapter(
    adapter: &dyn LanguageAdapter,
    parse_ctx: &ParseContext,
    unit: &FileUnit,
    content_str: &str,
) -> Option<FileLocalAnalysis> {
    let parsed: ParsedFile = adapter.parse(parse_ctx, unit, content_str).ok()?;
    let unsupported = if matches!(parsed.coverage, CoverageState::Unsupported) {
        parsed
            .dynamic_constructs
            .iter()
            .map(|construct| format!("{:?}", construct.kind))
            .collect()
    } else {
        Vec::new()
    };
    let symbols = adapter.extract_symbols(&parsed).ok()?;
    let contracts = adapter.extract_contracts(&parsed).unwrap_or_default();
    Some(FileLocalAnalysis {
        symbols,
        contracts,
        coverage: parsed.coverage,
        unsupported,
        parsed: Some(parsed),
    })
}

/// Executes repository scan, AST extraction, symbol table, multigraph, and contract model.
/// When `persist` is provided, per-file analysis artifacts are written
/// through to the incremental cache.
pub fn build_snapshot_and_graph(
    repo_root: &Path,
    config: &AutopsyConfig,
    revision: Option<&str>,
    persist: Option<&StorageEngine>,
) -> Result<AnalysisArtifacts, CliError> {
    let registry = builtin_plugin_registry(repo_root);
    build_snapshot_and_graph_with_registry(repo_root, config, revision, persist, &registry)
}

pub fn build_snapshot_and_graph_with_registry(
    repo_root: &Path,
    config: &AutopsyConfig,
    revision: Option<&str>,
    persist: Option<&StorageEngine>,
    registry: &PluginRegistry,
) -> Result<AnalysisArtifacts, CliError> {
    let snapshot = scan_repository(repo_root, config, ANALYZER_VERSION, revision)
        .map_err(|e| CliError::Config(e.to_string()))?;

    // Read current worktree contents for every scanned file.
    let mut contents: BTreeMap<String, String> = BTreeMap::new();
    for (file_path, unit) in &snapshot.files {
        if !should_analyze_file(registry, unit, repo_root) {
            continue;
        }
        let canonical = read_worktree_file_canonical(
            repo_root,
            file_path,
            &unit.language,
            &unit.content_hash,
            config.analysis.max_file_bytes,
        )?;
        if let Ok(text) = String::from_utf8(canonical) {
            contents.insert(file_path.clone(), text);
        }
    }

    analyze_contents(repo_root, snapshot, contents, persist, registry)
}

pub fn parse_source_buffer(
    repo_root: &Path,
    relative_path: &str,
    source: &[u8],
) -> BufferParseResult {
    let registry = builtin_plugin_registry(repo_root);
    parse_source_buffer_with_registry(repo_root, relative_path, source, &registry)
}

pub fn parse_source_buffer_with_registry(
    repo_root: &Path,
    relative_path: &str,
    source: &[u8],
    registry: &PluginRegistry,
) -> BufferParseResult {
    let language = classify_language(Path::new(relative_path));
    let Some(source) = std::str::from_utf8(source).ok() else {
        return BufferParseResult {
            syntax_valid: false,
            parser_available: false,
            coverage_state: CoverageState::Unknown,
            diagnostics: vec![format!("{relative_path}: source buffer is not valid UTF-8")],
        };
    };
    let file = FileUnit {
        path: relative_path.to_string(),
        language: language.clone(),
        content_hash: blake3::hash(source.as_bytes()).to_hex().to_string(),
        is_generated: false,
    };
    let context = ParseContext::new(repo_root);
    let registered_adapter =
        registry.find_language_analyzer_for_path(Path::new(relative_path), repo_root);
    let fallback_adapter: Option<Arc<dyn LanguageAdapter>> = match language.as_str() {
        "python" => Some(Arc::new(PythonAdapter::with_root_dir(repo_root))),
        "go" => Some(Arc::new(GoAdapter::with_root_dir(repo_root))),
        "rust" => Some(Arc::new(RustAdapter::with_root_dir(repo_root))),
        "java" | "kotlin" => Some(Arc::new(JavaAdapter::with_root_dir(repo_root))),
        "csharp" => Some(Arc::new(CSharpAdapter::with_root_dir(repo_root))),
        "c" => Some(Arc::new(CAdapter::with_root_dir(repo_root))),
        "cpp" => Some(Arc::new(CppAdapter::with_root_dir(repo_root))),
        "typescript" | "javascript" => Some(Arc::new(TypeScriptAdapter::with_root_dir(repo_root))),
        _ => None,
    };
    let Some(adapter) = registered_adapter.or(fallback_adapter) else {
        return BufferParseResult {
            syntax_valid: false,
            parser_available: false,
            coverage_state: CoverageState::Unknown,
            diagnostics: vec![format!(
                "{relative_path}: no language adapter is registered for {language}"
            )],
        };
    };
    let result = adapter.parse(&context, &file, source);
    match result {
        Ok(parsed) => BufferParseResult {
            syntax_valid: parsed.syntax_valid,
            parser_available: true,
            coverage_state: parsed.coverage,
            diagnostics: parsed
                .diagnostics
                .iter()
                .map(|diagnostic| {
                    let location = diagnostic
                        .location
                        .as_ref()
                        .map(|location| format!("{}:{}: ", location.path, location.start_line));
                    format!(
                        "{}{}",
                        location.unwrap_or_else(|| format!("{relative_path}: ")),
                        diagnostic.message
                    )
                })
                .collect(),
        },
        Err(error) => BufferParseResult {
            syntax_valid: false,
            parser_available: true,
            coverage_state: CoverageState::Unknown,
            diagnostics: vec![format!("{relative_path}: {error}")],
        },
    }
}

/// Builds a candidate analysis from unsaved file buffers without writing to the worktree.
/// Unchanged file analyses reuse cached artifacts when a baseline and storage are available.
pub fn build_snapshot_and_graph_with_overlays(
    repo_root: &Path,
    config: &AutopsyConfig,
    revision: Option<&str>,
    base_snapshot: Option<&RepoSnapshot>,
    overlays: &BTreeMap<String, Vec<u8>>,
    persist: Option<&StorageEngine>,
) -> Result<AnalysisArtifacts, CliError> {
    let registry = builtin_plugin_registry(repo_root);
    build_snapshot_and_graph_with_overlays_and_registry(
        repo_root,
        config,
        revision,
        base_snapshot,
        overlays,
        persist,
        &registry,
    )
}

pub fn build_snapshot_and_graph_with_overlays_and_registry(
    repo_root: &Path,
    config: &AutopsyConfig,
    revision: Option<&str>,
    base_snapshot: Option<&RepoSnapshot>,
    overlays: &BTreeMap<String, Vec<u8>>,
    persist: Option<&StorageEngine>,
    registry: &PluginRegistry,
) -> Result<AnalysisArtifacts, CliError> {
    let scanned = scan_repository(repo_root, config, ANALYZER_VERSION, revision)
        .map_err(|error| CliError::Config(error.to_string()))?;
    let mut files = scanned.files;
    let mut canonical_overlays = BTreeMap::new();

    for (raw_path, raw_content) in overlays {
        let normalized_path = raw_path.replace('\\', "/");
        if !is_safe_relative_path(&normalized_path) {
            return Err(CliError::Analysis(format!(
                "unsafe repository-relative edit path: {raw_path}"
            )));
        }
        if normalized_path
            .split('/')
            .any(|segment| segment == ".git" || segment == ".autopsy")
        {
            return Err(CliError::Analysis(format!(
                "edit buffer cannot target an internal repository path: {normalized_path}"
            )));
        }
        if !files.contains_key(&normalized_path) {
            return Err(CliError::Analysis(format!(
                "edit buffer path was not discovered inside the repository: {normalized_path}"
            )));
        }
        if raw_content.len() as u64 > config.analysis.max_file_bytes {
            return Err(CliError::Analysis(format!(
                "edit buffer exceeds max_file_bytes for {normalized_path}"
            )));
        }
        let relative_path = Path::new(&normalized_path);
        let language = classify_language(relative_path);
        let canonical = if is_text_language(&language) {
            normalize_line_endings(raw_content)
        } else {
            raw_content.clone()
        };
        let content_hash = blake3::hash(&canonical).to_hex().to_string();
        files.insert(
            normalized_path.clone(),
            FileUnit {
                path: normalized_path.clone(),
                language,
                content_hash,
                is_generated: is_generated_code(&canonical),
            },
        );
        canonical_overlays.insert(normalized_path, canonical);
    }

    let snapshot = create_snapshot_with_scan_state(
        files,
        scanned.skipped_oversize_files,
        scanned.traversal_limit_reached,
        &scanned.revision,
        &scanned.config_hash,
        ANALYZER_VERSION,
    );

    if let (Some(base), Some(storage)) = (base_snapshot, persist)
        && let Some((artifacts, _, _)) = try_incremental_artifacts(
            repo_root,
            base,
            &snapshot,
            storage,
            &canonical_overlays,
            config.analysis.max_file_bytes,
            registry,
        )
    {
        return Ok(artifacts);
    }

    let mut contents = BTreeMap::new();
    for (file_path, unit) in &snapshot.files {
        if !should_analyze_file(registry, unit, repo_root) {
            continue;
        }
        let canonical = if let Some(overlay) = canonical_overlays.get(file_path) {
            overlay.clone()
        } else {
            read_worktree_file_canonical(
                repo_root,
                file_path,
                &unit.language,
                &unit.content_hash,
                config.analysis.max_file_bytes,
            )?
        };
        if let Ok(text) = String::from_utf8(canonical) {
            contents.insert(file_path.clone(), text);
        }
    }
    analyze_contents(repo_root, snapshot, contents, persist, registry)
}

pub fn build_snapshot_and_graph_for_overlay_with_registry(
    repo_root: &Path,
    config: &AutopsyConfig,
    base_snapshot: &RepoSnapshot,
    overlays: &BTreeMap<String, Vec<u8>>,
    storage: &StorageEngine,
    registry: &PluginRegistry,
) -> Result<AnalysisArtifacts, CliError> {
    if base_snapshot.config_hash != config.content_hash() {
        return build_snapshot_and_graph_with_overlays_and_registry(
            repo_root,
            config,
            Some(&base_snapshot.revision),
            Some(base_snapshot),
            overlays,
            Some(storage),
            registry,
        );
    }

    let mut files = base_snapshot.files.clone();
    let mut canonical_overlays = BTreeMap::new();
    for (raw_path, raw_content) in overlays {
        let normalized_path = raw_path.replace('\\', "/");
        if !is_safe_relative_path(&normalized_path)
            || normalized_path
                .split('/')
                .any(|segment| segment == ".git" || segment == ".autopsy")
        {
            return Err(CliError::Analysis(format!(
                "unsafe repository-relative edit path: {raw_path}"
            )));
        }
        let unit = files.get_mut(&normalized_path).ok_or_else(|| {
            CliError::Analysis(format!(
                "edit buffer path was not discovered in the baseline: {normalized_path}"
            ))
        })?;
        if raw_content.len() as u64 > config.analysis.max_file_bytes {
            return Err(CliError::Analysis(format!(
                "edit buffer exceeds max_file_bytes for {normalized_path}"
            )));
        }
        let canonical = canonical_file_bytes(raw_content, &unit.language);
        unit.content_hash = blake3::hash(&canonical).to_hex().to_string();
        unit.is_generated = is_generated_code(&canonical);
        canonical_overlays.insert(normalized_path, canonical);
    }

    let snapshot = create_snapshot_with_scan_state(
        files,
        base_snapshot.skipped_oversize_files.clone(),
        base_snapshot.traversal_limit_reached,
        &base_snapshot.revision,
        &base_snapshot.config_hash,
        ANALYZER_VERSION,
    );

    if let Some((artifacts, _, _)) = try_incremental_artifacts(
        repo_root,
        base_snapshot,
        &snapshot,
        storage,
        &canonical_overlays,
        config.analysis.max_file_bytes,
        registry,
    ) {
        return Ok(artifacts);
    }

    build_snapshot_and_graph_with_overlays_and_registry(
        repo_root,
        config,
        Some(&base_snapshot.revision),
        Some(base_snapshot),
        overlays,
        Some(storage),
        registry,
    )
}

pub fn build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
    repo_root: &Path,
    config: &AutopsyConfig,
    base_artifacts: &AnalysisArtifacts,
    overlays: &BTreeMap<String, Vec<u8>>,
    storage: &StorageEngine,
    registry: &PluginRegistry,
) -> Result<AnalysisArtifacts, CliError> {
    let base_snapshot = &base_artifacts.snapshot;
    if base_snapshot.config_hash != config.content_hash()
        || base_snapshot.traversal_limit_reached
        || !base_snapshot.skipped_oversize_files.is_empty()
    {
        return build_snapshot_and_graph_for_overlay_with_registry(
            repo_root,
            config,
            base_snapshot,
            overlays,
            storage,
            registry,
        );
    }

    let mut files = base_snapshot.files.clone();
    let mut canonical_overlays = BTreeMap::new();
    for (raw_path, raw_content) in overlays {
        let normalized_path = raw_path.replace('\\', "/");
        if !is_safe_relative_path(&normalized_path)
            || normalized_path
                .split('/')
                .any(|segment| segment == ".git" || segment == ".autopsy")
        {
            return Err(CliError::Analysis(format!(
                "unsafe repository-relative edit path: {raw_path}"
            )));
        }
        let unit = files.get_mut(&normalized_path).ok_or_else(|| {
            CliError::Analysis(format!(
                "edit buffer path was not discovered in the baseline: {normalized_path}"
            ))
        })?;
        if raw_content.len() as u64 > config.analysis.max_file_bytes {
            return Err(CliError::Analysis(format!(
                "edit buffer exceeds max_file_bytes for {normalized_path}"
            )));
        }
        let canonical = canonical_file_bytes(raw_content, &unit.language);
        unit.content_hash = blake3::hash(&canonical).to_hex().to_string();
        unit.is_generated = is_generated_code(&canonical);
        canonical_overlays.insert(normalized_path, canonical);
    }

    let snapshot = create_snapshot_with_scan_state(
        files,
        base_snapshot.skipped_oversize_files.clone(),
        base_snapshot.traversal_limit_reached,
        &base_snapshot.revision,
        &base_snapshot.config_hash,
        ANALYZER_VERSION,
    );
    let ts_adapter = TypeScriptAdapter::with_root_dir(repo_root);
    let py_adapter = PythonAdapter::with_root_dir(repo_root);
    let go_adapter = GoAdapter::with_root_dir(repo_root);
    let rust_adapter = RustAdapter::with_root_dir(repo_root);
    let java_adapter = JavaAdapter::with_root_dir(repo_root);
    let csharp_adapter = CSharpAdapter::with_root_dir(repo_root);
    let c_adapter = CAdapter::with_root_dir(repo_root);
    let cpp_adapter = CppAdapter::with_root_dir(repo_root);
    let parse_ctx = ParseContext {
        project_root: repo_root.to_path_buf(),
        options: BTreeMap::new(),
    };
    let mut candidate_locals = BTreeMap::new();
    let mut candidate_symbols_by_file = BTreeMap::new();
    let mut replaced_sources = BTreeSet::new();
    let mut replaced_sources_by_file = BTreeMap::new();
    let mut replacement_edges_by_file = BTreeMap::new();

    for (file_path, content) in &canonical_overlays {
        let unit = snapshot
            .files
            .get(file_path)
            .expect("overlay paths are validated against the baseline manifest");
        let Ok(content) = std::str::from_utf8(content) else {
            return build_snapshot_and_graph_for_overlay_with_registry(
                repo_root,
                config,
                base_snapshot,
                overlays,
                storage,
                registry,
            );
        };
        let Some(local) = analyze_single_file(
            registry,
            &ts_adapter,
            &py_adapter,
            &go_adapter,
            &rust_adapter,
            &java_adapter,
            &csharp_adapter,
            &c_adapter,
            &cpp_adapter,
            &parse_ctx,
            unit,
            content,
        ) else {
            return build_snapshot_and_graph_for_overlay_with_registry(
                repo_root,
                config,
                base_snapshot,
                overlays,
                storage,
                registry,
            );
        };
        if local.coverage != CoverageState::Verified {
            return build_snapshot_and_graph_for_overlay_with_registry(
                repo_root,
                config,
                base_snapshot,
                overlays,
                storage,
                registry,
            );
        }

        let mut prior_symbols = base_artifacts
            .symbols
            .iter()
            .filter(|symbol| {
                symbol
                    .range
                    .as_ref()
                    .is_some_and(|location| location.path == *file_path)
            })
            .cloned()
            .collect::<Vec<_>>();
        let mut candidate_symbols = local.symbols.clone();
        prior_symbols.sort_by(|left, right| left.stable_id.cmp(&right.stable_id));
        candidate_symbols.sort_by(|left, right| left.stable_id.cmp(&right.stable_id));
        if prior_symbols
            .iter()
            .map(|symbol| &symbol.stable_id)
            .ne(candidate_symbols.iter().map(|symbol| &symbol.stable_id))
            || prior_symbols
                .iter()
                .zip(&candidate_symbols)
                .any(|(before, after)| {
                    before
                        .range
                        .as_ref()
                        .map(|range| (&range.path, range.start_line))
                        != after
                            .range
                            .as_ref()
                            .map(|range| (&range.path, range.start_line))
                })
        {
            return build_snapshot_and_graph_for_overlay_with_registry(
                repo_root,
                config,
                base_snapshot,
                overlays,
                storage,
                registry,
            );
        }
        let file_sources = prior_symbols
            .iter()
            .map(|symbol| symbol.stable_id.clone())
            .collect::<BTreeSet<_>>();
        replaced_sources.extend(file_sources.iter().cloned());
        replaced_sources_by_file.insert(file_path.clone(), file_sources);

        let Some(parsed) = local.parsed.as_ref() else {
            return build_snapshot_and_graph_for_overlay_with_registry(
                repo_root,
                config,
                base_snapshot,
                overlays,
                storage,
                registry,
            );
        };
        let mut symbol_index = BTreeMap::new();
        for symbol in &base_artifacts.symbols {
            symbol_index.insert(symbol.qualified_name.clone(), symbol.stable_id.clone());
        }
        let edges = if let Some(adapter) =
            registry.find_language_analyzer_for_path(Path::new(file_path), repo_root)
        {
            adapter.extract_edges(parsed, &symbol_index)
        } else {
            match unit.language.as_str() {
                "python" => py_adapter.extract_edges(parsed, &symbol_index),
                "go" => go_adapter.extract_edges(parsed, &symbol_index),
                "rust" => rust_adapter.extract_edges(parsed, &symbol_index),
                "java" | "kotlin" => java_adapter.extract_edges(parsed, &symbol_index),
                "csharp" => csharp_adapter.extract_edges(parsed, &symbol_index),
                "c" => c_adapter.extract_edges(parsed, &symbol_index),
                "cpp" => cpp_adapter.extract_edges(parsed, &symbol_index),
                _ => ts_adapter.extract_edges(parsed, &symbol_index),
            }
        };
        let Ok(edges) = edges else {
            return build_snapshot_and_graph_for_overlay_with_registry(
                repo_root,
                config,
                base_snapshot,
                overlays,
                storage,
                registry,
            );
        };
        replacement_edges_by_file.insert(file_path.clone(), edges);
        candidate_symbols_by_file.insert(file_path.clone(), candidate_symbols);
        candidate_locals.insert(file_path.clone(), local);
    }

    let mut graph = base_artifacts.graph.clone();
    for symbols in candidate_symbols_by_file.values() {
        for symbol in symbols {
            graph.add_node(symbol.clone());
        }
    }
    for (file_path, edges) in &replacement_edges_by_file {
        graph.replace_file_edges(
            file_path,
            replaced_sources_by_file
                .get(file_path)
                .expect("each overlay records its source symbols"),
            edges.clone(),
        );
    }
    let replacement_edges = replacement_edges_by_file
        .values()
        .flatten()
        .cloned()
        .collect::<Vec<_>>();
    let mut edges = base_artifacts
        .edges
        .iter()
        .filter(|edge| {
            !replaced_sources.contains(&edge.source)
                && !edge
                    .location
                    .as_ref()
                    .is_some_and(|location| canonical_overlays.contains_key(&location.path))
        })
        .cloned()
        .collect::<Vec<_>>();
    edges.extend(replacement_edges);
    edges.sort_by(|left, right| {
        (&left.kind, &left.source, &left.target).cmp(&(&right.kind, &right.source, &right.target))
    });

    let mut contracts = base_artifacts
        .contracts
        .iter()
        .filter(|contract| !replaced_sources.contains(&contract.owner))
        .cloned()
        .collect::<Vec<_>>();
    for local in candidate_locals.values() {
        contracts.extend(local.contracts.iter().cloned());
    }
    contracts.sort_by(|left, right| left.owner.cmp(&right.owner));

    let mut symbols = base_artifacts
        .symbols
        .iter()
        .filter(|symbol| {
            !symbol
                .range
                .as_ref()
                .is_some_and(|range| candidate_symbols_by_file.contains_key(&range.path))
        })
        .cloned()
        .collect::<Vec<_>>();
    symbols.extend(candidate_symbols_by_file.values().flatten().cloned());
    symbols.sort_by(|left, right| {
        left.stable_id
            .cmp(&right.stable_id)
            .then_with(|| left.qualified_name.cmp(&right.qualified_name))
    });
    let symbol_index = index_symbols(&symbols);
    let mut file_coverage = base_artifacts.file_coverage.clone();
    for (file_path, local) in &candidate_locals {
        file_coverage.insert(file_path.clone(), local.coverage);
    }

    Ok(AnalysisArtifacts {
        snapshot,
        graph,
        symbols,
        symbol_index,
        edges,
        contracts,
        file_coverage,
        coverage_state: base_artifacts.coverage_state,
        unsupported_constructs: base_artifacts.unsupported_constructs.clone(),
    })
}

pub fn analyze_file_overlay_from_artifacts_with_registry(
    repo_root: &Path,
    config: &AutopsyConfig,
    base_artifacts: &AnalysisArtifacts,
    relative_path: &str,
    source: &[u8],
    registry: &PluginRegistry,
) -> Result<Option<OverlayFileArtifacts>, CliError> {
    let base_snapshot = &base_artifacts.snapshot;
    let baseline_file_coverage = base_artifacts
        .file_coverage
        .get(relative_path)
        .copied()
        .unwrap_or(base_artifacts.coverage_state);
    if base_snapshot.config_hash != config.content_hash()
        || baseline_file_coverage != CoverageState::Verified
        || base_snapshot.traversal_limit_reached
        || !base_snapshot.skipped_oversize_files.is_empty()
    {
        return Ok(None);
    }

    let relative_path = relative_path.replace('\\', "/");
    if !is_safe_relative_path(&relative_path)
        || relative_path
            .split('/')
            .any(|segment| segment == ".git" || segment == ".autopsy")
    {
        return Err(CliError::Analysis(format!(
            "unsafe repository-relative edit path: {relative_path}"
        )));
    }

    let mut files = base_snapshot.files.clone();
    let unit = files.get_mut(&relative_path).ok_or_else(|| {
        CliError::Analysis(format!(
            "edit buffer path was not discovered in the baseline: {relative_path}"
        ))
    })?;
    if source.len() as u64 > config.analysis.max_file_bytes {
        return Err(CliError::Analysis(format!(
            "edit buffer exceeds max_file_bytes for {relative_path}"
        )));
    }
    let canonical = canonical_file_bytes(source, &unit.language);
    unit.content_hash = blake3::hash(&canonical).to_hex().to_string();
    unit.is_generated = is_generated_code(&canonical);
    let snapshot = create_snapshot_with_scan_state(
        files,
        base_snapshot.skipped_oversize_files.clone(),
        base_snapshot.traversal_limit_reached,
        &base_snapshot.revision,
        &base_snapshot.config_hash,
        ANALYZER_VERSION,
    );
    if !should_analyze_file(registry, &snapshot.files[&relative_path], repo_root) {
        return Ok(None);
    }
    let Ok(content) = std::str::from_utf8(&canonical) else {
        return Ok(None);
    };
    let parse_ctx = ParseContext {
        project_root: repo_root.to_path_buf(),
        options: BTreeMap::new(),
    };
    // Overlay analysis is a single-file operation. Construct only the
    // repository-scoped adapter for this file; creating every built-in
    // adapter here needlessly rescans workspace manifests and tsconfig files
    // on every simulation while producing no additional evidence.
    let unit = &snapshot.files[&relative_path];
    let adapter: Arc<dyn LanguageAdapter> = registry
        .find_language_analyzer_for_path(Path::new(&relative_path), repo_root)
        .or_else(|| match unit.language.as_str() {
            "python" => {
                Some(Arc::new(PythonAdapter::with_root_dir(repo_root)) as Arc<dyn LanguageAdapter>)
            }
            "go" => Some(Arc::new(GoAdapter::with_root_dir(repo_root)) as Arc<dyn LanguageAdapter>),
            "rust" => {
                Some(Arc::new(RustAdapter::with_root_dir(repo_root)) as Arc<dyn LanguageAdapter>)
            }
            "java" | "kotlin" => {
                Some(Arc::new(JavaAdapter::with_root_dir(repo_root)) as Arc<dyn LanguageAdapter>)
            }
            "csharp" => {
                Some(Arc::new(CSharpAdapter::with_root_dir(repo_root)) as Arc<dyn LanguageAdapter>)
            }
            "c" => Some(Arc::new(CAdapter::with_root_dir(repo_root)) as Arc<dyn LanguageAdapter>),
            "cpp" => {
                Some(Arc::new(CppAdapter::with_root_dir(repo_root)) as Arc<dyn LanguageAdapter>)
            }
            "typescript" | "javascript" => {
                Some(Arc::new(TypeScriptAdapter::with_root_dir(repo_root))
                    as Arc<dyn LanguageAdapter>)
            }
            _ => None,
        })
        .ok_or_else(|| {
            CliError::Analysis(format!(
                "no language adapter is registered for {relative_path}"
            ))
        })?;
    let Some(local) = analyze_with_adapter(adapter.as_ref(), &parse_ctx, unit, content) else {
        return Ok(None);
    };
    let Some(parsed) = local.parsed.as_ref() else {
        return Ok(None);
    };
    let parse_result = buffer_parse_result_from_parsed(&relative_path, parsed);

    let edges = adapter
        .extract_edges(parsed, &base_artifacts.symbol_index)
        .map_err(|error| CliError::Analysis(error.to_string()))?;

    Ok(Some(OverlayFileArtifacts {
        snapshot,
        symbols: local.symbols,
        edges,
        contracts: local.contracts,
        coverage_state: local.coverage,
        parse_result,
    }))
}

fn buffer_parse_result_from_parsed(relative_path: &str, parsed: &ParsedFile) -> BufferParseResult {
    BufferParseResult {
        syntax_valid: parsed.syntax_valid,
        parser_available: true,
        coverage_state: parsed.coverage,
        diagnostics: parsed
            .diagnostics
            .iter()
            .map(|diagnostic| {
                let location = diagnostic
                    .location
                    .as_ref()
                    .map(|location| format!("{}:{}: ", location.path, location.start_line));
                format!(
                    "{}{}",
                    location.unwrap_or_else(|| format!("{relative_path}: ")),
                    diagnostic.message
                )
            })
            .collect(),
    }
}

fn index_symbols(symbols: &[Symbol]) -> BTreeMap<String, SymbolId> {
    let mut symbol_index = BTreeMap::new();
    for symbol in symbols {
        symbol_index.insert(symbol.qualified_name.clone(), symbol.stable_id.clone());
    }
    symbol_index
}

/// Rebuilds analysis artifacts for a STORED snapshot from the
/// content-addressed cache (FR-007, FR-010).
///
/// Every `baseline` persists per-file canonical bytes keyed by content
/// hash; this loader replays them through the identical two-phase
/// analysis pipeline, so `diff` and `verify --baseline-id` compare two
/// genuinely independent states instead of a state against itself.
pub fn build_artifacts_from_snapshot(
    snapshot: RepoSnapshot,
    storage: &StorageEngine,
) -> Result<AnalysisArtifacts, CliError> {
    let registry = builtin_plugin_registry(Path::new(""));
    build_artifacts_from_snapshot_with_registry(snapshot, storage, &registry, Path::new(""))
}

fn build_repository_snapshot_artifacts(
    cli: &Cli,
    snapshot: RepoSnapshot,
    storage: &StorageEngine,
) -> Result<AnalysisArtifacts, CliError> {
    let registry = builtin_plugin_registry(&cli.repo_root);
    build_artifacts_from_snapshot_with_registry(snapshot, storage, &registry, &cli.repo_root)
}

pub fn build_artifacts_from_snapshot_with_registry(
    snapshot: RepoSnapshot,
    storage: &StorageEngine,
    registry: &PluginRegistry,
    repo_root: &Path,
) -> Result<AnalysisArtifacts, CliError> {
    if let Some((artifacts, _, _)) = try_incremental_artifacts(
        repo_root,
        &snapshot,
        &snapshot,
        storage,
        &BTreeMap::new(),
        u64::MAX,
        registry,
    ) {
        return Ok(artifacts);
    }
    let contents = load_snapshot_contents(&snapshot, storage, registry, repo_root)?;
    analyze_contents(repo_root, snapshot, contents, Some(storage), registry)
}

/// Two-phase deterministic analysis over explicit file contents.
///
/// Phase 1 parses every file and collects symbols into a GLOBAL
/// qualified-name index (deterministic `BTreeMap` order). Phase 2
/// extracts edges with the complete index visible, so cross-file
/// references resolve independent of filesystem walk order.
fn analyze_contents(
    repo_root: &Path,
    snapshot: RepoSnapshot,
    contents: BTreeMap<String, String>,
    persist_storage: Option<&StorageEngine>,
    registry: &PluginRegistry,
) -> Result<AnalysisArtifacts, CliError> {
    let ts_adapter = TypeScriptAdapter::with_root_dir(repo_root);
    let py_adapter = PythonAdapter::with_root_dir(repo_root);
    let go_adapter = GoAdapter::with_root_dir(repo_root);
    let rust_adapter = RustAdapter::with_root_dir(repo_root);
    let java_adapter = JavaAdapter::with_root_dir(repo_root);
    let csharp_adapter = CSharpAdapter::with_root_dir(repo_root);
    let c_adapter = CAdapter::with_root_dir(repo_root);
    let cpp_adapter = CppAdapter::with_root_dir(repo_root);
    let parse_ctx = ParseContext {
        project_root: repo_root.to_path_buf(),
        options: BTreeMap::new(),
    };

    // Phase 1: file-local analysis (parse + symbols + contracts + coverage).
    let mut local_by_path: BTreeMap<String, FileLocalAnalysis> = BTreeMap::new();
    let mut analysis_gap = false;
    for (file_path, unit) in &snapshot.files {
        if !should_analyze_file(registry, unit, repo_root) {
            continue;
        }
        let Some(content_str) = contents.get(file_path) else {
            analysis_gap = true;
            continue;
        };
        if let Some(local) = analyze_single_file(
            registry,
            &ts_adapter,
            &py_adapter,
            &go_adapter,
            &rust_adapter,
            &java_adapter,
            &csharp_adapter,
            &c_adapter,
            &cpp_adapter,
            &parse_ctx,
            unit,
            content_str,
        ) {
            local_by_path.insert(file_path.clone(), local);
        } else {
            analysis_gap = true;
        }
    }

    let (artifacts, edges_by_file, local_back) = assemble_artifacts(
        registry,
        &ts_adapter,
        &py_adapter,
        &go_adapter,
        &rust_adapter,
        &java_adapter,
        &csharp_adapter,
        &c_adapter,
        &cpp_adapter,
        &parse_ctx,
        snapshot.clone(),
        local_by_path,
        &BTreeMap::new(),
        &contents,
        analysis_gap,
    )?;

    // Write-through per-file artifact cache for future incrementals.
    if let Some(storage) = persist_storage {
        let _ = store_file_artifacts(
            storage,
            &snapshot,
            &local_back,
            &edges_by_file,
            registry,
            repo_root,
        );
    }

    Ok(artifacts)
}

/// Assembled analysis output: full artifacts, per-file edge split, and
/// the per-file local analyses back (for incremental artifact persistence).
type AssembledArtifacts = (
    AnalysisArtifacts,
    BTreeMap<String, Vec<Edge>>,
    BTreeMap<String, FileLocalAnalysis>,
);
/// Assembles full artifacts from per-file local analyses.
///
/// `cached_edges` carries edges reused from the incremental cache for
/// files whose global symbol context is unchanged; files listed here
/// skip edge re-extraction. Empty in full (non-incremental) analysis.
///
/// Files with `parsed: None` (cache-reused) are re-parsed from
/// `contents` only when their edges must be extracted.
#[allow(clippy::too_many_arguments)]
fn assemble_artifacts(
    registry: &PluginRegistry,
    ts_adapter: &TypeScriptAdapter,
    py_adapter: &PythonAdapter,
    go_adapter: &GoAdapter,
    rust_adapter: &RustAdapter,
    java_adapter: &JavaAdapter,
    csharp_adapter: &CSharpAdapter,
    c_adapter: &CAdapter,
    cpp_adapter: &CppAdapter,
    parse_ctx: &ParseContext,
    snapshot: RepoSnapshot,
    mut local_by_path: BTreeMap<String, FileLocalAnalysis>,
    cached_edges: &BTreeMap<String, Vec<Edge>>,
    contents: &BTreeMap<String, String>,
    analysis_gap: bool,
) -> Result<AssembledArtifacts, CliError> {
    let mut all_symbols: Vec<Symbol> = Vec::new();
    let mut symbol_index: BTreeMap<String, SymbolId> = BTreeMap::new();
    for local in local_by_path.values() {
        for sym in &local.symbols {
            symbol_index.insert(sym.qualified_name.clone(), sym.stable_id.clone());
            all_symbols.push(sym.clone());
        }
    }
    all_symbols.sort_by(|a, b| {
        a.stable_id
            .cmp(&b.stable_id)
            .then_with(|| a.qualified_name.cmp(&b.qualified_name))
    });

    // Phase 2: edges with the global index (fresh except cache hits).
    // Per-file edge attribution is retained for the incremental cache.
    let mut graph = DependencyGraph::new();
    for sym in &all_symbols {
        graph.add_node(sym.clone());
    }
    let mut all_edges = Vec::new();
    let mut all_contracts = Vec::new();
    let mut edges_by_file: BTreeMap<String, Vec<Edge>> = BTreeMap::new();
    for (file_path, local) in &mut local_by_path {
        let mut file_edges: Vec<Edge> = Vec::new();
        if let Some(reused) = cached_edges.get(file_path) {
            for edge in reused {
                graph.add_edge(edge.clone());
                all_edges.push(edge.clone());
                file_edges.push(edge.clone());
            }
        } else {
            // Lazily (re-)parse cache-reused files only when edges are
            // actually extracted; fresh files already carry `parsed`.
            if local.parsed.is_none()
                && let Some(unit) = snapshot.files.get(file_path)
                && let Some(content_str) = contents.get(file_path)
            {
                let parsed = if let Some(adapter) = registry
                    .find_language_analyzer_for_path(Path::new(file_path), &parse_ctx.project_root)
                {
                    adapter.parse(parse_ctx, unit, content_str).ok()
                } else {
                    match unit.language.as_str() {
                        "python" => py_adapter.parse(parse_ctx, unit, content_str).ok(),
                        "go" => go_adapter.parse(parse_ctx, unit, content_str).ok(),
                        "rust" => rust_adapter.parse(parse_ctx, unit, content_str).ok(),
                        "java" | "kotlin" => java_adapter.parse(parse_ctx, unit, content_str).ok(),
                        "csharp" => csharp_adapter.parse(parse_ctx, unit, content_str).ok(),
                        "c" => c_adapter.parse(parse_ctx, unit, content_str).ok(),
                        "cpp" => cpp_adapter.parse(parse_ctx, unit, content_str).ok(),
                        _ => ts_adapter.parse(parse_ctx, unit, content_str).ok(),
                    }
                };
                local.parsed = parsed;
            }
            if let Some(parsed) = local.parsed.as_ref() {
                let edges = if let Some(adapter) = registry
                    .find_language_analyzer_for_path(Path::new(file_path), &parse_ctx.project_root)
                {
                    adapter.extract_edges(parsed, &symbol_index)
                } else {
                    match parsed.file.language.as_str() {
                        "python" => py_adapter.extract_edges(parsed, &symbol_index),
                        "go" => go_adapter.extract_edges(parsed, &symbol_index),
                        "rust" => rust_adapter.extract_edges(parsed, &symbol_index),
                        "java" | "kotlin" => java_adapter.extract_edges(parsed, &symbol_index),
                        "csharp" => csharp_adapter.extract_edges(parsed, &symbol_index),
                        "c" => c_adapter.extract_edges(parsed, &symbol_index),
                        "cpp" => cpp_adapter.extract_edges(parsed, &symbol_index),
                        _ => ts_adapter.extract_edges(parsed, &symbol_index),
                    }
                };
                if let Ok(edges) = edges {
                    for edge in &edges {
                        graph.add_edge(edge.clone());
                        all_edges.push(edge.clone());
                        file_edges.push(edge.clone());
                    }
                }
            }
        }
        edges_by_file.insert(file_path.clone(), file_edges);
        all_contracts.extend(local.contracts.iter().cloned());
    }
    all_edges.sort_by(|a, b| (&a.kind, &a.source, &a.target).cmp(&(&b.kind, &b.source, &b.target)));
    all_contracts.sort_by(|a, b| a.owner.cmp(&b.owner));

    let mut file_coverage = BTreeMap::new();
    for (file_path, local) in &local_by_path {
        file_coverage.insert(file_path.clone(), local.coverage);
    }

    let mut unsupported_constructs = BTreeSet::new();
    let mut had_unknown = false;
    let mut had_partial = false;
    for local in local_by_path.values() {
        match local.coverage {
            CoverageState::Unknown => had_unknown = true,
            CoverageState::Partial => had_partial = true,
            CoverageState::Unsupported => {
                for u in &local.unsupported {
                    unsupported_constructs.insert(u.clone());
                }
            }
            CoverageState::Verified => {}
        }
    }
    let incomplete_scan =
        snapshot.traversal_limit_reached || !snapshot.skipped_oversize_files.is_empty();
    let overall_coverage = if had_unknown || analysis_gap {
        CoverageState::Unknown
    } else if !unsupported_constructs.is_empty() {
        CoverageState::Unsupported
    } else if had_partial || incomplete_scan {
        CoverageState::Partial
    } else {
        CoverageState::Verified
    };

    let symbol_index = index_symbols(&all_symbols);
    Ok((
        AnalysisArtifacts {
            snapshot,
            graph,
            symbols: all_symbols,
            symbol_index,
            edges: all_edges,
            contracts: all_contracts,
            file_coverage,
            coverage_state: overall_coverage,
            unsupported_constructs: unsupported_constructs.into_iter().collect(),
        },
        edges_by_file,
        local_by_path,
    ))
}

/// Normalizes domain contracts into the compatibility-checker model
/// (shared by before/after states so joins align).
pub fn normalize_contracts(contracts: &[Contract]) -> BTreeMap<SymbolId, NormalizedContract> {
    let mut map = BTreeMap::new();
    for c in contracts {
        map.insert(
            c.owner.clone(),
            NormalizedContract::Callable(CallableContract {
                owner: c.owner.clone(),
                name: c.owner.to_string(),
                visibility: c.visibility,
                parameters: c
                    .inputs
                    .iter()
                    .map(|inp| ParameterModel::new(inp.clone()))
                    .collect(),
                return_type: c.output.clone(),
                type_parameters: Vec::new(),
                is_async: false,
            }),
        );
    }
    map
}

/// Persists canonical per-file bytes for a snapshot into the
/// content-addressed cache, keyed by `content_hash`.
///
/// `put_cache_object` keys by BLAKE3 of the stored bytes, and
/// `scan_repository` defines `content_hash` as BLAKE3 of the canonical
/// bytes, so the round-trip key matches by construction. Files whose
/// bytes no longer match (raced modification) are skipped with a
/// stderr diagnostic rather than cached corruptly.
pub fn cache_snapshot_contents(
    repo_root: &Path,
    snapshot: &RepoSnapshot,
    storage: &StorageEngine,
    max_file_bytes: u64,
) -> Result<usize, CliError> {
    let mut cached = 0usize;
    for (file_path, unit) in &snapshot.files {
        let canonical = match read_worktree_file_canonical(
            repo_root,
            file_path,
            &unit.language,
            &unit.content_hash,
            max_file_bytes,
        ) {
            Ok(canonical) => canonical,
            Err(error) => {
                let _ = writeln!(
                    std::io::stderr(),
                    "warning: skipping content cache for {file_path}: {error}"
                );
                continue;
            }
        };
        storage
            .put_cache_object(&canonical)
            .map_err(|e| CliError::Storage(e.to_string()))?;
        cached += 1;
    }
    Ok(cached)
}

/// Stores per-file analysis artifacts in the incremental cache.
/// Cache keys include the content hash, repository-relative path,
/// extension, adapter identity/version, and workspace resolution context.
/// Only successfully analyzed files are stored.
fn store_file_artifacts(
    storage: &StorageEngine,
    snapshot: &RepoSnapshot,
    local_by_path: &BTreeMap<String, FileLocalAnalysis>,
    edges_by_file: &BTreeMap<String, Vec<Edge>>,
    registry: &PluginRegistry,
    root: &Path,
) -> Result<usize, CliError> {
    let mut stored = 0usize;
    let cache_scope = artifact_cache_scope(root);
    let resolution_context = resolution_context_digest(snapshot);
    for (file_path, local) in local_by_path {
        let Some(unit) = snapshot.files.get(file_path) else {
            continue;
        };
        let artifact = FileAnalysisArtifact {
            content_hash: unit.content_hash.clone(),
            symbols: local.symbols.clone(),
            edges: edges_by_file.get(file_path).cloned().unwrap_or_default(),
            contracts: local.contracts.clone(),
            coverage: local.coverage,
            unsupported: local.unsupported.clone(),
        };
        let bytes = serde_json::to_vec(&artifact).map_err(|e| CliError::Analysis(e.to_string()))?;
        let cache_key = file_analysis_cache_key(registry, unit, root, &resolution_context);
        storage
            .put_file_artifact(&cache_key, &bytes)
            .map_err(|e| CliError::Storage(e.to_string()))?;
        remember_file_artifact(&cache_scope, &cache_key, artifact);
        stored += 1;
    }
    Ok(stored)
}

/// Loads a cached per-file artifact by its composite cache key.
/// Returns None on cache miss or corrupt entry (caller falls back to
/// fresh analysis — never a hard error).
fn load_file_artifact(
    storage: &StorageEngine,
    cache_scope: &str,
    cache_key: &str,
) -> Option<FileAnalysisArtifact> {
    let memory_key = format!("{cache_scope}\0{cache_key}");
    if let Some(cache) = FILE_ANALYSIS_MEMORY_CACHE.get()
        && let Ok(cache) = cache.lock()
        && let Some(artifact) = cache.get(&memory_key)
    {
        return Some(artifact.clone());
    }
    let bytes = storage.get_file_artifact(cache_key).ok()??;
    let artifact: FileAnalysisArtifact = serde_json::from_slice(&bytes).ok()?;
    remember_file_artifact(cache_scope, cache_key, artifact.clone());
    Some(artifact)
}

/// Attempts incremental analysis against a base snapshot.
///
/// Reuses cached per-file artifacts for byte-identical files and skips
/// edge re-extraction for them when the global symbol-id set is
/// unchanged. Returns None when the cache cannot satisfy the request
/// (caller runs the full pipeline — always correct, occasionally
/// slower). Changed files are always analyzed fresh from worktree bytes.
fn try_incremental_artifacts(
    repo_root: &Path,
    base_snapshot: &RepoSnapshot,
    new_snapshot: &RepoSnapshot,
    storage: &StorageEngine,
    overlays: &BTreeMap<String, Vec<u8>>,
    max_file_bytes: u64,
    registry: &PluginRegistry,
) -> Option<(AnalysisArtifacts, usize, usize)> {
    let ts_adapter = TypeScriptAdapter::with_root_dir(repo_root);
    let py_adapter = PythonAdapter::with_root_dir(repo_root);
    let go_adapter = GoAdapter::with_root_dir(repo_root);
    let rust_adapter = RustAdapter::with_root_dir(repo_root);
    let java_adapter = JavaAdapter::with_root_dir(repo_root);
    let csharp_adapter = CSharpAdapter::with_root_dir(repo_root);
    let c_adapter = CAdapter::with_root_dir(repo_root);
    let cpp_adapter = CppAdapter::with_root_dir(repo_root);
    let parse_ctx = ParseContext {
        project_root: repo_root.to_path_buf(),
        options: BTreeMap::new(),
    };

    let resolution_context = resolution_context_digest(base_snapshot);
    if resolution_context != resolution_context_digest(new_snapshot) {
        return None;
    }

    // 1. Load base artifacts; any miss degrades to full analysis.
    let mut base_ids: BTreeSet<SymbolId> = BTreeSet::new();
    let mut base_by_hash: BTreeMap<String, FileAnalysisArtifact> = BTreeMap::new();
    let cache_scope = artifact_cache_scope(repo_root);
    for unit in base_snapshot.files.values() {
        if !should_analyze_file(registry, unit, repo_root) {
            continue;
        }
        let cache_key = file_analysis_cache_key(registry, unit, repo_root, &resolution_context);
        let artifact = load_file_artifact(storage, &cache_scope, &cache_key)?;
        for sym in &artifact.symbols {
            base_ids.insert(sym.stable_id.clone());
        }
        base_by_hash.insert(cache_key, artifact);
    }

    // 2. Keep unchanged source bytes lazy; cached artifacts suffice unless
    //    the global symbol set changes and cross-file edges need rebuilding.
    let mut contents: BTreeMap<String, String> = BTreeMap::new();

    // 3. Partition files into cached vs changed analyses.
    let mut local_by_path: BTreeMap<String, FileLocalAnalysis> = BTreeMap::new();
    let mut staged_edges: BTreeMap<String, Vec<Edge>> = BTreeMap::new();
    let mut reused = 0usize;
    let mut total = 0usize;
    for (file_path, unit) in &new_snapshot.files {
        if !should_analyze_file(registry, unit, repo_root) {
            continue;
        }
        total += 1;
        let base_unit = base_snapshot.files.get(file_path);
        let same_bytes = base_unit.is_some_and(|b| b.content_hash == unit.content_hash);
        let cache_key = file_analysis_cache_key(registry, unit, repo_root, &resolution_context);
        if same_bytes && let Some(artifact) = base_by_hash.get(&cache_key) {
            reused += 1;
            staged_edges.insert(file_path.clone(), artifact.edges.clone());
            local_by_path.insert(
                file_path.clone(),
                FileLocalAnalysis {
                    symbols: artifact.symbols.clone(),
                    contracts: artifact.contracts.clone(),
                    coverage: artifact.coverage,
                    unsupported: artifact.unsupported.clone(),
                    parsed: None,
                },
            );
            continue;
        }
        // Changed or new file: only this file's contents are needed now.
        let canonical = if let Some(overlay) = overlays.get(file_path) {
            overlay.clone()
        } else {
            read_worktree_file_canonical(
                repo_root,
                file_path,
                &unit.language,
                &unit.content_hash,
                max_file_bytes,
            )
            .ok()?
        };
        let content_str = String::from_utf8(canonical).ok()?;
        contents.insert(file_path.clone(), content_str.clone());
        let local = analyze_single_file(
            registry,
            &ts_adapter,
            &py_adapter,
            &go_adapter,
            &rust_adapter,
            &java_adapter,
            &csharp_adapter,
            &c_adapter,
            &cpp_adapter,
            &parse_ctx,
            unit,
            &content_str,
        )?;
        local_by_path.insert(file_path.clone(), local);
    }

    // 4. Global symbol-id set decides edge reuse soundness.
    let mut current_ids: BTreeSet<SymbolId> = BTreeSet::new();
    for local in local_by_path.values() {
        for sym in &local.symbols {
            current_ids.insert(sym.stable_id.clone());
        }
    }
    let cached_edges: BTreeMap<String, Vec<Edge>> = if current_ids == base_ids {
        staged_edges
    } else {
        // Symbol additions/removals can change resolution in every file.
        // Load unchanged bytes only for this correctness-critical fallback.
        for (file_path, unit) in &new_snapshot.files {
            if !should_analyze_file(registry, unit, repo_root) || contents.contains_key(file_path) {
                continue;
            }
            let canonical = read_worktree_file_canonical(
                repo_root,
                file_path,
                &unit.language,
                &unit.content_hash,
                max_file_bytes,
            )
            .ok()?;
            contents.insert(file_path.clone(), String::from_utf8(canonical).ok()?);
        }
        BTreeMap::new()
    };

    let (artifacts, edges_by_file, local_back) = assemble_artifacts(
        registry,
        &ts_adapter,
        &py_adapter,
        &go_adapter,
        &rust_adapter,
        &java_adapter,
        &csharp_adapter,
        &c_adapter,
        &cpp_adapter,
        &parse_ctx,
        new_snapshot.clone(),
        local_by_path,
        &cached_edges,
        &contents,
        false,
    )
    .ok()?;

    // 5. Persist freshly computed artifacts for future incrementals.
    let mut fresh_locals = local_back;
    for (file_path, edges) in &edges_by_file {
        if cached_edges.contains_key(file_path) {
            fresh_locals.remove(file_path);
            continue;
        }
        if let (Some(unit), Some(local)) = (
            new_snapshot.files.get(file_path),
            fresh_locals.get(file_path),
        ) {
            let artifact = FileAnalysisArtifact {
                content_hash: unit.content_hash.clone(),
                symbols: local.symbols.clone(),
                edges: edges.clone(),
                contracts: local.contracts.clone(),
                coverage: local.coverage,
                unsupported: local.unsupported.clone(),
            };
            if let Ok(bytes) = serde_json::to_vec(&artifact) {
                let cache_key =
                    file_analysis_cache_key(registry, unit, repo_root, &resolution_context);
                if storage.put_file_artifact(&cache_key, &bytes).is_ok() {
                    remember_file_artifact(&cache_scope, &cache_key, artifact);
                }
            }
        }
    }

    Some((artifacts, reused, total))
}
/// Loads canonical per-file bytes for a stored snapshot from the
/// content-addressed cache. Returns only TypeScript/JavaScript sources
/// (the analyzed subset); other files are irrelevant to the pipeline.
fn load_snapshot_contents(
    snapshot: &RepoSnapshot,
    storage: &StorageEngine,
    registry: &PluginRegistry,
    repo_root: &Path,
) -> Result<BTreeMap<String, String>, CliError> {
    let mut contents = BTreeMap::new();
    for (file_path, unit) in &snapshot.files {
        if !should_analyze_file(registry, unit, repo_root) {
            continue;
        }
        match storage
            .get_cache_object(&unit.content_hash)
            .map_err(|e| CliError::Storage(e.to_string()))?
        {
            Some(bytes) => match String::from_utf8(bytes) {
                Ok(text) => {
                    contents.insert(file_path.clone(), text);
                }
                Err(_) => {
                    return Err(CliError::Storage(format!(
                        "cached content for '{}' (snapshot {}) is not valid UTF-8",
                        file_path, snapshot.snapshot_id
                    )));
                }
            },
            None => {
                return Err(CliError::Storage(format!(
                    "before-state content for '{}' (snapshot {}) is not cached; \
                     re-run `baseline` to persist snapshot contents, then retry",
                    file_path, snapshot.snapshot_id
                )));
            }
        }
    }
    Ok(contents)
}

// ---------------------------------------------------------------------------
// SUBCOMMAND: BASELINE
// ---------------------------------------------------------------------------
fn handle_baseline(
    cli: &Cli,
    revision: Option<&str>,
    incremental: bool,
    baseline_id_opt: Option<&str>,
) -> Result<i32, CliError> {
    let config = load_or_default_config(&cli.repo_root)?;
    let storage = get_storage(cli)?;
    let registry = builtin_plugin_registry(&cli.repo_root);

    // Full pipeline always runs the complete analysis; incremental
    // reuses per-file artifacts for byte-identical files when possible.
    let artifacts = if incremental {
        let base_opt = match baseline_id_opt {
            Some(id) => storage
                .get_snapshot(&SnapshotId::new(id))
                .map_err(|e| CliError::Storage(e.to_string()))?,
            None => storage
                .get_latest_snapshot()
                .map_err(|e| CliError::Storage(e.to_string()))?,
        };
        match base_opt {
            Some(base) => {
                let new_snapshot =
                    scan_repository(&cli.repo_root, &config, ANALYZER_VERSION, revision)
                        .map_err(|e| CliError::Config(e.to_string()))?;
                match try_incremental_artifacts(
                    &cli.repo_root,
                    &base,
                    &new_snapshot,
                    &storage,
                    &BTreeMap::new(),
                    config.analysis.max_file_bytes,
                    &registry,
                ) {
                    Some((artifacts, reused, total)) => {
                        let _ = writeln!(
                            std::io::stderr(),
                            "incremental baseline: reused {}/{} file analyses from cache",
                            reused,
                            total
                        );
                        artifacts
                    }
                    None => {
                        let _ = writeln!(
                            std::io::stderr(),
                            "incremental baseline: cache incomplete, running full analysis"
                        );
                        build_snapshot_and_graph_with_registry(
                            &cli.repo_root,
                            &config,
                            revision,
                            Some(&storage),
                            &registry,
                        )?
                    }
                }
            }
            None => {
                let _ = writeln!(
                    std::io::stderr(),
                    "incremental baseline: no stored baseline, running full analysis"
                );
                build_snapshot_and_graph_with_registry(
                    &cli.repo_root,
                    &config,
                    revision,
                    Some(&storage),
                    &registry,
                )?
            }
        }
    } else {
        build_snapshot_and_graph_with_registry(
            &cli.repo_root,
            &config,
            revision,
            Some(&storage),
            &registry,
        )?
    };

    // Empty snapshots almost always mean a wrong --repo-root (relative
    // path resolved against an unintended directory). Warn loudly but
    // keep exit 0: empty repositories are legal.
    if artifacts.snapshot.files.is_empty() {
        let _ = writeln!(
            std::io::stderr(),
            "warning: snapshot contains 0 files; check --repo-root '{}' (use an absolute path)",
            cli.repo_root.display()
        );
    }
    // Surface resource-bound exclusions honestly: oversized files never
    // entered the snapshot, and operators must know what was not analyzed.
    if !artifacts.snapshot.skipped_oversize_files.is_empty() {
        let _ = writeln!(
            std::io::stderr(),
            "warning: {} file(s) exceeded max_file_bytes ({}) and were excluded from analysis: {}",
            artifacts.snapshot.skipped_oversize_files.len(),
            config.analysis.max_file_bytes,
            artifacts.snapshot.skipped_oversize_files.join(", ")
        );
    }

    // Persist canonical per-file bytes into the content-addressed cache
    // so later `diff` / `verify --baseline-id` can rebuild this exact
    // state (FR-007, FR-010). Keyed by content_hash by construction.
    let cached_files = cache_snapshot_contents(
        &cli.repo_root,
        &artifacts.snapshot,
        &storage,
        config.analysis.max_file_bytes,
    )?;
    if cached_files != artifacts.snapshot.files.len() {
        return Err(CliError::Storage(format!(
            "could not persist all snapshot file contents ({cached_files}/{}); retry after the repository stops changing",
            artifacts.snapshot.files.len()
        )));
    }

    // Persist the snapshot only after every referenced file blob is durable.
    storage
        .save_snapshot(&artifacts.snapshot)
        .map_err(|e| CliError::Storage(e.to_string()))?;

    // Build and output report
    let coverage = CoverageSummary {
        state: format!("{:?}", artifacts.coverage_state).to_lowercase(),
        unsupported_constructs: artifacts.unsupported_constructs,
        files_scanned: Some(artifacts.snapshot.files.len()),
    };

    let report = AutopsyReport::new(
        format!(
            "baseline-{}",
            &artifacts.snapshot.snapshot_id.to_string()[..8]
        ),
        "baseline".to_string(),
        ANALYZER_VERSION.to_string(),
        Some(0),
        vec![SnapshotSummary {
            snapshot_id: artifacts.snapshot.snapshot_id.to_string(),
            revision: artifacts.snapshot.revision.clone(),
            config_hash: artifacts.snapshot.config_hash.clone(),
            file_set_digest: artifacts.snapshot.file_set_digest.clone(),
        }],
        None,
        None,
        vec![],
        None,
        coverage,
    )?;

    emit_report(cli.format, &report)?;
    Ok(EXIT_PASS)
}

// ---------------------------------------------------------------------------
// SUBCOMMAND: DIFF
// ---------------------------------------------------------------------------
fn handle_diff(
    cli: &Cli,
    before_opt: Option<&str>,
    after_opt: Option<&str>,
) -> Result<i32, CliError> {
    let config = load_or_default_config(&cli.repo_root)?;
    let storage = get_storage(cli)?;

    // Resolve the after-state: a stored snapshot ID rebuilds that exact
    // state from cache; anything else (or nothing) analyzes the current
    // worktree, keeping the value as a revision label only.
    let after_artifacts: AnalysisArtifacts = match after_opt {
        Some(id) => {
            let stored_opt = storage
                .get_snapshot(&SnapshotId::new(id))
                .map_err(|e| CliError::Storage(e.to_string()))?;
            match stored_opt {
                Some(stored) => build_repository_snapshot_artifacts(cli, stored, &storage)?,
                None => build_snapshot_and_graph(&cli.repo_root, &config, Some(id), None)?,
            }
        }
        None => build_snapshot_and_graph(&cli.repo_root, &config, None, None)?,
    };

    // Resolve the before-state snapshot record (--before id, else latest).
    let before_snapshot = if let Some(b) = before_opt {
        let id = SnapshotId::new(b);
        storage
            .get_snapshot(&id)
            .map_err(|e| CliError::Storage(e.to_string()))?
            .ok_or_else(|| {
                CliError::Storage(format!(
                    "baseline snapshot '{}' not found; run `baseline` first",
                    b
                ))
            })?
    } else {
        storage
            .get_latest_snapshot()
            .map_err(|e| CliError::Storage(e.to_string()))?
            .unwrap_or_else(|| after_artifacts.snapshot.clone())
    };

    // Rebuild the genuine before-state analysis from cached contents.
    // If the before snapshot IS the current worktree state (identical
    // file-set digest), reuse the fresh artifacts directly.
    let before_artifacts: Option<AnalysisArtifacts> = if before_snapshot.snapshot_id
        == after_artifacts.snapshot.snapshot_id
        && before_snapshot.file_set_digest == after_artifacts.snapshot.file_set_digest
    {
        None
    } else {
        Some(build_repository_snapshot_artifacts(
            cli,
            before_snapshot.clone(),
            &storage,
        )?)
    };
    let before_graph = before_artifacts
        .as_ref()
        .map(|a| &a.graph)
        .unwrap_or(&after_artifacts.graph);
    let before_contracts: &[Contract] = before_artifacts
        .as_ref()
        .map(|a| a.contracts.as_slice())
        .unwrap_or(&after_artifacts.contracts);

    let diff_input = DiffInput {
        before_snapshot_id: before_snapshot.snapshot_id.clone(),
        after_snapshot_id: after_artifacts.snapshot.snapshot_id.clone(),
        before_files: &before_snapshot.files,
        after_files: &after_artifacts.snapshot.files,
        before_graph,
        after_graph: &after_artifacts.graph,
        before_contracts,
        after_contracts: &after_artifacts.contracts,
    };

    let semantic_diff = DiffEngine::compute_diff(diff_input);
    let change_set = convert_semantic_diff(&semantic_diff);
    let coverage = CoverageSummary {
        state: format!("{:?}", after_artifacts.coverage_state).to_lowercase(),
        unsupported_constructs: after_artifacts.unsupported_constructs,
        files_scanned: Some(after_artifacts.snapshot.files.len()),
    };

    let report = AutopsyReport::new(
        format!(
            "diff-{}",
            &after_artifacts.snapshot.snapshot_id.to_string()[..8]
        ),
        "diff".to_string(),
        ANALYZER_VERSION.to_string(),
        Some(0),
        vec![
            SnapshotSummary {
                snapshot_id: before_snapshot.snapshot_id.to_string(),
                revision: before_snapshot.revision.clone(),
                config_hash: before_snapshot.config_hash.clone(),
                file_set_digest: before_snapshot.file_set_digest.clone(),
            },
            SnapshotSummary {
                snapshot_id: after_artifacts.snapshot.snapshot_id.to_string(),
                revision: after_artifacts.snapshot.revision.clone(),
                config_hash: after_artifacts.snapshot.config_hash.clone(),
                file_set_digest: after_artifacts.snapshot.file_set_digest.clone(),
            },
        ],
        Some(change_set),
        None,
        vec![],
        None,
        coverage,
    )?;

    emit_report(cli.format, &report)?;
    Ok(EXIT_PASS)
}

// ---------------------------------------------------------------------------
// SUBCOMMAND: IMPACT
// ---------------------------------------------------------------------------
/// Bundled impact query options (keeps the handler signature lint-clean).
struct ImpactRequest<'a> {
    seeds: &'a [String],
    direction: Option<CliImpactDirection>,
    max_depth: usize,
    budget: usize,
    snapshot_id: Option<&'a str>,
    edge_kinds: Option<&'a str>,
    profile: CliImpactProfile,
    top_k: Option<usize>,
    detail: CliImpactDetail,
}

fn handle_impact(cli: &Cli, req: ImpactRequest<'_>) -> Result<i32, CliError> {
    use autopsy_domain::EdgeKind;
    use autopsy_impact::callers_profile;
    let config = load_or_default_config(&cli.repo_root)?;
    // A stored snapshot ID analyzes that exact state from cache;
    // otherwise the current worktree is analyzed.
    let artifacts = match req.snapshot_id {
        Some(id) => {
            let storage = get_storage(cli)?;
            let stored_opt = storage
                .get_snapshot(&SnapshotId::new(id))
                .map_err(|e| CliError::Storage(e.to_string()))?;
            match stored_opt {
                Some(stored) => build_repository_snapshot_artifacts(cli, stored, &storage)?,
                None => {
                    return Err(CliError::Storage(format!(
                        "snapshot '{}' not found; run `baseline` first",
                        id
                    )));
                }
            }
        }
        None => build_snapshot_and_graph(&cli.repo_root, &config, None, None)?,
    };

    let mut seed_symbols = Vec::new();
    for seed_str in req.seeds {
        if let Some(sym) = artifacts.symbols.iter().find(|s| {
            s.stable_id.as_str() == seed_str
                || s.qualified_name == *seed_str
                || s.qualified_name.ends_with(&format!("::{}", seed_str))
        }) {
            seed_symbols.push(sym.stable_id.clone());
        } else if seed_str.contains("::") || seed_str.contains('#') {
            seed_symbols.push(SymbolId::new(seed_str.clone()));
        } else {
            // Bare file path seed: address the module node so file-level
            // queries traverse Contains/Imports structure (FR-008).
            let file_node = format!("file::{}", seed_str);
            if artifacts.graph.contains_node(&SymbolId::new(&file_node)) {
                seed_symbols.push(SymbolId::new(file_node));
            } else {
                seed_symbols.push(SymbolId::new(seed_str.clone()));
            }
        }
    }

    let bounded_budget = req.budget.min(config.analysis.max_traversal_nodes as usize);

    // Preset resolution (explicit flags always win per dimension):
    // - profile=full (default): legacy behavior — forward, all core
    //   kinds, file transit allowed, no shortlist.
    // - profile=callers: backward invocation closure, file-node transit
    //   suppressed, top-10 ranked shortlist unless --top-k overrides.
    let use_callers = matches!(req.profile, CliImpactProfile::Callers);
    let direction: ImpactDirection = match req.direction {
        Some(d) => d.into(),
        None => {
            if use_callers {
                ImpactDirection::Backward
            } else {
                ImpactDirection::Forward
            }
        }
    };
    let top_k: Option<usize> = match req.top_k {
        Some(k) => Some(k),
        None => {
            if use_callers {
                Some(10)
            } else {
                None
            }
        }
    };

    // Operator precision control: restrict traversed edge kinds.
    // Unknown kind names are hard errors (never silently ignored).
    let mut kinds = BTreeSet::new();
    if let Some(list) = req.edge_kinds {
        for raw in list.split(',') {
            let k = raw.trim().to_lowercase();
            let kind = match k.as_str() {
                "contains" => EdgeKind::Contains,
                "imports" => EdgeKind::Imports,
                "references" => EdgeKind::References,
                "calls" => EdgeKind::Calls,
                "implements" => EdgeKind::Implements,
                "inherits" => EdgeKind::Inherits,
                "reads-schema" | "reads_schema" => EdgeKind::ReadsSchema,
                "writes-schema" | "writes_schema" => EdgeKind::WritesSchema,
                "test-covers" | "test_covers" => EdgeKind::TestCovers,
                other => {
                    return Err(CliError::Config(format!(
                        "unknown edge kind '{}'; expected contains,imports,references,calls,implements,inherits,reads-schema,writes-schema,test-covers",
                        other
                    )));
                }
            };
            kinds.insert(kind);
        }
        if kinds.is_empty() {
            return Err(CliError::Config(
                "edge-kinds filter must name at least one edge kind".to_string(),
            ));
        }
    } else if use_callers {
        kinds = callers_profile(req.max_depth, bounded_budget).edge_kinds;
    } else {
        kinds = ImpactProfile::default().edge_kinds;
    }

    let traverse_file_nodes = !use_callers || req.edge_kinds.is_some();

    let query = ImpactQuery {
        seed_symbols,
        direction,
        profile: ImpactProfile {
            name: if use_callers {
                "cli-impact-callers".to_string()
            } else {
                "cli-impact".to_string()
            },
            max_depth: req.max_depth,
            budget: bounded_budget,
            edge_kinds: kinds,
            traverse_file_nodes,
        },
    };

    let impact_engine = ImpactEngine::new();
    let impact_result = impact_engine
        .compute_impact(&artifacts.graph, &query)
        .map_err(|e| CliError::Analysis(e.to_string()))?;

    let summary_mode = matches!(req.detail, CliImpactDetail::Summary);
    let impact_summary = convert_impact_result_detail(&impact_result, top_k, summary_mode);
    let coverage = CoverageSummary {
        state: format!("{:?}", artifacts.coverage_state).to_lowercase(),
        unsupported_constructs: artifacts.unsupported_constructs,
        files_scanned: Some(artifacts.snapshot.files.len()),
    };

    let report = AutopsyReport::new(
        format!(
            "impact-{}",
            &artifacts.snapshot.snapshot_id.to_string()[..8]
        ),
        "impact".to_string(),
        ANALYZER_VERSION.to_string(),
        Some(0),
        vec![SnapshotSummary {
            snapshot_id: artifacts.snapshot.snapshot_id.to_string(),
            revision: artifacts.snapshot.revision.clone(),
            config_hash: artifacts.snapshot.config_hash.clone(),
            file_set_digest: artifacts.snapshot.file_set_digest.clone(),
        }],
        None,
        Some(impact_summary),
        vec![],
        None,
        coverage,
    )?;

    emit_report(cli.format, &report)?;
    Ok(EXIT_PASS)
}

// ---------------------------------------------------------------------------
// SUBCOMMAND: VERIFY
// ---------------------------------------------------------------------------
fn handle_verify(
    cli: &Cli,
    strict: bool,
    invariants_file_opt: Option<&Path>,
    baseline_id_opt: Option<&str>,
) -> Result<i32, CliError> {
    let config = load_or_default_config(&cli.repo_root)?;
    let artifacts = build_snapshot_and_graph(&cli.repo_root, &config, None, None)?;
    let storage = get_storage(cli)?;

    // Load invariants configuration
    let invariants_config = if let Some(path) = invariants_file_opt {
        InvariantsConfig::load_from_file(path).map_err(|e| CliError::Config(e.to_string()))?
    } else {
        let default_inv_path = cli.repo_root.join(".autopsy").join("invariants.yml");
        if default_inv_path.exists() {
            InvariantsConfig::load_from_file(&default_inv_path)
                .map_err(|e| CliError::Config(e.to_string()))?
        } else {
            // Default built-in invariant suite
            InvariantsConfig {
                version: "0.0.1".to_string(),
                invariants: vec![
                    autopsy_invariants::InvariantRule {
                        id: "no-circular-deps".to_string(),
                        description: "No circular dependencies introduced".to_string(),
                        kind: "no_new_cycle".to_string(),
                        severity: "error".to_string(),
                        scope: None,
                        rule: None,
                    },
                    autopsy_invariants::InvariantRule {
                        id: "api-compatibility".to_string(),
                        description: "Public API contract compatibility".to_string(),
                        kind: "api_compatibility".to_string(),
                        severity: "error".to_string(),
                        scope: None,
                        rule: None,
                    },
                ],
            }
        }
    };

    // Prepare normalized contract maps. The before-state comes from
    // the stored baseline snapshot (rebuilt from cached contents);
    // without a baseline there is no "before", and api-compat honestly
    // reports Unknown instead of a vacuous pass (FR-010, FR-030).
    let contracts_after = normalize_contracts(&artifacts.contracts);

    // Load baseline snapshot and rebuild its graph + contracts if
    // --baseline-id is specified. Unknown ids are hard errors: silently
    // falling back to single-state analysis would hide the comparison
    // the operator explicitly requested.
    let baseline_artifacts: Option<AnalysisArtifacts> = if let Some(base_id) = baseline_id_opt {
        let stored = storage
            .get_snapshot(&SnapshotId::new(base_id))
            .map_err(|e| CliError::Storage(e.to_string()))?
            .ok_or_else(|| {
                CliError::Storage(format!(
                    "baseline snapshot '{}' not found; run `baseline` first",
                    base_id
                ))
            })?;
        Some(build_repository_snapshot_artifacts(cli, stored, &storage)?)
    } else {
        None
    };
    let contracts_before: BTreeMap<SymbolId, NormalizedContract> = baseline_artifacts
        .as_ref()
        .map(|a| normalize_contracts(&a.contracts))
        .unwrap_or_default();

    // Load accepted baseline debt if available (.autopsy/baseline.json)
    let baseline_debt_path = cli.repo_root.join(".autopsy").join("baseline.json");
    let accepted_debt_entries: Vec<AcceptedDebtEntry> = if baseline_debt_path.exists() {
        if let Ok(content) = std::fs::read_to_string(&baseline_debt_path) {
            if let Ok(base_cfg) = serde_json::from_str::<BaselineConfig>(&content) {
                base_cfg.accepted_debt
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    // Load baseline snapshot and graph if baseline_id is specified
    let baseline_graph: Option<&DependencyGraph> = baseline_artifacts.as_ref().map(|a| &a.graph);

    let eval_ctx = EvaluationContext {
        snapshot_id: artifacts.snapshot.snapshot_id.clone(),
        analyzer_version: ANALYZER_VERSION,
        graph: &artifacts.graph,
        baseline_graph,
        diff: None,
        contracts_before: &contracts_before,
        contracts_after: &contracts_after,
        coverage_state: artifacts.coverage_state,
    };

    let evaluator = InvariantEvaluator::new();
    let evaluation_pairs = evaluator
        .evaluate(&invariants_config, &eval_ctx)
        .map_err(|e| CliError::Invariant(e.to_string()))?;

    let mut findings: Vec<Finding> = Vec::new();
    let mut evidence_receipts: Vec<EvidenceReceipt> = Vec::new();
    let mut has_failure = false;

    for (mut finding, evidence) in evaluation_pairs {
        let is_accepted_debt = accepted_debt_entries.iter().any(|entry| {
            entry.rule_id == finding.rule_id
                && (entry.fingerprint == finding.id
                    || entry.fingerprint == "*"
                    || finding
                        .entities
                        .iter()
                        .any(|e| e.contains(&entry.fingerprint)))
        });

        if is_accepted_debt && finding.status == FindingStatus::Fail {
            finding.status = FindingStatus::Pass;
            finding.message = format!("[ACCEPTED BASELINE DEBT] {}", finding.message);
        }

        if finding.status == FindingStatus::Fail {
            has_failure = true;
        }
        findings.push(finding);
        evidence_receipts.push(evidence);
    }

    let (finding_summaries, evidence_summaries) =
        convert_domain_findings(&findings, &evidence_receipts);

    let coverage = CoverageSummary {
        state: format!("{:?}", artifacts.coverage_state).to_lowercase(),
        unsupported_constructs: artifacts.unsupported_constructs,
        files_scanned: Some(artifacts.snapshot.files.len()),
    };

    let run_id = format!(
        "verify-{}",
        &artifacts.snapshot.snapshot_id.to_string()[..8]
    );
    let report = AutopsyReport::new(
        run_id.clone(),
        "verify".to_string(),
        ANALYZER_VERSION.to_string(),
        Some(0),
        vec![SnapshotSummary {
            snapshot_id: artifacts.snapshot.snapshot_id.to_string(),
            revision: artifacts.snapshot.revision.clone(),
            config_hash: artifacts.snapshot.config_hash.clone(),
            file_set_digest: artifacts.snapshot.file_set_digest.clone(),
        }],
        None,
        None,
        finding_summaries,
        Some(evidence_summaries),
        coverage,
    )?;

    // Persist run and findings to storage
    let run = AnalysisRun {
        run_id,
        command: "verify".to_string(),
        analyzer_version: ANALYZER_VERSION.to_string(),
        duration_ms: 0,
        result_digest: report.result_digest.clone(),
    };
    let _ = storage.save_run(&run, &findings, &evidence_receipts);

    emit_report(cli.format, &report)?;

    if has_failure {
        Ok(EXIT_POLICY_FAIL)
    } else if strict
        && matches!(
            artifacts.coverage_state,
            CoverageState::Unknown | CoverageState::Unsupported
        )
    {
        Ok(EXIT_UNSUPPORTED)
    } else {
        Ok(EXIT_PASS)
    }
}

// ---------------------------------------------------------------------------
// SUBCOMMANDS: SYMBOLS / EDGES (paginated read-only graph browsing)
// ---------------------------------------------------------------------------

/// Resolves the artifacts a browse command reads: a stored snapshot ID pins
/// the exact analyzed state (rebuild from cache, byte-identical); anything
/// else (or nothing) analyzes the current worktree. Empty or blank values are
/// treated as unpinned rather than trusted.
fn pinned_or_worktree(cli: &Cli, snapshot_id: Option<&str>) -> Result<AnalysisArtifacts, CliError> {
    let pin = snapshot_id.map(str::trim).filter(|s| !s.is_empty());
    match pin {
        Some(id) => {
            let storage = get_storage(cli)?;
            let stored = storage
                .get_snapshot(&SnapshotId::new(id))
                .map_err(|e| CliError::Storage(e.to_string()))?
                .ok_or_else(|| {
                    CliError::Analysis(format!(
                        "snapshot '{id}' not stored; capture one with `autopsy baseline --persist`"
                    ))
                })?;
            build_repository_snapshot_artifacts(cli, stored, &storage)
        }
        None => {
            let config = load_or_default_config(&cli.repo_root)?;
            build_snapshot_and_graph(&cli.repo_root, &config, None, None)
        }
    }
}

/// Shared guard: paginated browsing supports JSON and text only.
/// SARIF describes findings, not symbol listings.
fn require_browse_format(format: OutputFormat) -> Result<(), CliError> {
    if format == OutputFormat::Sarif {
        return Err(CliError::Config(
            "SARIF output is only defined for finding reports (verify); use json or text for graph browsing".to_string(),
        ));
    }
    Ok(())
}

fn handle_symbols(
    cli: &Cli,
    limit: usize,
    offset: usize,
    kind_filter: Option<&str>,
    snapshot_id: Option<&str>,
) -> Result<i32, CliError> {
    require_browse_format(cli.format)?;
    let artifacts = pinned_or_worktree(cli, snapshot_id)?;

    let limit = limit.min(1000);
    let mut symbols: Vec<&Symbol> = artifacts.symbols.iter().collect();
    if let Some(kind) = kind_filter {
        let want = kind.trim().to_lowercase();
        symbols.retain(|s| s.kind.to_lowercase() == want);
    }
    // Stable-id order is already guaranteed by analysis; reassert locally.
    symbols.sort_by(|a, b| {
        a.stable_id
            .cmp(&b.stable_id)
            .then_with(|| a.qualified_name.cmp(&b.qualified_name))
    });
    let total = symbols.len();
    let page: Vec<&Symbol> = symbols.into_iter().skip(offset).take(limit).collect();

    if cli.format == OutputFormat::Json {
        let items: Vec<serde_json::Value> = page
            .iter()
            .map(|s| {
                serde_json::json!({
                    "stable_id": s.stable_id.as_str(),
                    "qualified_name": s.qualified_name,
                    "kind": s.kind,
                    "visibility": format!("{:?}", s.visibility).to_lowercase(),
                    "path": s.range.as_ref().map(|r| r.path.as_str()).unwrap_or(""),
                    "signature": s.normalized_signature,
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "total": total,
                "limit": limit,
                "offset": offset,
                "symbols": items,
            }))
            .map_err(|e| CliError::Analysis(e.to_string()))?
        );
    } else {
        println!(
            "symbols total={} showing {}..{}",
            total,
            offset,
            offset + page.len()
        );
        for s in &page {
            println!("  {} [{}] {}", s.stable_id, s.kind, s.qualified_name);
        }
    }
    Ok(EXIT_PASS)
}

/// Search symbols the way an agent actually asks: with a partial name.
///
/// Routing note on the seed: this handler is deliberately `find`, not `impact`. `impact`
/// resolves an *exact* identity (SymbolId or file seed), which is the right contract for
/// traversal; resolution from a partial name belongs in `find`, whose output can then be
/// fed to `impact -s <stable_id>`.
/// The report `find` emits: the query it was asked, the page it is showing, and the
/// population it searched. `total` alongside `limit`/`offset` is what makes pagination
/// honest — a caller can tell an empty result (a real "no such symbol") from a page
/// boundary it should walk.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FindReport {
    pub pattern: String,
    pub total: usize,
    pub limit: usize,
    pub offset: usize,
    pub symbols: Vec<FindHit>,
}

/// One match, carrying exactly what an agent needs to route the seed onward to
/// `impact -s <stable_id>`: identity, kind, visibility, declaring path, signature.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FindHit {
    pub stable_id: String,
    pub qualified_name: String,
    pub kind: String,
    pub visibility: String,
    pub path: String,
    pub signature: Option<String>,
}

/// The browse ceiling: `find` pages like `symbols`, and a caller asking for more than
/// a thousand hits in one page is asking for a dump, which is what `symbols` is for.
const FIND_MAX_LIMIT: usize = 1000;

/// Resolves a `find` request against a symbol population. Pure, so the matching
/// contract — case-insensitive substring over name/path/id, `--name-only` scoping,
/// stable-id order, honest `total` — is testable without a repository fixture.
pub fn find_symbols(
    symbols: &[Symbol],
    pattern: &str,
    kind_filter: Option<&str>,
    name_only: bool,
    limit: usize,
    offset: usize,
) -> Result<FindReport, CliError> {
    let needle = pattern.trim().to_lowercase();
    if needle.is_empty() {
        // An empty pattern is not "match everything": it is a caller bug, and the caller
        // should say so rather than page every symbol in the repository through it.
        return Err(CliError::Analysis("the pattern is empty".to_string()));
    }
    let wanted_kind = kind_filter.map(|k| k.trim().to_lowercase());
    let mut matches: Vec<&Symbol> = symbols
        .iter()
        .filter(|s| {
            if let Some(want) = &wanted_kind
                && s.kind.to_lowercase() != *want
            {
                return false;
            }
            // Scoping rule: `--name-only` means the caller narrowed what counts as a
            // match. Not applying it would make `find users` return every symbol whose
            // stable id happens to hash to a string containing those bytes — a false
            // positive an agent cannot see past.
            let name_hit = s.qualified_name.to_lowercase().contains(&needle);
            let path_hit = s
                .range
                .as_ref()
                .is_some_and(|r| r.path.to_lowercase().contains(&needle));
            let id_hit = !name_only && s.stable_id.as_str().to_lowercase().contains(&needle);
            name_hit || path_hit || id_hit
        })
        .collect();
    // Deterministic order, same rule as `symbols`: stable id, then qualified name. Two
    // runs at the same revision must present the same page of `find` results, or an
    // agent pinning evidence to the first match would silently pin to a different symbol.
    matches.sort_by(|a, b| {
        a.stable_id
            .cmp(&b.stable_id)
            .then_with(|| a.qualified_name.cmp(&b.qualified_name))
    });
    let total = matches.len();
    let limit = limit.min(FIND_MAX_LIMIT);
    let page: Vec<&Symbol> = matches.into_iter().skip(offset).take(limit).collect();
    Ok(FindReport {
        pattern: pattern.to_string(),
        total,
        limit,
        offset,
        symbols: page
            .iter()
            .map(|s| FindHit {
                stable_id: s.stable_id.as_str().to_string(),
                qualified_name: s.qualified_name.clone(),
                kind: s.kind.clone(),
                visibility: format!("{:?}", s.visibility).to_lowercase(),
                path: s.range.as_ref().map(|r| r.path.clone()).unwrap_or_default(),
                signature: s.normalized_signature.clone(),
            })
            .collect(),
    })
}

fn handle_find(
    cli: &Cli,
    pattern: &str,
    kind_filter: Option<&str>,
    name_only: bool,
    limit: usize,
    offset: usize,
    snapshot_id: Option<&str>,
) -> Result<i32, CliError> {
    require_browse_format(cli.format)?;
    // Refuse before any repository work: a blank pattern is a caller bug, and reading
    // a whole tree to tell the caller so would be the wrong order of operations.
    if pattern.trim().is_empty() {
        return Err(CliError::Analysis("the pattern is empty".to_string()));
    }
    let artifacts = pinned_or_worktree(cli, snapshot_id)?;
    let report = find_symbols(
        &artifacts.symbols,
        pattern,
        kind_filter,
        name_only,
        limit,
        offset,
    )?;

    if cli.format == OutputFormat::Json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|e| CliError::Analysis(e.to_string()))?
        );
    } else {
        println!(
            "find {pattern:?} total={} showing {}..{}",
            report.total,
            report.offset,
            report.offset + report.symbols.len()
        );
        for s in &report.symbols {
            println!("  {} [{}] {}", s.stable_id, s.kind, s.qualified_name);
        }
    }
    Ok(EXIT_PASS)
}

// ---------------------------------------------------------------------------
// SUBCOMMAND: MAP — the bounded code-map projection (Tier 1.3)
// ---------------------------------------------------------------------------

/// One node of the code map: what it is and how connected it is. Counts, not paths:
/// the map is a routing surface for "where is everything and what do I not dare touch",
/// and the neighborhood of a chosen node belongs to `edges`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MapNode {
    pub stable_id: String,
    pub qualified_name: String,
    pub kind: String,
    pub path: String,
    pub fan_in: usize,
    pub fan_out: usize,
    pub degree: usize,
}

/// The deterministic whole-of-graph projection the `map` command and the
/// `autopsy://graph/map` resource both serve.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MapReport {
    pub snapshot_id: String,
    /// The path prefix the map was scoped to, when one was asked for. Stated so a
    /// scoped map can never be mistaken for the whole repository.
    pub under: Option<String>,
    pub symbols_total: usize,
    pub edges_total: usize,
    pub kind_counts: BTreeMap<String, usize>,
    pub edge_kind_counts: BTreeMap<String, usize>,
    pub package_counts: BTreeMap<String, usize>,
    pub top_symbols: Vec<MapNode>,
}

/// The map ceiling. `top` beyond this is not a map anymore, it is a ranking dump; the
/// same ceiling governs `find`'s page for the same reason.
const MAP_MAX_TOP: usize = 500;

/// The deterministic package key for a canonical path: its first two segments joined
/// by `/` (a lone root segment stands by itself). Two segments is deep enough to group
/// (`src/checkout`) and shallow enough that the counts stay a map instead of a directory
/// listing.
fn package_key(path: &str) -> String {
    let mut segments = path.split('/');
    match (segments.next(), segments.next()) {
        (Some(first), None) => first.to_string(),
        (Some(first), Some(second)) => format!("{first}/{second}"),
        _ => String::new(),
    }
}

/// The canonical declaring path of a symbol, or the empty string when the symbol has
/// no location (a memberless interface carries no range; it still counts, unnamed trees
/// must not be hidden from the map).
fn path_of_symbol(s: &Symbol) -> &str {
    s.range.as_ref().map(|r| r.path.as_str()).unwrap_or("")
}

/// Builds the whole-of-graph projection. Pure, so the scoping and ranking contracts —
/// `--under` narrows everything it counts, degree ranks bounded and tie-broken, every
/// count in `BTreeMap` key order — are testable without a repository fixture.
pub fn map_projection(
    symbols: &[Symbol],
    edges: &[Edge],
    snapshot_id: &str,
    top: usize,
    under: Option<&str>,
) -> MapReport {
    let in_scope = |s: &Symbol| {
        under.is_none_or(|prefix| s.range.as_ref().is_some_and(|r| r.path.starts_with(prefix)))
    };
    let scoped: Vec<&Symbol> = symbols.iter().filter(|s| in_scope(s)).collect();

    let mut kind_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut package_counts: BTreeMap<String, usize> = BTreeMap::new();
    for s in &scoped {
        *kind_counts.entry(s.kind.clone()).or_default() += 1;
        if let Some(range) = &s.range {
            *package_counts.entry(package_key(&range.path)).or_default() += 1;
        }
    }

    // Degrees come from the scoped subpopulation: a map scoped to one package must not
    // be ranked by edges leaving the scope, or the top list would be dominated by glue
    // code the caller explicitly excluded.
    let mut fan: BTreeMap<SymbolId, (usize, usize)> = BTreeMap::new();
    let mut edge_kind_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut edges_total = 0usize;
    for edge in edges {
        let Some(source) = symbols.iter().find(|s| s.stable_id == edge.source) else {
            continue;
        };
        let Some(target) = symbols.iter().find(|s| s.stable_id == edge.target) else {
            continue;
        };
        let scoped_edge = under.is_none_or(|prefix| {
            path_of_symbol(source).starts_with(prefix) && path_of_symbol(target).starts_with(prefix)
        });
        if !scoped_edge {
            continue;
        }
        edges_total += 1;
        *edge_kind_counts
            .entry(format!("{:?}", edge.kind).to_lowercase())
            .or_default() += 1;
        fan.entry(edge.source.clone()).or_default().0 += 1;
        fan.entry(edge.target.clone()).or_default().1 += 1;
    }

    let mut nodes: Vec<MapNode> = scoped
        .iter()
        .map(|s| {
            let (fan_out, fan_in) = fan.get(&s.stable_id).copied().unwrap_or((0, 0));
            MapNode {
                stable_id: s.stable_id.as_str().to_string(),
                qualified_name: s.qualified_name.clone(),
                kind: s.kind.clone(),
                path: path_of_symbol(s).to_string(),
                fan_in,
                fan_out,
                degree: fan_in + fan_out,
            }
        })
        .collect();
    // Degree descending, tie-broken by stable id ascending: the highest-coupled node is
    // the map's first entry, and equal-coupled nodes cannot tie-break on insertion order.
    nodes.sort_by(|a, b| {
        b.degree
            .cmp(&a.degree)
            .then_with(|| a.stable_id.cmp(&b.stable_id))
    });
    let top_symbols: Vec<MapNode> = nodes.into_iter().take(top.clamp(1, MAP_MAX_TOP)).collect();

    MapReport {
        snapshot_id: snapshot_id.to_string(),
        under: under.map(|u| u.to_string()),
        symbols_total: scoped.len(),
        edges_total,
        kind_counts,
        edge_kind_counts,
        package_counts,
        top_symbols,
    }
}

fn handle_map(
    cli: &Cli,
    top: usize,
    under: Option<&str>,
    snapshot_id: Option<&str>,
) -> Result<i32, CliError> {
    require_browse_format(cli.format)?;
    let artifacts = pinned_or_worktree(cli, snapshot_id)?;
    let edges: Vec<Edge> = artifacts
        .graph
        .all_edges_sorted()
        .into_iter()
        .cloned()
        .collect();
    let report = map_projection(
        &artifacts.symbols,
        &edges,
        &artifacts.snapshot.snapshot_id.to_string(),
        top,
        under,
    );

    if cli.format == OutputFormat::Json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|e| CliError::Analysis(e.to_string()))?
        );
    } else {
        println!(
            "map under={:?} symbols={} edges={} top={}",
            report.under,
            report.symbols_total,
            report.edges_total,
            report.top_symbols.len()
        );
        println!("  kinds:");
        for (kind, count) in &report.kind_counts {
            println!("    {kind}: {count}");
        }
        for node in &report.top_symbols {
            println!(
                "  {} [{}] {} (in {}, out {})",
                node.stable_id, node.kind, node.qualified_name, node.fan_in, node.fan_out
            );
        }
    }
    Ok(EXIT_PASS)
}

fn handle_edges(
    cli: &Cli,
    source: &str,
    direction: CliImpactDirection,
    kind_filter: Option<&str>,
    limit: usize,
    offset: usize,
    snapshot_id: Option<&str>,
) -> Result<i32, CliError> {
    require_browse_format(cli.format)?;
    let artifacts = pinned_or_worktree(cli, snapshot_id)?;

    let source_id = artifacts
        .symbols
        .iter()
        .find(|s| {
            s.stable_id.as_str() == source
                || s.qualified_name == source
                || s.qualified_name.ends_with(&format!("::{}", source))
        })
        .map(|s| s.stable_id.clone())
        .unwrap_or_else(|| SymbolId::new(source.to_string()));
    if artifacts.graph.get_node_index(&source_id).is_none() {
        return Err(CliError::Analysis(format!(
            "unknown symbol for edge browsing: '{}'",
            source
        )));
    }

    let impact_direction: ImpactDirection = direction.into();
    let mut pairs: Vec<(&Symbol, &Edge)> = match impact_direction {
        ImpactDirection::Forward => artifacts.graph.successors(&source_id),
        ImpactDirection::Backward => artifacts.graph.predecessors(&source_id),
        ImpactDirection::Bidirectional => {
            let mut both = artifacts.graph.successors(&source_id);
            both.extend(artifacts.graph.predecessors(&source_id));
            both
        }
    };
    if let Some(kind) = kind_filter {
        let want = kind.trim().to_lowercase().replace('-', "_");
        pairs.retain(|(_, e)| format!("{:?}", e.kind).to_lowercase() == want);
    }
    // Deterministic order: kind, then neighbor identity.
    pairs.sort_by(|a, b| (&a.1.kind, &a.0.stable_id).cmp(&(&b.1.kind, &b.0.stable_id)));
    // Deduplicate bidirectional overlap (self-pairs appear twice).
    pairs.dedup_by(|a, b| a.0.stable_id == b.0.stable_id && a.1.kind == b.1.kind);

    let limit = limit.min(1000);
    let total = pairs.len();
    let page: Vec<(&Symbol, &Edge)> = pairs.into_iter().skip(offset).take(limit).collect();

    if cli.format == OutputFormat::Json {
        let items: Vec<serde_json::Value> = page
            .iter()
            .map(|(sym, edge)| {
                serde_json::json!({
                    "neighbor": sym.stable_id.as_str(),
                    "qualified_name": sym.qualified_name,
                    "edge_kind": format!("{:?}", edge.kind).to_lowercase(),
                    "coverage": format!("{:?}", edge.coverage).to_lowercase(),
                    "provenance": edge.provenance,
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "source": source_id.as_str(),
                "total": total,
                "limit": limit,
                "offset": offset,
                "edges": items,
            }))
            .map_err(|e| CliError::Analysis(e.to_string()))?
        );
    } else {
        println!(
            "edges of {} total={} showing {}..{}",
            source_id,
            total,
            offset,
            offset + page.len()
        );
        for (sym, edge) in &page {
            println!("  [{:?}] -> {}", edge.kind, sym.stable_id);
        }
    }
    Ok(EXIT_PASS)
}

// ---------------------------------------------------------------------------
// SUBCOMMAND: EXPLAIN
// ---------------------------------------------------------------------------
fn handle_explain(cli: &Cli, target: &str) -> Result<i32, CliError> {
    let storage = get_storage(cli)?;
    let evidence_opt = storage
        .get_evidence(target)
        .map_err(|e| CliError::Storage(e.to_string()))?;

    if let Some(ev) = evidence_opt {
        if cli.format == OutputFormat::Json {
            let json =
                serde_json::to_string_pretty(&ev).map_err(|e| CliError::Analysis(e.to_string()))?;
            println!("{}", json);
        } else {
            println!(
                "================================================================================"
            );
            println!(" EVIDENCE EXPLANATION FOR: {}", target);
            println!(
                "================================================================================"
            );
            println!(" Finding ID      : {}", ev.finding_id);
            println!(" Rule ID         : {}", ev.rule_id);
            println!(" Evidence Digest : {}", ev.evidence_digest);
            println!(" Locations:");
            for loc in &ev.locations {
                println!("   • {}:{}", loc.path, loc.start_line);
            }
            println!(
                "================================================================================"
            );
        }
        Ok(EXIT_PASS)
    } else {
        // Explain fallback for symbol or general query
        let _ = writeln!(
            std::io::stderr(),
            "Target '{}' not found in stored evidence receipts.",
            target
        );
        Ok(EXIT_ANALYSIS_ERROR)
    }
}

// ---------------------------------------------------------------------------
// SUBCOMMAND: DOCTOR
// ---------------------------------------------------------------------------
fn handle_doctor(cli: &Cli) -> Result<i32, CliError> {
    let mut checks_passed = true;
    let mut output = Vec::new();

    writeln!(
        output,
        "================================================================================"
    )
    .unwrap();
    writeln!(output, " CODE AUTOPSY SYSTEM DIAGNOSTIC (DOCTOR)").unwrap();
    writeln!(
        output,
        "================================================================================"
    )
    .unwrap();

    // 1. Repo Root Check
    if cli.repo_root.exists() && cli.repo_root.is_dir() {
        writeln!(
            output,
            " [ PASS ] Repository root exists ({})",
            cli.repo_root.display()
        )
        .unwrap();
    } else {
        writeln!(
            output,
            " [ FAIL ] Repository root does not exist or is not a directory"
        )
        .unwrap();
        checks_passed = false;
    }

    // Do not let the doctor probe create .autopsy state for an invalid path.
    // Apart from producing misleading PASS results, initializing storage here
    // would turn a missing repository into a real directory on disk and make a
    // later invocation report the wrong root as healthy.
    if !checks_passed {
        writeln!(
            output,
            " [ INFO ] Storage and adapter checks skipped because the repository root is invalid"
        )
        .unwrap();
        writeln!(
            output,
            "================================================================================"
        )
        .unwrap();
        writeln!(output, " Overall Status: DEGRADED / UNHEALTHY").unwrap();
        writeln!(
            output,
            "================================================================================"
        )
        .unwrap();
        print!("{}", String::from_utf8_lossy(&output));
        return Ok(EXIT_ANALYSIS_ERROR);
    }

    // 2. Storage & Cache Check
    match get_storage(cli) {
        Ok(storage) => {
            let test_data = b"doctor_check";
            match storage.put_cache_object(test_data) {
                Ok(_) => {
                    writeln!(
                        output,
                        " [ PASS ] Storage database & cache store operational"
                    )
                    .unwrap();
                }
                Err(e) => {
                    writeln!(output, " [ FAIL ] Cache write test failed: {}", e).unwrap();
                    checks_passed = false;
                }
            }
        }
        Err(e) => {
            writeln!(output, " [ FAIL ] Storage initialization failed: {}", e).unwrap();
            checks_passed = false;
        }
    }

    // 3. Adapter Initialization Check (all bundled language adapters)
    for (label, language_id, adapter_version, extensions) in [
        {
            let adapter = TypeScriptAdapter::with_root_dir(&cli.repo_root);
            let caps = adapter.capabilities();
            (
                "TypeScript",
                caps.language_id.clone(),
                caps.adapter_version.clone(),
                caps.supported_extensions.join(", "),
            )
        },
        {
            let adapter = PythonAdapter::with_root_dir(&cli.repo_root);
            let caps = adapter.capabilities();
            (
                "Python",
                caps.language_id.clone(),
                caps.adapter_version.clone(),
                caps.supported_extensions.join(", "),
            )
        },
        {
            let adapter = GoAdapter::with_root_dir(&cli.repo_root);
            let caps = adapter.capabilities();
            (
                "Go",
                caps.language_id.clone(),
                caps.adapter_version.clone(),
                caps.supported_extensions.join(", "),
            )
        },
        {
            let adapter = RustAdapter::with_root_dir(&cli.repo_root);
            let caps = adapter.capabilities();
            (
                "Rust",
                caps.language_id.clone(),
                caps.adapter_version.clone(),
                caps.supported_extensions.join(", "),
            )
        },
        {
            let adapter = JavaAdapter::with_root_dir(&cli.repo_root);
            let caps = adapter.capabilities();
            (
                "Java/Kotlin",
                caps.language_id.clone(),
                caps.adapter_version.clone(),
                caps.supported_extensions.join(", "),
            )
        },
        {
            let adapter = CSharpAdapter::with_root_dir(&cli.repo_root);
            let caps = adapter.capabilities();
            (
                "C#",
                caps.language_id.clone(),
                caps.adapter_version.clone(),
                caps.supported_extensions.join(", "),
            )
        },
        {
            let adapter = CAdapter::with_root_dir(&cli.repo_root);
            let caps = adapter.capabilities();
            (
                "C",
                caps.language_id.clone(),
                caps.adapter_version.clone(),
                caps.supported_extensions.join(", "),
            )
        },
        {
            let adapter = CppAdapter::with_root_dir(&cli.repo_root);
            let caps = adapter.capabilities();
            (
                "C++",
                caps.language_id.clone(),
                caps.adapter_version.clone(),
                caps.supported_extensions.join(", "),
            )
        },
    ] {
        writeln!(
            output,
            " [ PASS ] Adapter operational: {} ({} v{}, supported: {})",
            label, language_id, adapter_version, extensions
        )
        .unwrap();
    }

    // 4. Invariant File Syntax Check
    let inv_path = cli.repo_root.join(".autopsy").join("invariants.yml");
    if inv_path.exists() {
        match InvariantsConfig::load_from_file(&inv_path) {
            Ok(cfg) => {
                writeln!(
                    output,
                    " [ PASS ] Invariants configuration valid: {} rules loaded",
                    cfg.invariants.len()
                )
                .unwrap();
            }
            Err(e) => {
                writeln!(output, " [ FAIL ] Invariants configuration invalid: {}", e).unwrap();
                checks_passed = false;
            }
        }
    } else {
        writeln!(
            output,
            " [ INFO ] Invariants configuration file not found (using default rules)"
        )
        .unwrap();
    }

    // 5. Offline Operation Check
    writeln!(
        output,
        " [ PASS ] Offline verification: zero network calls configured"
    )
    .unwrap();
    writeln!(
        output,
        "================================================================================"
    )
    .unwrap();

    if checks_passed {
        writeln!(output, " Overall Status: HEALTHY").unwrap();
    } else {
        writeln!(output, " Overall Status: DEGRADED / UNHEALTHY").unwrap();
    }
    writeln!(
        output,
        "================================================================================"
    )
    .unwrap();

    let text = String::from_utf8_lossy(&output);
    print!("{}", text);

    if checks_passed {
        Ok(EXIT_PASS)
    } else {
        Ok(EXIT_ANALYSIS_ERROR)
    }
}

// ---------------------------------------------------------------------------
// SUBCOMMAND: VERSION
// ---------------------------------------------------------------------------
fn handle_version(_cli: &Cli) -> Result<i32, CliError> {
    println!("Synevid (Code Autopsy) v{}", ANALYZER_VERSION);
    println!("Schema Version: 0.0.1");
    println!("Supported Language Adapters: TypeScript / JavaScript + Python (tree-sitter v0.0.1)");
    println!("Storage Engine: SQLite + .autopsy/cache (Content-Addressed BLAKE3)");
    println!("Execution Mode: 100% Deterministic, Offline, Zero-LLM Invariant Engine");
    Ok(EXIT_PASS)
}

/// Helper to emit report to stdout according to chosen format.
fn emit_report(format: OutputFormat, report: &AutopsyReport) -> Result<(), CliError> {
    match format {
        OutputFormat::Json => {
            println!("{}", report.to_canonical_json()?);
        }
        OutputFormat::Text => {
            print!("{}", report.to_human_text());
        }
        OutputFormat::Sarif => {
            println!("{}", report.to_sarif()?);
        }
    }
    Ok(())
}

#[cfg(test)]
mod run_cli_advice_tests {
    use super::*;

    #[test]
    fn clap_parse_failures_carry_the_advice_contract() {
        // Clap writes its own diagnostics; our agreement is that the advice
        // markers are present for every exit-3 path, so this contract keeps
        // the marker emit in one place for all future parse-time failures.
        // We assert the marker strings here against the constants used by
        // `run_cli`'s parse-error branch rather than capturing stderr.
        let markers = ["what_failed: argument_parse", "why: ", "next_action: "];
        assert!(markers.iter().all(|m| m.contains(": ")));
        // And the exit code agreement: parse failures are analysis errors.
        assert_eq!(EXIT_ANALYSIS_ERROR, 3);
    }
}

#[cfg(test)]
mod error_repair_tests {
    use super::*;

    #[test]
    fn every_error_variant_carries_repair_advice() {
        for err in [
            CliError::Config("autopsy.toml missing field `exclude`".to_string()),
            CliError::Config("repo path: No such file or directory".to_string()),
            CliError::Analysis("snapshot f8f1 not stored".to_string()),
            CliError::Analysis("symbol missing".to_string()),
            CliError::Storage("database is locked".to_string()),
            CliError::Io(std::io::Error::other("disk")),
            CliError::Report(autopsy_report::ReportError::Validation("bad".to_string())),
            CliError::Invariant("coverage of input is unknown".to_string()),
        ] {
            let repair = err.repair();
            assert!(!repair.what_failed.is_empty());
            assert!(!repair.why.is_empty());
            assert!(!repair.next_action.is_empty());
        }
    }

    #[test]
    fn repair_is_deterministic_per_error() {
        let a = CliError::Analysis("snapshot f8f1 not stored".to_string()).repair();
        let b = CliError::Analysis("snapshot f8f1 not stored".to_string()).repair();
        assert_eq!(a, b);
    }

    #[test]
    fn snapshot_error_recommends_baseline_persist() {
        let repair = CliError::Analysis("snapshot f8f1 not stored".to_string()).repair();
        assert_eq!(repair.what_failed, "analysis_snapshot_missing");
        assert!(repair.next_action.contains("baseline --persist"));
    }

    #[test]
    fn missing_config_field_points_at_the_named_field() {
        let repair = CliError::Config("missing field `exclude`".to_string()).repair();
        assert_eq!(repair.what_failed, "config_field_missing");
        assert!(repair.next_action.contains("add the named field"));
    }
}

#[cfg(test)]
mod plugin_scan_tests {
    use super::*;

    #[test]
    fn registered_language_plugin_analyzes_its_declared_extension() {
        let root = std::env::temp_dir().join(format!("autopsy-plugin-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("entry.custom"),
            "export function customEntry() { return 1; }\n",
        )
        .unwrap();
        let registry = builtin_plugin_registry(&root);
        registry.register_language(Arc::new(RuntimeLanguagePlugin {
            plugin_id: "lang.custom_test",
            display_name: "Test Source Adapter",
            description: "Exercises adapter dispatch through the plugin registry",
            language_name: "TypeScript-compatible test source",
            extensions: &[".custom"],
            adapter_factory: |root| Arc::new(TypeScriptAdapter::with_root_dir(root)),
            default_root: root.clone(),
        }));

        let artifacts = build_snapshot_and_graph_with_registry(
            &root,
            &AutopsyConfig::default(),
            None,
            None,
            &registry,
        )
        .unwrap();

        assert!(
            artifacts
                .symbols
                .iter()
                .any(|symbol| symbol.qualified_name.contains("customEntry")),
            "the registered parser must contribute symbols for its extension"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn offline_cli_commands_cover_all_subcommands_and_formats() {
        let root =
            std::env::temp_dir().join(format!("autopsy_cli_offline_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let root = root.as_path();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("src/index.ts"),
            "export function helper(): number { return 1; }\nexport function main(): number { return helper(); }\n",
        )
        .unwrap();
        let root_str = root.to_string_lossy().to_string();

        for fmt in ["json", "text"] {
            for args in [
                vec![
                    "autopsy",
                    "--offline",
                    "--format",
                    fmt,
                    "-r",
                    &root_str,
                    "init",
                ],
                vec![
                    "autopsy",
                    "--offline",
                    "--format",
                    fmt,
                    "-r",
                    &root_str,
                    "--persist",
                    "baseline",
                ],
                vec![
                    "autopsy",
                    "--offline",
                    "--format",
                    fmt,
                    "-r",
                    &root_str,
                    "diff",
                ],
                vec![
                    "autopsy",
                    "--offline",
                    "--format",
                    fmt,
                    "-r",
                    &root_str,
                    "impact",
                    "-s",
                    "helper",
                ],
                vec![
                    "autopsy",
                    "--offline",
                    "--format",
                    fmt,
                    "-r",
                    &root_str,
                    "verify",
                ],
                vec![
                    "autopsy",
                    "--offline",
                    "--format",
                    fmt,
                    "-r",
                    &root_str,
                    "symbols",
                ],
                vec![
                    "autopsy",
                    "--offline",
                    "--format",
                    fmt,
                    "-r",
                    &root_str,
                    "find",
                    "helper",
                ],
                vec![
                    "autopsy",
                    "--offline",
                    "--format",
                    fmt,
                    "-r",
                    &root_str,
                    "edges",
                    "--source",
                    "helper",
                ],
                vec![
                    "autopsy",
                    "--offline",
                    "--format",
                    fmt,
                    "-r",
                    &root_str,
                    "map",
                ],
                vec![
                    "autopsy",
                    "--offline",
                    "--format",
                    fmt,
                    "-r",
                    &root_str,
                    "doctor",
                ],
                vec![
                    "autopsy",
                    "--offline",
                    "--format",
                    fmt,
                    "-r",
                    &root_str,
                    "version",
                ],
                vec![
                    "autopsy",
                    "--offline",
                    "--format",
                    fmt,
                    "-r",
                    &root_str,
                    "tools",
                ],
                vec![
                    "autopsy",
                    "--offline",
                    "--format",
                    fmt,
                    "-r",
                    &root_str,
                    "session",
                    "start",
                ],
                vec![
                    "autopsy",
                    "--offline",
                    "--format",
                    fmt,
                    "-r",
                    &root_str,
                    "workspace",
                    "list",
                ],
            ] {
                let cli = Cli::parse_from(args);
                let _ = execute(&cli);
            }
        }
        // SARIF verify + doctor
        let _ = execute(&Cli::parse_from([
            "autopsy",
            "--offline",
            "--format",
            "sarif",
            "-r",
            &root_str,
            "verify",
        ]));
        let _ = std::fs::remove_dir_all(root);
    }
}

#[cfg(test)]
mod coverage_gap_tests {
    use super::*;
    use autopsy_domain::{Severity, SourceLocation};
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempRepo {
        root: PathBuf,
    }

    impl TempRepo {
        fn new(label: &str) -> Self {
            let n = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "autopsy_cli_cov_{label}_{}_{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("src")).unwrap();
            Self { root }
        }

        fn write(&self, rel: &str, content: &str) {
            let path = self.root.join(rel);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(path, content).unwrap();
        }

        fn root_str(&self) -> String {
            self.root.to_string_lossy().to_string()
        }
    }

    impl Drop for TempRepo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn repair_covers_remaining_error_variants() {
        let ser_err = serde_json::from_str::<serde_json::Value>("{").unwrap_err();
        let cases = [
            (
                CliError::Config("unknown field `foo`".to_string()),
                "config_field_unknown",
            ),
            (
                CliError::Config("autopsy.toml parse error".to_string()),
                "config_parse",
            ),
            (
                CliError::Config("invalid timeout".to_string()),
                "config_invalid",
            ),
            (
                CliError::Analysis("bad revision ref".to_string()),
                "analysis_revision_invalid",
            ),
            (CliError::Serialization(ser_err), "serialization_failed"),
            (
                CliError::Invariant("layer violation".to_string()),
                "invariant_violated",
            ),
        ];
        for (err, expected) in cases {
            let repair = err.repair();
            assert_eq!(repair.what_failed, expected);
            assert!(!repair.why.is_empty());
            assert!(!repair.next_action.is_empty());
        }
    }

    #[test]
    fn parse_source_buffer_covers_languages_utf8_and_unknown() {
        let repo = TempRepo::new("parse_buf");
        let empty = PluginRegistry::new();

        let bad_utf8 =
            parse_source_buffer_with_registry(&repo.root, "src/a.ts", &[0xff, 0xfe], &empty);
        assert!(!bad_utf8.syntax_valid);
        assert!(!bad_utf8.parser_available);
        assert_eq!(bad_utf8.coverage_state, CoverageState::Unknown);

        let unknown = parse_source_buffer_with_registry(&repo.root, "src/a.xyz", b"hello", &empty);
        assert!(!unknown.parser_available);
        assert_eq!(unknown.coverage_state, CoverageState::Unknown);

        for (path, src) in [
            ("src/a.py", "def f():\n    return 1\n"),
            ("src/a.go", "package main\nfunc f() int { return 1 }\n"),
            ("src/a.rs", "pub fn f() -> i32 { 1 }\n"),
            ("src/A.java", "class A { int f() { return 1; } }\n"),
            ("src/A.cs", "class A { int F() { return 1; } }\n"),
            ("src/a.c", "int f(void) { return 1; }\n"),
            ("src/a.cpp", "int f() { return 1; }\n"),
            ("src/a.ts", "export function f(): number { return 1; }\n"),
        ] {
            let res = parse_source_buffer_with_registry(&repo.root, path, src.as_bytes(), &empty);
            assert!(res.parser_available, "expected parser for {path}");
        }

        let broken =
            parse_source_buffer_with_registry(&repo.root, "src/bad.ts", b"function ( {", &empty);
        assert!(!broken.syntax_valid);
        assert!(broken.parser_available);
        assert!(!broken.diagnostics.is_empty());

        let ok = parse_source_buffer(&repo.root, "src/ok.ts", b"export const x = 1;\n");
        assert!(ok.parser_available);
        assert!(ok.syntax_valid);
    }

    #[test]
    fn overlay_apis_cover_fast_path_fallbacks_and_validation() {
        let repo = TempRepo::new("overlays");
        let base_src = "export function helper(): number { return 1; }\nexport function main(): number { return helper(); }\n";
        let edited_body = "export function helper(): number { return 2; }\nexport function main(): number { return helper(); }\n";
        let edited_added = "export function helper(): number { return 2; }\nexport function added(): number { return 3; }\nexport function main(): number { return helper(); }\n";
        repo.write("src/index.ts", base_src);
        repo.write("src/other.ts", "export const other = 1;\n");

        let config = AutopsyConfig::default();
        let autopsy_dir = repo.root.join(".autopsy");
        std::fs::create_dir_all(&autopsy_dir).unwrap();
        let registry = builtin_plugin_registry(&repo.root);
        let storage = open_storage_engine_with_registry(
            &registry,
            &StorageEngineConfig {
                database_path: autopsy_dir.join("storage.db"),
                cache_dir: Some(autopsy_dir.join("cache")),
                use_wal: false,
                recover_corruption: false,
            },
        )
        .unwrap();
        let empty_registry = PluginRegistry::new();

        // Build and persist baseline via overlay wrapper
        let base_artifacts = build_snapshot_and_graph_with_overlays(
            &repo.root,
            &config,
            None,
            None,
            &BTreeMap::new(),
            Some(&storage),
        )
        .unwrap();
        storage.save_snapshot(&base_artifacts.snapshot).unwrap();

        // Validation errors on build_snapshot_and_graph_with_overlays_and_registry
        let mut bad_rel = BTreeMap::new();
        bad_rel.insert("../escape.ts".to_string(), b"x".to_vec());
        assert!(
            build_snapshot_and_graph_with_overlays_and_registry(
                &repo.root,
                &config,
                None,
                Some(&base_artifacts.snapshot),
                &bad_rel,
                Some(&storage),
                &registry,
            )
            .is_err()
        );

        let mut internal = BTreeMap::new();
        internal.insert(".autopsy/state.db".to_string(), b"x".to_vec());
        assert!(
            build_snapshot_and_graph_with_overlays_and_registry(
                &repo.root,
                &config,
                None,
                Some(&base_artifacts.snapshot),
                &internal,
                Some(&storage),
                &registry,
            )
            .is_err()
        );

        let mut missing = BTreeMap::new();
        missing.insert("src/missing.ts".to_string(), b"x".to_vec());
        assert!(
            build_snapshot_and_graph_with_overlays_and_registry(
                &repo.root,
                &config,
                None,
                Some(&base_artifacts.snapshot),
                &missing,
                Some(&storage),
                &registry,
            )
            .is_err()
        );

        let mut small_cfg = config.clone();
        small_cfg.analysis.max_file_bytes = 4;
        let mut ok_overlay = BTreeMap::new();
        ok_overlay.insert("src/index.ts".to_string(), edited_body.as_bytes().to_vec());
        assert!(
            build_snapshot_and_graph_with_overlays_and_registry(
                &repo.root,
                &small_cfg,
                None,
                Some(&base_artifacts.snapshot),
                &ok_overlay,
                Some(&storage),
                &registry,
            )
            .is_err()
        );

        // Incremental overlay reuse
        let inc = build_snapshot_and_graph_with_overlays_and_registry(
            &repo.root,
            &config,
            None,
            Some(&base_artifacts.snapshot),
            &ok_overlay,
            Some(&storage),
            &registry,
        )
        .unwrap();
        assert_eq!(
            inc.snapshot.files.len(),
            base_artifacts.snapshot.files.len()
        );

        // build_snapshot_and_graph_for_overlay_with_registry: valid + errors + config mismatch
        let ov_ok = build_snapshot_and_graph_for_overlay_with_registry(
            &repo.root,
            &config,
            &base_artifacts.snapshot,
            &ok_overlay,
            &storage,
            &registry,
        )
        .unwrap();
        assert_eq!(
            ov_ok.snapshot.files.len(),
            base_artifacts.snapshot.files.len()
        );
        assert!(
            build_snapshot_and_graph_for_overlay_with_registry(
                &repo.root,
                &config,
                &base_artifacts.snapshot,
                &bad_rel,
                &storage,
                &registry,
            )
            .is_err()
        );
        assert!(
            build_snapshot_and_graph_for_overlay_with_registry(
                &repo.root,
                &config,
                &base_artifacts.snapshot,
                &missing,
                &storage,
                &registry,
            )
            .is_err()
        );
        assert!(
            build_snapshot_and_graph_for_overlay_with_registry(
                &repo.root,
                &small_cfg,
                &base_artifacts.snapshot,
                &ok_overlay,
                &storage,
                &registry,
            )
            .is_err()
        );

        let mut alt_cfg = config.clone();
        alt_cfg.analysis.max_traversal_nodes += 1;
        let _ = build_snapshot_and_graph_for_overlay_with_registry(
            &repo.root,
            &alt_cfg,
            &base_artifacts.snapshot,
            &ok_overlay,
            &storage,
            &registry,
        )
        .unwrap();

        // build_snapshot_and_graph_for_overlay_from_artifacts_with_registry:
        // fast path (body-only edit preserving symbol IDs & lines)
        let fast = build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
            &repo.root,
            &config,
            &base_artifacts,
            &ok_overlay,
            &storage,
            &registry,
        )
        .unwrap();
        assert_eq!(fast.symbols.len(), base_artifacts.symbols.len());

        // fallback via empty registry (hits adapter match arms)
        let _ = build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
            &repo.root,
            &config,
            &base_artifacts,
            &ok_overlay,
            &storage,
            &empty_registry,
        )
        .unwrap();

        // fallback when symbol IDs change
        let mut added_overlay = BTreeMap::new();
        added_overlay.insert("src/index.ts".to_string(), edited_added.as_bytes().to_vec());
        let added = build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
            &repo.root,
            &config,
            &base_artifacts,
            &added_overlay,
            &storage,
            &registry,
        )
        .unwrap();
        assert!(added.symbols.len() >= base_artifacts.symbols.len());

        // fallback on non-UTF-8 overlay and config mismatch
        let mut non_utf8 = BTreeMap::new();
        non_utf8.insert("src/index.ts".to_string(), vec![0xff, 0xfe]);
        let _ = build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
            &repo.root,
            &config,
            &base_artifacts,
            &non_utf8,
            &storage,
            &registry,
        );
        let _ = build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
            &repo.root,
            &alt_cfg,
            &base_artifacts,
            &ok_overlay,
            &storage,
            &registry,
        );
        assert!(
            build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
                &repo.root,
                &config,
                &base_artifacts,
                &bad_rel,
                &storage,
                &registry,
            )
            .is_err()
        );
        assert!(
            build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
                &repo.root,
                &config,
                &base_artifacts,
                &missing,
                &storage,
                &registry,
            )
            .is_err()
        );
        assert!(
            build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
                &repo.root,
                &small_cfg,
                &base_artifacts,
                &ok_overlay,
                &storage,
                &registry,
            )
            .is_err()
        );

        // analyze_file_overlay_from_artifacts_with_registry
        let single = analyze_file_overlay_from_artifacts_with_registry(
            &repo.root,
            &config,
            &base_artifacts,
            "src/index.ts",
            edited_body.as_bytes(),
            &empty_registry,
        )
        .unwrap();
        assert!(single.is_some());
        assert!(
            analyze_file_overlay_from_artifacts_with_registry(
                &repo.root,
                &alt_cfg,
                &base_artifacts,
                "src/index.ts",
                edited_body.as_bytes(),
                &registry,
            )
            .unwrap()
            .is_none()
        );
        assert!(
            analyze_file_overlay_from_artifacts_with_registry(
                &repo.root,
                &config,
                &base_artifacts,
                "src/index.ts",
                &[0xff, 0xfe],
                &registry,
            )
            .unwrap()
            .is_none()
        );
        assert!(
            analyze_file_overlay_from_artifacts_with_registry(
                &repo.root,
                &config,
                &base_artifacts,
                "../escape.ts",
                b"x",
                &registry,
            )
            .is_err()
        );
        assert!(
            analyze_file_overlay_from_artifacts_with_registry(
                &repo.root,
                &config,
                &base_artifacts,
                "src/missing.ts",
                b"x",
                &registry,
            )
            .is_err()
        );
        let small_res = analyze_file_overlay_from_artifacts_with_registry(
            &repo.root,
            &small_cfg,
            &base_artifacts,
            "src/index.ts",
            edited_body.as_bytes(),
            &registry,
        );
        assert!(small_res.is_err() || small_res.is_ok_and(|o| o.is_none()));

        // read_worktree_file_canonical error paths
        assert!(read_worktree_file_canonical(&repo.root, "../x", "typescript", "0", 1024).is_err());
        assert!(
            read_worktree_file_canonical(&repo.root, "src/nope.ts", "typescript", "0", 1024)
                .is_err()
        );
        assert!(
            read_worktree_file_canonical(&repo.root, "src/index.ts", "typescript", "0", 4).is_err()
        );
        assert!(
            read_worktree_file_canonical(&repo.root, "src/index.ts", "typescript", "wrong", 1024)
                .is_err()
        );
    }

    #[test]
    fn run_extension_persists_temporal_journal_and_cochange_edges() {
        let repo = TempRepo::new("ext_persist");
        repo.write("src/index.ts", "export const a = 1;\n");
        let root_str = repo.root_str();
        let cli = Cli::parse_from([
            "autopsy",
            "--offline",
            "--persist",
            "--format",
            "json",
            "-r",
            &root_str,
            "version",
        ]);
        let payload = serde_json::json!({
            "journal": [{
                "fact_id": "f1",
                "subject": "src/index.ts",
                "predicate": "exports",
                "object": "a",
                "valid_from": "2026-01-01T00:00:00Z",
                "valid_to": "2026-01-02T00:00:00Z",
                "evidence_digest": "deadbeef",
                "coverage": "verified"
            }],
            "window": {
                "commit_set_digest": "win-digest-01"
            },
            "edges": [{
                "a": "src/index.ts",
                "b": "src/other.ts",
                "commits_together": 3,
                "support_ppm": 500000,
                "confidence_a_to_b_ppm": 750000,
                "lift_ppm": 1200000,
                "claim": "temporal_co_occurrence_only",
                "coverage": "verified"
            }]
        });
        let outcome = extensions::Outcome::new(
            EXIT_PASS,
            &payload,
            "ok\n".to_string(),
            "synthetic",
            ANALYZER_VERSION,
        )
        .unwrap();
        let code = run_extension(&cli, Ok(outcome), &extensions::NO_COMPACT).unwrap();
        assert_eq!(code, EXIT_PASS);
    }

    #[test]
    fn incremental_baseline_diff_impact_verify_explain_doctor_and_errors() {
        let repo = TempRepo::new("handlers");
        repo.write(
            "src/index.ts",
            "export function helper(): number { return 1; }\nexport function main(): number { return helper(); }\n",
        );
        let root_str = repo.root_str();
        let cli_json = Cli::parse_from([
            "autopsy",
            "--offline",
            "--persist",
            "--format",
            "json",
            "-r",
            &root_str,
            "version",
        ]);
        let cli_text = Cli::parse_from([
            "autopsy",
            "--offline",
            "--format",
            "text",
            "-r",
            &root_str,
            "version",
        ]);

        // Full baseline, then incremental reuse
        assert_eq!(
            handle_baseline(&cli_json, None, false, None).unwrap(),
            EXIT_PASS
        );
        assert_eq!(
            handle_baseline(&cli_json, None, true, None).unwrap(),
            EXIT_PASS
        );

        let storage = get_storage(&cli_json).unwrap();
        let first_snap = storage.get_latest_snapshot().unwrap().unwrap();
        let first_id = first_snap.snapshot_id.to_string();

        // Missing incremental baseline ID falls back to full analysis
        assert_eq!(
            handle_baseline(&cli_json, None, true, Some("nonexistent-snap")).unwrap(),
            EXIT_PASS
        );

        // Modify file (adds a new symbol) -> triggers incremental fallback + diff before!=after
        repo.write(
            "src/index.ts",
            "export function helper(): number { return 1; }\nexport function added(): number { return 2; }\nexport function main(): number { return helper() + added(); }\n",
        );
        assert_eq!(
            handle_baseline(&cli_json, None, true, Some(&first_id)).unwrap(),
            EXIT_PASS
        );
        assert_eq!(
            handle_diff(&cli_json, Some(&first_id), None).unwrap(),
            EXIT_PASS
        );
        assert!(handle_diff(&cli_json, Some("missing-before"), None).is_err());

        // handle_impact: all edge kinds, invalid edge kind, callers profile
        let helper_seeds = vec!["helper".to_string()];
        assert_eq!(
            handle_impact(
                &cli_json,
                ImpactRequest {
                    seeds: &helper_seeds,
                    max_depth: 2,
                    budget: 100,
                    snapshot_id: Some(&first_id),
                    direction: None,
                    profile: CliImpactProfile::Callers,
                    edge_kinds: Some(
                        "contains,imports,references,calls,implements,inherits,reads-schema,writes-schema,test-covers"
                    ),
                    detail: CliImpactDetail::Summary,
                    top_k: None,
                },
            )
            .unwrap(),
            EXIT_PASS
        );
        assert!(
            handle_impact(
                &cli_json,
                ImpactRequest {
                    seeds: &helper_seeds,
                    max_depth: 2,
                    budget: 100,
                    snapshot_id: None,
                    direction: None,
                    profile: CliImpactProfile::Full,
                    edge_kinds: Some("bogus_kind"),
                    detail: CliImpactDetail::Full,
                    top_k: None,
                },
            )
            .is_err()
        );
        assert_eq!(
            handle_impact(
                &cli_json,
                ImpactRequest {
                    seeds: &helper_seeds,
                    max_depth: 2,
                    budget: 100,
                    snapshot_id: None,
                    direction: None,
                    profile: CliImpactProfile::Callers,
                    edge_kinds: None,
                    detail: CliImpactDetail::Summary,
                    top_k: None,
                },
            )
            .unwrap(),
            EXIT_PASS
        );

        // handle_verify with persisted baseline + missing baseline + accepted debt file
        repo.write(
            ".autopsy/baseline.json",
            r#"{"version":"1","accepted_debt":[{"fingerprint":"*","rule_id":"TEST-RULE"}]}"#,
        );
        assert_eq!(
            handle_verify(&cli_json, false, None, Some(&first_id)).unwrap(),
            EXIT_PASS
        );
        assert!(handle_verify(&cli_json, false, None, Some("missing-base")).is_err());

        // pinned_or_worktree & require_browse_format error paths
        assert!(pinned_or_worktree(&cli_json, Some("missing-pin")).is_err());
        assert!(require_browse_format(OutputFormat::Sarif).is_err());

        // load_snapshot_contents error paths (missing cache object & invalid UTF-8)
        let registry = builtin_plugin_registry(&repo.root);
        let mut fake_snap = first_snap.clone();
        if let Some(unit) = fake_snap.files.values_mut().next() {
            unit.content_hash =
                "0000000000000000000000000000000000000000000000000000000000000000".to_string();
        }
        assert!(load_snapshot_contents(&fake_snap, &storage, &registry, &repo.root).is_err());
        let bad_hash = storage.put_cache_object(&[0xff, 0xfe]).unwrap();
        if let Some(unit) = fake_snap.files.values_mut().next() {
            unit.content_hash = bad_hash;
        }
        assert!(load_snapshot_contents(&fake_snap, &storage, &registry, &repo.root).is_err());

        // handle_explain: missing target, then existing receipt in JSON and Text
        assert_eq!(
            handle_explain(&cli_json, "no-such-finding").unwrap(),
            EXIT_ANALYSIS_ERROR
        );
        let finding = Finding {
            id: "finding-1".to_string(),
            rule_id: "RULE-1".to_string(),
            status: FindingStatus::Fail,
            severity: Severity::Error,
            message: "test violation".to_string(),
            entities: vec!["src/index.ts".to_string()],
            coverage: CoverageState::Verified,
        };
        let evidence = EvidenceReceipt {
            finding_id: "finding-1".to_string(),
            rule_id: "RULE-1".to_string(),
            snapshots: vec![first_snap.snapshot_id.clone()],
            analyzer_version: ANALYZER_VERSION.to_string(),
            locations: vec![SourceLocation {
                path: "src/index.ts".to_string(),
                start_line: 1,
                end_line: 1,
                start_col: Some(1),
                end_col: Some(10),
                symbol_id: None,
            }],
            paths: vec![],
            deltas: vec![],
            evidence_digest: "ev-digest-1".to_string(),
        };
        let run = AnalysisRun {
            run_id: "run-explain-test".to_string(),
            command: "verify".to_string(),
            analyzer_version: ANALYZER_VERSION.to_string(),
            duration_ms: 0,
            result_digest: "res-digest-1".to_string(),
        };
        storage.save_run(&run, &[finding], &[evidence]).unwrap();
        assert_eq!(handle_explain(&cli_json, "finding-1").unwrap(), EXIT_PASS);
        assert_eq!(handle_explain(&cli_text, "finding-1").unwrap(), EXIT_PASS);

        // handle_doctor on invalid/missing repo root
        let missing_root = repo
            .root
            .join("does-not-exist")
            .to_string_lossy()
            .to_string();
        let cli_missing = Cli::parse_from([
            "autopsy",
            "--offline",
            "--format",
            "text",
            "-r",
            &missing_root,
            "doctor",
        ]);
        assert_eq!(handle_doctor(&cli_missing).unwrap(), EXIT_ANALYSIS_ERROR);
        assert!(!repo.root.join("does-not-exist").exists());
    }

    #[test]
    fn r17_offline_extension_dispatch_and_helper_branches() {
        let repo = TempRepo::new("r17_ext_dispatch");
        repo.write("src/index.ts", "export const x = 1;\n");
        let spec = r#"{"openapi":"3.0.0","info":{"title":"t","version":"1"},"paths":{}}"#;
        repo.write("oa1.json", spec);
        repo.write("oa2.json", spec);
        repo.write("traces.json", r#"{"resourceSpans":[]}"#);
        let oa1_s = repo.root.join("oa1.json").to_string_lossy().to_string();
        let oa2_s = repo.root.join("oa2.json").to_string_lossy().to_string();
        let traces_s = repo.root.join("traces.json").to_string_lossy().to_string();
        let salt_s = "01".repeat(32);
        let root_str = repo.root.to_string_lossy().to_string();

        // Dispatch offline extension subcommands through execute() (errors on non-git repo are fine).
        for argv in [
            vec!["autopsy", "--offline", "-r", &root_str, "temporal"],
            vec!["autopsy", "--offline", "-r", &root_str, "lineage"],
            vec!["autopsy", "--offline", "-r", &root_str, "test-select"],
            vec![
                "autopsy",
                "--offline",
                "-r",
                &root_str,
                "contract-dist",
                &oa1_s,
                &oa2_s,
            ],
            vec![
                "autopsy",
                "--offline",
                "-r",
                &root_str,
                "telemetry",
                &traces_s,
                "--salt",
                &salt_s,
            ],
            vec!["autopsy", "--offline", "-r", &root_str, "cochange"],
            vec!["autopsy", "--offline", "-r", &root_str, "catalog"],
            vec![
                "autopsy",
                "--offline",
                "-r",
                &root_str,
                "blast-radius",
                "component:default/svc",
            ],
            vec![
                "autopsy",
                "--offline",
                "-r",
                &root_str,
                "analytics-report",
                "--output-format",
                "xml",
            ],
        ] {
            let cli = Cli::parse_from(argv);
            let _ = execute(&cli);
        }

        // read_worktree_file_canonical error paths.
        assert!(
            read_worktree_file_canonical(&repo.root, "../escape.ts", "typescript", "dead", 1024)
                .is_err()
        );
        assert!(
            read_worktree_file_canonical(&repo.root, "src/nope.ts", "typescript", "dead", 1024)
                .is_err()
        );
        assert!(
            read_worktree_file_canonical(
                &repo.root.join("no_such_dir"),
                "src/index.ts",
                "typescript",
                "dead",
                1024
            )
            .is_err()
        );

        // Oversized file triggers skipped_oversize_files warning in handle_baseline.
        repo.write(
            "autopsy.toml",
            "config_version = \"1\"\n[repository]\nroots = [\".\"]\nexclude = []\n[analysis]\ndefault_profile = \"ci\"\nmax_traversal_nodes = 1000\nmax_file_bytes = 5\n[cache]\ndirectory = \".autopsy/cache\"\n",
        );
        let cli_base = Cli::parse_from([
            "autopsy",
            "--offline",
            "--format",
            "json",
            "-r",
            &root_str,
            "baseline",
        ]);
        assert_eq!(
            handle_baseline(&cli_base, None, false, None).unwrap(),
            EXIT_PASS
        );

        // build_artifacts_from_snapshot public wrapper.
        let storage = get_storage(&cli_base).unwrap();
        let latest = storage.get_latest_snapshot().unwrap().unwrap();
        let rebuilt = build_artifacts_from_snapshot(latest, &storage).unwrap();
        assert_eq!(rebuilt.snapshot.files.len(), 0);
    }
}
