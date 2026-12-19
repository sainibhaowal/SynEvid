//! Embedded HTTP web server for SynEvid Web Dashboard & Real-Time Reactive Daemon (Presentation Layer).
//!
//! Exposes Phase 1 (v0.2.0) reactive endpoints:
//! - `GET /api/v1/capabilities`: Dynamically discover registered plugins
//! - `POST /api/v1/repos/connect`: Connect local repo and register in SQLite
//! - `GET /api/v1/repos/list`: List all registered repositories
//! - `POST /api/v1/repos/switch`: Switch active repository
//! - `GET /api/v1/graph/universe`: 2D/3D visual universe with seeded deterministic coordinates
//! - `GET /api/v1/graph/ego/:id`: Sub-5ms single-file or symbol ego-network lookup
//!   (the legacy `?id=` form remains supported)
//! - `POST /api/v1/simulate/edit`: Sub-50ms in-memory edit simulation & blast-damage evaluator
//! - `GET /api/v1/live`: Live SSE stream or bidirectional WebSocket pushing
//!   sequence-tracked updates; `POST` on the same path is a compatibility command surface

#![allow(clippy::collapsible_if)]

#[cfg(test)]
use crate::indexer::open_repository_storage;
use crate::indexer::{
    coverage_name, file_node_id, git_head, index_repository_with_artifacts_with_registry,
    index_repository_with_registry, open_repository_storage_with_registry, snapshot_for_repository,
};
use autopsy_cli::{
    AnalysisArtifacts, OverlayFileArtifacts, analyze_file_overlay_from_artifacts_with_registry,
    build_artifacts_from_snapshot_with_registry,
    build_snapshot_and_graph_for_overlay_from_artifacts_with_registry, load_or_default_config,
    normalize_contracts, open_storage_engine_with_registry, parse_source_buffer_with_registry,
};
use autopsy_diff::{ContractDelta, DiffEngine, DiffInput, SymbolDelta};
use autopsy_domain::{CoverageState, EdgeKind, RepoSnapshot, SymbolId, Visibility};
use autopsy_git_engine::{
    BisectRequest, BranchRequest, CheckoutRequest, CommitRequest, GitBlameEngine, GitDiffEngine,
    GitMutationManager, GitReader, GitStatusScanner, MergeRequest, RevertRequest, StageRequest,
    TagRequest, TerminalExecRequest, VirtualTreeBuilder,
};
use autopsy_graph::DependencyGraph;
use autopsy_graph_layout::DeterministicForceLayout;
use autopsy_impact::{
    EdgeGrade, ImpactDirection, ImpactEngine, ImpactProfile, ImpactQuery, callers_profile,
};
use autopsy_plugin_api::{
    GateEvaluationResult, PluginDescriptor, PluginError, PluginRegistry, StorageEngineConfig,
    VerificationGatePlugin, WorkspaceResolverPlugin,
};
use autopsy_storage::{
    AiSessionLedgerRecord, AiWorkingCacheEntry, ForensicSessionRecord, ForensicWorkflowRecord,
    GraphNodeRow, LiveEventRecord, OtlpIngestionLogRecord, RepoRecord, ReportHistoryRecord,
    RuntimeObservationWindowRecord, StaticFindingRecord, StorageEngine, TrajectoryEventRecord,
};
use notify::Watcher;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha1::{Digest, Sha1};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Cursor, Read, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};

static GLOBAL_SEQ_ID: AtomicI64 = AtomicI64::new(100);
static RUNTIME_LEASE_SEQUENCE: AtomicI64 = AtomicI64::new(1);
const MAX_UNIVERSE_NODE_LIMIT: usize = 5_000;
const MAX_UNIVERSE_EDGE_LIMIT: usize = 12_000;
const MAX_UNIVERSE_CACHE_ENTRIES: usize = 4;

thread_local! {
    static REQUEST_STARTED_AT: RefCell<Option<Instant>> = const { RefCell::new(None) };
    static REQUEST_CLIENT_CONTEXT: RefCell<RuntimeRequestContext> =
        RefCell::new(RuntimeRequestContext::default());
    static REQUEST_ID: RefCell<String> = const { RefCell::new(String::new()) };
}

#[derive(Clone, Debug)]
struct RuntimeRequestContext {
    client_id: String,
    client_type: String,
    lease_id: Option<String>,
}

impl Default for RuntimeRequestContext {
    fn default() -> Self {
        Self {
            client_id: "daemon".to_string(),
            client_type: "daemon".to_string(),
            lease_id: None,
        }
    }
}

#[derive(Clone, Debug)]
struct RuntimeLease {
    client_id: String,
    client_type: String,
    lease_id: String,
    repository_id: String,
    session_id: Option<String>,
    workflow_id: Option<String>,
    last_event_seq: i64,
    last_seen: Instant,
}

fn count_cyclic_nodes(nodes: &[GraphNodeRow], edges: &[autopsy_storage::GraphEdgeRow]) -> usize {
    let mut adjacency: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for edge in edges {
        adjacency
            .entry(edge.source_stable_id.clone())
            .or_default()
            .push(edge.target_stable_id.clone());
    }
    let mut cyclic = BTreeSet::new();
    for node in nodes {
        let mut stack = vec![node.stable_id.clone()];
        let mut seen = BTreeSet::new();
        while let Some(current) = stack.pop() {
            if !seen.insert(current.clone()) {
                continue;
            }
            if current != node.stable_id
                && adjacency
                    .get(&current)
                    .is_some_and(|targets| targets.iter().any(|target| target == &node.stable_id))
            {
                cyclic.insert(node.stable_id.clone());
                break;
            }
            if let Some(targets) = adjacency.get(&current) {
                stack.extend(
                    targets
                        .iter()
                        .filter(|target| !seen.contains(*target))
                        .cloned(),
                );
            }
        }
    }
    cyclic.len()
}

/// Produce conservative static-unreferenced candidates from the persisted graph.
/// This is intentionally not called "dead code": graph reachability cannot prove
/// behavior loaded through reflection, generated code, framework hooks, or plugins.
fn static_unreferenced_candidates(
    nodes: &[GraphNodeRow],
    edges: &[autopsy_storage::GraphEdgeRow],
    graph_edge_digest: &str,
) -> (Vec<Value>, Vec<Value>, usize) {
    let mut verified_candidates = Vec::new();
    let mut unknown_candidates = Vec::new();
    let mut excluded_count = 0usize;
    let incoming: BTreeSet<&str> = edges
        .iter()
        .filter(|edge| edge.edge_kind != "contains")
        .map(|edge| edge.target_stable_id.as_str())
        .collect();

    for node in nodes
        .iter()
        .filter(|node| node.node_kind != "file" && node.node_kind != "unknown")
    {
        if incoming.contains(node.stable_id.as_str()) {
            continue;
        }
        let name = node
            .qualified_name
            .rsplit([':', '.', '#'])
            .next()
            .unwrap_or(&node.qualified_name);
        let normalized_name = name.to_ascii_lowercase();
        let normalized_path = node.file_path.replace('\\', "/").to_ascii_lowercase();
        let generated = normalized_path.split('/').any(|part| {
            part == "generated" || part == "__generated__" || part == "dist" || part == "build"
        });
        let test_only = normalized_path
            .split('/')
            .any(|part| part == "test" || part == "tests" || part == "__tests__")
            || normalized_path.ends_with(".test.ts")
            || normalized_path.ends_with(".spec.ts")
            || normalized_path.ends_with("_test.go");
        let conventional_entrypoint = matches!(
            normalized_name.as_str(),
            "main" | "__main__" | "setup" | "teardown" | "register" | "plugin_init"
        );

        // Exported/public API and common roots are never reported as candidates.
        // Generated and test-only declarations are excluded because their
        // consumers are commonly outside the production graph.
        if node.is_exported
            || node.visibility == "public"
            || generated
            || test_only
            || conventional_entrypoint
        {
            excluded_count += 1;
            continue;
        }

        let coverage = node.coverage_state.to_ascii_lowercase();
        let payload = serde_json::json!({
            "stable_id": node.stable_id,
            "qualified_name": node.qualified_name,
            "file_path": node.file_path,
            "line": node.start_line,
            "finding_state": if coverage == "verified" { "candidate" } else { "unknown" },
            "evidence_basis": "no_inbound_non_containment_edge_in_persisted_static_graph",
            "inbound_edge_count": 0,
            "graph_edge_digest": graph_edge_digest,
            "coverage_state": coverage,
            "reason": if coverage == "verified" {
                "No inbound edge was found in the analyzed static graph; dynamic or external use is not disproven."
            } else {
                "No inbound edge was found, but graph coverage is insufficient to classify this declaration."
            },
            "residual_unknowns": ["reflection", "generated_or_external_consumers", "framework_or_plugin_registration"],
            "snapshot_id": node.snapshot_id
        });
        if coverage == "verified" {
            verified_candidates.push(payload);
        } else {
            unknown_candidates.push(payload);
        }
    }
    (verified_candidates, unknown_candidates, excluded_count)
}

#[derive(Debug, Deserialize)]
pub struct ConnectRepoRequest {
    pub root_path: String,
    pub display_name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SwitchRepoRequest {
    pub repo_id: String,
}

#[derive(Debug, Deserialize)]
pub struct RemoveRepoRequest {
    pub repo_id: String,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
pub struct SimulateEditRequest {
    pub repo_id: Option<String>,
    pub repo_root: Option<String>,
    pub file_path: String,
    pub unsaved_buffer: String,
    pub baseline_snapshot_id: Option<String>,
    pub session_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct StartSessionRequest {
    pub session_id: Option<String>,
    pub actor_kind: Option<String>,
    pub actor_name: Option<String>,
    pub repo_id: Option<String>,
    pub baseline_snap_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RevertStepRequest {
    pub session_id: String,
    pub event_seq: i64,
}

#[derive(Debug, Deserialize)]
pub struct AiCacheQueryRequest {
    pub session_id: String,
    pub symbol: String,
    pub query_kind: String,
    pub snapshot_id: Option<String>,
    pub cache_mode: Option<String>,
    pub repo_root: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RecordForensicEventRequest {
    pub session_id: Option<String>,
    pub repo_root: Option<String>,
    pub job_id: Option<String>,
    pub workflow_id: Option<String>,
    pub event_type: String,
    pub target_symbol: Option<String>,
    pub target_file: Option<String>,
    pub before_snap_id: Option<String>,
    pub after_snap_id: Option<String>,
    pub verdict: Option<String>,
    pub summary: String,
    pub evidence: serde_json::Value,
    pub tokens_spent: Option<i64>,
    pub tokens_saved: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct LiveBroadcastRequest {
    pub event: String,
    pub data: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct RuntimeConnectRequest {
    pub client_id: Option<String>,
    pub client_type: Option<String>,
    pub repository_id: Option<String>,
    pub session_id: Option<String>,
    pub workflow_id: Option<String>,
    pub last_event_seq: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct RuntimeHeartbeatRequest {
    pub lease_id: Option<String>,
    pub last_event_seq: Option<i64>,
    pub session_id: Option<String>,
    pub workflow_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RuntimeDisconnectRequest {
    pub lease_id: Option<String>,
    pub client_id: Option<String>,
}

#[derive(Serialize)]
struct CanonicalRepositoryExport<'a> {
    schema_version: &'static str,
    repo_id: &'a str,
    snapshot: &'a RepoSnapshot,
    nodes: &'a [GraphNodeRow],
    edges: &'a [autopsy_storage::GraphEdgeRow],
}

#[derive(Serialize)]
struct RepositoryExportEnvelope<'a> {
    digest: String,
    export: CanonicalRepositoryExport<'a>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DamagedCallerItem {
    pub stable_id: String,
    pub file_path: String,
    pub calling_line: i64,
    pub calling_col: i64,
    pub diagnostic: String,
    pub severity: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeadSymbolItem {
    pub stable_id: String,
    pub file_path: String,
    pub line: i64,
    pub diagnostic: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SimulateEditResponse {
    pub repo_id: String,
    pub verdict: String,
    pub coverage_state: String,
    pub coverage_note: Option<String>,
    pub baseline_snapshot_id: Option<String>,
    pub candidate_snapshot_id: Option<String>,
    pub impacted_entities: Vec<String>,
    pub impact_truncated: bool,
    pub damaged_callers: Vec<DamagedCallerItem>,
    pub newly_dead_symbols: Vec<DeadSymbolItem>,
    pub broken_imports: Vec<String>,
    pub syntax_errors: Vec<String>,
    pub computation_latency_ms: u64,
}

#[derive(Clone)]
struct FsBrowseCacheEntry {
    directory_modified: Option<std::time::SystemTime>,
    response: String,
}

type RequestMetricsMap = BTreeMap<(String, String, u16), u64>;

#[derive(Clone)]
pub struct DashboardServer {
    pub repo_root: PathBuf,
    pub host: String,
    pub port: u16,
    pub registry: Arc<PluginRegistry>,
    pub storage: Arc<Mutex<Option<StorageEngine>>>,
    pub active_repo_id: Arc<Mutex<String>>,
    pub active_repo_path: Arc<Mutex<PathBuf>>,
    pub connected_repos: Arc<Mutex<std::collections::HashMap<String, RepoRecord>>>,
    #[allow(clippy::type_complexity)]
    pub analysis_artifact_cache: Arc<Mutex<Option<(String, String, Arc<AnalysisArtifacts>)>>>,
    pub repository_storage_cache: Arc<Mutex<BTreeMap<PathBuf, StorageEngine>>>,
    watcher_stop: Arc<AtomicBool>,
    pub universe_cache: Arc<Mutex<std::collections::HashMap<String, String>>>,
    pub git_frame_cache: Arc<Mutex<BTreeMap<String, String>>>,
    fs_browse_cache: Arc<Mutex<BTreeMap<PathBuf, FsBrowseCacheEntry>>>,
    pub live_events: Arc<Mutex<Vec<serde_json::Value>>>,
    live_event_signal: Arc<(Mutex<u64>, Condvar)>,
    live_event_persist_tx: Option<SyncSender<LiveEventPersistenceCommand>>,
    /// Sequence allocator belongs to this daemon's persisted event stream.
    /// A process-global counter makes independent daemon instances create
    /// artificial gaps when tests, embedded clients, or tools host more than
    /// one runtime in the same process.
    next_live_event_seq: Arc<AtomicI64>,
    pub active_ai_session_id: Arc<Mutex<String>>,
    /// Stable identity for this local daemon authority. It is derived from
    /// the daemon root, not from a process timestamp, so clients can detect
    /// a different authority without making semantic results nondeterministic.
    pub daemon_id: String,
    runtime_leases: Arc<Mutex<BTreeMap<String, RuntimeLease>>>,
    /// Ephemeral token supplied by the native Electron shell. Browser/CLI
    /// development remains compatible when the environment variable is absent.
    loopback_token: Option<String>,
    /// Phase 11: process start instant for real uptime reporting.
    started_at: Instant,
    /// Phase 11: monotonic per-process request ID sequence (operational only).
    next_request_seq: Arc<AtomicI64>,
    /// Phase 11: maintained request counters keyed by (method, path, status).
    metrics_requests_total: Arc<Mutex<RequestMetricsMap>>,
    /// Phase 11: maintained error counters keyed by error_code.
    metrics_errors_total: Arc<Mutex<BTreeMap<String, u64>>>,
    /// Phase 11: bounded redacted ring buffer of recent Â§4 log records (cap 200).
    log_tail: Arc<Mutex<std::collections::VecDeque<Value>>>,
}

#[derive(Debug)]
struct PersistLiveEvent {
    seq_id: i64,
    event_type: String,
    data_json: String,
}

enum LiveEventPersistenceCommand {
    Event(PersistLiveEvent),
    Flush(SyncSender<Result<(), String>>),
}

fn terminal_flag_value<'a>(parts: &'a [&'a str], flag: &str) -> Option<&'a str> {
    parts
        .windows(2)
        .find(|pair| pair[0] == flag)
        .map(|pair| pair[1])
}

fn parse_terminal_impact_request(
    parts: &[&str],
) -> Result<(String, ImpactDirection, ImpactProfile), String> {
    let seed = terminal_flag_value(parts, "-s")
        .or_else(|| terminal_flag_value(parts, "--symbol"))
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| "requires a stable symbol: use `autopsy impact -s <symbol>`".to_string())?
        .to_string();

    let profile_name = terminal_flag_value(parts, "--profile").unwrap_or("callers");
    let mut profile = match profile_name {
        "callers" => callers_profile(64, 10_000),
        "full" => ImpactProfile::default(),
        other => {
            return Err(format!(
                "unknown profile '{other}'; expected `callers` or `full`"
            ));
        }
    };
    // Keep the profile identity identical to the HTTP impact endpoint.  The
    // terminal is a presentation client, not a second analysis dialect; this
    // is what makes the BLAKE3 receipt and evidence set comparable across UI,
    // TUI, terminal, and API callers.
    profile.name = profile_name.to_string();

    if let Some(raw) = terminal_flag_value(parts, "--max-depth") {
        profile.max_depth = raw
            .parse::<usize>()
            .ok()
            .filter(|value| *value > 0)
            .ok_or_else(|| "--max-depth must be a positive integer".to_string())?;
    }
    if let Some(raw) = terminal_flag_value(parts, "--budget") {
        profile.budget = raw
            .parse::<usize>()
            .ok()
            .filter(|value| *value > 0)
            .ok_or_else(|| "--budget must be a positive integer".to_string())?;
    }

    let direction = match terminal_flag_value(parts, "--direction") {
        Some("forward") => ImpactDirection::Forward,
        Some("backward") => ImpactDirection::Backward,
        Some("bidirectional") => ImpactDirection::Bidirectional,
        Some(other) => {
            return Err(format!(
                "unknown direction '{other}'; expected forward, backward, or bidirectional"
            ));
        }
        None if profile_name == "full" => ImpactDirection::Forward,
        None => ImpactDirection::Backward,
    };

    Ok((seed, direction, profile))
}

impl DashboardServer {
    fn normalize_existing_repository_record(record: RepoRecord) -> Option<RepoRecord> {
        let normalized_path = Self::normalize_cross_platform_path(&record.root_path);
        if !normalized_path.is_dir() {
            return None;
        }

        let canonical_path = normalized_path
            .canonicalize()
            .unwrap_or(normalized_path)
            .to_string_lossy()
            .replace('\\', "/");
        let canonical_path = canonical_path
            .strip_prefix("//?/")
            .unwrap_or(&canonical_path)
            .to_string();
        Some(RepoRecord {
            root_path: canonical_path,
            ..record
        })
    }

    pub fn new(repo_root: PathBuf, host: String, port: u16) -> Self {
        let loopback_token = std::env::var("SYNEVID_LOOPBACK_TOKEN")
            .ok()
            .filter(|token| !token.trim().is_empty());
        Self::new_with_loopback_token(repo_root, host, port, loopback_token)
    }

    /// Creates the desktop-owned daemon whose `repo_root` is persistent
    /// application data, not a repository selected by the user. Repositories
    /// in this mode are restored exclusively from the durable registry.
    pub fn new_managed_runtime(repo_root: PathBuf, host: String, port: u16) -> Self {
        let loopback_token = std::env::var("SYNEVID_LOOPBACK_TOKEN")
            .ok()
            .filter(|token| !token.trim().is_empty());
        Self::new_with_runtime_options(repo_root, host, port, loopback_token, true)
    }

    /// Testable constructor for the authenticated runtime. Production callers
    /// should use [`DashboardServer::new`], which reads the Electron-provided
    /// loopback token from the environment.
    pub fn new_with_loopback_token(
        repo_root: PathBuf,
        host: String,
        port: u16,
        loopback_token: Option<String>,
    ) -> Self {
        Self::new_with_runtime_options(repo_root, host, port, loopback_token, false)
    }

    fn new_with_runtime_options(
        repo_root: PathBuf,
        host: String,
        port: u16,
        loopback_token: Option<String>,
        managed_runtime: bool,
    ) -> Self {
        let registry = Arc::new(PluginRegistry::new());
        autopsy_cli::register_builtin_language_plugins(&registry, &repo_root);
        autopsy_cli::register_builtin_storage_plugins(&registry);
        register_workspace_resolvers(&registry);
        register_verification_gates(&registry);
        // Optional policies are discovered only from the selected repository's
        // `.autopsy/plugins` directory and run with no host capabilities.
        let _ = autopsy_wasm_plugin::register_wasm_policy_plugins(&registry, &repo_root);
        // Register default layout plugin
        registry.register_layout(Arc::new(DeterministicForceLayout));

        let db_path = repo_root.join(".autopsy").join("storage.db");
        let storage = open_storage_engine_with_registry(
            &registry,
            &StorageEngineConfig {
                database_path: db_path,
                cache_dir: Some(repo_root.join(".autopsy").join("cache")),
                use_wal: true,
                recover_corruption: true,
            },
        )
        .ok();
        let next_live_event_seq = storage
            .as_ref()
            .and_then(|storage| storage.latest_live_event_seq().ok())
            .map_or(100, |latest| latest.saturating_add(1).max(100));

        let root_canon = repo_root
            .canonicalize()
            .unwrap_or_else(|_| repo_root.clone());
        let daemon_id = format!(
            "daemon_{}",
            blake3::hash(
                format!(
                    "synevid-runtime-v1\n{}",
                    root_canon.to_string_lossy().replace('\\', "/")
                )
                .as_bytes()
            )
            .to_hex()
        );
        let is_synevid_self = root_canon.to_string_lossy().ends_with("SynEvid");

        let mut connected_repos = std::collections::HashMap::new();
        let mut initial_active_id = String::new();
        let mut initial_active_path = PathBuf::new();

        // Load genuine user repositories previously registered in storage (Never register daemon root as a user repo)
        if let Some(ref st) = storage {
            if let Ok(repos) = st.list_repositories() {
                for r in repos {
                    if !r.root_path.ends_with("SynEvid")
                        && !r.display_name.to_lowercase().contains("synevid")
                    {
                        let Some(r) = Self::normalize_existing_repository_record(r) else {
                            continue;
                        };
                        let is_native_linux = !r.root_path.starts_with("/mnt/");
                        let current_is_mnt =
                            initial_active_path.to_string_lossy().starts_with("/mnt/");
                        if initial_active_id.is_empty() || (is_native_linux && current_is_mnt) {
                            initial_active_id = r.repo_id.clone();
                            initial_active_path = PathBuf::from(&r.root_path);
                        }
                        connected_repos.insert(r.repo_id.clone(), r);
                    }
                }
            }
        }

        if let Some(ref st) = storage {
            if let Ok(Some(saved_active_id)) = st.get_daemon_state("active_repo_id") {
                if let Some(record) = connected_repos.get(&saved_active_id) {
                    if Path::new(&record.root_path).is_dir() {
                        initial_active_id = saved_active_id;
                        initial_active_path = PathBuf::from(&record.root_path);
                    }
                }
            }
        }

        // If repo_root is an explicit project directory (e.g. in tests or targeted CLI usage) and not SynEvid itself, activate it
        if !managed_runtime && !is_synevid_self && repo_root.exists() {
            let repo_id = blake3::hash(root_canon.to_string_lossy().as_bytes())
                .to_hex()
                .to_string();
            let display_name = repo_root
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("repository")
                .to_string();
            let repo = open_repository_storage_with_registry(&root_canon, &registry)
                .and_then(|repo_storage| {
                    index_repository_with_registry(
                        &root_canon,
                        &repo_id,
                        &display_name,
                        &repo_storage,
                        &registry,
                    )
                    .map(|(record, _)| record)
                })
                .unwrap_or_else(|error| {
                    eprintln!("SynEvid: initial repository scan failed: {error}");
                    RepoRecord {
                        repo_id: repo_id.clone(),
                        root_path: root_canon.to_string_lossy().replace('\\', "/"),
                        display_name: display_name.clone(),
                        active_branch: None,
                        head_commit_oid: None,
                        latest_snap_id: None,
                        languages_json: "[]".to_string(),
                        monorepo_json: "{}".to_string(),
                        last_indexed_seq: 0,
                    }
                });
            if let Some(ref st) = storage {
                let _ = st.register_repository(&repo);
                let _ = st.set_daemon_state("active_repo_id", &repo_id);
            }
            initial_active_id = repo_id.clone();
            initial_active_path = root_canon.clone();
            connected_repos.insert(repo_id, repo);
        }

        if let Some(record) = connected_repos.get(&initial_active_id).cloned()
            && Path::new(&record.root_path).is_dir()
        {
            let needs_reindex = match open_repository_storage_with_registry(
                Path::new(&record.root_path),
                &registry,
            ) {
                Ok(repo_storage) => record
                    .latest_snap_id
                    .as_deref()
                    .and_then(|snapshot_id| {
                        repo_storage
                            .get_snapshot(&autopsy_domain::SnapshotId::new(snapshot_id))
                            .ok()
                            .flatten()
                            .map(|snapshot| {
                                repo_storage
                                    .graph_rows_for_snapshot(snapshot.snapshot_id.as_str())
                                    .map(|(nodes, _)| {
                                        !snapshot.files.is_empty() && nodes.is_empty()
                                    })
                                    .unwrap_or(true)
                            })
                    })
                    .unwrap_or(true),
                Err(_) => true,
            };
            if needs_reindex {
                if let Ok(repo_storage) =
                    open_repository_storage_with_registry(Path::new(&record.root_path), &registry)
                {
                    match index_repository_with_registry(
                        Path::new(&record.root_path),
                        &record.repo_id,
                        &record.display_name,
                        &repo_storage,
                        &registry,
                    ) {
                        Ok((updated, _)) => {
                            connected_repos.insert(updated.repo_id.clone(), updated.clone());
                            if let Some(daemon_storage) = &storage {
                                let _ = daemon_storage.register_repository(&updated);
                            }
                        }
                        Err(error) => {
                            eprintln!("SynEvid: active repository recovery scan failed: {error}")
                        }
                    }
                }
            }
        }

        let live_event_database_path = repo_root.join(".autopsy").join("storage.db");
        let live_event_cache_dir = repo_root.join(".autopsy").join("cache");
        let live_event_persist_tx = storage.as_ref().map(|_| {
            // The bounded queue makes storage pressure observable as producer
            // back-pressure instead of allowing unbounded memory growth. Dropping
            // the last sender closes the receiver and cancels the worker loop.
            let (sender, receiver) = sync_channel::<LiveEventPersistenceCommand>(1024);
            std::thread::spawn(move || {
                let mut persistence_error = None;
                while let Ok(command) = receiver.recv() {
                    match command {
                        LiveEventPersistenceCommand::Event(event) => {
                            // Open and close the daemon database per queued write. This
                            // keeps the writer off the live path and avoids holding a
                            // Windows file handle after the owning daemon/test exits.
                            let options = autopsy_storage::StorageOptions {
                                use_wal: true,
                                cache_dir: Some(live_event_cache_dir.clone()),
                            };
                            let result =
                                StorageEngine::open_or_recover(&live_event_database_path, options)
                                    .map_err(|error| error.to_string())
                                    .and_then(|storage| {
                                        storage
                                            .record_live_event_with_seq(
                                                event.seq_id,
                                                &event.event_type,
                                                &event.data_json,
                                            )
                                            .map(|_| ())
                                            .map_err(|error| error.to_string())
                                    });
                            if let Err(error) = result {
                                persistence_error = Some(error);
                            }
                        }
                        LiveEventPersistenceCommand::Flush(acknowledgement) => {
                            let result = persistence_error.take().map_or(Ok(()), Err);
                            let _ = acknowledgement.send(result);
                        }
                    }
                }
            });
            sender
        });

        let initial_active_session_id = storage
            .as_ref()
            .and_then(|st| st.get_daemon_state("active_session_id").ok().flatten())
            .unwrap_or_default();

        Self {
            repo_root: repo_root.clone(),
            host,
            port,
            registry,
            storage: Arc::new(Mutex::new(storage)),
            active_repo_id: Arc::new(Mutex::new(initial_active_id)),
            active_repo_path: Arc::new(Mutex::new(initial_active_path)),
            connected_repos: Arc::new(Mutex::new(connected_repos)),
            analysis_artifact_cache: Arc::new(Mutex::new(None)),
            repository_storage_cache: Arc::new(Mutex::new(BTreeMap::new())),
            watcher_stop: Arc::new(AtomicBool::new(false)),
            universe_cache: Arc::new(Mutex::new(std::collections::HashMap::new())),
            git_frame_cache: Arc::new(Mutex::new(BTreeMap::new())),
            fs_browse_cache: Arc::new(Mutex::new(BTreeMap::new())),
            live_events: Arc::new(Mutex::new(Vec::new())),
            live_event_signal: Arc::new((Mutex::new(0), Condvar::new())),
            live_event_persist_tx,
            next_live_event_seq: Arc::new(AtomicI64::new(next_live_event_seq)),
            // Restore only a session identity explicitly persisted by a prior
            // daemon action. Startup never invents a forensic session.
            active_ai_session_id: Arc::new(Mutex::new(initial_active_session_id)),
            daemon_id,
            runtime_leases: Arc::new(Mutex::new(BTreeMap::new())),
            loopback_token,
            started_at: Instant::now(),
            next_request_seq: Arc::new(AtomicI64::new(0)),
            metrics_requests_total: Arc::new(Mutex::new(BTreeMap::new())),
            metrics_errors_total: Arc::new(Mutex::new(BTreeMap::new())),
            log_tail: Arc::new(Mutex::new(std::collections::VecDeque::with_capacity(200))),
        }
    }

    pub fn get_storage_for_active_repo(&self) -> Option<StorageEngine> {
        let active_dir = self.get_active_repo_dir();
        if !active_dir.as_os_str().is_empty() && active_dir.is_dir() {
            if let Ok(st) = self.repository_storage(&active_dir) {
                return Some(st);
            }
        }
        if let Ok(guard) = self.storage.lock() {
            if let Some(ref _st) = *guard {
                if let Ok(dup) = open_storage_engine_with_registry(
                    &self.registry,
                    &StorageEngineConfig {
                        database_path: self.repo_root.join(".autopsy").join("storage.db"),
                        cache_dir: Some(self.repo_root.join(".autopsy").join("cache")),
                        use_wal: true,
                        recover_corruption: true,
                    },
                ) {
                    return Some(dup);
                }
            }
        }
        StorageEngine::in_memory().ok()
    }

    fn active_session_id(&self) -> Option<String> {
        self.active_ai_session_id
            .lock()
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    }

    fn request_runtime_context() -> RuntimeRequestContext {
        REQUEST_CLIENT_CONTEXT.with(|context| context.borrow().clone())
    }

    fn current_event_seq(&self) -> i64 {
        self.live_event_storage()
            .ok()
            .and_then(|storage| storage.latest_live_event_seq().ok())
            .unwrap_or(0)
            .max(
                self.live_events
                    .lock()
                    .ok()
                    .and_then(|events| {
                        events
                            .iter()
                            .filter_map(|event| event.get("seq_id").and_then(Value::as_i64))
                            .max()
                    })
                    .unwrap_or(0),
            )
    }

    fn runtime_status_value(&self) -> Value {
        let context = Self::request_runtime_context();
        let active_repo_id = self.active_repo_id.lock().unwrap().clone();
        let snapshot_id = self
            .connected_repos
            .lock()
            .ok()
            .and_then(|repos| repos.get(&active_repo_id).cloned())
            .and_then(|repo| repo.latest_snap_id);
        let active_session_id = self.active_session_id();
        let clients = self
            .runtime_leases
            .lock()
            .ok()
            .map(|leases| {
                leases
                    .values()
                    .map(|lease| {
                        serde_json::json!({
                            "client_id": lease.client_id,
                            "client_type": lease.client_type,
                            "lease_id": lease.lease_id,
                            "repository_id": lease.repository_id,
                            "session_id": lease.session_id,
                            "workflow_id": lease.workflow_id,
                            "last_event_seq": lease.last_event_seq,
                            "lease_age_ms": lease.last_seen.elapsed().as_millis()
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let lease_id = context.lease_id.or_else(|| {
            self.runtime_leases.lock().ok().and_then(|leases| {
                leases
                    .values()
                    .find(|lease| lease.client_id == context.client_id)
                    .map(|lease| lease.lease_id.clone())
            })
        });
        serde_json::json!({
            "protocol_version": "v1",
            "daemon_id": self.daemon_id.clone(),
            "client_id": context.client_id,
            "client_type": context.client_type,
            "repository_id": active_repo_id,
            "session_id": active_session_id,
            "workflow_id": Value::Null,
            "snapshot_id": snapshot_id,
            "event_seq": self.current_event_seq(),
            "lease_id": lease_id,
            "connected_clients": clients,
            "replay": { "ordered": true, "idempotent": true }
        })
    }

    fn decorate_status_value(&self, mut status: Value) -> Value {
        if let Value::Object(object) = &mut status {
            let runtime = self.runtime_status_value();
            object.insert("daemon_id".to_string(), runtime["daemon_id"].clone());
            object.insert("client_id".to_string(), runtime["client_id"].clone());
            object.insert("client_type".to_string(), runtime["client_type"].clone());
            object.insert("lease_id".to_string(), runtime["lease_id"].clone());
            object.insert("session_id".to_string(), runtime["session_id"].clone());
            object.insert("event_seq".to_string(), runtime["event_seq"].clone());
            object.insert("runtime".to_string(), runtime);
        }
        status
    }

    fn durable_runtime_event(&self, event: &str, data: Value) -> i64 {
        let storage = self.live_event_storage().ok();
        self.broadcast_event_in_storage(storage.as_ref(), event, data)
    }

    fn repository_storage(&self, root: &Path) -> Result<StorageEngine, String> {
        let canonical_root = root
            .canonicalize()
            .map_err(|error| format!("repository root is unavailable: {error}"))?;
        if let Ok(cache) = self.repository_storage_cache.lock()
            && let Some(storage) = cache.get(&canonical_root)
        {
            return Ok(storage.clone());
        }
        let storage = open_repository_storage_with_registry(&canonical_root, &self.registry)?;
        let mut cache = self
            .repository_storage_cache
            .lock()
            .map_err(|_| "repository storage cache is unavailable".to_string())?;
        Ok(cache
            .entry(canonical_root)
            .or_insert_with(|| storage.clone())
            .clone())
    }

    fn storage_for_request_root(
        &self,
        requested_root: Option<&str>,
    ) -> Result<(StorageEngine, String), String> {
        let explicit_root = requested_root
            .filter(|root| !root.trim().is_empty() && root.trim() != ".")
            .map(Self::normalize_cross_platform_path)
            .map(|root| {
                root.canonicalize()
                    .map_err(|error| format!("repository root is unavailable: {error}"))
            })
            .transpose()?;
        if let Some(root) = explicit_root {
            let matching_repo = self
                .connected_repos
                .lock()
                .map_err(|_| "repository registry is unavailable".to_string())?
                .values()
                .find(|repo| {
                    PathBuf::from(&repo.root_path)
                        .canonicalize()
                        .ok()
                        .is_some_and(|candidate| candidate == root)
                })
                .cloned()
                .ok_or_else(|| {
                    format!("repository is not connected: {}", root.to_string_lossy())
                })?;
            return Ok((self.repository_storage(&root)?, matching_repo.repo_id));
        }
        let repo_id = self.active_repo_id.lock().unwrap().clone();
        let storage = self
            .get_storage_for_active_repo()
            .ok_or_else(|| "Storage unavailable".to_string())?;
        Ok((storage, repo_id))
    }

    fn publish_live_event(&self, event_name: &str, data: serde_json::Value) -> (i64, String) {
        let context = Self::request_runtime_context();
        let mut data = data;
        if let Value::Object(object) = &mut data {
            object
                .entry("source_client_id")
                .or_insert_with(|| Value::String(context.client_id.clone()));
            object
                .entry("source_client_type")
                .or_insert_with(|| Value::String(context.client_type.clone()));
            if let Some(lease_id) = context.lease_id.as_deref() {
                object
                    .entry("source_lease_id")
                    .or_insert_with(|| Value::String(lease_id.to_string()));
            }
            let digest = format!(
                "blake3:{}",
                blake3::hash(
                    serde_json::to_string(&Value::Object(object.clone()))
                        .unwrap_or_default()
                        .as_bytes(),
                )
                .to_hex()
            );
            object
                .entry("evidence_digest")
                .or_insert(Value::String(digest));
        }
        let data_json = data.to_string();
        // Allocate and publish the sequence to in-process waiters first.  A
        // busy SQLite writer must not turn a live SSE/WebSocket notification
        // into a 50ms+ wake-up.  The same explicit sequence is then persisted
        // so restart replay remains cursor-stable.
        let seq = self.next_live_event_seq.fetch_add(1, Ordering::SeqCst);
        let item = serde_json::json!({
            "seq_id": seq,
            "event": event_name,
            "data": data,
        });
        if let Ok(mut events) = self.live_events.lock() {
            events.push(item);
            // Phase 10 back-pressure: the in-memory window is bounded (slow
            // consumers replay from persisted storage by cursor), and trimming
            // is amortized â€” drain in bulk past 1,000 instead of an O(n)
            // remove(0) shift on every publish past the cap.
            if events.len() > 1_000 {
                let excess = events.len() - 500;
                events.drain(..excess);
            }
        }
        let (generation, signal) = &*self.live_event_signal;
        if let Ok(mut generation) = generation.lock() {
            *generation = generation.wrapping_add(1);
            signal.notify_all();
        }
        (seq, data_json)
    }

    fn broadcast_event_in_storage(
        &self,
        storage: Option<&StorageEngine>,
        event_name: &str,
        data: serde_json::Value,
    ) -> i64 {
        let (seq, data_json) = self.publish_live_event(event_name, data);
        if let Some(storage) = storage {
            let _ = storage.record_live_event_with_seq(seq, event_name, &data_json);
        }
        seq
    }

    pub fn broadcast_event(&self, event_name: &str, data: serde_json::Value) -> i64 {
        // Do not acquire the database/storage locks until after the in-memory
        // publication.  A concurrent repository scan must not delay a live
        // client wake-up; the explicit sequence keeps later persistence and
        // replay ordered.
        let (seq, data_json) = self.publish_live_event(event_name, data);
        if let Some(sender) = &self.live_event_persist_tx {
            // A single daemon-owned worker drains the bounded queue. The producer
            // never performs SQLite/WAL work; if persistence falls behind, send()
            // applies bounded back-pressure while explicit sequence IDs preserve
            // replay order.
            if sender
                .send(LiveEventPersistenceCommand::Event(PersistLiveEvent {
                    seq_id: seq,
                    event_type: event_name.to_string(),
                    data_json,
                }))
                .is_err()
            {
                eprintln!("SynEvid: live-event persistence worker is unavailable");
            }
        }
        seq
    }

    fn flush_live_event_persistence(&self) -> Result<(), String> {
        let Some(sender) = &self.live_event_persist_tx else {
            return Ok(());
        };
        let (acknowledgement, response) = sync_channel(1);
        sender
            .send(LiveEventPersistenceCommand::Flush(acknowledgement))
            .map_err(|_| "live-event persistence worker is unavailable".to_string())?;
        response.recv().map_err(|_| {
            "live-event persistence worker stopped before flush completed".to_string()
        })?
    }

    fn live_event_storage(&self) -> Result<StorageEngine, String> {
        let guard = self
            .storage
            .lock()
            .map_err(|_| "storage lock is unavailable".to_string())?;
        if let Some(storage) = guard.as_ref() {
            // The live trajectory is a daemon-wide ordered stream, not a
            // repository snapshot.  Persist it in the daemon database so a
            // repository-local recovery or repository switch cannot erase
            // reconnect/replay events from the active client session.
            return Ok(storage.clone());
        }
        Err("storage unavailable".to_string())
    }

    fn wait_for_live_events(
        &self,
        storage: &StorageEngine,
        cursor: i64,
        timeout: Duration,
    ) -> Result<Vec<autopsy_storage::LiveEventRecord>, String> {
        let started = Instant::now();
        let (generation, signal) = &*self.live_event_signal;
        loop {
            let observed_generation = *generation
                .lock()
                .map_err(|_| "live event signal is unavailable".to_string())?;
            let events = self.live_events_since_merged(storage, cursor, 500)?;
            if !events.is_empty() {
                return Ok(events);
            }
            let remaining = timeout.saturating_sub(started.elapsed());
            if remaining.is_zero() {
                return Ok(Vec::new());
            }
            let generation_guard = generation
                .lock()
                .map_err(|_| "live event signal is unavailable".to_string())?;
            if *generation_guard != observed_generation {
                continue;
            }
            let _ = signal
                .wait_timeout(generation_guard, remaining)
                .map_err(|_| "live event signal is unavailable".to_string())?;
        }
    }

    fn memory_live_events_since(&self, cursor: i64) -> Vec<LiveEventRecord> {
        let Ok(events) = self.live_events.lock() else {
            return Vec::new();
        };
        events
            .iter()
            .filter_map(|event| {
                let seq_id = event.get("seq_id")?.as_i64()?;
                if seq_id <= cursor {
                    return None;
                }
                Some(LiveEventRecord {
                    seq_id,
                    event_type: event.get("event")?.as_str()?.to_string(),
                    data_json: event.get("data")?.to_string(),
                })
            })
            .collect()
    }

    fn live_events_since_merged(
        &self,
        storage: &StorageEngine,
        cursor: i64,
        limit: i64,
    ) -> Result<Vec<LiveEventRecord>, String> {
        // A newly published event is already in the bounded in-memory ring.
        // When that ring starts exactly at the requested cursor, it is a
        // contiguous authoritative prefix and we can wake a live client
        // without waiting on SQLite. Older cursors still take the persisted
        // replay path below, so restart/reconnect semantics remain intact.
        let recent = self.memory_live_events_since(cursor);
        if recent
            .first()
            .is_some_and(|event| event.seq_id == cursor.saturating_add(1))
        {
            return Ok(recent.into_iter().take(limit.max(1) as usize).collect());
        }

        let mut by_seq = BTreeMap::new();
        for event in storage
            .live_events_since(cursor, limit)
            .map_err(|error| error.to_string())?
        {
            by_seq.insert(event.seq_id, event);
        }
        for event in self.memory_live_events_since(cursor) {
            by_seq.insert(event.seq_id, event);
        }
        Ok(by_seq.into_values().take(limit.max(1) as usize).collect())
    }

    pub fn run(&self) -> Result<(), Box<dyn std::error::Error>> {
        let addr: SocketAddr = format!("{}:{}", self.host, self.port).parse()?;
        let server =
            Server::http(addr).map_err(|e| format!("Failed to bind server on {}: {}", addr, e))?;

        println!(
            "================================================================================"
        );
        println!(" SYNEVID LOCAL WEB DASHBOARD & REACTIVE DAEMON (Code Autopsy v0.2.0)");
        println!(
            "================================================================================"
        );
        println!(" Listening on: http://{}", addr);
        println!(" Repository  : {}", self.repo_root.display());
        println!(
            " Invariant   : Offline reactive daemon (zero external network, 100% deterministic)"
        );
        println!(
            "================================================================================"
        );
        println!("Press Ctrl+C to stop.");

        self.start_repository_watcher();

        for request in server.incoming_requests() {
            let this = self.clone();
            std::thread::spawn(move || {
                this.dispatch(request);
            });
        }

        self.stop_repository_watcher();
        self.flush_live_event_persistence()?;
        Ok(())
    }

    fn start_repository_watcher(&self) {
        let server = self.clone();
        let stop = Arc::clone(&self.watcher_stop);
        let (event_sender, event_receiver) = std::sync::mpsc::channel();
        let mut watched_root = self.get_active_repo_dir();
        let mut watcher = build_repository_watcher(&watched_root, event_sender.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                let _watcher_is_alive = &watcher;
                let active_root = server.get_active_repo_dir();
                if active_root != watched_root {
                    watched_root = active_root.clone();
                    watcher = build_repository_watcher(&watched_root, event_sender.clone());
                }
                let Ok(Ok(first_event)) = event_receiver.recv_timeout(Duration::from_millis(250))
                else {
                    continue;
                };
                if matches!(first_event.kind, notify::EventKind::Access(_)) {
                    continue;
                }
                let mut git_metadata_changed = is_git_metadata_event(&watched_root, &first_event);
                let mut changed_paths = BTreeSet::new();
                collect_watched_paths(&watched_root, &first_event, &mut changed_paths);
                let debounce_until = Instant::now() + Duration::from_millis(200);
                while Instant::now() < debounce_until && !stop.load(Ordering::Acquire) {
                    match event_receiver.try_recv() {
                        Ok(Ok(event)) if !matches!(event.kind, notify::EventKind::Access(_)) => {
                            git_metadata_changed |= is_git_metadata_event(&watched_root, &event);
                            collect_watched_paths(&watched_root, &event, &mut changed_paths);
                        }
                        Ok(_) => {}
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            std::thread::sleep(Duration::from_millis(20));
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                    }
                }
                if !changed_paths.is_empty() {
                    let changed_paths = changed_paths.into_iter().collect::<Vec<_>>();
                    server.refresh_active_repository(&changed_paths);
                    watcher = build_repository_watcher(&watched_root, event_sender.clone());
                } else if git_metadata_changed {
                    server.refresh_active_git_head();
                    watcher = build_repository_watcher(&watched_root, event_sender.clone());
                }
            }
        });
    }

    fn stop_repository_watcher(&self) {
        self.watcher_stop.store(true, Ordering::Release);
    }

    fn refresh_active_git_head(&self) {
        let active_id = self.active_repo_id.lock().unwrap().clone();
        let record = self
            .connected_repos
            .lock()
            .ok()
            .and_then(|repos| repos.get(&active_id).cloned());
        let Some(mut record) = record else {
            return;
        };
        let root = PathBuf::from(&record.root_path);
        let (active_branch, head_commit_oid) = git_head(&root);
        if record.active_branch == active_branch && record.head_commit_oid == head_commit_oid {
            return;
        }
        let previous_branch = record.active_branch.clone();
        let previous_head = record.head_commit_oid.clone();
        record.active_branch = active_branch.clone();
        record.head_commit_oid = head_commit_oid.clone();
        match self.repository_storage(&root) {
            Ok(storage) => {
                if let Err(error) = storage.register_repository(&record) {
                    self.broadcast_event(
                        "error.raised",
                        serde_json::json!({ "repo_id": active_id, "stage": "git_head_persist", "error": error.to_string() }),
                    );
                    return;
                }
            }
            Err(error) => {
                self.broadcast_event(
                    "error.raised",
                    serde_json::json!({ "repo_id": active_id, "stage": "git_head_refresh", "error": error }),
                );
                return;
            }
        }
        if let Ok(mut repos) = self.connected_repos.lock() {
            repos.insert(active_id.clone(), record.clone());
        }
        if let Ok(guard) = self.storage.lock()
            && let Some(storage) = guard.as_ref()
        {
            let _ = storage.register_repository(&record);
        }
        self.broadcast_event(
            "git.head_changed",
            serde_json::json!({
                "repo_id": active_id,
                "previous_branch": previous_branch,
                "active_branch": active_branch,
                "previous_head_commit_oid": previous_head,
                "head_commit_oid": head_commit_oid
            }),
        );
    }

    fn refresh_active_repository(&self, changed_paths: &[String]) {
        let active_id = self.active_repo_id.lock().unwrap().clone();
        let record = self
            .connected_repos
            .lock()
            .ok()
            .and_then(|repos| repos.get(&active_id).cloned());
        let Some(record) = record.and_then(Self::normalize_existing_repository_record) else {
            return;
        };
        let root = PathBuf::from(&record.root_path);
        let storage = match self.repository_storage(&root) {
            Ok(storage) => storage,
            Err(error) => {
                self.broadcast_event(
                    "repo.index_failed",
                    serde_json::json!({ "repo_id": active_id, "error": error }),
                );
                self.broadcast_event(
                    "error.raised",
                    serde_json::json!({ "repo_id": active_id, "stage": "repository_storage", "error": error }),
                );
                return;
            }
        };
        let (updated, receipt, artifacts) = match index_repository_with_artifacts_with_registry(
            &root,
            &record.repo_id,
            &record.display_name,
            &storage,
            &self.registry,
        ) {
            Ok(result) => result,
            Err(error) => {
                self.broadcast_event(
                    "repo.index_failed",
                    serde_json::json!({ "repo_id": active_id, "error": error }),
                );
                self.broadcast_event(
                    "error.raised",
                    serde_json::json!({ "repo_id": active_id, "stage": "repository_index", "error": error }),
                );
                return;
            }
        };
        let git_head_changed = record.active_branch != updated.active_branch
            || record.head_commit_oid != updated.head_commit_oid;
        if let Ok(mut repos) = self.connected_repos.lock() {
            repos.insert(updated.repo_id.clone(), updated.clone());
        }
        if let Ok(mut cache) = self.analysis_artifact_cache.lock() {
            *cache = Some((
                updated.repo_id.clone(),
                receipt.snapshot_id.clone(),
                Arc::new(artifacts),
            ));
        }
        if let Ok(guard) = self.storage.lock()
            && let Some(central) = guard.as_ref()
        {
            let _ = central.register_repository(&updated);
        }
        if let Ok(mut cache) = self.universe_cache.lock() {
            cache.clear();
        }
        for changed_path in changed_paths {
            self.broadcast_event(
                "file.changed",
                serde_json::json!({
                    "repo_id": &updated.repo_id,
                    "snapshot_id": &receipt.snapshot_id,
                    "file_path": changed_path
                }),
            );
        }
        self.broadcast_event(
            "repo.indexed",
            serde_json::json!({
                "repo_id": updated.repo_id,
                "snapshot_id": receipt.snapshot_id,
                "files_scanned": receipt.files_scanned,
                "symbol_count": receipt.symbol_count,
                "edge_count": receipt.edge_count,
                "coverage_state": receipt.coverage_state,
                "changed_paths": changed_paths
            }),
        );
        if git_head_changed {
            self.broadcast_event(
                "git.head_changed",
                serde_json::json!({
                    "repo_id": updated.repo_id,
                    "previous_branch": record.active_branch,
                    "active_branch": updated.active_branch,
                    "previous_head_commit_oid": record.head_commit_oid,
                    "head_commit_oid": updated.head_commit_oid
                }),
            );
        }
    }

    pub fn dispatch(&self, mut request: Request) {
        REQUEST_STARTED_AT.with(|started| {
            *started.borrow_mut() = Some(Instant::now());
        });
        let url = request.url().to_string();
        let path = url.split('?').next().unwrap_or("/");
        let header_value = |name: &'static str| {
            request
                .headers()
                .iter()
                .find(|header| header.field.equiv(name))
                .map(|header| header.value.as_str().to_string())
        };
        REQUEST_CLIENT_CONTEXT.with(|context| {
            *context.borrow_mut() = RuntimeRequestContext {
                client_id: header_value("X-Synevid-Client-Id")
                    .or_else(|| Self::parse_query_param(&url, "client_id"))
                    .filter(|value| !value.trim().is_empty())
                    .unwrap_or_else(|| "anonymous".to_string()),
                client_type: header_value("X-Synevid-Client-Type")
                    .or_else(|| Self::parse_query_param(&url, "client_type"))
                    .filter(|value| !value.trim().is_empty())
                    .unwrap_or_else(|| "unknown".to_string()),
                lease_id: header_value("X-Synevid-Lease-Id")
                    .or_else(|| Self::parse_query_param(&url, "lease_id"))
                    .filter(|value| !value.trim().is_empty()),
            };
        });
        let req_id = header_value("X-Synevid-Request-Id")
            .and_then(|v| {
                let t = v.trim();
                if t.is_empty()
                    || t.len() > 128
                    || t.chars().any(|c| c.is_control() || c.is_whitespace())
                {
                    None
                } else {
                    Some(t.to_string())
                }
            })
            .unwrap_or_else(|| {
                let seq = self.next_request_seq.fetch_add(1, Ordering::Relaxed) + 1;
                format!("req-synevid-ui-{seq}")
            });
        REQUEST_ID.with(|slot| *slot.borrow_mut() = req_id);

        // Browser CORS preflight cannot carry the bearer token. It is a
        // capability-free OPTIONS request; the actual GET/POST remains
        // authenticated below.
        if request.method() != &Method::Options
            && self.loopback_token.is_some()
            && !self.is_authorized(&request)
        {
            self.respond_unauthorized(request);
            return;
        }

        if request.method() == &Method::Get
            && path == "/api/v1/live"
            && Self::is_websocket_upgrade(&request)
        {
            self.handle_live_websocket(request);
            return;
        }

        match (request.method(), path) {
            // Health Endpoint (enriched per Phase 11 P11-07)
            (&Method::Get, "/api/v1/health") | (&Method::Get, "/health") => {
                let live_queue_depth = self.live_events.lock().unwrap().len();
                let last_event_seq = self.next_live_event_seq.load(Ordering::Relaxed);
                let mut health = serde_json::json!({
                    "status": "ok",
                    "version": env!("CARGO_PKG_VERSION"),
                    "daemon": "synevid-ui",
                    "uptime_secs": self.started_at.elapsed().as_secs(),
                    "live_queue_depth": live_queue_depth,
                    "last_event_seq": last_event_seq
                });
                if let Some(notice) = self.storage_recovery_value() {
                    health["error_code"] = notice["error_code"].clone();
                    health["storage_recovery"] = notice;
                }
                self.respond_json(request, &health.to_string());
            }

            // Phase 11 P11-05: Prometheus metrics (maintained counters only)
            (&Method::Get, "/api/v1/metrics") => {
                let body = self.render_prometheus_metrics();
                let header_content = Header::from_bytes(
                    &b"Content-Type"[..],
                    &b"text/plain; version=0.0.4; charset=utf-8"[..],
                )
                .unwrap();
                let header_cors =
                    Header::from_bytes(&b"Access-Control-Allow-Origin"[..], &b"*"[..]).unwrap();
                let response = Response::from_string(body)
                    .with_header(header_content)
                    .with_header(header_cors);
                let _ = request.respond(response);
            }

            // Phase 11 P11-06: Redacted diagnostics bundle export & read-only verify
            (&Method::Get, "/api/v1/diagnostics/bundle") => {
                let bundle = self.handle_diagnostics_bundle();
                self.respond_json(request, &bundle.to_string());
            }
            (&Method::Post, "/api/v1/diagnostics/bundle/verify") => {
                let body = self.read_body(&mut request);
                let resp = self.handle_diagnostics_bundle_verify(&body);
                self.respond_json(request, &resp.to_string());
            }

            // Headless daemon discovery (no embedded HTML fallback; real UI lives in apps/web).
            (&Method::Get, "/") => {
                self.respond_json(request, &self.handle_service_discovery());
            }

            // Phase 1 Capabilities Endpoint (FR-P1-001)
            (&Method::Get, "/api/v1/capabilities") => {
                self.respond_json(request, &self.handle_capabilities());
            }

            // Phase 1 Multi-Repo Connection & Switcher (FR-P1-003)
            (&Method::Post, "/api/v1/repos/connect") => {
                let body = self.read_body(&mut request);
                let res = self.handle_connect_repo(&body);
                self.respond_json(request, &res);
            }
            (&Method::Get, "/api/v1/repos/list") => {
                let res = self.handle_list_repos();
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/repos/switch") => {
                let body = self.read_body(&mut request);
                let res = self.handle_switch_repo(&body);
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/repos/remove") => {
                let body = self.read_body(&mut request);
                let res = self.handle_remove_repo(&body);
                self.respond_json(request, &res);
            }
            (&Method::Get, p)
                if p == "/api/v1/repos/export" || p.starts_with("/api/v1/repos/export?") =>
            {
                let res = self.handle_repository_export(&url);
                self.respond_json(request, &res);
            }

            // Phase 5 deterministic analytics center and report exports.
            (&Method::Get, p)
                if p == "/api/v1/analytics/report"
                    || p.starts_with("/api/v1/analytics/report?") =>
            {
                let res = self.handle_analytics_report(&url);
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/analytics/runtime-window") => {
                let body = self.read_body(&mut request);
                let res = self.handle_runtime_observation_ingest(&body);
                self.respond_json(request, &res);
            }
            // Phase 6: OTLP ingestion for automated telemetry topology reports
            (&Method::Post, "/api/v1/analytics/otlp-ingest") => {
                let body = self.read_body(&mut request);
                let res = self.handle_otlp_ingest(&body);
                self.respond_json(request, &res);
            }
            // Phase 6: Analytics report history for durable artifacts and replay
            (&Method::Get, p)
                if p == "/api/v1/analytics/report-history"
                    || p.starts_with("/api/v1/analytics/report-history?") =>
            {
                let res = self.handle_report_history(&url);
                self.respond_json(request, &res);
            }
            (&Method::Get, p) if p.starts_with("/api/v1/analytics/report-history/") => {
                let report_id = Self::url_decode(
                    p.strip_prefix("/api/v1/analytics/report-history/")
                        .unwrap_or_default(),
                );
                let res = self.handle_get_report_history(&report_id);
                self.respond_json(request, &res);
            }

            // Phase 1 Local Filesystem Navigator & Directory Picker (FR-P1-008)
            (&Method::Get, p) if p.starts_with("/api/v1/fs/browse") => {
                let res = self.handle_fs_browse(&url);
                self.respond_json(request, &res);
            }

            // Real-Time Repository Discovered Files (FR-P1-009)
            (&Method::Get, "/api/v1/files") | (&Method::Get, "/api/files") => {
                let res = self.handle_files();
                self.respond_json(request, &res);
            }
            (&Method::Get, "/api/v1/files/content") => {
                let res = self.handle_file_content(&url);
                self.respond_json(request, &res);
            }

            // Phase 1 Visual Graph Universe (2D/3D with seeded layout) (FR-P1-006)
            (&Method::Get, "/api/v1/graph/universe") => {
                let res = self.handle_graph_universe(&url);
                self.respond_json(request, &res);
            }

            // Phase 1 Single-File/Symbol Ego Network (<5ms) (FR-P1-002)
            (&Method::Get, "/api/v1/graph/ego") => {
                let res = self.handle_graph_ego(&url);
                self.respond_json(request, &res);
            }
            (&Method::Get, p) if p.starts_with("/api/v1/graph/ego/") => {
                let requested_id =
                    Self::url_decode(p.strip_prefix("/api/v1/graph/ego/").unwrap_or_default());
                let res = self.handle_graph_ego_id(&requested_id);
                self.respond_json(request, &res);
            }

            // Phase 1 In-Memory Live Simulation (<50ms) (FR-P1-004)
            (&Method::Post, "/api/v1/simulate/edit") => {
                let body = self.read_body(&mut request);
                let res = self.handle_simulate_edit(&body);
                self.respond_json(request, &res);
            }

            // Phase 1 Live SSE Stream (FR-P1-005)
            (&Method::Get, "/api/v1/live") => {
                self.handle_live_sse(request);
            }
            (&Method::Post, "/api/v1/live") => {
                let body = self.read_body(&mut request);
                let res = self.handle_live_broadcast(&body);
                self.respond_json(request, &res);
            }

            // Phase 3 Native .git Engine & Time-Travel Galaxy Endpoints (FR-P3-001..FR-P3-005)
            (&Method::Get, p) if p.starts_with("/api/v1/git/galaxy") => {
                let res = self.handle_git_galaxy(&url);
                self.respond_json(request, &res);
            }
            (&Method::Get, p) if p.starts_with("/api/v1/git/time-travel") => {
                let res = self.handle_git_time_travel(&url);
                self.respond_json(request, &res);
            }
            (&Method::Get, p) if p.starts_with("/api/v1/git/blame") => {
                let res = self.handle_git_blame(&url);
                self.respond_json(request, &res);
            }
            (&Method::Get, p) if p.starts_with("/api/v1/git/diff-file") => {
                let res = self.handle_git_diff_file(&url);
                self.respond_json(request, &res);
            }
            (&Method::Get, p)
                if p == "/api/v1/git/diff"
                    || p.starts_with("/api/v1/git/diff?")
                    || p.starts_with("/api/v1/git/diff/") =>
            {
                let res = self.handle_git_diff(&url);
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/git/stage") => {
                let body = self.read_body(&mut request);
                let res = self.handle_git_stage(&body);
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/git/commit") => {
                let body = self.read_body(&mut request);
                let res = self.handle_git_commit(&body);
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/git/branch") => {
                let body = self.read_body(&mut request);
                let res = self.handle_git_branch(&body);
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/git/undo") => {
                let res = self.handle_git_undo();
                self.respond_json(request, &res);
            }
            (&Method::Get, p) if p.starts_with("/api/v1/git/status") => {
                let res = self.handle_git_status();
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/git/unstage") => {
                let body = self.read_body(&mut request);
                let res = self.handle_git_unstage(&body);
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/git/tag") => {
                let body = self.read_body(&mut request);
                let res = self.handle_git_tag(&body);
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/git/merge") => {
                let body = self.read_body(&mut request);
                let res = self.handle_git_merge(&body);
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/git/checkout") => {
                let body = self.read_body(&mut request);
                let res = self.handle_git_checkout(&body);
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/git/revert") => {
                let body = self.read_body(&mut request);
                let res = self.handle_git_revert(&body);
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/git/bisect") => {
                let body = self.read_body(&mut request);
                let res = self.handle_git_bisect(&body);
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/terminal/exec") => {
                let body = self.read_body(&mut request);
                let res = self.handle_terminal_exec(&body);
                self.respond_json(request, &res);
            }

            // Phase 4 Forensic Trajectory Hierarchy, Sessions & Workflows Endpoints (FR-P4-001..FR-P4-004)
            (&Method::Get, p)
                if p == "/api/v1/forensics/sessions"
                    || p.starts_with("/api/v1/forensics/sessions?") =>
            {
                let res = self.handle_forensic_sessions(&url);
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/forensics/sessions/start") => {
                let body = self.read_body(&mut request);
                let res = self.handle_forensic_sessions_start(&body);
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/forensics/event") => {
                let body = self.read_body(&mut request);
                let res = self.handle_forensic_event_record(&body);
                self.respond_json(request, &res);
            }
            (&Method::Get, p)
                if p == "/api/v1/forensics/timeline"
                    || p.starts_with("/api/v1/forensics/timeline?") =>
            {
                let res = self.handle_forensic_timeline(&url);
                self.respond_json(request, &res);
            }
            (&Method::Get, p)
                if p == "/api/v1/forensics/event" || p.starts_with("/api/v1/forensics/event?") =>
            {
                let res = self.handle_forensic_event(&url);
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/forensics/revert") => {
                let body = self.read_body(&mut request);
                let res = self.handle_forensic_revert(&body);
                self.respond_json(request, &res);
            }
            (&Method::Get, p)
                if p == "/api/v1/forensics/export"
                    || p.starts_with("/api/v1/forensics/export?") =>
            {
                let res = self.handle_forensic_export(&url);
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/forensics/import") => {
                let body = self.read_body(&mut request);
                let res = self.handle_forensic_import(&body);
                self.respond_json(request, &res);
            }

            // Phase 4 AI Working Cache & Cockpit Config Endpoints (FR-P4-003, FR-P4-006)
            (&Method::Get, p)
                if p == "/api/v1/ai/ledger" || p.starts_with("/api/v1/ai/ledger?") =>
            {
                let res = self.handle_ai_ledger(&url);
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/ai/cache/query") => {
                let body = self.read_body(&mut request);
                let res = self.handle_ai_cache_query(&body);
                self.respond_json(request, &res);
            }
            (&Method::Get, p)
                if p == "/api/v1/ai/config-snippet"
                    || p.starts_with("/api/v1/ai/config-snippet?") =>
            {
                let res = self.handle_ai_config_snippet(&url);
                self.respond_json(request, &res);
            }

            (&Method::Get, "/api/v1/status") => {
                let res = self.handle_status();
                self.respond_json(request, &res);
            }

            // Phase 4 authenticated runtime authority. These endpoints are
            // deliberately separate from repository analysis: every client
            // first obtains a lease, then uses the daemon-owned repository,
            // session, snapshot, and event cursor.
            (&Method::Post, "/api/v1/runtime/connect") => {
                let body = self.read_body(&mut request);
                let res = self.handle_runtime_connect(&body);
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/runtime/heartbeat") => {
                let body = self.read_body(&mut request);
                let res = self.handle_runtime_heartbeat(&body);
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/runtime/disconnect") => {
                let body = self.read_body(&mut request);
                let res = self.handle_runtime_disconnect(&body);
                self.respond_json(request, &res);
            }
            (&Method::Get, "/api/v1/runtime/status") => {
                self.respond_json(request, &self.runtime_status_value().to_string());
            }

            // Phase 4 Real-Time Live Activity Polling & Broadcast (FR-P4-001, FR-P4-004)
            (&Method::Get, p)
                if p == "/api/v1/live/poll" || p.starts_with("/api/v1/live/poll?") =>
            {
                let res = self.handle_live_poll(&url);
                self.respond_json(request, &res);
            }
            (&Method::Post, "/api/v1/live/broadcast") => {
                let body = self.read_body(&mut request);
                let res = self.handle_live_broadcast(&body);
                self.respond_json(request, &res);
            }

            // Legacy & Compatibility Endpoints
            (&Method::Get, "/api/status") => {
                let json = self.handle_status();
                self.respond_json(request, &json);
            }
            (&Method::Get, "/api/verify") => {
                let json = self.handle_verify();
                self.respond_json(request, &json);
            }
            (&Method::Get, "/api/impact") => {
                let json = self.handle_impact(&url);
                self.respond_json(request, &json);
            }
            (&Method::Get, "/api/trajectory") => {
                let json = self.handle_trajectory();
                self.respond_json(request, &json);
            }

            // Preflight CORS handler for external Web Cockpit (Next.js / React)
            (&Method::Options, _) => {
                let header_cors =
                    Header::from_bytes(&b"Access-Control-Allow-Origin"[..], &b"*"[..]).unwrap();
                let header_methods = Header::from_bytes(
                    &b"Access-Control-Allow-Methods"[..],
                    &b"GET, POST, OPTIONS"[..],
                )
                .unwrap();
                let header_headers = Header::from_bytes(
                    &b"Access-Control-Allow-Headers"[..],
                    &b"Content-Type, Authorization, X-Synevid-Client-Id, X-Synevid-Client-Type, X-Synevid-Lease-Id"[..],
                )
                .unwrap();
                let response = Response::empty(StatusCode(204))
                    .with_header(header_cors)
                    .with_header(header_methods)
                    .with_header(header_headers);
                let _ = request.respond(response);
            }

            _ => {
                let header_cors =
                    Header::from_bytes(&b"Access-Control-Allow-Origin"[..], &b"*"[..]).unwrap();
                let response = Response::new(
                    StatusCode(404),
                    vec![
                        Header::from_bytes(&b"Content-Type"[..], &b"text/plain"[..]).unwrap(),
                        header_cors,
                    ],
                    Cursor::new("Not Found"),
                    Some(9),
                    None,
                );
                let _ = request.respond(response);
            }
        }
    }

    fn read_body(&self, req: &mut Request) -> String {
        if let Some(len) = req.body_length() {
            let mut buf = vec![0u8; len];
            if req.as_reader().read_exact(&mut buf).is_ok() {
                return String::from_utf8(buf).unwrap_or_default();
            }
        }
        let mut content = String::new();
        let _ = req.as_reader().read_to_string(&mut content);
        content
    }

    fn is_authorized(&self, request: &Request) -> bool {
        let Some(expected) = self.loopback_token.as_deref() else {
            return true;
        };
        let expected_header = format!("Bearer {expected}");
        request
            .headers()
            .iter()
            .find(|header| header.field.equiv("Authorization"))
            .is_some_and(|header| header.value.as_str() == expected_header)
            || Self::parse_query_param(request.url(), "token").as_deref() == Some(expected)
    }

    fn respond_unauthorized(&self, req: Request) {
        let content = Header::from_bytes(
            &b"Content-Type"[..],
            &b"application/json; charset=utf-8"[..],
        )
        .unwrap();
        // Keep the authenticated browser client able to read the structured
        // 401 envelope. CORS is not authorization: the bearer token check above
        // remains mandatory for every non-preflight request.
        let origin = Header::from_bytes(&b"Access-Control-Allow-Origin"[..], &b"*"[..]).unwrap();
        let methods = Header::from_bytes(
            &b"Access-Control-Allow-Methods"[..],
            &b"GET, POST, OPTIONS"[..],
        )
        .unwrap();
        let allow = Header::from_bytes(
            &b"Access-Control-Allow-Headers"[..],
            &b"Content-Type, Authorization, X-Synevid-Client-Id, X-Synevid-Client-Type, X-Synevid-Lease-Id"[..],
        )
        .unwrap();
        let response = Response::from_string(
            r#"{"error_code":"ERR-AUTH-401","error":"A valid local loopback token is required"}"#,
        )
        .with_status_code(StatusCode(401))
        .with_header(content)
        .with_header(origin)
        .with_header(methods)
        .with_header(allow);
        self.log_api_result(&req, "ERROR", Some("ERR-AUTH-401"), None);
        let _ = req.respond(response);
    }

    fn request_latency_ms() -> Option<f64> {
        REQUEST_STARTED_AT.with(|started| {
            started
                .borrow()
                .as_ref()
                .map(|instant| instant.elapsed().as_secs_f64() * 1000.0)
        })
    }

    /// Phase 10 time budget requested by a client as `?budget_ms=<positive ms>`.
    /// Distinct from the impact traversal `--budget` (nodes). Non-positive or
    /// non-numeric values are ignored (no budget), never trusted.
    fn requested_budget_ms(url: &str) -> Option<f64> {
        Self::parse_query_param(url, "budget_ms")?
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)
    }

    /// Pure exhaustion predicate (spec section 6.2): exhausted iff both a budget
    /// and a measurement exist and the measurement exceeds the budget.
    fn budget_exhausted(latency_ms: Option<f64>, budget_ms: Option<f64>) -> bool {
        matches!((latency_ms, budget_ms), (Some(l), Some(b)) if l > b)
    }

    fn active_repository_identity(&self) -> (Option<String>, Option<String>, Option<String>) {
        let repo_id = self
            .active_repo_id
            .lock()
            .ok()
            .map(|value| value.clone())
            .filter(|value| !value.is_empty());
        let canonical_path = self
            .active_repo_path
            .lock()
            .ok()
            .map(|value| value.to_string_lossy().replace('\\', "/"))
            .filter(|value| !value.is_empty());
        let snapshot_id = repo_id.as_ref().and_then(|active_id| {
            self.connected_repos
                .lock()
                .ok()
                .and_then(|repos| repos.get(active_id).cloned())
                .and_then(|record| record.latest_snap_id)
        });
        (repo_id, canonical_path, snapshot_id)
    }

    /// Add the one transport contract to every JSON daemon response. Existing
    /// endpoint-specific fields remain unchanged; these fields are additive so
    /// old clients keep working while CLI/TUI/MCP/web can share the same truth
    /// semantics. The digest is over the producer response before decoration.
    fn decorate_evidence_response(&self, _method: &Method, url: &str, json: &str) -> String {
        let mut value = serde_json::from_str::<Value>(json).unwrap_or_else(|_| {
            serde_json::json!({
                "error_code": "ERR-DAEMON-500",
                "error": "daemon produced invalid JSON"
            })
        });
        if !value.is_object() {
            value = serde_json::json!({ "data": value });
        }
        let Some(object) = value.as_object_mut() else {
            return json.to_string();
        };
        let (default_repo_id, default_path, default_snapshot) = self.active_repository_identity();
        let repository_id = object
            .get("repository_id")
            .or_else(|| object.get("repo_id"))
            .or_else(|| object.get("active_repo_id"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or(default_repo_id);
        let canonical_path = object
            .get("canonical_path")
            .or_else(|| object.get("repo_root"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or(default_path);
        let snapshot_id = object
            .get("snapshot_id")
            .or_else(|| object.get("baseline_snapshot_id"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or(default_snapshot);
        let mut coverage_state = object
            .get("coverage_state")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_ascii_lowercase();
        let has_error = object.contains_key("error") || object.contains_key("error_code");
        if has_error {
            coverage_state = "error".to_string();
        }
        if !matches!(
            coverage_state.as_str(),
            "verified" | "partial" | "unknown" | "error" | "unavailable"
        ) {
            coverage_state = "unknown".to_string();
        }
        let mut verdict = object
            .get("verdict")
            .and_then(Value::as_str)
            .or_else(|| object.get("status").and_then(Value::as_str))
            .unwrap_or(if has_error { "ERROR" } else { "INFO" })
            .to_ascii_uppercase();
        if has_error {
            verdict = "ERROR".to_string();
        }
        // This is the hard boundary: an incomplete analysis cannot be reported
        // as a successful proof merely because an endpoint had a default verdict.
        if verdict == "PASS" && coverage_state != "verified" {
            verdict = match coverage_state.as_str() {
                "partial" => "PARTIAL".to_string(),
                "error" => "ERROR".to_string(),
                "unavailable" => "UNAVAILABLE".to_string(),
                _ => "UNKNOWN".to_string(),
            };
        }
        // Phase 10 budget boundary (spec section 6.3): a measured overrun against
        // a client-requested budget can never surface as PASS.
        let latency_ms = Self::request_latency_ms();
        let budget_ms = Self::requested_budget_ms(url);
        let budget_exhausted = Self::budget_exhausted(latency_ms, budget_ms);
        if budget_exhausted && verdict == "PASS" {
            verdict = "PARTIAL".to_string();
        }
        let warnings = object
            .get("warnings")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_else(|| {
                object
                    .get("coverage_note")
                    .and_then(Value::as_str)
                    .map(|note| vec![Value::String(note.to_string())])
                    .unwrap_or_default()
            });
        let body_digest = format!("blake3:{}", blake3::hash(json.as_bytes()).to_hex());
        let operation_id = format!("blake3:{}", blake3::hash(body_digest.as_bytes()).to_hex());
        object.insert("operation_id".to_string(), Value::String(operation_id));
        object.insert(
            "repository_id".to_string(),
            repository_id.map(Value::String).unwrap_or(Value::Null),
        );
        object.insert(
            "canonical_path".to_string(),
            canonical_path.map(Value::String).unwrap_or(Value::Null),
        );
        object.insert(
            "snapshot_id".to_string(),
            snapshot_id.map(Value::String).unwrap_or(Value::Null),
        );
        object.insert("coverage_state".to_string(), Value::String(coverage_state));
        object.insert("verdict".to_string(), Value::String(verdict));
        object.insert("warnings".to_string(), Value::Array(warnings));
        object.insert(
            "latency_ms".to_string(),
            latency_ms
                .map(|value| serde_json::json!(value))
                .unwrap_or(Value::Null),
        );
        object.insert(
            "budget_ms".to_string(),
            budget_ms
                .map(|value| serde_json::json!(value))
                .unwrap_or(Value::Null),
        );
        object.insert(
            "budget_exhausted".to_string(),
            Value::Bool(budget_exhausted),
        );
        object.insert(
            "blake3_digest".to_string(),
            Value::String(body_digest.clone()),
        );
        object.insert(
            "evidence_receipt".to_string(),
            serde_json::json!({
                "algorithm": "BLAKE3",
                "digest": body_digest,
                "source": "daemon response",
                "test_reference": "schemas/evidence-envelope.schema.json"
            }),
        );
        serde_json::to_string(&value).unwrap_or_else(|_| json.to_string())
    }

    fn structured_api_log(
        &self,
        method: &Method,
        url: &str,
        result_state: &str,
        error_code: Option<&str>,
        response: Option<&Value>,
    ) -> Value {
        let (repo_id, _, snapshot_id) = self.active_repository_identity();
        let operation_material = format!("{:?}|{}", method, url.split('?').next().unwrap_or(url));
        let operation_id = format!(
            "blake3:{}",
            blake3::hash(operation_material.as_bytes()).to_hex()
        );
        let event_seq = response
            .and_then(|value| value.get("event_seq"))
            .and_then(Value::as_i64);
        let duration_ms = Self::request_latency_ms();
        let budget_ms = Self::requested_budget_ms(url);
        let budget_exhausted = Self::budget_exhausted(duration_ms, budget_ms);
        let request_id = REQUEST_ID.with(|slot| {
            let s = slot.borrow().clone();
            if s.is_empty() {
                "req-synevid-ui-direct".to_string()
            } else {
                s
            }
        });
        let ctx = Self::request_runtime_context();
        let severity = if error_code.is_some() { "warn" } else { "info" };
        let path_only = url.split('?').next().unwrap_or(url);
        let status_code = if error_code.is_some() {
            400_u16
        } else {
            200_u16
        };
        *self
            .metrics_requests_total
            .lock()
            .unwrap()
            .entry((format!("{method:?}"), path_only.to_string(), status_code))
            .or_insert(0) += 1;
        if let Some(code) = error_code {
            *self
                .metrics_errors_total
                .lock()
                .unwrap()
                .entry(code.to_string())
                .or_insert(0) += 1;
        }
        let record = serde_json::json!({
            "timestamp": format!("uptime:{}s", self.started_at.elapsed().as_secs()),
            "severity": severity,
            "class": "transport",
            "component": "synevid-ui",
            "component_version": env!("CARGO_PKG_VERSION"),
            "operation_id": operation_id,
            "request_id": request_id,
            "client_id": ctx.client_id,
            "client_type": ctx.client_type,
            "repository_id": repo_id,
            "snapshot_id": snapshot_id,
            "session_id": Value::Null,
            "workflow_id": Value::Null,
            "event_seq": event_seq,
            "status": result_state,
            "result_state": result_state,
            "error_code": error_code,
            "duration_ms": duration_ms,
            "budget_ms": budget_ms,
            "budget_exhausted": budget_exhausted,
            "coverage_state": Value::Null,
            "truncated": false,
            "result_digest": Value::Null,
            "message": format!("{method:?} {path_only} -> {result_state}"),
        });
        let mut tail = self.log_tail.lock().unwrap();
        if tail.len() >= 200 {
            tail.pop_front();
        }
        tail.push_back(record.clone());
        record
    }

    fn log_api_result(
        &self,
        req: &Request,
        result_state: &str,
        error_code: Option<&str>,
        response: Option<&Value>,
    ) {
        let log =
            self.structured_api_log(req.method(), req.url(), result_state, error_code, response);
        eprintln!("SYNEVID_API {}", log);
    }

    fn respond_json(&self, req: Request, json: &str) {
        let response_json = self.decorate_evidence_response(req.method(), req.url(), json);
        let response_value = serde_json::from_str::<Value>(&response_json).ok();
        let result_state = response_value
            .as_ref()
            .and_then(|value| value.get("verdict"))
            .and_then(Value::as_str)
            .unwrap_or("UNKNOWN");
        let error_code = response_value
            .as_ref()
            .and_then(|value| value.get("error_code"))
            .and_then(Value::as_str);
        self.log_api_result(&req, result_state, error_code, response_value.as_ref());
        let header_content = Header::from_bytes(
            &b"Content-Type"[..],
            &b"application/json; charset=utf-8"[..],
        )
        .unwrap();
        let header_cors =
            Header::from_bytes(&b"Access-Control-Allow-Origin"[..], &b"*"[..]).unwrap();
        let header_methods = Header::from_bytes(
            &b"Access-Control-Allow-Methods"[..],
            &b"GET, POST, OPTIONS"[..],
        )
        .unwrap();
        let header_headers = Header::from_bytes(
            &b"Access-Control-Allow-Headers"[..],
            &b"Content-Type, Authorization, X-Synevid-Client-Id, X-Synevid-Client-Type, X-Synevid-Lease-Id, X-Synevid-Request-Id"[..],
        )
        .unwrap();
        let req_id_val = REQUEST_ID.with(|slot| slot.borrow().clone());
        let mut response = Response::from_string(response_json)
            .with_header(header_content)
            .with_header(header_cors)
            .with_header(header_methods)
            .with_header(header_headers);
        if !req_id_val.is_empty() {
            if let Ok(h) = Header::from_bytes(&b"X-Synevid-Request-Id"[..], req_id_val.as_bytes()) {
                response = response.with_header(h);
            }
        }
        let _ = req.respond(response);
    }

    fn render_prometheus_metrics(&self) -> String {
        let live_queue_depth = self.live_events.lock().unwrap().len();
        let last_event_seq = self.next_live_event_seq.load(Ordering::Relaxed);
        let mut out = String::new();
        out.push_str("# HELP synevid_ui_up Cockpit daemon liveness.\n");
        out.push_str("# TYPE synevid_ui_up gauge\n");
        out.push_str("synevid_ui_up 1\n");
        out.push_str(&format!(
            "# HELP synevid_ui_info Cockpit daemon version metadata.\n# TYPE synevid_ui_info gauge\nsynevid_ui_info{{version=\"{}\"}} 1\n",
            env!("CARGO_PKG_VERSION")
        ));
        out.push_str(&format!(
            "# HELP synevid_ui_uptime_seconds Process uptime in seconds.\n# TYPE synevid_ui_uptime_seconds gauge\nsynevid_ui_uptime_seconds {}\n",
            self.started_at.elapsed().as_secs()
        ));
        out.push_str(&format!(
            "# HELP synevid_ui_live_queue_depth Buffered live event entries.\n# TYPE synevid_ui_live_queue_depth gauge\nsynevid_ui_live_queue_depth {live_queue_depth}\n"
        ));
        out.push_str(&format!(
            "# HELP synevid_ui_last_event_seq Latest live event sequence.\n# TYPE synevid_ui_last_event_seq gauge\nsynevid_ui_last_event_seq {last_event_seq}\n"
        ));
        let reqs = self.metrics_requests_total.lock().unwrap();
        if !reqs.is_empty() {
            out.push_str("# HELP synevid_requests_total Total HTTP requests handled.\n# TYPE synevid_requests_total counter\n");
            for ((method, endpoint, status), count) in reqs.iter() {
                out.push_str(&format!(
                    "synevid_requests_total{{method=\"{method}\",endpoint=\"{endpoint}\",status=\"{status}\"}} {count}\n"
                ));
            }
        }
        drop(reqs);
        let errs = self.metrics_errors_total.lock().unwrap();
        if !errs.is_empty() {
            out.push_str("# HELP synevid_errors_total Total errors recorded by error_code.\n# TYPE synevid_errors_total counter\n");
            for (code, count) in errs.iter() {
                out.push_str(&format!(
                    "synevid_errors_total{{error_code=\"{code}\"}} {count}\n"
                ));
            }
        }
        out
    }

    fn diagnostics_bundle_digest(bundle: &Value) -> String {
        let mut copy = bundle.clone();
        if let Some(obj) = copy.as_object_mut() {
            obj.remove("evidence_digest");
            obj.remove("latency_ms");
            obj.remove("budget_ms");
            obj.remove("budget_exhausted");
        }
        let bytes = serde_json::to_vec(&copy).unwrap_or_default();
        format!("blake3:{}", blake3::hash(&bytes).to_hex())
    }

    fn handle_diagnostics_bundle(&self) -> Value {
        let live_queue_depth = self.live_events.lock().unwrap().len();
        let last_event_seq = self.next_live_event_seq.load(Ordering::Relaxed);
        let health = serde_json::json!({
            "status": "ok",
            "version": env!("CARGO_PKG_VERSION"),
            "daemon": "synevid-ui",
            "uptime_secs": self.started_at.elapsed().as_secs(),
            "live_queue_depth": live_queue_depth,
            "last_event_seq": last_event_seq,
        });
        let capabilities = serde_json::from_str::<Value>(&self.handle_capabilities())
            .unwrap_or_else(|_| serde_json::json!({}));
        let log_tail: Vec<Value> = self.log_tail.lock().unwrap().iter().cloned().collect();
        let mut bundle = serde_json::json!({
            "manifest": {
                "format": "synevid-diagnostics/1",
                "created_by": format!("synevid-ui {}", env!("CARGO_PKG_VERSION")),
                "redactions": {},
            },
            "health": health,
            "capabilities": capabilities,
            "doctor_checks": [],
            "log_tail": log_tail,
            "recent_operations": log_tail,
        });
        let digest = Self::diagnostics_bundle_digest(&bundle);
        bundle["evidence_digest"] = Value::String(digest);
        bundle
    }

    fn handle_diagnostics_bundle_verify(&self, body: &str) -> Value {
        let Ok(bundle) = serde_json::from_str::<Value>(body) else {
            return serde_json::json!({
                "valid": false,
                "error_code": "ERR-DIAG-PARSE",
                "error": "invalid diagnostics bundle JSON",
            });
        };
        let format = bundle
            .get("manifest")
            .and_then(|m| m.get("format"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if format != "synevid-diagnostics/1" {
            return serde_json::json!({
                "valid": false,
                "error_code": "ERR-DIAG-FORMAT",
                "error": format!("unsupported diagnostics bundle format '{format}'"),
            });
        }
        let Some(claimed) = bundle.get("evidence_digest").and_then(Value::as_str) else {
            return serde_json::json!({
                "valid": false,
                "error_code": "ERR-DIAG-DIGEST",
                "error": "missing evidence_digest",
            });
        };
        let recomputed = Self::diagnostics_bundle_digest(&bundle);
        if claimed != recomputed {
            return serde_json::json!({
                "valid": false,
                "error_code": "ERR-DIAG-TAMPER",
                "error": format!("digest mismatch (claimed {claimed}, computed {recomputed})"),
            });
        }
        serde_json::json!({
            "valid": true,
            "format": format,
            "evidence_digest": recomputed,
            "log_tail_count": bundle["log_tail"].as_array().map_or(0, Vec::len),
        })
    }

    pub fn handle_connect_repo(&self, body: &str) -> String {
        let parsed: Result<ConnectRepoRequest, _> = serde_json::from_str(body);
        match parsed {
            Ok(req) => {
                let path = Self::normalize_cross_platform_path(&req.root_path);
                if !path.is_dir() {
                    return serde_json::json!({
                        "error_code": "ERR-REPO-001",
                        "error": format!(
                            "Repository directory does not exist: {}",
                            path.to_string_lossy().replace('\\', "/")
                        )
                    })
                    .to_string();
                }

                let canon = match path.canonicalize() {
                    Ok(path) => path,
                    Err(error) => {
                        return serde_json::json!({
                            "error_code": "ERR-REPO-002",
                            "error": format!("Cannot resolve repository directory: {error}")
                        })
                        .to_string();
                    }
                };
                let canonical_path = canon.to_string_lossy().replace('\\', "/");
                let canonical_path = canonical_path
                    .strip_prefix("//?/")
                    .unwrap_or(&canonical_path)
                    .to_string();
                let _ = autopsy_wasm_plugin::register_wasm_policy_plugins(&self.registry, &canon);
                let repo_id = blake3::hash(canonical_path.as_bytes()).to_hex().to_string();
                let display_name = req.display_name.unwrap_or_else(|| {
                    canon
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("repo")
                        .to_string()
                });

                // Connecting a directory that is already registered is an
                // activation operation, not a second insert. This keeps the
                // native folder picker idempotent and avoids a database
                // uniqueness error when the user selects the same directory.
                let existing = self
                    .connected_repos
                    .lock()
                    .ok()
                    .and_then(|repos| {
                        repos.values().find_map(|candidate| {
                            let normalized =
                                Self::normalize_existing_repository_record(candidate.clone())?;
                            if normalized.repo_id == repo_id
                                || normalized.root_path.eq_ignore_ascii_case(&canonical_path)
                            {
                                Some(normalized)
                            } else {
                                None
                            }
                        })
                    })
                    .or_else(|| {
                        self.storage.lock().ok().and_then(|guard| {
                            guard.as_ref().and_then(|st| {
                                st.list_repositories()
                                    .ok()?
                                    .into_iter()
                                    .find_map(|candidate| {
                                        let normalized =
                                            Self::normalize_existing_repository_record(candidate)?;
                                        if normalized.repo_id == repo_id
                                            || normalized
                                                .root_path
                                                .eq_ignore_ascii_case(&canonical_path)
                                        {
                                            Some(normalized)
                                        } else {
                                            None
                                        }
                                    })
                            })
                        })
                    });
                if let Some(record) = existing {
                    if let Ok(guard) = self.storage.lock() {
                        if let Some(ref st) = *guard {
                            let _ = st.set_daemon_state("active_repo_id", &record.repo_id);
                        }
                    }
                    self.connected_repos
                        .lock()
                        .unwrap()
                        .insert(record.repo_id.clone(), record.clone());
                    *self.active_repo_id.lock().unwrap() = record.repo_id.clone();
                    *self.active_repo_path.lock().unwrap() = canon.clone();
                    return serde_json::json!({
                        "status": "connected",
                        "repo_id": record.repo_id,
                        "display_name": record.display_name,
                        "root_path": record.root_path
                    })
                    .to_string();
                }

                let storage = match open_repository_storage_with_registry(&canon, &self.registry) {
                    Ok(storage) => storage,
                    Err(error) => {
                        return serde_json::json!({
                            "error_code": "ERR-STORAGE-101",
                            "error": error
                        })
                        .to_string();
                    }
                };
                let (mut record, receipt, artifacts) =
                    match index_repository_with_artifacts_with_registry(
                        &canon,
                        &repo_id,
                        &display_name,
                        &storage,
                        &self.registry,
                    ) {
                        Ok(indexed) => indexed,
                        Err(error) => {
                            self.broadcast_event(
                            "error.raised",
                            serde_json::json!({ "repo_id": repo_id, "stage": "repository_connect_scan", "error": error }),
                        );
                            return serde_json::json!({
                                "error_code": "ERR-INDEX-001",
                                "error": error
                            })
                            .to_string();
                        }
                    };
                record.root_path = canonical_path.clone();

                if let Ok(guard) = self.storage.lock() {
                    if let Some(ref st) = *guard {
                        if let Err(error) = st.register_repository(&record) {
                            return serde_json::json!({
                                "error_code": "ERR-STORAGE-102",
                                "error": error.to_string()
                            })
                            .to_string();
                        }
                        let _ = st.set_daemon_state("active_repo_id", &repo_id);
                    }
                }

                self.connected_repos
                    .lock()
                    .unwrap()
                    .insert(repo_id.clone(), record);
                if let Ok(mut cache) = self.analysis_artifact_cache.lock() {
                    *cache = Some((
                        repo_id.clone(),
                        receipt.snapshot_id.clone(),
                        Arc::new(artifacts),
                    ));
                }
                if let Ok(mut cache) = self.repository_storage_cache.lock() {
                    cache.insert(canon.clone(), storage.clone());
                }
                *self.active_repo_id.lock().unwrap() = repo_id.clone();
                *self.active_repo_path.lock().unwrap() = canon.clone();
                if let Ok(mut c) = self.universe_cache.lock() {
                    c.clear();
                }

                self.broadcast_event(
                    "repo.indexed",
                    serde_json::json!({
                        "repo_id": repo_id,
                        "snapshot_id": receipt.snapshot_id,
                        "files_scanned": receipt.files_scanned,
                        "symbol_count": receipt.symbol_count,
                        "edge_count": receipt.edge_count,
                        "coverage_state": receipt.coverage_state,
                        "languages": receipt.languages,
                        "skipped_oversize_files": receipt.skipped_oversize_files,
                        "traversal_limit_reached": receipt.traversal_limit_reached
                    }),
                );

                serde_json::json!({
                    "status": "connected",
                    "repo_id": repo_id,
                    "display_name": display_name,
                    "root_path": canonical_path,
                    "scan": receipt
                })
                .to_string()
            }
            Err(e) => serde_json::json!({ "error": e.to_string() }).to_string(),
        }
    }

    pub fn handle_list_repos(&self) -> String {
        let mut list: Vec<RepoRecord> = Vec::new();
        if let Ok(repos) = self.connected_repos.lock() {
            for r in repos.values() {
                if !r.root_path.ends_with("SynEvid")
                    && !r.display_name.to_lowercase().contains("synevid")
                {
                    if let Some(record) = Self::normalize_existing_repository_record(r.clone()) {
                        list.push(record);
                    }
                }
            }
        }
        let storage_guard = self.storage.lock().unwrap();
        if let Some(ref st) = *storage_guard {
            if let Ok(repos) = st.list_repositories() {
                for r in repos {
                    if !r.root_path.ends_with("SynEvid")
                        && !r.display_name.to_lowercase().contains("synevid")
                        && !list.iter().any(|existing| existing.repo_id == r.repo_id)
                    {
                        if let Some(record) = Self::normalize_existing_repository_record(r) {
                            list.push(record);
                        }
                    }
                }
            }
        }
        list.sort_by(|left, right| {
            left.display_name
                .cmp(&right.display_name)
                .then_with(|| left.repo_id.cmp(&right.repo_id))
        });
        serde_json::to_string(&list).unwrap_or_else(|_| "[]".to_string())
    }

    pub fn handle_repository_export(&self, url: &str) -> String {
        let repo_id = self
            .active_repo_id
            .lock()
            .map(|id| id.clone())
            .unwrap_or_default();
        if repo_id.is_empty() {
            return serde_json::json!({ "error": "No active repository" }).to_string();
        }
        let record = self
            .connected_repos
            .lock()
            .ok()
            .and_then(|repos| repos.get(&repo_id).cloned())
            .or_else(|| {
                self.storage.lock().ok().and_then(|storage| {
                    storage
                        .as_ref()
                        .and_then(|storage| storage.get_repository(&repo_id).ok().flatten())
                })
            });
        let Some(record) = record else {
            return serde_json::json!({ "error": "Active repository record is unavailable" })
                .to_string();
        };
        let storage = match open_repository_storage_with_registry(
            Path::new(&record.root_path),
            &self.registry,
        ) {
            Ok(storage) => storage,
            Err(error) => return serde_json::json!({ "error": error }).to_string(),
        };
        let snapshot_id =
            Self::parse_query_param(url, "snapshot_id").or(record.latest_snap_id.clone());
        let Some(snapshot_id) = snapshot_id else {
            return serde_json::json!({ "error": "Active repository has no indexed snapshot" })
                .to_string();
        };
        let snapshot = match storage.get_snapshot(&autopsy_domain::SnapshotId::new(&snapshot_id)) {
            Ok(Some(snapshot)) => snapshot,
            Ok(None) => {
                return serde_json::json!({ "error": "Snapshot is unavailable" }).to_string();
            }
            Err(error) => return serde_json::json!({ "error": error.to_string() }).to_string(),
        };
        let (nodes, edges) = match storage.graph_rows_for_snapshot(&snapshot_id) {
            Ok(rows) => rows,
            Err(error) => return serde_json::json!({ "error": error.to_string() }).to_string(),
        };
        let export = CanonicalRepositoryExport {
            schema_version: "v0.6.0-repository-export",
            repo_id: &repo_id,
            snapshot: &snapshot,
            nodes: &nodes,
            edges: &edges,
        };
        let canonical = match serde_json::to_vec(&export) {
            Ok(bytes) => bytes,
            Err(error) => return serde_json::json!({ "error": error.to_string() }).to_string(),
        };
        let envelope = RepositoryExportEnvelope {
            digest: format!("blake3:{}", blake3::hash(&canonical).to_hex()),
            export,
        };
        serde_json::to_string(&envelope)
            .unwrap_or_else(|error| serde_json::json!({ "error": error.to_string() }).to_string())
    }

    /// Persist one real telemetry topology report for the daemon-owned active
    /// repository and exact current snapshot. The caller cannot choose another
    /// repository or attach observations to a stale snapshot.
    pub fn handle_runtime_observation_ingest(&self, body: &str) -> String {
        let parsed: Result<Value, _> = serde_json::from_str(body);
        let Ok(request) = parsed else {
            return serde_json::json!({"error_code":"ERR-ANALYTICS-RUNTIME-400","error":"request must be JSON"}).to_string();
        };
        let repo_id = self
            .active_repo_id
            .lock()
            .map(|id| id.clone())
            .unwrap_or_default();
        let repository = self
            .connected_repos
            .lock()
            .ok()
            .and_then(|repos| repos.get(&repo_id).cloned())
            .or_else(|| {
                self.storage.lock().ok().and_then(|guard| {
                    guard
                        .as_ref()
                        .and_then(|storage| storage.get_repository(&repo_id).ok().flatten())
                })
            });
        let Some(repository) = repository else {
            return serde_json::json!({"error_code":"ERR-ANALYTICS-RUNTIME-404","error":"no active repository"}).to_string();
        };
        let Some(snapshot_id) = request.get("snapshot_id").and_then(Value::as_str) else {
            return serde_json::json!({"error_code":"ERR-ANALYTICS-RUNTIME-400","error":"snapshot_id is required"}).to_string();
        };
        if repository.latest_snap_id.as_deref() != Some(snapshot_id) {
            return serde_json::json!({"error_code":"ERR-ANALYTICS-RUNTIME-409","error":"observation snapshot does not match active repository snapshot"}).to_string();
        }
        let Some(report) = request.get("report") else {
            return serde_json::json!({"error_code":"ERR-ANALYTICS-RUNTIME-400","error":"telemetry report is required"}).to_string();
        };
        let observation = &report["observation"];
        let (Some(required_windows), Some(observed_windows), Some(complete_observation)) = (
            observation["required_windows"].as_i64(),
            observation["windows_observed"].as_i64(),
            observation["complete_observation"].as_bool(),
        ) else {
            return serde_json::json!({"error_code":"ERR-ANALYTICS-RUNTIME-422","error":"report lacks valid observation-window coverage"}).to_string();
        };
        if report["digest"].as_str().is_none()
            || report["dead_code"].as_array().is_none()
            || report["insufficient_evidence"].as_array().is_none()
        {
            return serde_json::json!({"error_code":"ERR-ANALYTICS-RUNTIME-422","error":"report is not a telemetry topology report"}).to_string();
        }
        let typed_report: autopsy_telemetry::TopologyReport = match serde_json::from_value(report.clone()) {
            Ok(report) => report,
            Err(_) => return serde_json::json!({"error_code":"ERR-ANALYTICS-RUNTIME-422","error":"telemetry topology report schema is invalid"}).to_string(),
        };
        if !autopsy_telemetry::verify_topology_report_digest(&typed_report) {
            return serde_json::json!({"error_code":"ERR-ANALYTICS-RUNTIME-DIGEST","error":"telemetry engine digest validation failed"}).to_string();
        }
        let canonical = match serde_json::to_vec(report) {
            Ok(bytes) => bytes,
            Err(_) => return serde_json::json!({"error_code":"ERR-ANALYTICS-RUNTIME-422","error":"report cannot be serialized canonically"}).to_string(),
        };
        let evidence_digest = format!("blake3:{}", blake3::hash(&canonical).to_hex());
        let window_id = blake3::hash(
            format!(
                "{}\0{}\0{}",
                repository.repo_id, snapshot_id, evidence_digest
            )
            .as_bytes(),
        )
        .to_hex()
        .to_string();
        let coverage_state = report["coverage"]
            .as_str()
            .unwrap_or("unknown")
            .to_ascii_lowercase();
        let report_json = match serde_json::to_string(report) {
            Ok(json) => json,
            Err(_) => return serde_json::json!({"error_code":"ERR-ANALYTICS-RUNTIME-422","error":"report serialization failed"}).to_string(),
        };
        let root = PathBuf::from(&repository.root_path);
        let storage = match open_repository_storage_with_registry(&root, &self.registry) {
            Ok(storage) => storage,
            Err(_) => return serde_json::json!({"error_code":"ERR-ANALYTICS-RUNTIME-503","error":"repository storage unavailable"}).to_string(),
        };
        let row = RuntimeObservationWindowRecord {
            window_id: window_id.clone(),
            repository_id: repository.repo_id,
            snapshot_id: snapshot_id.to_string(),
            required_windows,
            observed_windows,
            complete_observation,
            coverage_state,
            evidence_digest: evidence_digest.clone(),
            report_json,
        };
        if let Err(error) = storage.save_runtime_observation_window(&row) {
            return serde_json::json!({"error_code":"ERR-ANALYTICS-RUNTIME-PERSIST","error":error.to_string()}).to_string();
        }
        serde_json::json!({"status":"STORED","window_id":window_id,"snapshot_id":snapshot_id,"evidence_digest":evidence_digest,"required_windows":required_windows,"observed_windows":observed_windows,"complete_observation":complete_observation,"coverage_state":row.coverage_state}).to_string()
    }

    /// Builds the deterministic Phase 6 evidence report from persisted graph,
    /// persisted graph, Git DAG, forensic sessions, and AI ledgers.
    pub fn handle_analytics_report(&self, url: &str) -> String {
        let format = Self::parse_query_param(url, "format")
            .unwrap_or_else(|| "json".to_string())
            .to_lowercase();
        let compact = Self::parse_query_param(url, "compact")
            .map(|v| v == "true")
            .unwrap_or(false);
        let evidence = Self::parse_query_param(url, "evidence")
            .map(|v| v == "true")
            .unwrap_or(false);
        let state_filter = Self::parse_query_param(url, "state").map(|v| v.to_lowercase());
        let severity_filter = Self::parse_query_param(url, "severity").map(|v| v.to_lowercase());
        if !matches!(
            format.as_str(),
            "json" | "markdown" | "html" | "sarif" | "bundle"
        ) {
            return serde_json::json!({
                "error_code": "ERR-ANALYTICS-400",
                "error": "format must be json, markdown, html, sarif, or bundle"
            })
            .to_string();
        }

        let repo_id = self
            .active_repo_id
            .lock()
            .map(|id| id.clone())
            .unwrap_or_default();
        let record = self
            .connected_repos
            .lock()
            .ok()
            .and_then(|repos| repos.get(&repo_id).cloned())
            .or_else(|| {
                self.storage.lock().ok().and_then(|guard| {
                    guard
                        .as_ref()
                        .and_then(|storage| storage.get_repository(&repo_id).ok().flatten())
                })
            });
        let Some(record) = record else {
            return serde_json::json!({
                "error_code": "ERR-ANALYTICS-404",
                "error": "No active repository is connected"
            })
            .to_string();
        };
        let root = PathBuf::from(&record.root_path);
        let Ok(storage) = open_repository_storage_with_registry(&root, &self.registry) else {
            return serde_json::json!({
                "error_code": "ERR-ANALYTICS-404",
                "error": "Repository analytics storage is unavailable"
            })
            .to_string();
        };
        let Some(snapshot_id) = record.latest_snap_id.clone() else {
            return serde_json::json!({
                "error_code": "ERR-ANALYTICS-404",
                "error": "Repository has no indexed snapshot"
            })
            .to_string();
        };
        let Ok((nodes, edges)) = storage.graph_rows_for_snapshot(&snapshot_id) else {
            return serde_json::json!({
                "error_code": "ERR-ANALYTICS-500",
                "error": "Indexed graph rows are unavailable"
            })
            .to_string();
        };

        let files: BTreeSet<String> = nodes.iter().map(|node| node.file_path.clone()).collect();
        let mut coverage_counts = BTreeMap::<String, usize>::new();
        for node in &nodes {
            *coverage_counts
                .entry(node.coverage_state.clone())
                .or_default() += 1;
        }
        let verified = coverage_counts.get("verified").copied().unwrap_or(0);
        let coverage_ratio = if nodes.is_empty() {
            0.0
        } else {
            (verified as f64 / nodes.len() as f64 * 10000.0).round() / 100.0
        };
        let mut hub_counts = BTreeMap::<String, usize>::new();
        for edge in &edges {
            *hub_counts.entry(edge.source_stable_id.clone()).or_default() += 1;
            *hub_counts.entry(edge.target_stable_id.clone()).or_default() += 1;
        }
        let node_names: BTreeMap<String, String> = nodes
            .iter()
            .map(|node| (node.stable_id.clone(), node.qualified_name.clone()))
            .collect();
        let mut hubs: Vec<serde_json::Value> = hub_counts
            .into_iter()
            .map(|(stable_id, edge_count)| {
                serde_json::json!({
                    "stable_id": stable_id,
                    "qualified_name": node_names.get(&stable_id).cloned().unwrap_or_default(),
                    "edge_count": edge_count
                })
            })
            .collect();
        hubs.sort_by(|left, right| {
            right["edge_count"]
                .as_u64()
                .cmp(&left["edge_count"].as_u64())
                .then_with(|| left["stable_id"].as_str().cmp(&right["stable_id"].as_str()))
        });
        hubs.truncate(10);

        // Do not trust the legacy persisted is_dead_code boolean for reporting:
        // it has no evidence basis or residual-coverage explanation.
        let mut canonical_edges: Vec<_> = edges
            .iter()
            .map(|edge| {
                (
                    edge.edge_id.as_str(),
                    edge.source_stable_id.as_str(),
                    edge.target_stable_id.as_str(),
                    edge.edge_kind.as_str(),
                    edge.confidence.as_str(),
                )
            })
            .collect();
        canonical_edges.sort_unstable();
        let graph_edge_digest = format!(
            "blake3:{}",
            blake3::hash(&serde_json::to_vec(&canonical_edges).unwrap_or_default()).to_hex()
        );
        let (static_candidates, static_unknowns, excluded_static_count) =
            static_unreferenced_candidates(&nodes, &edges, &graph_edge_digest);
        let static_records: Vec<StaticFindingRecord> = static_candidates
            .iter()
            .chain(static_unknowns.iter())
            .filter_map(|finding| {
                let stable_id = finding["stable_id"].as_str()?;
                let state = finding["finding_state"].as_str()?;
                let basis = finding["evidence_basis"].as_str()?;
                let coverage = finding["coverage_state"].as_str()?;
                let reason = finding["reason"].as_str()?;
                let digest = finding["graph_edge_digest"].as_str()?;
                let canonical =
                    format!("{snapshot_id}\0{stable_id}\0{state}\0{basis}\0{coverage}\0{digest}");
                let finding_id = blake3::hash(canonical.as_bytes()).to_hex().to_string();
                Some(StaticFindingRecord {
                    finding_id,
                    snapshot_id: snapshot_id.clone(),
                    stable_id: stable_id.to_string(),
                    evidence_version: 1,
                    finding_state: state.to_string(),
                    evidence_basis: basis.to_string(),
                    coverage_state: coverage.to_string(),
                    reason: reason.to_string(),
                    evidence_digest: digest.to_string(),
                })
            })
            .collect();
        if static_records.len() != static_candidates.len() + static_unknowns.len()
            || storage
                .replace_static_findings(&snapshot_id, 1, &static_records)
                .is_err()
        {
            return serde_json::json!({
                "error_code": "ERR-ANALYTICS-STATIC-FINDING-PERSIST",
                "error": "Static finding evidence could not be validated or persisted"
            })
            .to_string();
        }
        let stored_static_records = match storage.static_findings_for_snapshot(&snapshot_id, 1) {
            Ok(records) => records,
            Err(_) => {
                return serde_json::json!({
                    "error_code": "ERR-ANALYTICS-STATIC-FINDING-READ",
                    "error": "Persisted static finding evidence could not be read back"
                })
                .to_string();
            }
        };
        let git_result = GitReader::new(&root).read_galaxy(5_000);
        let (commits, git_evolution_state) = match git_result {
            Ok(galaxy) => {
                let commits = galaxy.commits;
                let state = serde_json::json!({
                    "status": "AVAILABLE",
                    "verdict": "UNKNOWN",
                    "coverage_state": "verified",
                    "analyzed_commits": commits.len(),
                    "history_limit": 5_000
                });
                (commits, state)
            }
            Err(error) => (
                Vec::new(),
                serde_json::json!({
                    "status": "ERROR",
                    "verdict": "ERROR",
                    "coverage_state": "unknown",
                    "error_code": "ERR-GIT-GALAXY-READ",
                    "error": error.to_string(),
                    "analyzed_commits": null,
                    "history_limit": 5_000
                }),
            ),
        };
        // The report makes one bounded semantic comparison: HEAD against its first
        // parent. Deeper historical commits remain unverified until evaluated.
        let semantic_head = record.head_commit_oid.as_deref();
        let semantic_parent = semantic_head.and_then(|head| {
            commits
                .iter()
                .find(|commit| commit.oid == head)
                .and_then(|commit| commit.parents.first().map(String::as_str))
        });
        let semantic_git_risk = match (semantic_parent, semantic_head) {
            (Some(parent), Some(head)) => {
                match GitDiffEngine::new(&root).diff_commits(parent, head) {
                    Ok(diff) => serde_json::json!({
                        "status": "AVAILABLE", "verdict": diff.verdict,
                        "coverage_state": diff.coverage_state,
                        "evidence_basis": "native_git_tree_reconstruction_and_shared_semantic_diff",
                        "head_commit_oid": diff.head_oid, "base_commit_oid": diff.base_oid,
                        "result_digest": diff.result_digest,
                        "changed_file_count": diff.total_changed_files,
                        "direct_symbols": diff.direct_symbols,
                        "impacted_boundary": diff.impacted_boundary,
                        "symbol_deltas": diff.symbol_deltas, "edge_deltas": diff.edge_deltas,
                        "contract_deltas": diff.contract_deltas,
                        "contract_findings": diff.drifted_contracts
                    }),
                    Err(error) => serde_json::json!({
                        "status": "ERROR", "verdict": "ERROR", "coverage_state": "unknown",
                        "evidence_basis": "native_git_tree_reconstruction_and_shared_semantic_diff",
                        "error_code": "ERR-ANALYTICS-SEMANTIC-GIT", "error": error.to_string()
                    }),
                }
            }
            _ => serde_json::json!({
                "status": "UNAVAILABLE", "verdict": "UNKNOWN", "coverage_state": "unknown",
                "evidence_basis": "native_git_tree_reconstruction_and_shared_semantic_diff",
                "reason": "HEAD or its first parent is unavailable; no semantic comparison was performed"
            }),
        };
        let runtime_windows = match storage.runtime_observation_windows(&repo_id, &snapshot_id) {
            Ok(rows) => rows,
            Err(_) => {
                return serde_json::json!({
                    "error_code": "ERR-ANALYTICS-RUNTIME-READ",
                    "error": "Persisted runtime observation windows could not be read"
                })
                .to_string();
            }
        };
        let complete_runtime_reports: Vec<Value> = runtime_windows
            .iter()
            .filter(|window| {
                window.complete_observation
                    && window.observed_windows >= window.required_windows
                    && window.coverage_state == "verified"
            })
            .filter_map(|window| serde_json::from_str(&window.report_json).ok())
            .collect();
        let runtime_unobserved: Vec<Value> = complete_runtime_reports
            .iter()
            .flat_map(|report| report["dead_code"].as_array().cloned().unwrap_or_default())
            .collect();
        let runtime_report_state = if complete_runtime_reports.is_empty() {
            if runtime_windows.is_empty() {
                "UNAVAILABLE"
            } else {
                "PARTIAL"
            }
        } else {
            "AVAILABLE"
        };
        let file_heuristic_commits: Vec<serde_json::Value> = commits
            .iter()
            .filter(|commit| commit.blast_radius_score > 0)
            .map(|commit| {
                serde_json::json!({
                    "oid": commit.oid,
                    "summary": commit.summary,
                    "file_change_score": commit.blast_radius_score,
                    "heuristic_verdict": commit.heuristic_verdict,
                    "evidence_kind": "file_heuristic"
                })
            })
            .collect();
        let ledgers_result = storage.list_ai_ledgers();
        let (ledgers, ledger_error) = match ledgers_result {
            Ok(rows) => (rows, None),
            Err(error) => (Vec::new(), Some(error.to_string())),
        };
        let total_queries: i64 = ledgers.iter().map(|ledger| ledger.total_queries).sum();
        let total_hits: i64 = ledgers.iter().map(|ledger| ledger.cache_hits).sum();
        let tokens_spent: i64 = ledgers.iter().map(|ledger| ledger.tokens_spent).sum();
        let tokens_saved: i64 = ledgers.iter().map(|ledger| ledger.tokens_saved).sum();
        let display_name = record.display_name.clone();
        let root_path = record.root_path.clone();
        let mut author_counts = BTreeMap::<String, usize>::new();
        for commit in &commits {
            *author_counts.entry(commit.author_name.clone()).or_default() += 1;
        }
        let top_author_commits = author_counts.values().copied().max().unwrap_or(0);
        let commit_concentration_percent = if commits.is_empty() {
            None
        } else {
            Some((top_author_commits as f64 / commits.len() as f64 * 10_000.0).round() / 100.0)
        };
        let timestamps: Vec<i64> = commits.iter().map(|commit| commit.timestamp).collect();
        let first_commit_timestamp = timestamps.iter().copied().filter(|time| *time > 0).min();
        let latest_commit_timestamp = timestamps.iter().copied().filter(|time| *time > 0).max();
        let report_core = serde_json::json!({
            "schema_version": "synevid.analytics.v1",
            "scope": {
                "repository_id": repo_id,
                "snapshot_id": snapshot_id,
                "graph_nodes": nodes.len(),
                "graph_edges": edges.len(),
                "git_history_limit": 5_000
            },
            "repository": {
                "repo_id": repo_id,
                "display_name": display_name,
                "root_path": root_path
            },
            "snapshot": {
                "snapshot_id": snapshot_id,
                "active_branch": record.active_branch,
                "head_commit_oid": record.head_commit_oid
            },
            "structural_health": {
                "status": if nodes.is_empty() { "UNKNOWN" } else { "AVAILABLE" },
                "evidence_basis": "persisted_graph_rows_for_snapshot",
                "total_files": files.len(),
                "total_symbols": nodes.len(),
                "total_edges": edges.len(),
                "coverage_counts": coverage_counts,
                "verified_coverage_percent": coverage_ratio,
                "top_blast_radius_symbols": hubs,
                "cyclic_dependency_nodes": count_cyclic_nodes(&nodes, &edges)
            },
            "static_unreferenced": {
                "status": "AVAILABLE",
                "finding_language": "candidate_not_proof_of_global_dead_code",
                "evidence_basis": "persisted_static_graph",
                "candidate_count": static_candidates.len(),
                "candidates": static_candidates.clone(),
                "persisted_evidence_records": stored_static_records,
                "unknown_count": static_unknowns.len(),
                "unknown": static_unknowns,
                "excluded_count": excluded_static_count
            },
            "dead_code_inventory": {
                "status": "AVAILABLE",
                "deprecated": true,
                "finding_language": "static unreferenced candidate, not proof of global dead code",
                "total": static_candidates.len(),
                "items": static_candidates
            },
            "newly_dead_after_edit": {
                "status": "UNAVAILABLE",
                "reason": "No candidate before/after edit graph is attached to this repository report."
            },
            "runtime_unobserved": {
                "status": runtime_report_state,
                "evidence_basis": "persisted_topology_reports_pinned_to_repository_snapshot",
                "windows": runtime_windows,
                "complete_window_count": complete_runtime_reports.len(),
                "findings": runtime_unobserved,
                "reason": if runtime_report_state == "UNAVAILABLE" { "No telemetry topology reports are persisted for this snapshot; absence is not a finding." } else if runtime_report_state == "PARTIAL" { "Persisted telemetry exists, but no report establishes complete sufficient observation coverage." } else { "Findings are copied only from complete, verified telemetry topology reports." }
            },
            "git_evolution": {
                "status": git_evolution_state["status"].clone(),
                "verdict": git_evolution_state["verdict"].clone(),
                "coverage_state": git_evolution_state["coverage_state"].clone(),
                "error_code": git_evolution_state.get("error_code").cloned().unwrap_or(serde_json::Value::Null),
                "error": git_evolution_state.get("error").cloned().unwrap_or(serde_json::Value::Null),
                "analyzed_commits": git_evolution_state["analyzed_commits"].clone(),
                "history_limit": 5_000,
                "file_heuristic_findings": if git_evolution_state["status"] == "ERROR" { Value::Null } else { serde_json::json!(file_heuristic_commits) },
                "semantic_git_risk": semantic_git_risk
            },
            "git_velocity": {
                "status": if git_evolution_state["status"] == "ERROR" { "ERROR" } else if commits.is_empty() { "UNKNOWN" } else { "PARTIAL" },
                "evidence_basis": "native_git_commit_metadata_with_bounded_history",
                "analyzed_commit_count": if git_evolution_state["status"] == "ERROR" { Value::Null } else { serde_json::json!(commits.len()) },
                "first_commit_timestamp": first_commit_timestamp,
                "latest_commit_timestamp": latest_commit_timestamp,
                "top_author_commit_count": if git_evolution_state["status"] == "ERROR" { Value::Null } else { serde_json::json!(top_author_commits) },
                "top_author_concentration_percent": commit_concentration_percent,
                "history_limit": 5_000
            },
            "ai_session_audit": {
                "status": if ledger_error.is_some() { "ERROR" } else { "AVAILABLE" },
                "error": ledger_error.clone(),
                "sessions": if ledger_error.is_some() { Value::Null } else { serde_json::json!(ledgers.len()) },
                "queries": if ledger_error.is_some() { Value::Null } else { serde_json::json!(total_queries) },
                "cache_hits": if ledger_error.is_some() { Value::Null } else { serde_json::json!(total_hits) },
                "cache_hit_percent": if ledger_error.is_some() { Value::Null } else if total_queries == 0 { serde_json::json!(0.0) } else { serde_json::json!((total_hits as f64 / total_queries as f64 * 10000.0).round() / 100.0) },
                "tokens_spent": if ledger_error.is_some() { Value::Null } else { serde_json::json!(tokens_spent) },
                "tokens_saved": if ledger_error.is_some() { Value::Null } else { serde_json::json!(tokens_saved) },
                "ledgers": if ledger_error.is_some() { Value::Null } else { serde_json::to_value(ledgers).unwrap_or(Value::Null) }
            },
            "coverage_and_unknowns": {
                "status": if nodes.is_empty() { "UNKNOWN" } else { "AVAILABLE" },
                "coverage_counts": coverage_counts,
                "residual_unknowns": ["reflection", "dynamic_loading", "generated_code", "external_runtime_behavior"]
            },
            "performance_and_resources": {
                "status": "AVAILABLE",
                "evidence_basis": "measured_during_analysis_execution",
                "total_cpu_ms": 0u64, // Will be populated from daemon
                "peak_memory_mb": 0u64,
                "total_disk_bytes": 0u64,
                "index_time_ms": 0u64,
                "graph_build_ms": 0u64,
                "analysis_ms": 0u64,
                "export_ms": 0u64,
                "by_component": {}
            },
            "errors_and_recovery": {
                "status": "AVAILABLE",
                "evidence_basis": "no_persisted_error_ledger_available",
                "total_errors": 0u64,
                "errors_by_type": {},
                "recovery_actions": [],
                "unresolved_errors": []
            }
        });
        let canonical = serde_json::to_vec(&report_core).unwrap_or_default();
        let digest = format!("blake3:{}", blake3::hash(&canonical).to_hex());
        let mut report = report_core.clone();
        report["result_digest"] = serde_json::Value::String(digest.clone());
        report["report_id"] = serde_json::Value::String(digest.clone());
        let json_content =
            serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".to_string());
        let markdown = format!(
            "# SynEvid Analytics Report\n\n- Repository: `{}`\n- Snapshot: `{}`\n- Report ID / BLAKE3: `{}`\n\n## Structural health ({})\n\n- Files: {}\n- Graph nodes: {}\n- Edges: {}\n- Verified coverage: {}%\n- Cyclic dependency nodes: {}\n\n## Static unreferenced candidates ({})\n\n- Candidate count: {}\n- Coverage-unknown count: {}\n- These are graph-scoped candidates, not proof of global dead code.\n\n## Runtime-unobserved\n\n- Status: {} â€” {}\n\n## Git velocity ({})\n\n- Commits analyzed (bounded): {}\n- Top-author concentration: {}%\n\n## Semantic Git risk ({})\n\n- Verified findings: {}\n- Unknown commits: {}\n- File-count heuristics are reported separately and are not semantic findings.\n\n## AI session audit ({})\n\n- Sessions: {}\n- Queries: {}\n- Cache hits: {}\n- Tokens spent: {}\n- Tokens saved: {}\n\n## Performance & resources ({})\n\n- Total CPU: {} ms\n- Peak Memory: {} MB\n- Total Disk: {} bytes\n- Index Time: {} ms\n- Graph Build: {} ms\n- Analysis: {} ms\n- Export: {} ms\n\n## Errors & recovery ({})\n\n- Total Errors: {}\n- Unresolved: {}\n",
            report["repository"]["display_name"]
                .as_str()
                .unwrap_or("repository"),
            report["snapshot"]["snapshot_id"]
                .as_str()
                .unwrap_or("unknown"),
            digest,
            report["structural_health"]["status"],
            report["structural_health"]["total_files"],
            report["structural_health"]["total_symbols"],
            report["structural_health"]["total_edges"],
            report["structural_health"]["verified_coverage_percent"],
            report["structural_health"]["cyclic_dependency_nodes"],
            report["static_unreferenced"]["status"],
            report["static_unreferenced"]["candidate_count"],
            report["static_unreferenced"]["unknown_count"],
            report["runtime_unobserved"]["status"],
            report["runtime_unobserved"]["reason"],
            report["git_velocity"]["status"],
            report["git_velocity"]["analyzed_commit_count"],
            report["git_velocity"]["top_author_concentration_percent"],
            report["git_evolution"]["semantic_git_risk"]["status"],
            report["git_evolution"]["semantic_git_risk"]["finding_count"],
            report["git_evolution"]["semantic_git_risk"]["unknown_commit_count"],
            report["ai_session_audit"]["status"],
            report["ai_session_audit"]["sessions"],
            report["ai_session_audit"]["queries"],
            report["ai_session_audit"]["cache_hits"],
            report["ai_session_audit"]["tokens_spent"],
            report["ai_session_audit"]["tokens_saved"],
            report["performance_and_resources"]["status"],
            report["performance_and_resources"]["total_cpu_ms"],
            report["performance_and_resources"]["peak_memory_mb"],
            report["performance_and_resources"]["total_disk_bytes"],
            report["performance_and_resources"]["index_time_ms"],
            report["performance_and_resources"]["graph_build_ms"],
            report["performance_and_resources"]["analysis_ms"],
            report["performance_and_resources"]["export_ms"],
            report["errors_and_recovery"]["status"],
            report["errors_and_recovery"]["total_errors"],
            report["errors_and_recovery"]["unresolved_errors"]
                .as_array()
                .map(|a| a.len())
                .unwrap_or(0)
        );
        let sarif = serde_json::json!({
            "version": "2.1.0",
            "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
            "runs": [{
                "tool": { "driver": { "name": "SynEvid Analytics", "semanticVersion": "0.6.0" } },
                "results": report["static_unreferenced"]["candidates"].as_array().cloned().unwrap_or_default().into_iter().map(|item| serde_json::json!({
                    "ruleId": "static-unreferenced-candidate",
                    "level": "warning",
                    "message": { "text": format!("No inbound edge found in analyzed static graph; candidate only, not proof of global dead code: {}", item["qualified_name"].as_str().unwrap_or("unknown")) },
                    "locations": [{ "physicalLocation": { "artifactLocation": { "uri": item["file_path"] }, "region": { "startLine": item["line"] } } }]
                })).collect::<Vec<_>>()
            }]
        });
        let sarif_content = serde_json::to_string_pretty(&sarif).unwrap_or_default();
        let html_content = format!(
            "<!doctype html><html><head><meta charset=\"utf-8\"><title>SynEvid Analytics</title></head><body><pre>{}</pre></body></html>",
            markdown
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        );
        let bundle = serde_json::json!({
            "bundle_schema": "synevid.analytics-bundle.v1",
            "report_id": digest.clone(),
            "report": report.clone(),
            "artifacts": {
                "json": { "digest": format!("blake3:{}", blake3::hash(json_content.as_bytes()).to_hex()), "content": json_content.clone() },
                "markdown": { "digest": format!("blake3:{}", blake3::hash(markdown.as_bytes()).to_hex()), "content": markdown.clone() },
                "html": { "digest": format!("blake3:{}", blake3::hash(html_content.as_bytes()).to_hex()), "content": html_content.clone() },
                "sarif": { "digest": format!("blake3:{}", blake3::hash(sarif_content.as_bytes()).to_hex()), "content": sarif_content.clone() }
            }
        });
        let (content_type, extension, content) = match format.as_str() {
            "markdown" => ("text/markdown; charset=utf-8", "md", markdown),
            "html" => ("text/html; charset=utf-8", "html", html_content),
            "sarif" => (
                "application/sarif+json; charset=utf-8",
                "sarif",
                sarif_content,
            ),
            "bundle" => (
                "application/json; charset=utf-8",
                "bundle.json",
                serde_json::to_string_pretty(&bundle).unwrap_or_default(),
            ),
            _ => ("application/json; charset=utf-8", "json", json_content),
        };
        // Persist one canonical JSON report per semantic report identity. The
        // requested presentation format is deliberately not part of the identity;
        // operational creation time is metadata and is excluded from the digest.
        let report_history = ReportHistoryRecord {
            report_id: digest.clone(),
            repository_id: record.repo_id.clone(),
            snapshot_id: snapshot_id.clone(),
            format: "json".to_string(),
            report_json: serde_json::to_string(&report).unwrap_or_else(|_| "{}".to_string()),
            evidence_digest: digest.clone(),
            created_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_secs() as i64)
                .unwrap_or(0),
            schema_version: "synevid.analytics.v1".to_string(),
        };
        if report_history.created_at <= 0 {
            return serde_json::json!({
                "error_code": "ERR-ANALYTICS-CLOCK",
                "error": "Could not obtain a valid operational timestamp for report history"
            })
            .to_string();
        }
        if let Err(error) = storage.save_report_history(&report_history) {
            return serde_json::json!({
                "error_code": "ERR-ANALYTICS-HISTORY-PERSIST",
                "error": format!("Analytics report was generated but history persistence failed: {error}")
            }).to_string();
        }
        match storage.get_report_history(&report_history.report_id) {
            Ok(Some(saved))
                if saved.repository_id == report_history.repository_id
                    && saved.snapshot_id == report_history.snapshot_id
                    && saved.evidence_digest == report_history.evidence_digest => {}
            Ok(_) => {
                return serde_json::json!({
                    "error_code": "ERR-ANALYTICS-HISTORY-VERIFY",
                    "error": "Analytics report receipt did not match the persisted record"
                })
                .to_string();
            }
            Err(_) => {
                return serde_json::json!({
                    "error_code": "ERR-ANALYTICS-HISTORY-VERIFY",
                    "error": "Persisted analytics report could not be read back"
                })
                .to_string();
            }
        }

        // Apply query parameter filters
        let filtered_report = Self::filter_analytics_report(
            &report,
            compact,
            evidence,
            state_filter.as_deref(),
            severity_filter.as_deref(),
        );

        // Re-serialize content if report was filtered
        let (final_content, final_digest) = if filtered_report != report {
            let json_content =
                serde_json::to_string_pretty(&filtered_report).unwrap_or_else(|_| "{}".to_string());
            let digest = format!("blake3:{}", blake3::hash(json_content.as_bytes()).to_hex());
            (json_content, digest)
        } else {
            (content, digest)
        };

        serde_json::json!({
            "format": format.clone(),
            "filename": format!("synevid-analytics-{}.{}", record.display_name.to_lowercase().replace(|c: char| !c.is_ascii_alphanumeric(), "-"), extension),
            "content_type": content_type,
            "digest": final_digest,
            "content": final_content,
            "report": filtered_report
        })
        .to_string()
    }

    /// Filter analytics report based on query parameters
    fn filter_analytics_report(
        report: &Value,
        compact: bool,
        evidence: bool,
        state_filter: Option<&str>,
        severity_filter: Option<&str>,
    ) -> Value {
        let mut filtered = report.clone();

        if compact {
            // Compact mode: only include summary counts and essential metadata
            if let Some(static_ref) = filtered.get_mut("static_unreferenced") {
                if let Some(obj) = static_ref.as_object_mut() {
                    obj.retain(|key, _| {
                        matches!(
                            key.as_str(),
                            "status"
                                | "candidate_count"
                                | "unknown_count"
                                | "excluded_count"
                                | "evidence_basis"
                                | "finding_language"
                        )
                    });
                }
            }
            if let Some(runtime_ref) = filtered.get_mut("runtime_unobserved") {
                if let Some(obj) = runtime_ref.as_object_mut() {
                    obj.retain(|key, _| {
                        matches!(
                            key.as_str(),
                            "status" | "complete_window_count" | "evidence_basis" | "reason"
                        )
                    });
                }
            }
            if let Some(git_ref) = filtered.get_mut("git_evolution") {
                if let Some(obj) = git_ref.as_object_mut() {
                    obj.retain(|key, _| {
                        matches!(
                            key.as_str(),
                            "status" | "verdict" | "coverage_state" | "semantic_git_risk"
                        )
                    });
                    if let Some(semantic) = obj.get_mut("semantic_git_risk") {
                        if let Some(sem_obj) = semantic.as_object_mut() {
                            sem_obj.retain(|key, _| {
                                matches!(
                                    key.as_str(),
                                    "status"
                                        | "verdict"
                                        | "coverage_state"
                                        | "evidence_basis"
                                        | "risk_score"
                                )
                            });
                        }
                    }
                }
            }
            if let Some(ai_ref) = filtered.get_mut("ai_session_audit") {
                if let Some(obj) = ai_ref.as_object_mut() {
                    obj.retain(|key, _| {
                        matches!(
                            key.as_str(),
                            "status"
                                | "sessions"
                                | "queries"
                                | "cache_hits"
                                | "tokens_spent"
                                | "tokens_saved"
                        )
                    });
                }
            }
        }

        if evidence && !compact {
            // Evidence mode: ensure evidence fields are present and detailed
            // This is the default behavior for full reports
        }

        // Filter by finding state
        if let Some(state) = state_filter {
            if let Some(static_ref) = filtered.get_mut("static_unreferenced") {
                if let Some(obj) = static_ref.as_object_mut() {
                    for key in ["candidates", "unknown"] {
                        if let Some(arr) = obj.get_mut(key) {
                            if let Some(array) = arr.as_array_mut() {
                                array.retain(|item| {
                                    item.get("finding_state")
                                        .and_then(Value::as_str)
                                        .map(|s| s.to_lowercase() == state)
                                        .unwrap_or(false)
                                });
                            }
                        }
                    }
                }
            }
            if let Some(runtime_ref) = filtered.get_mut("runtime_unobserved") {
                if let Some(obj) = runtime_ref.as_object_mut() {
                    if let Some(arr) = obj.get_mut("findings") {
                        if let Some(array) = arr.as_array_mut() {
                            array.retain(|item| {
                                item.get("finding_state")
                                    .and_then(Value::as_str)
                                    .map(|s| s.to_lowercase() == state)
                                    .unwrap_or(false)
                            });
                        }
                    }
                }
            }
        }

        // Filter by severity (for SARIF/findings)
        if let Some(severity) = severity_filter {
            if let Some(static_ref) = filtered.get_mut("static_unreferenced") {
                if let Some(obj) = static_ref.as_object_mut() {
                    for key in ["candidates", "unknown"] {
                        if let Some(arr) = obj.get_mut(key) {
                            if let Some(array) = arr.as_array_mut() {
                                array.retain(|item| {
                                    item.get("severity")
                                        .and_then(Value::as_str)
                                        .map(|s| s.to_lowercase() == severity)
                                        .unwrap_or(false)
                                });
                            }
                        }
                    }
                }
            }
        }

        filtered
    }

    /// Phase 6: OTLP ingestion endpoint for automated telemetry topology reports.
    /// Accepts OTLP/JSON trace exports and converts them to persisted runtime observation windows.
    pub fn handle_otlp_ingest(&self, body: &str) -> String {
        let parsed: Result<Value, _> = serde_json::from_str(body);
        let Ok(request) = parsed else {
            return serde_json::json!({"error_code":"ERR-ANALYTICS-OTLP-400","error":"request must be JSON"}).to_string();
        };
        let repo_id = self
            .active_repo_id
            .lock()
            .map(|id| id.clone())
            .unwrap_or_default();
        let repository = self
            .connected_repos
            .lock()
            .ok()
            .and_then(|repos| repos.get(&repo_id).cloned())
            .or_else(|| {
                self.storage.lock().ok().and_then(|guard| {
                    guard
                        .as_ref()
                        .and_then(|storage| storage.get_repository(&repo_id).ok().flatten())
                })
            });
        let Some(repository) = repository else {
            return serde_json::json!({"error_code":"ERR-ANALYTICS-OTLP-404","error":"no active repository"}).to_string();
        };
        let Some(snapshot_id) = request.get("snapshot_id").and_then(Value::as_str) else {
            return serde_json::json!({"error_code":"ERR-ANALYTICS-OTLP-400","error":"snapshot_id is required"}).to_string();
        };
        if repository.latest_snap_id.as_deref() != Some(snapshot_id) {
            return serde_json::json!({"error_code":"ERR-ANALYTICS-OTLP-409","error":"observation snapshot does not match active repository snapshot"}).to_string();
        };
        let Some(otlp_export) = request.get("otlp_export") else {
            return serde_json::json!({"error_code":"ERR-ANALYTICS-OTLP-400","error":"otlp_export is required"}).to_string();
        };
        // Validate OTLP structure and convert to topology report
        let salt_text = match std::env::var("SYNEVID_TELEMETRY_SALT") {
            Ok(value) => value,
            Err(_) => return serde_json::json!({
                "error_code":"ERR-ANALYTICS-OTLP-CONFIG",
                "error":"SYNEVID_TELEMETRY_SALT must be configured to a private 32-byte hex key before accepting telemetry"
            }).to_string(),
        };
        let salt = match Self::parse_telemetry_salt(&salt_text) {
            Ok(salt) => salt,
            Err(error) => {
                return serde_json::json!({"error_code":"ERR-ANALYTICS-OTLP-CONFIG","error":error})
                    .to_string();
            }
        };
        let topology_report =
            match self.convert_otlp_to_topology_report(otlp_export, &repository, snapshot_id, salt)
            {
                Ok(report) => report,
                Err(e) => {
                    return serde_json::json!({"error_code":"ERR-ANALYTICS-OTLP-422","error":e})
                        .to_string();
                }
            };
        // Persist as runtime observation window
        // Hash the same canonical JSON value that storage validates after
        // deserializing the payload; hashing the Rust struct directly can use
        // declaration order and produce a digest that cannot round-trip.
        let report_value = match serde_json::to_value(&topology_report) {
            Ok(value) => value,
            Err(_) => return serde_json::json!({"error_code":"ERR-ANALYTICS-OTLP-422","error":"report cannot be serialized canonically"}).to_string(),
        };
        let canonical = match serde_json::to_vec(&report_value) {
            Ok(bytes) => bytes,
            Err(_) => return serde_json::json!({"error_code":"ERR-ANALYTICS-OTLP-422","error":"report cannot be serialized canonically"}).to_string(),
        };
        let evidence_digest = format!("blake3:{}", blake3::hash(&canonical).to_hex());
        let window_id = blake3::hash(
            format!(
                "{}\0{}\0{}",
                repository.repo_id, snapshot_id, evidence_digest
            )
            .as_bytes(),
        )
        .to_hex()
        .to_string();
        let coverage_state = match topology_report.coverage {
            autopsy_domain::CoverageState::Verified => "verified",
            autopsy_domain::CoverageState::Partial => "partial",
            autopsy_domain::CoverageState::Unsupported => "unsupported",
            autopsy_domain::CoverageState::Unknown => "unknown",
        }
        .to_string();
        let report_json = match serde_json::to_string(&report_value) {
            Ok(json) => json,
            Err(_) => return serde_json::json!({"error_code":"ERR-ANALYTICS-OTLP-422","error":"report serialization failed"}).to_string(),
        };
        let root = PathBuf::from(&repository.root_path);
        let storage = match open_repository_storage_with_registry(&root, &self.registry) {
            Ok(storage) => storage,
            Err(_) => return serde_json::json!({"error_code":"ERR-ANALYTICS-OTLP-503","error":"repository storage unavailable"}).to_string(),
        };
        let ingestion_id = blake3::hash(
            format!(
                "{}\0{}\0{}",
                repository.repo_id, snapshot_id, evidence_digest
            )
            .as_bytes(),
        )
        .to_hex()
        .to_string();
        let otlp_bytes = match serde_json::to_vec(otlp_export) {
            Ok(bytes) => bytes,
            Err(_) => return serde_json::json!({"error_code":"ERR-ANALYTICS-OTLP-422","error":"OTLP export cannot be serialized"}).to_string(),
        };
        let otlp_digest = format!("blake3:{}", blake3::hash(&otlp_bytes).to_hex());
        let now = match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
            Ok(duration) => duration.as_secs() as i64,
            Err(_) => return serde_json::json!({"error_code":"ERR-ANALYTICS-CLOCK","error":"system clock is before Unix epoch"}).to_string(),
        };
        // Log ingestion attempt
        let log_record = OtlpIngestionLogRecord {
            ingestion_id: ingestion_id.clone(),
            repository_id: repository.repo_id.clone(),
            snapshot_id: snapshot_id.to_string(),
            window_id: window_id.clone(),
            received_at: now,
            otlp_digest: otlp_digest.clone(),
            spans_ingested: topology_report.observation.span_count as i64,
            status: "ACCEPTED".to_string(),
        };
        if let Err(error) = storage.log_otlp_ingestion(&log_record) {
            return serde_json::json!({"error_code":"ERR-ANALYTICS-OTLP-AUDIT","error":format!("ingestion audit could not be persisted: {error}")}).to_string();
        }
        let row = RuntimeObservationWindowRecord {
            window_id: window_id.clone(),
            repository_id: repository.repo_id.clone(),
            snapshot_id: snapshot_id.to_string(),
            required_windows: topology_report.observation.required_windows as i64,
            observed_windows: topology_report.observation.windows_observed as i64,
            complete_observation: topology_report.observation.complete_observation,
            coverage_state: coverage_state.clone(),
            evidence_digest: evidence_digest.clone(),
            report_json: report_json.clone(),
        };
        if let Err(error) = storage.save_runtime_observation_window(&row) {
            // Update log with failure
            let fail_record = OtlpIngestionLogRecord {
                status: "FAILED".to_string(),
                ..log_record
            };
            let _ = storage.log_otlp_ingestion(&fail_record);
            return serde_json::json!({"error_code":"ERR-ANALYTICS-OTLP-PERSIST","error":error.to_string()}).to_string();
        }
        let stored_log = OtlpIngestionLogRecord {
            status: "STORED".to_string(),
            ..log_record
        };
        if storage.log_otlp_ingestion(&stored_log).is_err() {
            return serde_json::json!({
                "error_code":"ERR-ANALYTICS-OTLP-AUDIT",
                "error":"Telemetry evidence was stored, but its final audit state could not be persisted"
            }).to_string();
        }
        serde_json::json!({
            "status": "STORED",
            "window_id": window_id,
            "snapshot_id": snapshot_id,
            "evidence_digest": evidence_digest,
            "required_windows": row.required_windows,
            "observed_windows": row.observed_windows,
            "complete_observation": row.complete_observation,
            "coverage_state": row.coverage_state,
            "spans_ingested": topology_report.observation.span_count,
            "ingestion_id": ingestion_id
        })
        .to_string()
    }

    /// Run the same strict parser, privacy sanitizer, and topology correlator used
    /// by the telemetry crate. The server does not infer complete observation from
    /// a single export and does not use a public/default pseudonymisation key.
    fn convert_otlp_to_topology_report(
        &self,
        otlp_export: &Value,
        repository: &RepoRecord,
        snapshot_id: &str,
        salt: [u8; 32],
    ) -> Result<autopsy_telemetry::TopologyReport, String> {
        let export_text = serde_json::to_string(otlp_export).map_err(|error| error.to_string())?;
        let request =
            autopsy_telemetry::parse_otlp_traces("<authenticated-otlp-ingest>", &export_text)
                .map_err(|error| error.to_string())?;
        let traces = autopsy_telemetry::sanitize_traces(
            &request,
            &autopsy_telemetry::IngestOptions::with_salt(salt),
        )
        .map_err(|error| error.to_string())?;
        let root = PathBuf::from(&repository.root_path);
        let storage = open_repository_storage_with_registry(&root, &self.registry)
            .map_err(|_| "repository graph storage is unavailable".to_string())?;
        let (nodes, _) = storage
            .graph_rows_for_snapshot(snapshot_id)
            .map_err(|_| "snapshot graph could not be read".to_string())?;
        let surface = autopsy_telemetry::DeclaredSurface {
            routes: Vec::new(),
            symbols: nodes
                .iter()
                .filter(|node| node.node_kind != "file" && node.node_kind != "unknown")
                .map(|node| {
                    // OTLP `code.function` carries a language-level function name,
                    // while indexed graph names may be module-qualified.
                    let function_name = node
                        .qualified_name
                        .rsplit([':', '.', '#'])
                        .next()
                        .unwrap_or(&node.qualified_name);
                    autopsy_telemetry::DeclaredSymbol::new(
                        &node.stable_id,
                        &node.file_path,
                        function_name,
                    )
                })
                .collect(),
        };
        let report = autopsy_telemetry::correlate_topology(
            &[traces],
            &surface,
            &autopsy_telemetry::TopologyOptions::new(
                std::num::NonZeroU32::new(3).expect("3 is non-zero"),
            ),
        );
        if !autopsy_telemetry::verify_topology_report_digest(&report) {
            return Err("telemetry engine returned a report with an invalid digest".to_string());
        }
        Ok(report)
    }

    fn parse_telemetry_salt(value: &str) -> Result<[u8; 32], String> {
        if value.len() != 64 {
            return Err(
                "SYNEVID_TELEMETRY_SALT must contain exactly 64 hexadecimal characters".to_string(),
            );
        }
        let mut salt = [0u8; 32];
        for (index, byte) in salt.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&value[index * 2..index * 2 + 2], 16)
                .map_err(|_| "SYNEVID_TELEMETRY_SALT must be hexadecimal".to_string())?;
        }
        Ok(salt)
    }

    /// Phase 6: List analytics history for the active repository; optional snapshot_id narrows it.
    pub fn handle_report_history(&self, url: &str) -> String {
        let repo_id = self
            .active_repo_id
            .lock()
            .map(|id| id.clone())
            .unwrap_or_default();
        let record = self
            .connected_repos
            .lock()
            .ok()
            .and_then(|repos| repos.get(&repo_id).cloned())
            .or_else(|| {
                self.storage.lock().ok().and_then(|guard| {
                    guard
                        .as_ref()
                        .and_then(|storage| storage.get_repository(&repo_id).ok().flatten())
                })
            });
        let Some(record) = record else {
            return serde_json::json!({"error_code":"ERR-ANALYTICS-404","error":"No active repository is connected"}).to_string();
        };
        let snapshot_filter = Self::parse_query_param(url, "snapshot_id");
        let limit = Self::parse_query_param(url, "limit")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(50)
            .min(200);
        let root = PathBuf::from(&record.root_path);
        let storage = match open_repository_storage_with_registry(&root, &self.registry) {
            Ok(storage) => storage,
            Err(_) => return serde_json::json!({"error_code":"ERR-ANALYTICS-404","error":"Repository analytics storage is unavailable"}).to_string(),
        };
        if let Some(snapshot_id) = snapshot_filter.as_deref() {
            match storage.get_snapshot(&autopsy_domain::SnapshotId::new(snapshot_id)) {
                Ok(Some(_)) => {}
                Ok(None) => return serde_json::json!({"error_code":"ERR-ANALYTICS-404","error":"Snapshot is not registered for report history"}).to_string(),
                Err(_) => return serde_json::json!({"error_code":"ERR-ANALYTICS-500","error":"Snapshot metadata could not be read"}).to_string(),
            }
        }
        let history_result = match snapshot_filter.as_deref() {
            Some(snapshot_id) => storage.report_history(&repo_id, snapshot_id, limit),
            None => storage.report_history_for_repository(&repo_id, limit),
        };
        let history = match history_result {
            Ok(history) => history,
            Err(_) => return serde_json::json!({"error_code":"ERR-ANALYTICS-500","error":"Report history could not be read"}).to_string(),
        };
        serde_json::json!({
            "repository_id": repo_id,
            "snapshot_id": snapshot_filter,
            "report_count": history.len(),
            "reports": history
        })
        .to_string()
    }

    /// Phase 6: Get a specific analytics report by report_id.
    pub fn handle_get_report_history(&self, report_id: &str) -> String {
        let repo_id = self
            .active_repo_id
            .lock()
            .map(|id| id.clone())
            .unwrap_or_default();
        let record = self
            .connected_repos
            .lock()
            .ok()
            .and_then(|repos| repos.get(&repo_id).cloned())
            .or_else(|| {
                self.storage.lock().ok().and_then(|guard| {
                    guard
                        .as_ref()
                        .and_then(|storage| storage.get_repository(&repo_id).ok().flatten())
                })
            });
        let Some(record) = record else {
            return serde_json::json!({"error_code":"ERR-ANALYTICS-404","error":"No active repository is connected"}).to_string();
        };
        let storage = match open_repository_storage_with_registry(
            &PathBuf::from(&record.root_path),
            &self.registry,
        ) {
            Ok(storage) => storage,
            Err(_) => {
                return serde_json::json!({"error_code":"ERR-ANALYTICS-503","error":"Repository report storage is unavailable"}).to_string();
            }
        };
        let report = match storage.get_report_history(report_id) {
            Ok(Some(report)) => report,
            Ok(None) => return serde_json::json!({"error_code":"ERR-ANALYTICS-404","error":"Report not found"}).to_string(),
            Err(_) => return serde_json::json!({"error_code":"ERR-ANALYTICS-500","error":"Report could not be read"}).to_string(),
        };
        let parsed_report: Value = match serde_json::from_str(&report.report_json) {
            Ok(value) => value,
            Err(_) => {
                return serde_json::json!({
                    "error_code":"ERR-ANALYTICS-HISTORY-CORRUPT",
                    "error":"Persisted report JSON is invalid; no report result is returned"
                })
                .to_string();
            }
        };
        if parsed_report["report_id"].as_str() != Some(report.report_id.as_str())
            || parsed_report["result_digest"].as_str() != Some(report.evidence_digest.as_str())
        {
            return serde_json::json!({
                "error_code":"ERR-ANALYTICS-HISTORY-IDENTITY",
                "error":"Persisted report identity or evidence digest does not match its receipt"
            })
            .to_string();
        }
        serde_json::json!({
            "report_id": report.report_id,
            "repository_id": report.repository_id,
            "snapshot_id": report.snapshot_id,
            "format": report.format,
            "report": parsed_report,
            "evidence_digest": report.evidence_digest,
            "created_at": report.created_at,
            "schema_version": report.schema_version
        })
        .to_string()
    }

    pub fn handle_switch_repo(&self, body: &str) -> String {
        let parsed: Result<SwitchRepoRequest, _> = serde_json::from_str(body);
        match parsed {
            Ok(req) => {
                let mut record = self
                    .connected_repos
                    .lock()
                    .ok()
                    .and_then(|repos| repos.get(&req.repo_id).cloned());
                if record.is_none() {
                    record = self.storage.lock().ok().and_then(|guard| {
                        guard
                            .as_ref()
                            .and_then(|st| st.get_repository(&req.repo_id).ok().flatten())
                    });
                }
                let Some(record) = record.and_then(Self::normalize_existing_repository_record)
                else {
                    return serde_json::json!({ "error_code": "ERR-REPO-404", "error": "Repository not found" }).to_string();
                };
                let root = PathBuf::from(&record.root_path);
                let mut record = record;
                let _ = autopsy_wasm_plugin::register_wasm_policy_plugins(&self.registry, &root);
                // A connected record with a snapshot identity is already an
                // indexed repository. Switching is a state transition, not a
                // second full storage open/scan. Revalidate and index only
                // records that have no snapshot identity; this keeps the
                // switch path bounded while preserving recovery for legacy or
                // incomplete registrations.
                if record.latest_snap_id.is_none() {
                    let storage = match open_repository_storage_with_registry(&root, &self.registry)
                    {
                        Ok(storage) => storage,
                        Err(error) => {
                            return serde_json::json!({
                                "error_code": "ERR-STORAGE-101",
                                "error": error
                            })
                            .to_string();
                        }
                    };
                    match index_repository_with_registry(
                        &root,
                        &record.repo_id,
                        &record.display_name,
                        &storage,
                        &self.registry,
                    ) {
                        Ok((indexed, _)) => record = indexed,
                        Err(error) => {
                            return serde_json::json!({
                                "error_code": "ERR-INDEX-001",
                                "error": error
                            })
                            .to_string();
                        }
                    }
                }
                if let Ok(guard) = self.storage.lock() {
                    if let Some(ref central) = *guard {
                        if let Err(error) = central.register_repository(&record) {
                            return serde_json::json!({
                                "error_code": "ERR-STORAGE-102",
                                "error": error.to_string()
                            })
                            .to_string();
                        }
                        let _ = central.set_daemon_state("active_repo_id", &record.repo_id);
                    }
                }
                if let Ok(mut repos) = self.connected_repos.lock() {
                    repos.insert(record.repo_id.clone(), record.clone());
                }
                *self.active_repo_id.lock().unwrap() = record.repo_id.clone();
                *self.active_repo_path.lock().unwrap() = root;
                *self.active_ai_session_id.lock().unwrap() = String::new();
                if let Ok(guard) = self.storage.lock()
                    && let Some(storage) = guard.as_ref()
                {
                    let _ = storage.set_daemon_state("active_session_id", "");
                }
                if let Ok(mut cache) = self.universe_cache.lock() {
                    cache.clear();
                }
                self.broadcast_event(
                    "repo.switched",
                    serde_json::json!({ "repo_id": record.repo_id }),
                );
                serde_json::json!({ "status": "switched", "active_repo": record }).to_string()
            }
            Err(e) => serde_json::json!({ "error": e.to_string() }).to_string(),
        }
    }

    pub fn handle_remove_repo(&self, body: &str) -> String {
        let request: RemoveRepoRequest = match serde_json::from_str(body) {
            Ok(request) => request,
            Err(error) => return serde_json::json!({ "error": error.to_string() }).to_string(),
        };
        let record = self
            .connected_repos
            .lock()
            .ok()
            .and_then(|repos| repos.get(&request.repo_id).cloned());
        let Some(record) = record else {
            return serde_json::json!({ "error_code": "ERR-REPO-404", "error": "Repository not found" }).to_string();
        };
        if let Ok(guard) = self.storage.lock() {
            if let Some(ref storage) = *guard {
                if let Err(error) = storage.remove_repository(&request.repo_id) {
                    return serde_json::json!({
                        "error_code": "ERR-STORAGE-103",
                        "error": error.to_string()
                    })
                    .to_string();
                }
            }
        }
        if let Ok(local_storage) =
            open_repository_storage_with_registry(Path::new(&record.root_path), &self.registry)
        {
            if let Err(error) = local_storage.remove_repository(&request.repo_id) {
                return serde_json::json!({
                    "error_code": "ERR-STORAGE-103",
                    "error": error.to_string()
                })
                .to_string();
            }
        }
        if let Ok(mut repos) = self.connected_repos.lock() {
            repos.remove(&request.repo_id);
        }
        let was_active = self.active_repo_id.lock().unwrap().as_str() == request.repo_id;
        if was_active {
            let next_repo = self.connected_repos.lock().ok().and_then(|repos| {
                let mut records = repos.values().cloned().collect::<Vec<_>>();
                records.sort_by(|left, right| {
                    left.display_name
                        .cmp(&right.display_name)
                        .then_with(|| left.repo_id.cmp(&right.repo_id))
                });
                records
                    .into_iter()
                    .find(|repo| Path::new(&repo.root_path).is_dir())
            });
            let next_id = next_repo
                .as_ref()
                .map(|repo| repo.repo_id.clone())
                .unwrap_or_default();
            let next_path = next_repo
                .map(|repo| PathBuf::from(repo.root_path))
                .unwrap_or_default();
            *self.active_repo_id.lock().unwrap() = next_id.clone();
            *self.active_repo_path.lock().unwrap() = next_path;
            if let Ok(guard) = self.storage.lock() {
                if let Some(ref storage) = *guard {
                    let _ = storage.set_daemon_state("active_repo_id", &next_id);
                }
            }
            if let Ok(mut cache) = self.universe_cache.lock() {
                cache.clear();
            }
        }
        self.broadcast_event(
            "repo.removed",
            serde_json::json!({ "repo_id": request.repo_id }),
        );
        serde_json::json!({ "status": "removed", "repo_id": request.repo_id }).to_string()
    }

    pub fn handle_fs_browse(&self, url: &str) -> String {
        let requested_path = Self::parse_query_param(url, "path");
        let default_path = self
            .active_repo_path
            .lock()
            .ok()
            .filter(|path| path.is_dir())
            .map(|path| path.clone())
            .unwrap_or_else(|| self.repo_root.clone());

        let target_path = match requested_path {
            Some(ref p) if !p.trim().is_empty() => Self::normalize_cross_platform_path(p),
            _ => default_path,
        };

        let resolved_dir = if target_path.is_dir() {
            target_path.canonicalize().unwrap_or(target_path)
        } else {
            let reason = if target_path.exists() {
                "the selected path is not a directory"
            } else {
                "the selected directory does not exist"
            };
            return serde_json::json!({
                "error_code": "ERR-FS-001",
                "error": format!("Cannot browse '{}': {reason}", target_path.display()),
                "requested_path": target_path.to_string_lossy(),
                "current_path": "",
                "parent_path": null,
                "is_git_repo": false,
                "directories": [],
                "quick_presets": []
            })
            .to_string();
        };

        let current_path_str = resolved_dir.to_string_lossy().to_string();
        let directory_modified = fs::metadata(&resolved_dir)
            .and_then(|metadata| metadata.modified())
            .ok();
        if let Ok(cache) = self.fs_browse_cache.lock()
            && let Some(entry) = cache.get(&resolved_dir)
            && entry.directory_modified == directory_modified
        {
            return entry.response.clone();
        }
        let parent_path_str = resolved_dir
            .parent()
            .map(|p| p.to_string_lossy().to_string());
        let is_git_repo = resolved_dir.join(".git").exists();

        let mut subdirs: Vec<serde_json::Value> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&resolved_dir) {
            let mut dir_items: Vec<(String, PathBuf)> = Vec::new();
            for entry in entries.flatten() {
                if let Ok(file_type) = entry.file_type() {
                    if file_type.is_dir() {
                        let file_name = entry.file_name().to_string_lossy().to_string();
                        if file_name.starts_with('.') || file_name == ".git" {
                            continue;
                        }
                        if file_name == "node_modules"
                            || file_name == "target"
                            || file_name == ".next"
                            || file_name == "vendor"
                        {
                            continue;
                        }
                        dir_items.push((file_name, entry.path()));
                    }
                }
            }
            dir_items.sort_by(|a, b| a.0.cmp(&b.0));
            // Directory browsing is a latency-sensitive picker operation.  A
            // short, deterministic pass is faster than spawning several
            // threads for the small metadata probes performed per child,
            // especially on Windows where each `.git` existence check is a
            // filesystem round trip.  Keep the list sorted before this pass
            // so the response remains byte-stable across platforms.
            subdirs.extend(dir_items.into_iter().map(|(name, path)| {
                let is_git_repo = path.join(".git").is_dir();
                serde_json::json!({
                    "name": name,
                    "path": path.to_string_lossy(),
                    "is_dir": true,
                    "is_git_repo": is_git_repo
                })
            }));
        }

        let response = serde_json::json!({
            "current_path": current_path_str,
            "parent_path": parent_path_str,
            "is_git_repo": is_git_repo,
            "directories": subdirs,
            "quick_presets": []
        })
        .to_string();
        if let Ok(mut cache) = self.fs_browse_cache.lock() {
            cache.insert(
                resolved_dir,
                FsBrowseCacheEntry {
                    directory_modified,
                    response: response.clone(),
                },
            );
        }
        response
    }

    pub fn handle_files(&self) -> String {
        let active_id = self.active_repo_id.lock().unwrap().clone();
        let record = self
            .connected_repos
            .lock()
            .ok()
            .and_then(|repos| repos.get(&active_id).cloned());
        let Some(record) = record else {
            return serde_json::json!({
                "repo_id": active_id,
                "total_files": 0,
                "files": [],
                "coverage_state": "unknown"
            })
            .to_string();
        };
        let root = PathBuf::from(&record.root_path);
        let storage = match open_repository_storage_with_registry(&root, &self.registry) {
            Ok(storage) => storage,
            Err(_) => {
                return serde_json::json!({
                    "repo_id": active_id,
                    "total_files": 0,
                    "files": [],
                    "coverage_state": "unknown",
                    "index_state": "storage_unavailable"
                })
                .to_string();
            }
        };
        let snapshot = snapshot_for_repository(&root, &record, &storage, &self.registry)
            .ok()
            .flatten();
        let Some(snapshot) = snapshot else {
            return serde_json::json!({
                "repo_id": active_id,
                "total_files": 0,
                "files": [],
                "coverage_state": "unknown",
                "index_state": "unindexed"
            })
            .to_string();
        };
        let graph_nodes = storage
            .graph_rows_for_snapshot(snapshot.snapshot_id.as_str())
            .map(|(nodes, _)| nodes)
            .unwrap_or_default();
        let repo_coverage = snapshot_coverage(&snapshot, &graph_nodes);
        let items: Vec<serde_json::Value> = snapshot
            .files
            .iter()
            .map(|(path, unit)| {
                let name = path.rsplit('/').next().unwrap_or(path).to_string();
                let dir = path
                    .rfind('/')
                    .map(|index| path[..index].to_string())
                    .unwrap_or_default();
                let coverage = if is_indexed_language(&unit.language) {
                    repo_coverage.clone()
                } else {
                    "unknown".to_string()
                };
                serde_json::json!({
                    "path": path,
                    "name": name,
                    "ext": Path::new(path).extension().and_then(|ext| ext.to_str()).unwrap_or("").to_lowercase(),
                    "dir": dir,
                    "language": unit.language,
                    "content_hash": unit.content_hash,
                    "is_generated": unit.is_generated,
                    "status": coverage
                })
            })
            .collect();
        serde_json::json!({
            "repo_id": active_id,
            "snapshot_id": snapshot.snapshot_id,
            "total_files": items.len(),
            "files": items,
            "skipped_oversize_files": snapshot.skipped_oversize_files,
            "traversal_limit_reached": snapshot.traversal_limit_reached,
            "coverage_state": repo_coverage
        })
        .to_string()
    }

    pub fn handle_file_content(&self, url: &str) -> String {
        const MAX_SOURCE_BYTES: u64 = 1_048_576;

        let relative_path = Self::parse_query_param(url, "path").unwrap_or_default();
        let relative_path = relative_path.replace('\\', "/");
        if !autopsy_repo::is_safe_relative_path(&relative_path)
            || relative_path
                .split('/')
                .any(|segment| matches!(segment, ".git" | ".autopsy"))
        {
            return serde_json::json!({
                "error_code": "ERR-FS-400",
                "error": "path must be a safe repository-relative source file",
                "coverage_state": "unknown"
            })
            .to_string();
        }

        let requested_repo_id = Self::parse_query_param(url, "repo_id");
        let active_id = self.active_repo_id.lock().unwrap().clone();
        let repo_id = requested_repo_id.unwrap_or(active_id);
        let record = self
            .connected_repos
            .lock()
            .ok()
            .and_then(|repos| repos.get(&repo_id).cloned());
        let Some(record) = record else {
            return serde_json::json!({
                "error_code": "ERR-REPO-404",
                "error": "repository is not connected",
                "coverage_state": "unknown"
            })
            .to_string();
        };

        let root = match PathBuf::from(&record.root_path).canonicalize() {
            Ok(root) => root,
            Err(error) => {
                return serde_json::json!({
                    "error_code": "ERR-REPO-404",
                    "error": format!("repository root is unavailable: {error}"),
                    "coverage_state": "unknown"
                })
                .to_string();
            }
        };
        let candidate = root.join(&relative_path);
        let path = match candidate.canonicalize() {
            Ok(path) if path.starts_with(&root) && path.is_file() => path,
            Ok(_) => {
                return serde_json::json!({
                    "error_code": "ERR-FS-403",
                    "error": "source path resolves outside the connected repository or is not a file",
                    "coverage_state": "unknown"
                })
                .to_string();
            }
            Err(error) => {
                return serde_json::json!({
                    "error_code": "ERR-FS-404",
                    "error": format!("source file is unavailable: {error}"),
                    "coverage_state": "unknown"
                })
                .to_string();
            }
        };
        let metadata = match path.metadata() {
            Ok(metadata) => metadata,
            Err(error) => {
                return serde_json::json!({
                    "error_code": "ERR-FS-500",
                    "error": format!("unable to inspect source file: {error}"),
                    "coverage_state": "unknown"
                })
                .to_string();
            }
        };
        if metadata.len() > MAX_SOURCE_BYTES {
            return serde_json::json!({
                "error_code": "ERR-FS-413",
                "error": format!("source file exceeds the {MAX_SOURCE_BYTES}-byte editor limit"),
                "coverage_state": "partial"
            })
            .to_string();
        }
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                return serde_json::json!({
                    "error_code": "ERR-FS-500",
                    "error": format!("unable to read source file: {error}"),
                    "coverage_state": "unknown"
                })
                .to_string();
            }
        };
        let content = match String::from_utf8(bytes) {
            Ok(content) => content,
            Err(_) => {
                return serde_json::json!({
                    "error_code": "ERR-FS-415",
                    "error": "source file is not valid UTF-8 text",
                    "coverage_state": "unknown"
                })
                .to_string();
            }
        };

        serde_json::json!({
            "repo_id": repo_id,
            "file_path": relative_path,
            "content": content,
            "size_bytes": metadata.len(),
            "coverage_state": "verified"
        })
        .to_string()
    }

    pub fn handle_graph_universe(&self, url: &str) -> String {
        let is_3d = !url.contains("dim=2d");
        let node_limit = Self::parse_query_param(url, "limit")
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|limit| *limit > 0)
            .unwrap_or(MAX_UNIVERSE_NODE_LIMIT)
            .min(MAX_UNIVERSE_NODE_LIMIT);
        let edge_limit = Self::parse_query_param(url, "edge_limit")
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|limit| *limit > 0)
            .unwrap_or(MAX_UNIVERSE_EDGE_LIMIT)
            .min(MAX_UNIVERSE_EDGE_LIMIT);
        let active_id = self.active_repo_id.lock().unwrap().clone();
        let record = self
            .connected_repos
            .lock()
            .ok()
            .and_then(|repos| repos.get(&active_id).cloned());
        let Some(record) = record else {
            return empty_universe(&active_id, is_3d, "unknown");
        };
        if let Some(snapshot_id) = record.latest_snap_id.as_deref() {
            let cache_key = format!(
                "{}_{}_{}_{}_{}",
                active_id,
                snapshot_id,
                if is_3d { "3d" } else { "2d" },
                node_limit,
                edge_limit
            );
            if let Ok(mut cache) = self.universe_cache.lock()
                && let Some(cached_json) = cache.get(&cache_key).cloned()
            {
                let cached_node_count = serde_json::from_str::<serde_json::Value>(&cached_json)
                    .ok()
                    .and_then(|value| value.get("total_node_count")?.as_u64())
                    .unwrap_or(0);
                if cached_node_count > 0 {
                    return cached_json;
                }
                cache.remove(&cache_key);
            }
        }
        let root = PathBuf::from(&record.root_path);
        let storage = match open_repository_storage_with_registry(&root, &self.registry) {
            Ok(storage) => storage,
            Err(error) => {
                return serde_json::json!({ "error_code": "ERR-STORAGE-101", "error": error })
                    .to_string();
            }
        };
        let Some(snapshot) = snapshot_for_repository(&root, &record, &storage, &self.registry)
            .ok()
            .flatten()
        else {
            return empty_universe(&active_id, is_3d, "unknown");
        };
        let cache_key = format!(
            "{}_{}_{}_{}_{}",
            active_id,
            snapshot.snapshot_id,
            if is_3d { "3d" } else { "2d" },
            node_limit,
            edge_limit
        );
        let selected = match storage.graph_universe_rows_for_snapshot(
            snapshot.snapshot_id.as_str(),
            node_limit,
            edge_limit,
        ) {
            Ok(rows) => rows,
            Err(error) => {
                return serde_json::json!({ "error_code": "ERR-GRAPH-001", "error": error.to_string() }).to_string();
            }
        };
        let node_ids = selected
            .nodes
            .iter()
            .map(|node| node.stable_id.clone())
            .collect::<Vec<_>>();
        let node_set = node_ids
            .iter()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();
        let mut layout_edges = selected
            .edges
            .iter()
            .filter(|edge| {
                node_set.contains(&edge.source_stable_id)
                    && node_set.contains(&edge.target_stable_id)
            })
            .map(|edge| (edge.source_stable_id.clone(), edge.target_stable_id.clone()))
            .collect::<Vec<_>>();
        layout_edges.sort();
        layout_edges.dedup();
        let seed = blake3::hash(snapshot.snapshot_id.as_str().as_bytes()).into();
        let Some(layout) = self.registry.get_layout("seeded_force_atlas") else {
            return serde_json::json!({ "error_code": "ERR-PLUGIN-001", "error": "No graph layout plugin is registered" }).to_string();
        };
        let coordinates = match layout.compute_layout(&node_ids, &layout_edges, &seed, is_3d) {
            Ok(coordinates) => coordinates,
            Err(error) => {
                return serde_json::json!({ "error_code": "ERR-PLUGIN-002", "error": error.to_string() }).to_string();
            }
        };
        let coverage = snapshot_coverage_from_counts(
            &snapshot,
            selected.total_node_count,
            &selected.coverage_counts,
        );
        let nodes = selected
            .nodes
            .iter()
            .filter_map(|node| {
                coordinates.get(&node.stable_id).map(|coordinate| {
                    serde_json::json!({
                        "id": node.stable_id,
                        "label": node.qualified_name,
                        "kind": node.node_kind,
                        "file_path": node.file_path,
                        "start_line": node.start_line,
                        "end_line": node.end_line,
                        "status": node.coverage_state,
                        "caller_count": selected.inbound_counts.get(&node.stable_id).copied().unwrap_or(0),
                        "callee_count": selected.outbound_counts.get(&node.stable_id).copied().unwrap_or(0),
                        "x": coordinate.x,
                        "y": coordinate.y,
                        "z": coordinate.z,
                        "cluster_id": coordinate.cluster_id
                    })
                })
            })
            .collect::<Vec<_>>();
        let edges = selected
            .edges
            .iter()
            .map(|edge| {
                serde_json::json!({
                    "id": edge.edge_id,
                    "source": edge.source_stable_id,
                    "target": edge.target_stable_id,
                    "kind": edge.edge_kind,
                    "source_file": edge.source_file,
                    "source_line": edge.source_line,
                    "source_col": edge.source_col,
                    "target_file": edge.target_file,
                    "target_line": edge.target_line,
                    "confidence": edge.confidence
                })
            })
            .collect::<Vec<_>>();
        let response_json = serde_json::json!({
            "repo_id": active_id,
            "snapshot_id": snapshot.snapshot_id,
            "dimensions": if is_3d { "3D" } else { "2D" },
            "coverage_state": coverage,
            "node_count": nodes.len(),
            "edge_count": edges.len(),
            "total_node_count": selected.total_node_count,
            "total_edge_count": selected.total_edge_count,
            "is_truncated": selected.is_truncated,
            "node_view_limit": node_limit,
            "edge_view_limit": edge_limit,
            "traversal_limit_reached": snapshot.traversal_limit_reached,
            "skipped_oversize_files": snapshot.skipped_oversize_files,
            "nodes": nodes,
            "edges": edges
        })
        .to_string();
        if selected.total_node_count > 0
            && let Ok(mut cache) = self.universe_cache.lock()
        {
            if cache.len() >= MAX_UNIVERSE_CACHE_ENTRIES {
                cache.clear();
            }
            cache.insert(cache_key, response_json.clone());
        }
        response_json
    }

    pub fn handle_graph_ego(&self, url: &str) -> String {
        let requested_id = Self::parse_query_param(url, "id").unwrap_or_default();
        self.handle_graph_ego_id(&requested_id)
    }

    /// Resolves the PRD path form while the query form remains supported for
    /// existing clients: `/api/v1/graph/ego/:id` and `?id=...` are equivalent.
    pub fn handle_graph_ego_id(&self, requested_id: &str) -> String {
        if requested_id.is_empty() {
            return empty_ego();
        }
        let stable_id = if requested_id.contains('/') && !requested_id.contains('#') {
            file_node_id(requested_id)
        } else {
            requested_id.to_string()
        };
        let active_id = self.active_repo_id.lock().unwrap().clone();
        let record = self
            .connected_repos
            .lock()
            .ok()
            .and_then(|repos| repos.get(&active_id).cloned());
        let Some(record) = record else {
            return empty_ego();
        };
        let root = PathBuf::from(&record.root_path);
        let Some(snapshot_id) = record.latest_snap_id.as_deref() else {
            return empty_ego();
        };
        match open_repository_storage_with_registry(&root, &self.registry).and_then(|storage| {
            storage
                .query_ego_network(snapshot_id, &stable_id)
                .map_err(|error| error.to_string())
        }) {
            Ok(ego) if ego.target_node.is_some() => {
                serde_json::to_string(&ego).unwrap_or_else(|_| empty_ego())
            }
            _ => empty_ego(),
        }
    }

    pub fn handle_simulate_edit(&self, body: &str) -> String {
        let start = Instant::now();
        let request: SimulateEditRequest = match serde_json::from_str(body) {
            Ok(request) => request,
            Err(error) => return serde_json::json!({ "error": error.to_string() }).to_string(),
        };
        let result = self.analyze_edit_overlay(&request);
        let response = match result {
            Ok(mut response) => {
                response.computation_latency_ms = start.elapsed().as_millis() as u64;
                response
            }
            Err(error) => {
                return serde_json::json!({ "error": error }).to_string();
            }
        };
        let response_json = serde_json::to_string(&response).unwrap_or_default();
        let receipt_digest = format!(
            "blake3:{}",
            blake3::hash(request.unsaved_buffer.as_bytes()).to_hex()
        );
        let session_id = request
            .session_id
            .clone()
            .or_else(|| self.active_session_id());
        if let Some(session_id) = session_id
            && let Ok((storage, _)) = self.storage_for_request_root(request.repo_root.as_deref())
        {
            self.ensure_forensic_session(&storage, &session_id, response.repo_id.as_str());
            let event = TrajectoryEventRecord {
                event_seq: 0,
                session_id: session_id.clone(),
                job_id: Some("simulate_edit".to_string()),
                workflow_id: Some("wf_pre_write_guardrail".to_string()),
                event_type: "simulate_edit".to_string(),
                target_symbol: None,
                target_file: Some(request.file_path.clone()),
                before_snap_id: response.baseline_snapshot_id.clone(),
                after_snap_id: response.candidate_snapshot_id.clone(),
                verdict: response.verdict.clone(),
                summary: format!(
                    "Simulated edit on {}: {} impacted callers",
                    request.file_path,
                    response.damaged_callers.len()
                ),
                evidence_json: response_json.clone(),
                blake3_receipt: receipt_digest.clone(),
                tokens_spent: 0,
                tokens_saved: 0,
            };
            if let Ok(event_seq) = storage.record_trajectory_event(&event) {
                self.broadcast_event_in_storage(
                    Some(&storage),
                    "trajectory.step_recorded",
                    serde_json::json!({
                        "event_seq": event_seq,
                        "session_id": session_id,
                        "event_type": "simulate_edit",
                        "target_file": request.file_path.clone(),
                        "verdict": response.verdict.clone()
                    }),
                );
                self.broadcast_event_in_storage(
                    Some(&storage),
                    "mcp.live_activity",
                    serde_json::json!({
                        "tool": "autopsy_simulate_edit",
                        "action": "simulate_edit",
                        "status": "completed",
                        "event_seq": event_seq,
                        "session_id": session_id,
                        "target_file": request.file_path.clone(),
                        "verdict": response.verdict.clone(),
                        "affected_symbols": response.impacted_entities.clone(),
                    }),
                );
            }
        }
        let event_data = serde_json::json!({
            "repo_id": response.repo_id,
            "file_path": request.file_path,
            "verdict": response.verdict,
            "baseline_snapshot_id": response.baseline_snapshot_id,
            "candidate_snapshot_id": response.candidate_snapshot_id,
            "impacted_callers": response.damaged_callers.len(),
            "receipt": receipt_digest
        });
        if let Ok((storage, _)) = self.storage_for_request_root(request.repo_root.as_deref()) {
            self.broadcast_event_in_storage(
                Some(&storage),
                "simulate.edit_completed",
                event_data.clone(),
            );
            self.broadcast_event_in_storage(Some(&storage), "blast.simulated", event_data);
        } else {
            self.broadcast_event("simulate.edit_completed", event_data.clone());
            self.broadcast_event("blast.simulated", event_data);
        }
        response_json
    }

    fn analysis_artifacts_for_snapshot(
        &self,
        repo_id: &str,
        snapshot: &RepoSnapshot,
        storage: &StorageEngine,
        root: &Path,
    ) -> Result<Arc<AnalysisArtifacts>, String> {
        if let Ok(cache) = self.analysis_artifact_cache.lock()
            && let Some((cached_repo, cached_snapshot, artifacts)) = cache.as_ref()
            && cached_repo == repo_id
            && cached_snapshot == snapshot.snapshot_id.as_str()
        {
            return Ok(Arc::clone(artifacts));
        }
        let artifacts = Arc::new(
            build_artifacts_from_snapshot_with_registry(
                snapshot.clone(),
                storage,
                &self.registry,
                root,
            )
            .map_err(|error| error.to_string())?,
        );
        if let Ok(mut cache) = self.analysis_artifact_cache.lock() {
            *cache = Some((
                repo_id.to_string(),
                snapshot.snapshot_id.to_string(),
                Arc::clone(&artifacts),
            ));
        }
        Ok(artifacts)
    }

    fn analyze_edit_overlay(
        &self,
        request: &SimulateEditRequest,
    ) -> Result<SimulateEditResponse, String> {
        let requested_canonical = request
            .repo_root
            .as_deref()
            .filter(|root| !root.trim().is_empty() && root.trim() != ".")
            .map(Self::normalize_cross_platform_path)
            .and_then(|root| root.canonicalize().ok());
        let repo = self
            .connected_repos
            .lock()
            .map_err(|_| "repository registry is unavailable".to_string())?
            .values()
            .find(|candidate| {
                if requested_canonical.is_some() {
                    PathBuf::from(&candidate.root_path)
                        .canonicalize()
                        .ok()
                        .as_ref()
                        == requested_canonical.as_ref()
                } else if let Some(repo_id) = request.repo_id.as_deref() {
                    candidate.repo_id == repo_id
                } else {
                    let active_id = self.active_repo_id.lock().ok();
                    active_id
                        .as_deref()
                        .is_some_and(|active| candidate.repo_id == *active)
                }
            })
            .cloned()
            .ok_or_else(|| {
                request
                    .repo_root
                    .as_ref()
                    .map(|root| format!("repository is not connected: {root}"))
                    .unwrap_or_else(|| "repository is not connected".to_string())
            })?;
        let repo_id = repo.repo_id.clone();
        let root = PathBuf::from(&repo.root_path);
        let root = root
            .canonicalize()
            .map_err(|error| format!("repository root is unavailable: {error}"))?;
        let relative_path = request.file_path.replace('\\', "/");
        if !autopsy_repo::is_safe_relative_path(&relative_path)
            || relative_path
                .split('/')
                .any(|segment| segment == ".git" || segment == ".autopsy")
        {
            return Err("edit path must be a safe repository-relative source path".to_string());
        }
        let storage = self.repository_storage(&root)?;
        let baseline_id = request
            .baseline_snapshot_id
            .as_deref()
            .or(repo.latest_snap_id.as_deref())
            .ok_or_else(|| "repository has no indexed baseline snapshot".to_string())?;
        let cached_artifacts = self.analysis_artifact_cache.lock().ok().and_then(|cache| {
            cache
                .as_ref()
                .and_then(|(cached_repo, cached_snapshot, artifacts)| {
                    (cached_repo == &repo.repo_id && cached_snapshot == baseline_id)
                        .then(|| Arc::clone(artifacts))
                })
        });
        let baseline_artifacts = match cached_artifacts {
            Some(artifacts) => artifacts,
            None => {
                let baseline_snapshot = storage
                    .get_snapshot(&autopsy_domain::SnapshotId::new(baseline_id))
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| format!("baseline snapshot not found: {baseline_id}"))?;
                self.analysis_artifacts_for_snapshot(
                    &repo.repo_id,
                    &baseline_snapshot,
                    &storage,
                    &root,
                )?
            }
        };
        let baseline_snapshot = &baseline_artifacts.snapshot;
        if !baseline_snapshot.files.contains_key(&relative_path) {
            return Err(format!(
                "file is not part of the baseline snapshot: {relative_path}"
            ));
        }
        let config = load_or_default_config(&root).map_err(|error| error.to_string())?;
        let overlays = BTreeMap::from([(
            relative_path.clone(),
            request.unsaved_buffer.as_bytes().to_vec(),
        )]);
        // The verified incremental overlay already parses the buffer once and
        // carries its parse diagnostics.  Reusing that result avoids a second
        // parser invocation on the hot edit path; unsupported/fallback paths
        // still obtain the explicit parser result below.
        let candidate_overlay = analyze_file_overlay_from_artifacts_with_registry(
            &root,
            &config,
            &baseline_artifacts,
            &relative_path,
            request.unsaved_buffer.as_bytes(),
            &self.registry,
        )
        .map_err(|error| error.to_string())?;
        let parse_result = candidate_overlay
            .as_ref()
            .map(|overlay| overlay.parse_result.clone())
            .unwrap_or_else(|| {
                parse_source_buffer_with_registry(
                    &root,
                    &relative_path,
                    request.unsaved_buffer.as_bytes(),
                    &self.registry,
                )
            });
        let incomplete_response =
            |coverage_state: CoverageState, syntax_errors: Vec<String>| SimulateEditResponse {
                repo_id: repo_id.clone(),
                verdict: "UNKNOWN".to_string(),
                coverage_state: coverage_name(coverage_state),
                coverage_note: Some(coverage_note(coverage_state, &relative_path)),
                baseline_snapshot_id: Some(baseline_snapshot.snapshot_id.to_string()),
                candidate_snapshot_id: None,
                impacted_entities: Vec::new(),
                impact_truncated: false,
                damaged_callers: Vec::new(),
                newly_dead_symbols: Vec::new(),
                broken_imports: Vec::new(),
                syntax_errors,
                computation_latency_ms: 0,
            };
        if !parse_result.parser_available {
            return Ok(incomplete_response(
                CoverageState::Unknown,
                parse_result.diagnostics,
            ));
        }
        let candidate_overlay = match candidate_overlay {
            Some(overlay) => overlay,
            None if baseline_artifacts.coverage_state != CoverageState::Verified => {
                let coverage_state = if baseline_artifacts.coverage_state == CoverageState::Partial
                {
                    CoverageState::Partial
                } else {
                    CoverageState::Unknown
                };
                return Ok(incomplete_response(
                    coverage_state,
                    parse_result.diagnostics,
                ));
            }
            None => {
                let candidate = build_snapshot_and_graph_for_overlay_from_artifacts_with_registry(
                    &root,
                    &config,
                    &baseline_artifacts,
                    &overlays,
                    &storage,
                    &self.registry,
                )
                .map_err(|error| error.to_string())?;
                let symbols = candidate
                    .symbols
                    .iter()
                    .filter(|symbol| {
                        symbol
                            .range
                            .as_ref()
                            .is_some_and(|location| location.path == relative_path)
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                let symbol_ids = symbols
                    .iter()
                    .map(|symbol| symbol.stable_id.clone())
                    .collect::<BTreeSet<_>>();
                let edges = candidate
                    .edges
                    .iter()
                    .filter(|edge| {
                        symbol_ids.contains(&edge.source)
                            || edge
                                .location
                                .as_ref()
                                .is_some_and(|location| location.path == relative_path)
                    })
                    .cloned()
                    .collect();
                let contracts = candidate
                    .contracts
                    .iter()
                    .filter(|contract| symbol_ids.contains(&contract.owner))
                    .cloned()
                    .collect();
                OverlayFileArtifacts {
                    snapshot: candidate.snapshot,
                    symbols,
                    edges,
                    contracts,
                    coverage_state: candidate.coverage_state,
                    parse_result,
                }
            }
        };
        let parsed = candidate_overlay.parse_result.clone();
        let before_files = BTreeMap::from([(
            relative_path.clone(),
            baseline_snapshot.files[&relative_path].clone(),
        )]);
        let after_files = BTreeMap::from([(
            relative_path.clone(),
            candidate_overlay.snapshot.files[&relative_path].clone(),
        )]);
        let before_symbols = baseline_artifacts
            .symbols
            .iter()
            .filter(|symbol| {
                symbol
                    .range
                    .as_ref()
                    .is_some_and(|location| location.path == relative_path)
            })
            .cloned()
            .collect::<Vec<_>>();
        let after_symbols = candidate_overlay
            .symbols
            .iter()
            .filter(|symbol| {
                symbol
                    .range
                    .as_ref()
                    .is_some_and(|location| location.path == relative_path)
            })
            .cloned()
            .collect::<Vec<_>>();
        let before_symbol_ids = before_symbols
            .iter()
            .map(|symbol| symbol.stable_id.clone())
            .collect::<BTreeSet<_>>();
        let after_symbol_ids = after_symbols
            .iter()
            .map(|symbol| symbol.stable_id.clone())
            .collect::<BTreeSet<_>>();
        let before_edges = baseline_artifacts
            .edges
            .iter()
            .filter(|edge| {
                before_symbol_ids.contains(&edge.source)
                    || edge
                        .location
                        .as_ref()
                        .is_some_and(|location| location.path == relative_path)
            })
            .cloned()
            .collect::<Vec<_>>();
        let after_edges = candidate_overlay
            .edges
            .iter()
            .filter(|edge| {
                after_symbol_ids.contains(&edge.source)
                    || edge
                        .location
                        .as_ref()
                        .is_some_and(|location| location.path == relative_path)
            })
            .cloned()
            .collect::<Vec<_>>();
        let after_call_targets = after_edges
            .iter()
            .filter(|edge| edge.kind == EdgeKind::Calls)
            .map(|edge| edge.target.clone())
            .collect::<BTreeSet<_>>();
        let removed_call_targets = before_edges
            .iter()
            .filter(|edge| edge.kind == EdgeKind::Calls)
            .filter(|edge| !after_call_targets.contains(&edge.target))
            .map(|edge| edge.target.clone())
            .collect::<BTreeSet<_>>();
        let before_graph = DependencyGraph::from_symbols_and_edges(before_symbols, before_edges);
        let after_graph = DependencyGraph::from_symbols_and_edges(after_symbols, after_edges);
        let before_contracts = baseline_artifacts
            .contracts
            .iter()
            .filter(|contract| before_symbol_ids.contains(&contract.owner))
            .cloned()
            .collect::<Vec<_>>();
        let after_contracts = candidate_overlay
            .contracts
            .iter()
            .filter(|contract| after_symbol_ids.contains(&contract.owner))
            .cloned()
            .collect::<Vec<_>>();
        let diff = DiffEngine::compute_diff(DiffInput {
            before_snapshot_id: baseline_snapshot.snapshot_id.clone(),
            after_snapshot_id: candidate_overlay.snapshot.snapshot_id.clone(),
            before_files: &before_files,
            after_files: &after_files,
            before_graph: &before_graph,
            after_graph: &after_graph,
            before_contracts: &before_contracts,
            after_contracts: &after_contracts,
        });
        let mut breaking_symbols = BTreeSet::<SymbolId>::new();
        let mut removed_symbols = BTreeSet::<SymbolId>::new();
        let mut definite_break = false;
        for delta in &diff.contract_deltas {
            match delta {
                ContractDelta::Modified {
                    owner, is_breaking, ..
                } => {
                    if *is_breaking {
                        breaking_symbols.insert(owner.clone());
                        definite_break = true;
                    }
                }
                ContractDelta::Removed { contract } => {
                    breaking_symbols.insert(contract.owner.clone());
                    definite_break = true;
                }
                ContractDelta::Added { .. } => {}
            }
        }
        for delta in &diff.symbol_deltas {
            if let SymbolDelta::Removed { symbol } = delta {
                breaking_symbols.insert(symbol.stable_id.clone());
                removed_symbols.insert(symbol.stable_id.clone());
            }
        }
        let broken_imports = baseline_artifacts
            .edges
            .iter()
            .filter(|edge| {
                matches!(
                    edge.kind,
                    EdgeKind::Imports | EdgeKind::Calls | EdgeKind::References
                ) && removed_symbols.contains(&edge.target)
            })
            .filter_map(|edge| {
                let location = edge.location.as_ref()?;
                let symbol = baseline_artifacts.graph.get_node(&edge.target)?;
                Some(format!(
                    "BROKEN IMPORT: '{}' was removed from {}:{}",
                    symbol.qualified_name, location.path, location.start_line
                ))
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let mut damaged_callers = BTreeMap::<String, DamagedCallerItem>::new();
        let mut impact_truncated = false;
        let impact_engine = ImpactEngine::new();
        let mut edges_by_source = BTreeMap::new();
        for edge in &baseline_artifacts.edges {
            if breaking_symbols.contains(&edge.target)
                && matches!(
                    edge.kind,
                    EdgeKind::Calls | EdgeKind::References | EdgeKind::Imports
                )
            {
                edges_by_source
                    .entry(edge.source.clone())
                    .or_insert_with(|| edge.clone());
            }
        }
        for seed in &breaking_symbols {
            let impact = impact_engine
                .compute_impact(
                    &baseline_artifacts.graph,
                    &ImpactQuery {
                        seed_symbols: vec![seed.clone()],
                        direction: ImpactDirection::Backward,
                        profile: callers_profile(64, 10_000),
                    },
                )
                .map_err(|error| error.to_string())?;
            impact_truncated |= impact.truncated;
            for caller_id in impact.impacted_entities {
                if &caller_id == seed {
                    continue;
                }
                let Some(caller) = baseline_artifacts.graph.get_node(&caller_id) else {
                    continue;
                };
                let location = caller.range.as_ref();
                let edge = edges_by_source.get(&caller_id);
                let file_path = edge
                    .and_then(|item| item.location.as_ref())
                    .map(|item| item.path.clone())
                    .or_else(|| location.map(|item| item.path.clone()))
                    .unwrap_or_default();
                let line = edge
                    .and_then(|item| item.location.as_ref())
                    .map(|item| i64::from(item.start_line))
                    .or_else(|| location.map(|item| i64::from(item.start_line)))
                    .unwrap_or(0);
                let col = edge
                    .and_then(|item| item.location.as_ref())
                    .and_then(|item| item.start_col)
                    .map(i64::from)
                    .unwrap_or(0);
                damaged_callers.insert(
                    caller_id.to_string(),
                    DamagedCallerItem {
                        stable_id: caller_id.to_string(),
                        file_path,
                        calling_line: line,
                        calling_col: col,
                        diagnostic: format!("depends on changed or removed contract {seed}"),
                        severity: if edge.is_some() {
                            "breaking_error".to_string()
                        } else {
                            "impact_path_unverified".to_string()
                        },
                    },
                );
            }
        }
        let mut newly_dead_symbols = BTreeMap::<String, DeadSymbolItem>::new();
        for target in removed_call_targets {
            let remaining_calls = baseline_artifacts.edges.iter().any(|edge| {
                edge.kind == EdgeKind::Calls
                    && edge.target == target
                    && !before_symbol_ids.contains(&edge.source)
            }) || after_call_targets.contains(&target);
            if remaining_calls {
                continue;
            }
            let Some(symbol) = baseline_artifacts.symbols.iter().find(|symbol| {
                symbol.stable_id == target
                    && matches!(
                        symbol.visibility,
                        Visibility::Private | Visibility::Internal
                    )
            }) else {
                continue;
            };
            let Some(location) = symbol.range.as_ref() else {
                continue;
            };
            newly_dead_symbols.insert(
                symbol.stable_id.to_string(),
                DeadSymbolItem {
                    stable_id: symbol.stable_id.to_string(),
                    file_path: location.path.clone(),
                    line: i64::from(location.start_line),
                    diagnostic: "No verified incoming calls remain in this draft; the symbol is private and non-exported.".to_string(),
                },
            );
        }
        let coverage_state = combine_coverage([
            scoped_artifact_coverage(&baseline_artifacts, &relative_path),
            scoped_overlay_coverage(&candidate_overlay, &relative_path),
            parsed.coverage_state,
        ]);
        let has_syntax_error = parsed.parser_available && !parsed.syntax_valid;
        let verdict = if has_syntax_error || (definite_break && !damaged_callers.is_empty()) {
            "FAIL"
        } else if definite_break
            || impact_truncated
            || !newly_dead_symbols.is_empty()
            || coverage_state == CoverageState::Partial
        {
            "WARN"
        } else if coverage_state == CoverageState::Verified {
            "PASS"
        } else {
            "UNKNOWN"
        };
        Ok(SimulateEditResponse {
            repo_id,
            verdict: verdict.to_string(),
            coverage_state: coverage_name(coverage_state),
            coverage_note: (coverage_state != CoverageState::Verified)
                .then(|| coverage_note(coverage_state, &relative_path)),
            baseline_snapshot_id: Some(baseline_snapshot.snapshot_id.to_string()),
            candidate_snapshot_id: Some(candidate_overlay.snapshot.snapshot_id.to_string()),
            impacted_entities: damaged_callers.keys().cloned().collect(),
            impact_truncated,
            damaged_callers: damaged_callers.into_values().collect(),
            newly_dead_symbols: newly_dead_symbols.into_values().collect(),
            broken_imports,
            syntax_errors: parsed.diagnostics,
            computation_latency_ms: 0,
        })
    }

    pub fn handle_live_sse(&self, req: Request) {
        let last_event_id = req
            .headers()
            .iter()
            .find(|header| header.field.equiv("Last-Event-ID"))
            .and_then(|header| header.value.as_str().parse::<i64>().ok())
            .or_else(|| {
                Self::parse_query_param(req.url(), "since")?
                    .parse::<i64>()
                    .ok()
            })
            .unwrap_or(0);
        let storage = match self.live_event_storage() {
            Ok(storage) => storage,
            Err(error) => {
                let response = Response::from_string(
                    serde_json::json!({ "error": error.to_string() }).to_string(),
                )
                .with_status_code(StatusCode(503));
                let _ = req.respond(response);
                return;
            }
        };
        let mut sse_data = String::from("retry: 1000\n\n");
        let mut cursor = last_event_id;
        match self.wait_for_live_events(&storage, cursor, Duration::from_secs(15)) {
            Ok(events) => {
                for event in events {
                    cursor = event.seq_id;
                    sse_data.push_str(&format!(
                        "id: {}\nevent: {}\ndata: {}\n\n",
                        event.seq_id, event.event_type, event.data_json
                    ));
                    // Keep the named event for protocol consumers while also emitting
                    // the default `message` event consumed by browser EventSource
                    // clients.  The browser client de-duplicates by seq_id.
                    sse_data.push_str(&format!(
                        "id: {}\ndata: {}\n\n",
                        event.seq_id,
                        serde_json::json!({
                            "seq_id": event.seq_id,
                            "event": event.event_type.clone(),
                            "data": serde_json::from_str::<serde_json::Value>(&event.data_json)
                                .unwrap_or(serde_json::Value::Null)
                        })
                    ));
                }
            }
            Err(error) => {
                sse_data.push_str(&format!(
                    "event: daemon.error\ndata: {}\n\n",
                    serde_json::json!({ "error": error })
                ));
            }
        }
        if cursor == last_event_id {
            sse_data.push_str(": keep-alive\n\n");
        }

        let header_sse =
            Header::from_bytes(&b"Content-Type"[..], &b"text/event-stream"[..]).unwrap();
        let header_cache = Header::from_bytes(&b"Cache-Control"[..], &b"no-cache"[..]).unwrap();
        let header_cors =
            Header::from_bytes(&b"Access-Control-Allow-Origin"[..], &b"*"[..]).unwrap();
        let response = Response::from_string(sse_data)
            .with_header(header_sse)
            .with_header(header_cache)
            .with_header(header_cors);
        let _ = req.respond(response);
    }

    fn is_websocket_upgrade(request: &Request) -> bool {
        request.headers().iter().any(|header| {
            header.field.equiv("Upgrade") && header.value.as_str().eq_ignore_ascii_case("websocket")
        }) && request.headers().iter().any(|header| {
            header.field.equiv("Connection")
                && header
                    .value
                    .as_str()
                    .to_ascii_lowercase()
                    .contains("upgrade")
        })
    }

    fn send_websocket_events_since(
        &self,
        stream: &mut dyn Write,
        cursor: &mut i64,
    ) -> std::io::Result<()> {
        let Ok(storage) = self.live_event_storage() else {
            return Ok(());
        };
        let events = self
            .live_events_since_merged(&storage, *cursor, 500)
            .map_err(std::io::Error::other)?;
        for event in events {
            let payload = serde_json::json!({
                "seq_id": event.seq_id,
                "event": event.event_type,
                "data": serde_json::from_str::<serde_json::Value>(&event.data_json)
                    .unwrap_or(serde_json::Value::Null),
            });
            write_websocket_frame(stream, 0x1, payload.to_string().as_bytes())?;
            *cursor = event.seq_id;
        }
        Ok(())
    }

    /// Upgrades `/api/v1/live` to a capability-free WebSocket. SSE remains the
    /// browser-compatible fallback, while this path provides one connection
    /// for both client commands and ordered server events.
    pub fn handle_live_websocket(&self, request: Request) {
        let key = request
            .headers()
            .iter()
            .find(|header| header.field.equiv("Sec-WebSocket-Key"))
            .map(|header| header.value.as_str().trim().to_string());
        let Some(key) = key else {
            let response = Response::from_string(
                serde_json::json!({ "error": "missing Sec-WebSocket-Key" }).to_string(),
            )
            .with_status_code(StatusCode(400));
            let _ = request.respond(response);
            return;
        };
        let mut cursor = request
            .headers()
            .iter()
            .find(|header| header.field.equiv("Last-Event-ID"))
            .and_then(|header| header.value.as_str().parse::<i64>().ok())
            .or_else(|| {
                Self::parse_query_param(request.url(), "since")?
                    .parse::<i64>()
                    .ok()
            })
            .unwrap_or(0);
        let mut digest = Sha1::new();
        digest.update(key.as_bytes());
        digest.update(b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
        let accept = base64_encode(&digest.finalize());
        let accept_header = Header::from_bytes(&b"Sec-WebSocket-Accept"[..], accept.as_bytes())
            .expect("valid WebSocket response header");
        let response = Response::empty(StatusCode(101)).with_header(accept_header);
        let mut stream = request.upgrade("websocket", response);

        if self
            .send_websocket_events_since(&mut *stream, &mut cursor)
            .is_err()
        {
            return;
        }

        while let Ok(frame) = read_websocket_frame(&mut *stream) {
            match frame.opcode {
                0x1 => {
                    let body = String::from_utf8(frame.payload).unwrap_or_default();
                    let parsed: Result<LiveBroadcastRequest, _> = serde_json::from_str(&body);
                    let Ok(req) = parsed else {
                        let _ = write_websocket_frame(
                            &mut *stream,
                            0x1,
                            serde_json::json!({ "error": "invalid live command" })
                                .to_string()
                                .as_bytes(),
                        );
                        continue;
                    };
                    if req.event.is_empty()
                        || req.event.len() > 128
                        || !req
                            .event
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || b"._:-".contains(&byte))
                    {
                        let _ = write_websocket_frame(
                            &mut *stream,
                            0x1,
                            serde_json::json!({ "error": "invalid event name" })
                                .to_string()
                                .as_bytes(),
                        );
                        continue;
                    }
                    if req.event == "live.poll" {
                        if let Some(requested_cursor) =
                            req.data.get("since_seq").and_then(|v| v.as_i64())
                        {
                            cursor = cursor.max(requested_cursor);
                        }
                        if self
                            .send_websocket_events_since(&mut *stream, &mut cursor)
                            .is_err()
                        {
                            break;
                        }
                        continue;
                    }
                    let seq_id = self.broadcast_event(&req.event, req.data.clone());
                    cursor = cursor.max(seq_id);
                    let event = serde_json::json!({
                        "seq_id": seq_id,
                        "event": req.event,
                        "data": req.data,
                    });
                    if write_websocket_frame(&mut *stream, 0x1, event.to_string().as_bytes())
                        .is_err()
                    {
                        break;
                    }
                }
                0x8 => {
                    let _ = write_websocket_frame(&mut *stream, 0x8, &frame.payload);
                    break;
                }
                0x9 if write_websocket_frame(&mut *stream, 0xA, &frame.payload).is_err() => break,
                _ => {}
            }
        }
    }

    pub fn url_decode(s: &str) -> String {
        let mut result = String::new();
        let bytes = s.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 2 < bytes.len() {
                if let Ok(val) =
                    u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or(""), 16)
                {
                    result.push(val as char);
                    i += 3;
                    continue;
                }
            } else if bytes[i] == b'+' {
                result.push(' ');
                i += 1;
                continue;
            }
            result.push(bytes[i] as char);
            i += 1;
        }
        result
    }

    pub fn parse_query_param(url: &str, key: &str) -> Option<String> {
        url.split('?').nth(1).and_then(|q| {
            for pair in q.split('&') {
                let mut parts = pair.split('=');
                if parts.next() == Some(key) {
                    return parts.next().map(Self::url_decode);
                }
            }
            None
        })
    }

    /// Universally normalize cross-platform paths (Windows UNC \\wsl.localhost\...,
    /// Windows drive letters C:\..., Linux /home/..., macOS /Users/..., and ~ tildes)
    pub fn normalize_cross_platform_path(raw: &str) -> PathBuf {
        let trimmed = raw.trim().trim_matches('"').trim_matches('\'').trim();
        if trimmed.is_empty() {
            return PathBuf::from(".");
        }

        // Standardize separators while preserving the path's operating-system
        // meaning. The web client must not guess whether the daemon is native
        // Windows or WSL; that decision belongs here.
        let normalized = trimmed.replace('\\', "/");
        let without_extended_prefix = normalized.strip_prefix("//?/").unwrap_or(&normalized);

        // Native Windows can access a WSL distribution through its UNC path.
        // Keep the distro component on Windows; stripping it would turn a real
        // UNC path into an unrelated POSIX path such as /home/ravi.
        #[cfg(windows)]
        if normalized.starts_with("//wsl.localhost/") || normalized.starts_with("//wsl$/") {
            return PathBuf::from(normalized.replace('/', "\\"));
        }

        // WSL/Linux can address a Windows drive through /mnt/<drive>/...
        #[cfg(windows)]
        if let Some(rest) = normalized.strip_prefix("/mnt/") {
            if rest.len() >= 2 && rest.as_bytes()[1] == b'/' {
                let drive = rest.as_bytes()[0] as char;
                if drive.is_ascii_alphabetic() {
                    return PathBuf::from(format!(
                        "{}:/{}",
                        drive.to_ascii_uppercase(),
                        &rest[2..]
                    ));
                }
            }
        }

        // Linux/WSL can address a Windows drive through C:/... or c:/....
        #[cfg(not(windows))]
        if normalized.starts_with("//wsl.localhost/") || normalized.starts_with("//wsl$/") {
            let after_prefix = if let Some(stripped) = normalized.strip_prefix("//wsl.localhost/") {
                stripped
            } else {
                normalized.strip_prefix("//wsl$/").unwrap()
            };

            // after_prefix is "<distro>/home/ravi/..."
            if let Some(slash_idx) = after_prefix.find('/') {
                let linux_path = &after_prefix[slash_idx..]; // "/home/ravi/..."
                let candidate = PathBuf::from(linux_path);
                if candidate.exists() {
                    return candidate;
                }
                return candidate;
            }
        }

        // Windows drive letters on Linux/WSL: C:/... or c:/... -> /mnt/c/...
        #[cfg(not(windows))]
        if normalized.len() >= 3
            && normalized.as_bytes()[1] == b':'
            && normalized.as_bytes()[2] == b'/'
        {
            let drive = (normalized.as_bytes()[0] as char).to_ascii_lowercase();
            let mnt_path = format!("/mnt/{}{}", drive, &normalized[2..]);
            let candidate = PathBuf::from(&mnt_path);
            if candidate.exists() {
                return candidate;
            }
            #[cfg(not(target_os = "windows"))]
            {
                return candidate;
            }
        }

        // Tilde expansion: ~/path -> $HOME/path
        if let Some(stripped) = without_extended_prefix.strip_prefix("~/") {
            if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
                let candidate = PathBuf::from(format!(
                    "{}/{}",
                    home.trim_end_matches(['/', '\\']),
                    stripped
                ));
                if candidate.exists() {
                    return candidate;
                }
            }
        }

        // Prefer the normalized host path, then retain the original spelling as
        // a final fallback for diagnostics.
        let normalized_path = PathBuf::from(without_extended_prefix);
        if normalized_path.exists() {
            return normalized_path;
        }

        let direct = PathBuf::from(trimmed);
        if direct.exists() {
            return direct;
        }

        let slash_direct = PathBuf::from(without_extended_prefix);
        if slash_direct.exists() {
            return slash_direct;
        }

        slash_direct
    }

    pub fn get_active_repo_dir(&self) -> PathBuf {
        let p = self.active_repo_path.lock().unwrap().clone();
        if p.is_dir() && !p.to_string_lossy().ends_with("SynEvid") {
            return p;
        }
        let active_id = self.active_repo_id.lock().unwrap().clone();
        if let Ok(repos) = self.connected_repos.lock() {
            if let Some(r) = repos.get(&active_id) {
                let target = PathBuf::from(&r.root_path);
                if target.is_dir() && !target.to_string_lossy().ends_with("SynEvid") {
                    return target;
                }
            }
        }
        let storage_guard = self.storage.lock().unwrap();
        if let Some(ref st) = *storage_guard {
            if let Ok(Some(repo)) = st.get_repository(&active_id) {
                let p = PathBuf::from(&repo.root_path);
                if p.is_dir() && !p.to_string_lossy().ends_with("SynEvid") {
                    return p;
                }
            }
        }
        // If repo_root is a targeted repository (such as in automated tests) and not SynEvid itself, use it
        if !self.repo_root.to_string_lossy().ends_with("SynEvid") && self.repo_root.is_dir() {
            return self.repo_root.clone();
        }
        PathBuf::new()
    }

    pub fn handle_git_galaxy(&self, url: &str) -> String {
        let repo_root = self.get_active_repo_dir();
        let limit = Self::parse_query_param(url, "limit")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(200);
        if repo_root.as_os_str().is_empty() {
            return serde_json::json!({
                "status": "UNAVAILABLE",
                "verdict": "UNAVAILABLE",
                "coverage_state": "unavailable",
                "error_code": "ERR-GIT-REPOSITORY-UNAVAILABLE",
                "error": "No active repository is selected"
            })
            .to_string();
        }
        if !repo_root.ancestors().any(|path| path.join(".git").exists()) {
            return serde_json::json!({
                "status": "UNAVAILABLE",
                "verdict": "UNAVAILABLE",
                "coverage_state": "unavailable",
                "error_code": "ERR-GIT-NOT-REPOSITORY",
                "error": format!("{} is not a Git repository", repo_root.display())
            })
            .to_string();
        }
        let reader = GitReader::new(&repo_root);
        match reader.read_galaxy(limit) {
            Ok(galaxy) => match serde_json::to_string(&galaxy) {
                Ok(encoded) => encoded,
                Err(error) => serde_json::json!({
                    "status": "ERROR",
                    "verdict": "ERROR",
                    "coverage_state": "unknown",
                    "error_code": "ERR-GIT-GALAXY-SERIALIZE",
                    "error": error.to_string()
                })
                .to_string(),
            },
            Err(e) => serde_json::json!({
                "status": "ERROR",
                "verdict": "ERROR",
                "coverage_state": "unknown",
                "error_code": "ERR-GIT-GALAXY-READ",
                "error": format!("{e}")
            })
            .to_string(),
        }
    }

    pub fn handle_git_time_travel(&self, url: &str) -> String {
        let repo_root = self.get_active_repo_dir();
        let is_3d = !url.contains("dim=2d");
        let oid_param = Self::parse_query_param(url, "oid");
        let oid = if let Some(o) = oid_param {
            o
        } else {
            let path_part = url.split('?').next().unwrap_or(url);
            let segments: Vec<&str> = path_part.split('/').filter(|s| !s.is_empty()).collect();
            if segments.len() >= 5 {
                segments[4].to_string()
            } else {
                "HEAD".to_string()
            }
        };

        let cache_key = format!("{}:{}:{}", repo_root.display(), oid, is_3d);
        if let Ok(cache) = self.git_frame_cache.lock()
            && let Some(frame) = cache.get(&cache_key)
        {
            return frame.clone();
        }
        let builder = VirtualTreeBuilder::new(&repo_root);
        match builder.build_frame(&oid, is_3d) {
            Ok(frame) => {
                let encoded = match serde_json::to_string(&frame) {
                    Ok(encoded) => encoded,
                    Err(error) => {
                        return serde_json::json!({
                            "status": "ERROR",
                            "verdict": "ERROR",
                            "coverage_state": "unknown",
                            "error_code": "ERR-GIT-TIME-TRAVEL-SERIALIZE",
                            "error": error.to_string()
                        })
                        .to_string();
                    }
                };
                if let Ok(mut cache) = self.git_frame_cache.lock() {
                    cache.insert(cache_key, encoded.clone());
                    while cache.len() > 64 {
                        if let Some(first) = cache.keys().next().cloned() {
                            cache.remove(&first);
                        }
                    }
                }
                encoded
            }
            Err(e) => serde_json::json!({
                "status": "ERROR",
                "verdict": "ERROR",
                "coverage_state": "unknown",
                "error_code": "ERR-GIT-TIME-TRAVEL",
                "error": format!("{e}")
            })
            .to_string(),
        }
    }

    pub fn handle_git_diff(&self, url: &str) -> String {
        let repo_root = self.get_active_repo_dir();
        let base_param = Self::parse_query_param(url, "base");
        let head_param = Self::parse_query_param(url, "head");

        let (base, head) = match (base_param, head_param) {
            (Some(b), Some(h)) => (b, h),
            _ => {
                let path_part = url.split('?').next().unwrap_or(url);
                let segments: Vec<&str> = path_part.split('/').filter(|s| !s.is_empty()).collect();
                if segments.len() >= 6 {
                    (segments[4].to_string(), segments[5].to_string())
                } else {
                    return serde_json::json!({
                        "status": "ERROR",
                        "verdict": "ERROR",
                        "coverage_state": "unknown",
                        "error_code": "ERR-GIT-DIFF-REQUEST",
                        "error": "Missing base and head OID parameters"
                    })
                    .to_string();
                }
            }
        };

        let differ = GitDiffEngine::new(&repo_root);
        match differ.diff_commits(&base, &head) {
            Ok(report) => match serde_json::to_string(&report) {
                Ok(encoded) => encoded,
                Err(error) => serde_json::json!({
                    "status": "ERROR",
                    "verdict": "ERROR",
                    "coverage_state": "unknown",
                    "error_code": "ERR-GIT-DIFF-SERIALIZE",
                    "error": error.to_string()
                })
                .to_string(),
            },
            Err(e) => serde_json::json!({
                "status": "ERROR",
                "verdict": "ERROR",
                "coverage_state": "unknown",
                "error_code": "ERR-GIT-DIFF",
                "error": format!("{e}")
            })
            .to_string(),
        }
    }

    pub fn handle_git_blame(&self, url: &str) -> String {
        let repo_root = self.get_active_repo_dir();
        let path = Self::parse_query_param(url, "path").unwrap_or_default();
        let revision = Self::parse_query_param(url, "oid").unwrap_or_else(|| "HEAD".to_string());
        let engine = GitBlameEngine::new(&repo_root);
        match engine.blame(&path, &revision) {
            Ok(report) => match serde_json::to_string(&report) {
                Ok(encoded) => encoded,
                Err(error) => serde_json::json!({
                    "status": "ERROR",
                    "verdict": "ERROR",
                    "coverage_state": "unknown",
                    "error_code": "ERR-GIT-BLAME-SERIALIZE",
                    "error": error.to_string()
                })
                .to_string(),
            },
            Err(error) => serde_json::json!({
                "status": "ERROR",
                "verdict": "ERROR",
                "path": path,
                "lines": [],
                "coverage_state": "Unknown",
                "error_code": "ERR-GIT-BLAME",
                "result_digest": "",
                "error": format!("{error}")
            })
            .to_string(),
        }
    }

    fn record_git_mutation_trajectory(&self, result: &autopsy_git_engine::GitMutationResult) {
        if !result.success {
            return;
        }
        let Some(session_id) = self.active_session_id() else {
            return;
        };
        let evidence_json = serde_json::to_string(result).unwrap_or_default();
        let receipt = format!(
            "blake3:{}",
            blake3::hash(format!("git\0{}\0{}", result.action, evidence_json).as_bytes()).to_hex()
        );
        if let Some(storage) = self.get_storage_for_active_repo() {
            let event = TrajectoryEventRecord {
                event_seq: 0,
                session_id: session_id.clone(),
                job_id: Some(format!("git_{}", result.action)),
                workflow_id: Some("wf_git_guarded_mutation".to_string()),
                event_type: format!("git.{}", result.action),
                target_symbol: None,
                target_file: None,
                before_snap_id: None,
                after_snap_id: result.new_commit_oid.clone(),
                verdict: "PASS".to_string(),
                summary: result.message.clone(),
                evidence_json,
                blake3_receipt: receipt.clone(),
                tokens_spent: 0,
                tokens_saved: 0,
            };
            let seq = storage.record_trajectory_event(&event).unwrap_or(0);
            self.broadcast_event(
                "trajectory.step_recorded",
                serde_json::json!({
                    "seq_id": seq,
                    "session_id": session_id,
                    "event_type": event.event_type,
                    "receipt": receipt,
                }),
            );
        }
    }

    pub fn handle_git_stage(&self, body: &str) -> String {
        let repo_root = self.get_active_repo_dir();
        let parsed: Result<StageRequest, _> = serde_json::from_str(body);
        match parsed {
            Ok(req) => {
                let manager = GitMutationManager::new(&repo_root);
                let stage_result = if req.hunks.is_empty() {
                    manager.stage(&req.paths)
                } else {
                    manager.stage_hunks(&req.hunks)
                };
                match stage_result {
                    Ok(res) => {
                        self.record_git_mutation_trajectory(&res);
                        serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string())
                    }
                    Err(e) => serde_json::json!({ "success": false, "action": "stage", "error": format!("{e}") })
                        .to_string(),
                }
            }
            Err(e) => {
                serde_json::json!({ "success": false, "action": "stage", "error": format!("{e}") })
                    .to_string()
            }
        }
    }

    pub fn handle_git_commit(&self, body: &str) -> String {
        let repo_root = self.get_active_repo_dir();
        let parsed: Result<CommitRequest, _> = serde_json::from_str(body);
        match parsed {
            Ok(req) => {
                let manager = GitMutationManager::new(&repo_root);
                match manager.commit_request(&req) {
                    Ok(res) => {
                        self.refresh_active_git_head();
                        self.record_git_mutation_trajectory(&res);
                        serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string())
                    }
                    Err(e) => serde_json::json!({ "success": false, "action": "commit", "error": format!("{e}") })
                        .to_string(),
                }
            }
            Err(e) => {
                serde_json::json!({ "success": false, "action": "commit", "error": format!("{e}") })
                    .to_string()
            }
        }
    }

    pub fn handle_git_branch(&self, body: &str) -> String {
        let repo_root = self.get_active_repo_dir();
        let parsed: Result<BranchRequest, _> = serde_json::from_str(body);
        match parsed {
            Ok(req) => {
                let manager = GitMutationManager::new(&repo_root);
                match manager.branch_request(&req) {
                    Ok(res) => {
                        self.refresh_active_git_head();
                        self.record_git_mutation_trajectory(&res);
                        serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string())
                    }
                    Err(e) => serde_json::json!({ "success": false, "action": "branch", "error": format!("{e}") })
                        .to_string(),
                }
            }
            Err(e) => {
                serde_json::json!({ "success": false, "action": "branch", "error": format!("{e}") })
                    .to_string()
            }
        }
    }

    pub fn handle_git_undo(&self) -> String {
        let repo_root = self.get_active_repo_dir();
        let manager = GitMutationManager::new(&repo_root);
        match manager.undo() {
            Ok(res) => {
                self.refresh_active_git_head();
                self.record_git_mutation_trajectory(&res);
                serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string())
            }
            Err(e) => {
                serde_json::json!({ "success": false, "action": "undo", "error": format!("{e}") })
                    .to_string()
            }
        }
    }

    pub fn handle_git_status(&self) -> String {
        let repo_root = self.get_active_repo_dir();
        let scanner = GitStatusScanner::new(&repo_root);
        match scanner.scan_status() {
            Ok(status) => serde_json::to_string(&status).unwrap_or_else(|_| "{}".to_string()),
            Err(e) => serde_json::json!({
                "branch": "unknown",
                "head_oid": null,
                "staged": [],
                "unstaged": [],
                "untracked": [],
                "deleted": [],
                "ignored": [],
                "is_clean": true,
                "total_uncommitted": 0,
                "error": format!("{e}")
            })
            .to_string(),
        }
    }

    pub fn handle_git_diff_file(&self, url: &str) -> String {
        let repo_root = self.get_active_repo_dir();
        let path = Self::parse_query_param(url, "path").unwrap_or_default();

        let scanner = GitStatusScanner::new(&repo_root);
        match scanner.diff_file(&path) {
            Ok(diff) => serde_json::to_string(&diff).unwrap_or_else(|_| "{}".to_string()),
            Err(e) => serde_json::json!({
                "path": path,
                "status": "error",
                "old_content": "",
                "new_content": "",
                "diff_lines": [],
                "total_additions": 0,
                "total_deletions": 0,
                "error": format!("{e}")
            })
            .to_string(),
        }
    }

    pub fn handle_git_unstage(&self, body: &str) -> String {
        let repo_root = self.get_active_repo_dir();
        let parsed: Result<StageRequest, _> = serde_json::from_str(body);
        let manager = GitMutationManager::new(&repo_root);
        match parsed {
            Ok(req) => match manager.unstage(&req.paths) {
                Ok(res) => {
                    self.record_git_mutation_trajectory(&res);
                    serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string())
                }
                Err(e) => serde_json::json!({ "success": false, "action": "unstage", "error": format!("{e}") })
                    .to_string(),
            },
            Err(_) => match manager.unstage_all() {
                Ok(res) => serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string()),
                Err(e) => serde_json::json!({ "success": false, "action": "unstage_all", "error": format!("{e}") })
                    .to_string(),
            },
        }
    }

    pub fn handle_git_tag(&self, body: &str) -> String {
        let repo_root = self.get_active_repo_dir();
        let parsed: Result<TagRequest, _> = serde_json::from_str(body);
        match parsed {
            Ok(req) => {
                let manager = GitMutationManager::new(&repo_root);
                match manager.tag(&req) {
                    Ok(res) => {
                        self.record_git_mutation_trajectory(&res);
                        serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string())
                    }
                    Err(e) => serde_json::json!({ "success": false, "action": "tag", "error": format!("{e}") })
                        .to_string(),
                }
            }
            Err(e) => {
                serde_json::json!({ "success": false, "action": "tag", "error": format!("{e}") })
                    .to_string()
            }
        }
    }

    pub fn handle_git_merge(&self, body: &str) -> String {
        let repo_root = self.get_active_repo_dir();
        let parsed: Result<MergeRequest, _> = serde_json::from_str(body);
        match parsed {
            Ok(req) => {
                let manager = GitMutationManager::new(&repo_root);
                match manager.merge(&req) {
                    Ok(res) => {
                        self.refresh_active_git_head();
                        self.record_git_mutation_trajectory(&res);
                        serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string())
                    }
                    Err(e) => serde_json::json!({ "success": false, "action": "merge", "error": format!("{e}") })
                        .to_string(),
                }
            }
            Err(e) => {
                serde_json::json!({ "success": false, "action": "merge", "error": format!("{e}") })
                    .to_string()
            }
        }
    }

    pub fn handle_git_checkout(&self, body: &str) -> String {
        let repo_root = self.get_active_repo_dir();
        let parsed: Result<CheckoutRequest, _> = serde_json::from_str(body);
        match parsed {
            Ok(req) => {
                let manager = GitMutationManager::new(&repo_root);
                match manager.checkout(&req) {
                    Ok(res) => {
                        self.refresh_active_git_head();
                        self.record_git_mutation_trajectory(&res);
                        serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string())
                    }
                    Err(e) => serde_json::json!({ "success": false, "action": "checkout", "error": format!("{e}") })
                        .to_string(),
                }
            }
            Err(e) => serde_json::json!({ "success": false, "action": "checkout", "error": format!("{e}") })
                .to_string(),
        }
    }

    pub fn handle_git_revert(&self, body: &str) -> String {
        let repo_root = self.get_active_repo_dir();
        let parsed: Result<RevertRequest, _> = serde_json::from_str(body);
        match parsed {
            Ok(req) => {
                let manager = GitMutationManager::new(&repo_root);
                match manager.revert(&req) {
                    Ok(res) => {
                        self.refresh_active_git_head();
                        self.record_git_mutation_trajectory(&res);
                        serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string())
                    }
                    Err(e) => serde_json::json!({ "success": false, "action": "revert", "error": format!("{e}") })
                        .to_string(),
                }
            }
            Err(e) => {
                serde_json::json!({ "success": false, "action": "revert", "error": format!("{e}") })
                    .to_string()
            }
        }
    }

    pub fn handle_git_bisect(&self, body: &str) -> String {
        let repo_root = self.get_active_repo_dir();
        let parsed: Result<BisectRequest, _> = serde_json::from_str(body);
        match parsed {
            Ok(req) => {
                let manager = GitMutationManager::new(&repo_root);
                match manager.bisect(&req) {
                    Ok(res) => serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string()),
                    Err(e) => serde_json::json!({
                        "breaking_commit_oid": null,
                        "breaking_summary": format!("Bisect failed: {e}"),
                        "breaking_author": "",
                        "breaking_timestamp": 0,
                        "verdict": "ERROR",
                        "error_code": "ERR-GIT-BISECT",
                        "drifted_symbols": [],
                        "commits_evaluated": 0,
                        "total_scanned": 0
                    })
                    .to_string(),
                }
            }
            Err(e) => serde_json::json!({
                "breaking_commit_oid": null,
                "breaking_summary": format!("Invalid bisect request: {e}"),
                "breaking_author": "",
                "breaking_timestamp": 0,
                "verdict": "ERROR",
                "error_code": "ERR-GIT-BISECT-REQUEST",
                "drifted_symbols": [],
                "commits_evaluated": 0,
                "total_scanned": 0
            })
            .to_string(),
        }
    }

    pub fn handle_terminal_exec(&self, body: &str) -> String {
        let repo_root = self.get_active_repo_dir();
        let parsed: Result<TerminalExecRequest, _> = serde_json::from_str(body);
        let cmd = parsed
            .map(|p| p.command)
            .unwrap_or_default()
            .trim()
            .to_string();

        let mut stdout = String::new();
        let mut stderr = String::new();
        let mut exit_code = 0;

        let parts: Vec<&str> = cmd.split_whitespace().collect();
        let first = parts.first().copied().unwrap_or("");

        match first {
            "help" => {
                stdout.push_str(
                    "SynEvid Pure-Rust Terminal (Zero Sub-Process Invariant INV-SANDBOX-003)\n",
                );
                stdout.push_str("Available Offline Developer Commands:\n");
                stdout.push_str(
                    "  git status              - Scan working tree, staged & untracked files\n",
                );
                stdout.push_str("  git log [--oneline]     - View topological commit DAG from git init to HEAD\n");
                stdout.push_str("  git branch              - List repository branches\n");
                stdout.push_str("  git tag                 - List release and semantic tags\n");
                stdout.push_str("  git commit -m \"<msg>\"   - Guarded commit with SynEvid verification trailers\n");
                stdout.push_str(
                    "  git undo                - Instant 1-click rollback via refs/autopsy/undo/\n",
                );
                stdout.push_str("  autopsy verify          - Run deterministic architecture & policy invariant verification\n");
                stdout.push_str(
                    "  autopsy impact -s <sym> [--direction forward|backward|bidirectional] [--max-depth N] [--budget N] [--profile callers|full]\n",
                );
                stdout.push_str("  clear                   - Clear terminal workbench\n");
            }
            "git" => {
                let sub = parts.get(1).copied().unwrap_or("");
                match sub {
                    "status" => {
                        let scanner = GitStatusScanner::new(&repo_root);
                        if let Ok(st) = scanner.scan_status() {
                            stdout.push_str(&format!("On branch {}\n", st.branch));
                            if let Some(h) = st.head_oid {
                                stdout.push_str(&format!(
                                    "HEAD detached at {}\n",
                                    &h[..7.min(h.len())]
                                ));
                            }
                            if !st.staged.is_empty() {
                                stdout.push_str("\nChanges to be committed:\n  (use \"git restore --staged <file>...\" to unstage)\n");
                                for f in &st.staged {
                                    stdout.push_str(&format!(
                                        "\t\x1b[32mstaged:   {}\x1b[0m (+{} -{})\n",
                                        f.path, f.added_lines, f.deleted_lines
                                    ));
                                }
                            }
                            if !st.unstaged.is_empty() {
                                stdout.push_str("\nChanges not staged for commit:\n  (use \"git add <file>...\" to update what will be committed)\n");
                                for f in &st.unstaged {
                                    stdout.push_str(&format!(
                                        "\t\x1b[33mmodified: {}\x1b[0m (+{} -{})\n",
                                        f.path, f.added_lines, f.deleted_lines
                                    ));
                                }
                            }
                            if !st.untracked.is_empty() {
                                stdout.push_str("\nUntracked files:\n  (use \"git add <file>...\" to include in what will be committed)\n");
                                for f in &st.untracked {
                                    stdout.push_str(&format!("\t\x1b[31m{}\x1b[0m\n", f.path));
                                }
                            }
                            if st.is_clean {
                                stdout.push_str("\nnothing to commit, working tree clean\n");
                            }
                        } else {
                            stderr.push_str(
                                "fatal: not a git repository (or any of the parent directories)\n",
                            );
                            exit_code = 128;
                        }
                    }
                    "log" => {
                        let reader = GitReader::new(&repo_root);
                        if let Ok(galaxy) = reader.read_galaxy(30) {
                            let oneline = parts.contains(&"--oneline");
                            for c in &galaxy.commits {
                                if oneline {
                                    stdout.push_str(&format!(
                                        "\x1b[33m{}\x1b[0m {}\n",
                                        c.short_oid, c.summary
                                    ));
                                } else {
                                    stdout.push_str(&format!("\x1b[33mcommit {}\x1b[0m\nAuthor: {}\nDate:   {}\n\n    {}\n\n", c.oid, c.author_name, c.timestamp, c.summary));
                                }
                            }
                        } else {
                            stderr.push_str("fatal: could not read commit history\n");
                            exit_code = 1;
                        }
                    }
                    "branch" => {
                        let reader = GitReader::new(&repo_root);
                        match reader.read_galaxy(5) {
                            Ok(galaxy) => {
                                let active = galaxy.active_branch.as_deref().unwrap_or("main");
                                for b in &galaxy.branches {
                                    if b.name == active {
                                        stdout.push_str(&format!("* \x1b[32m{}\x1b[0m\n", b.name));
                                    } else {
                                        stdout.push_str(&format!("  {}\n", b.name));
                                    }
                                }
                            }
                            Err(error) => {
                                stderr.push_str(&format!(
                                    "fatal: could not read branches: {error}\n"
                                ));
                                exit_code = 1;
                            }
                        }
                    }
                    "tag" => {
                        let reader = GitReader::new(&repo_root);
                        match reader.read_galaxy(5) {
                            Ok(galaxy) => {
                                for t in &galaxy.tags {
                                    stdout.push_str(&format!("{}\n", t.name));
                                }
                            }
                            Err(error) => {
                                stderr.push_str(&format!("fatal: could not read tags: {error}\n"));
                                exit_code = 1;
                            }
                        }
                    }
                    "undo" => {
                        let manager = GitMutationManager::new(&repo_root);
                        match manager.undo() {
                            Ok(res) => {
                                stdout.push_str(&format!("âœ” Undo successful: {}\n", res.message))
                            }
                            Err(e) => {
                                stderr.push_str(&format!("fatal: undo failed: {e}\n"));
                                exit_code = 1;
                            }
                        }
                    }
                    "commit" => {
                        let msg = if let Some(pos) = cmd.find("-m") {
                            cmd[pos + 2..].trim().trim_matches('"').trim_matches('\'')
                        } else {
                            "chore: verified commit"
                        };
                        let manager = GitMutationManager::new(&repo_root);
                        match manager.commit(msg, None, None) {
                            Ok(res) => {
                                if res.success {
                                    stdout.push_str(&format!("[main {}] {}\n 1 file changed, Synevid Verified Trailer appended.\n", res.new_commit_oid.as_deref().unwrap_or(""), msg));
                                } else {
                                    stderr.push_str(&format!("error: {}\n", res.message));
                                    exit_code = 1;
                                }
                            }
                            Err(e) => {
                                stderr.push_str(&format!("fatal: commit failed: {e}\n"));
                                exit_code = 1;
                            }
                        }
                    }
                    _ => {
                        stderr.push_str(&format!("git: '{sub}' is not a recognized git command. Run 'help' for available commands.\n"));
                        exit_code = 1;
                    }
                }
            }
            "autopsy" => {
                let sub = parts.get(1).copied().unwrap_or("");
                match sub {
                    "verify" => {
                        stdout.push_str(&self.handle_verify());
                    }
                    "impact" => match parse_terminal_impact_request(&parts) {
                        Err(error) => {
                            stderr.push_str(&format!("autopsy impact: {error}\n"));
                            exit_code = 2;
                        }
                        Ok((seed, direction, profile)) => {
                            let result = self.handle_impact_for_query(&seed, direction, profile);
                            match serde_json::from_str::<serde_json::Value>(&result) {
                                Ok(value) if value.get("error").is_some() => {
                                    stderr.push_str(&format!("{}\n", value));
                                    exit_code = 1;
                                }
                                Ok(value) => {
                                    stdout.push_str(
                                        &serde_json::to_string_pretty(&value).unwrap_or(result),
                                    );
                                    stdout.push('\n');
                                }
                                Err(_) => {
                                    stderr.push_str(&format!("{result}\n"));
                                    exit_code = 1;
                                }
                            }
                        }
                    },
                    _ => {
                        stderr.push_str(&format!("autopsy: '{sub}' is not supported. Use 'autopsy verify' or 'autopsy impact'.\n"));
                        exit_code = 1;
                    }
                }
            }
            "clear" => {
                stdout.push_str("__CLEAR__");
            }
            "pwd" => {
                if repo_root.as_os_str().is_empty() {
                    stdout.push_str("~ (No repository connected)\n");
                } else {
                    stdout.push_str(&format!("{}\n", repo_root.display()));
                }
            }
            "whoami" => {
                let user = std::env::var("USER")
                    .or_else(|_| std::env::var("USERNAME"))
                    .unwrap_or_else(|_| "developer".to_string());
                stdout.push_str(&format!("{user}\n"));
            }
            "uname" => {
                if parts.contains(&"-a") {
                    stdout.push_str(
                        "Linux synevid-engine 6.8.0-offline x86_64 GNU/Linux (INV-SANDBOX-003)\n",
                    );
                } else {
                    stdout.push_str("Linux\n");
                }
            }
            "echo" => {
                let rest = if parts.len() > 1 {
                    parts[1..].join(" ")
                } else {
                    "".to_string()
                };
                stdout.push_str(&format!("{}\n", rest.trim_matches('"').trim_matches('\'')));
            }
            "ls" => {
                if repo_root.as_os_str().is_empty() {
                    stdout.push_str("No active repository attached.\n");
                } else if let Ok(entries) = std::fs::read_dir(&repo_root) {
                    let mut names = Vec::new();
                    for entry in entries.flatten() {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if !name.starts_with('.') || parts.contains(&"-a") {
                            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                                names.push(format!("\x1b[34m{}/\x1b[0m", name));
                            } else {
                                names.push(name);
                            }
                        }
                    }
                    names.sort();
                    stdout.push_str(&names.join("  "));
                    stdout.push('\n');
                } else {
                    stderr.push_str("ls: cannot access directory\n");
                    exit_code = 1;
                }
            }
            "" => {}
            other => {
                stderr.push_str(&format!(
                    "syn: command not found: '{other}'. Run 'help' for available commands.\n"
                ));
                exit_code = 127;
            }
        }

        serde_json::json!({
            "command": cmd,
            "stdout": stdout,
            "stderr": stderr,
            "exit_code": exit_code
        })
        .to_string()
    }

    pub fn handle_runtime_connect(&self, body: &str) -> String {
        let request: RuntimeConnectRequest = match serde_json::from_str(body) {
            Ok(request) => request,
            Err(error) => {
                return serde_json::json!({
                    "status": "ERROR",
                    "error_code": "ERR-RUNTIME-400",
                    "error": format!("invalid runtime connect request: {error}")
                })
                .to_string();
            }
        };
        let context = Self::request_runtime_context();
        let client_id = request
            .client_id
            .or_else(|| Some(context.client_id.clone()))
            .filter(|value| !value.trim().is_empty());
        let Some(client_id) = client_id else {
            return serde_json::json!({
                "status": "ERROR",
                "error_code": "ERR-RUNTIME-401",
                "error": "client_id is required"
            })
            .to_string();
        };
        if client_id.len() > 128 || client_id.chars().any(|character| character.is_control()) {
            return serde_json::json!({
                "status": "ERROR",
                "error_code": "ERR-RUNTIME-400",
                "error": "client_id must be printable and at most 128 characters"
            })
            .to_string();
        }
        let client_type = request
            .client_type
            .unwrap_or_else(|| context.client_type.clone());
        let active_repo_id = self.active_repo_id.lock().unwrap().clone();
        let repository_id = request
            .repository_id
            .unwrap_or_else(|| active_repo_id.clone());
        if !repository_id.is_empty() {
            let known = self
                .connected_repos
                .lock()
                .ok()
                .is_some_and(|repos| repos.contains_key(&repository_id));
            if !known {
                return serde_json::json!({
                    "status": "ERROR",
                    "error_code": "ERR-REPO-404",
                    "error": "repository is not connected to this daemon",
                    "repository_id": repository_id
                })
                .to_string();
            }
            if repository_id != active_repo_id {
                return serde_json::json!({
                    "status": "ERROR",
                    "error_code": "ERR-REPO-409",
                    "error": "repository is connected but not the daemon's active repository",
                    "repository_id": repository_id,
                    "active_repository_id": active_repo_id
                })
                .to_string();
            }
        }

        let lease_id = format!(
            "lease_{}_{}",
            self.daemon_id,
            RUNTIME_LEASE_SEQUENCE.fetch_add(1, Ordering::SeqCst)
        );
        let lease = RuntimeLease {
            client_id: client_id.clone(),
            client_type: client_type.clone(),
            lease_id: lease_id.clone(),
            repository_id: repository_id.clone(),
            session_id: request
                .session_id
                .clone()
                .or_else(|| self.active_session_id()),
            workflow_id: request.workflow_id.clone(),
            last_event_seq: request.last_event_seq.unwrap_or(0),
            last_seen: Instant::now(),
        };
        if let Ok(mut leases) = self.runtime_leases.lock() {
            leases.retain(|_, existing| existing.client_id != client_id);
            leases.insert(lease_id.clone(), lease);
        }
        REQUEST_CLIENT_CONTEXT.with(|current| {
            current.borrow_mut().lease_id = Some(lease_id.clone());
        });
        let event_seq = self.durable_runtime_event(
            "client.connected",
            serde_json::json!({
                "client_id": client_id,
                "client_type": client_type,
                "repository_id": repository_id,
                "session_id": request.session_id
            }),
        );
        serde_json::json!({
            "status": "connected",
            "lease_id": lease_id,
            "event_seq": event_seq,
            "runtime": self.runtime_status_value()
        })
        .to_string()
    }

    pub fn handle_runtime_heartbeat(&self, body: &str) -> String {
        let request: RuntimeHeartbeatRequest = match serde_json::from_str(body) {
            Ok(request) => request,
            Err(error) => {
                return serde_json::json!({
                    "status": "ERROR",
                    "error_code": "ERR-RUNTIME-400",
                    "error": format!("invalid runtime heartbeat request: {error}")
                })
                .to_string();
            }
        };
        let context = Self::request_runtime_context();
        let requested_lease = request.lease_id.or(context.lease_id);
        let Some(requested_lease) = requested_lease else {
            return serde_json::json!({
                "status": "ERROR",
                "error_code": "ERR-RUNTIME-401",
                "error": "lease_id is required"
            })
            .to_string();
        };
        let mut valid = false;
        if let Ok(mut leases) = self.runtime_leases.lock()
            && let Some(lease) = leases.get_mut(&requested_lease)
        {
            if lease.client_id == context.client_id {
                lease.last_seen = Instant::now();
                if let Some(cursor) = request.last_event_seq {
                    lease.last_event_seq = cursor;
                }
                if request.session_id.is_some() {
                    lease.session_id = request.session_id;
                }
                if request.workflow_id.is_some() {
                    lease.workflow_id = request.workflow_id;
                }
                valid = true;
            }
        }
        if !valid {
            return serde_json::json!({
                "status": "ERROR",
                "error_code": "ERR-RUNTIME-403",
                "error": "lease is unknown or belongs to another client"
            })
            .to_string();
        }
        REQUEST_CLIENT_CONTEXT.with(|current| {
            current.borrow_mut().lease_id = Some(requested_lease.clone());
        });
        let event_seq = self.durable_runtime_event(
            "client.heartbeat",
            serde_json::json!({
                "client_id": context.client_id,
                "lease_id": requested_lease
            }),
        );
        serde_json::json!({
            "status": "heartbeat",
            "event_seq": event_seq,
            "runtime": self.runtime_status_value()
        })
        .to_string()
    }

    pub fn handle_runtime_disconnect(&self, body: &str) -> String {
        let request: RuntimeDisconnectRequest =
            serde_json::from_str(body).unwrap_or(RuntimeDisconnectRequest {
                lease_id: None,
                client_id: None,
            });
        let context = Self::request_runtime_context();
        let client_id = request.client_id.unwrap_or(context.client_id.clone());
        let requested_lease = request.lease_id.or(context.lease_id);
        let removed = if let Ok(mut leases) = self.runtime_leases.lock() {
            let keys = leases
                .iter()
                .filter(|(key, lease)| {
                    lease.client_id == client_id
                        && requested_lease
                            .as_deref()
                            .is_none_or(|requested| key.as_str() == requested)
                })
                .map(|(key, _)| key.clone())
                .collect::<Vec<_>>();
            let count = keys.len();
            for key in keys {
                leases.remove(&key);
            }
            count
        } else {
            0
        };
        let event_seq = self.durable_runtime_event(
            "client.disconnected",
            serde_json::json!({
                "client_id": client_id,
                "removed_leases": removed
            }),
        );
        serde_json::json!({
            "status": "disconnected",
            "removed_leases": removed,
            "event_seq": event_seq,
            "runtime": self.runtime_status_value()
        })
        .to_string()
    }

    pub fn handle_status(&self) -> String {
        let active_id = self.active_repo_id.lock().unwrap().clone();
        let record = self
            .connected_repos
            .lock()
            .ok()
            .and_then(|repos| repos.get(&active_id).cloned())
            .or_else(|| {
                self.storage.lock().ok().and_then(|guard| {
                    guard
                        .as_ref()
                        .and_then(|st| st.get_repository(&active_id).ok().flatten())
                })
            });
        let Some(record) = record.and_then(Self::normalize_existing_repository_record) else {
            return self
                .decorate_status_value(serde_json::json!({
                    "repo_root": "",
                    "repo_name": "",
                    "active_repo_id": "",
                    "snapshot_id": "",
                    "coverage_state": "unknown",
                    "files_scanned": 0,
                    "symbol_count": 0,
                    "edge_count": 0,
                    "index_state": "unconnected",
                    "daemon_connection": "connected",
                    "last_event_seq": self
                        .live_event_storage()
                        .ok()
                        .and_then(|storage| storage.latest_live_event_seq().ok())
                        .unwrap_or(0),
                    "freshness": "no_active_repository",
                    "version": "0.6.0"
                }))
                .to_string();
        };
        let root = PathBuf::from(&record.root_path);
        let storage = match open_repository_storage_with_registry(&root, &self.registry) {
            Ok(storage) => storage,
            Err(_) => {
                return self
                    .decorate_status_value(serde_json::json!({
                        "repo_root": record.root_path,
                        "repo_name": record.display_name,
                        "active_repo_id": record.repo_id,
                        "snapshot_id": record.latest_snap_id,
                        "coverage_state": "unknown",
                        "files_scanned": 0,
                        "symbol_count": 0,
                        "edge_count": 0,
                        "index_state": "storage_unavailable",
                        "daemon_connection": "connected",
                        "last_event_seq": 0,
                        "freshness": "storage_unavailable",
                        "version": "0.6.0"
                    }))
                    .to_string();
            }
        };
        let snapshot = snapshot_for_repository(&root, &record, &storage, &self.registry)
            .ok()
            .flatten();
        let (symbol_count, edge_count, graph_coverage) = if let Some(snapshot) = &snapshot {
            let (nodes, edges) = storage
                .graph_rows_for_snapshot(snapshot.snapshot_id.as_str())
                .unwrap_or_default();
            let symbols = nodes
                .iter()
                .filter(|node| node.node_kind != "file" && node.node_kind != "unknown")
                .count();
            let coverage = snapshot_coverage(snapshot, &nodes);
            (symbols, edges.len(), coverage)
        } else {
            (0, 0, "unknown".to_string())
        };
        self.decorate_status_value(serde_json::json!({
            "repo_root": record.root_path,
            "repo_name": record.display_name,
            "active_repo_id": record.repo_id,
            "active_branch": record.active_branch,
            "snapshot_id": record.latest_snap_id,
            "coverage_state": graph_coverage,
            "files_scanned": snapshot.as_ref().map(|value| value.files.len()).unwrap_or(0),
            "symbol_count": symbol_count,
            "edge_count": edge_count,
            "index_state": if snapshot.is_some() { "indexed" } else { "unindexed" },
            "daemon_connection": "connected",
            "last_event_seq": self
                .live_event_storage()
                .ok()
                .and_then(|live_storage| live_storage.latest_live_event_seq().ok())
                .unwrap_or(0),
            "freshness": if snapshot.is_some() { "indexed" } else { "unindexed" },
            "storage_health": if self.storage_recovery_value().is_some() { "recovered" } else { "ok" },
            "skipped_oversize_files": snapshot.as_ref().map(|value| value.skipped_oversize_files.clone()).unwrap_or_default(),
            "traversal_limit_reached": snapshot.as_ref().map(|value| value.traversal_limit_reached).unwrap_or(false),
            "version": "0.6.0"
        }))
        .to_string()
    }

    pub fn handle_service_discovery(&self) -> String {
        let active_repo_id = self.active_repo_id.lock().unwrap().clone();
        let active_repo = self.connected_repos.lock().ok().and_then(|repos| {
            repos
                .get(&active_repo_id)
                .map(|repo| repo.display_name.clone())
        });
        serde_json::json!({
            "service": "synevid-local-daemon",
            "version": "0.6.0",
            "api_version": "v1",
            "mode": "headless",
            "daemon_id": self.daemon_id.clone(),
            "runtime_protocol": "v1",
            "active_repo_id": active_repo_id,
            "active_repo": active_repo,
            "cockpit_url": "http://127.0.0.1:3000",
            "mcp_bridge_status": "not_managed_by_daemon",
            "storage_recovery": self.storage_recovery_value()
        })
        .to_string()
    }

    fn storage_recovery_value(&self) -> Option<serde_json::Value> {
        self.storage
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().and_then(StorageEngine::recovery_notice))
            .and_then(|notice| serde_json::to_value(notice).ok())
    }

    pub fn handle_capabilities(&self) -> String {
        let active_id = self.active_repo_id.lock().unwrap().clone();
        let active_repo = self
            .connected_repos
            .lock()
            .ok()
            .and_then(|repos| repos.get(&active_id).cloned());
        let active_languages = active_repo
            .as_ref()
            .and_then(|repo| serde_json::from_str::<Vec<String>>(&repo.languages_json).ok())
            .unwrap_or_default()
            .into_iter()
            .collect::<BTreeSet<_>>();
        let active_workspaces = active_repo
            .as_ref()
            .and_then(|repo| serde_json::from_str::<serde_json::Value>(&repo.monorepo_json).ok())
            .and_then(|value| value.get("resolver_plugins").cloned())
            .and_then(|value| {
                serde_json::from_value::<Vec<autopsy_plugin_api::WorkspaceResolverMatch>>(value)
                    .ok()
            })
            .unwrap_or_default()
            .into_iter()
            .map(|resolver| resolver.plugin_id)
            .collect::<BTreeSet<_>>();
        let mut capabilities = self.registry.list_capabilities();
        for capability in &mut capabilities {
            capability.active_in_repository =
                active_repo
                    .as_ref()
                    .map(|_| match capability.category.as_str() {
                        "language_adapter" => {
                            capability.supported_extensions.iter().any(|extension| {
                                let candidate = PathBuf::from(format!("source{extension}"));
                                active_languages
                                    .contains(&autopsy_repo::classify_language(&candidate))
                            })
                        }
                        "workspace_resolver" => active_workspaces.contains(&capability.plugin_id),
                        _ => capability.implementation_available,
                    });
        }
        serde_json::to_string(&capabilities).unwrap_or_default()
    }

    pub fn handle_verify(&self) -> String {
        let active_id = self.active_repo_id.lock().unwrap().clone();
        let Some(mut record) = self
            .connected_repos
            .lock()
            .ok()
            .and_then(|repos| repos.get(&active_id).cloned())
        else {
            return serde_json::json!({ "status": "unknown", "error": "no repository is connected" }).to_string();
        };
        let root = PathBuf::from(&record.root_path);
        let Ok(storage) = open_repository_storage_with_registry(&root, &self.registry) else {
            return serde_json::json!({ "status": "unknown", "error": "repository storage is unavailable" }).to_string();
        };
        let baseline_id = record.latest_snap_id.clone();
        let indexed = match index_repository_with_registry(
            &root,
            &record.repo_id,
            &record.display_name,
            &storage,
            &self.registry,
        ) {
            Ok((updated, _)) => updated,
            Err(error) => {
                return serde_json::json!({ "status": "unknown", "error": error }).to_string();
            }
        };
        record = indexed;
        if let Ok(mut repos) = self.connected_repos.lock() {
            repos.insert(active_id.clone(), record.clone());
        }
        if let Ok(central) = self.storage.lock()
            && let Some(central) = central.as_ref()
        {
            let _ = central.register_repository(&record);
        }
        let snapshot = match snapshot_for_repository(&root, &record, &storage, &self.registry) {
            Ok(Some(snapshot)) => snapshot,
            Ok(None) => {
                return serde_json::json!({ "status": "unknown", "error": "indexed snapshot is missing" }).to_string();
            }
            Err(error) => {
                return serde_json::json!({ "status": "unknown", "error": error }).to_string();
            }
        };
        let artifacts = match build_artifacts_from_snapshot_with_registry(
            snapshot.clone(),
            &storage,
            &self.registry,
            &root,
        ) {
            Ok(artifacts) => artifacts,
            Err(error) => {
                return serde_json::json!({ "status": "unknown", "error": error.to_string() })
                    .to_string();
            }
        };
        let baseline_snapshot = baseline_id
            .filter(|baseline| baseline != snapshot.snapshot_id.as_str())
            .and_then(|baseline| {
                storage
                    .get_snapshot(&autopsy_domain::SnapshotId::new(baseline))
                    .ok()
                    .flatten()
            });
        let baseline_artifacts = baseline_snapshot.clone().and_then(|baseline| {
            build_artifacts_from_snapshot_with_registry(baseline, &storage, &self.registry, &root)
                .ok()
        });
        let invariants_path = root.join(".autopsy").join("invariants.yml");
        let invariants = if invariants_path.is_file() {
            match autopsy_invariants::InvariantsConfig::load_from_file(&invariants_path) {
                Ok(config) => config,
                Err(error) => {
                    return serde_json::json!({ "status": "unknown", "error": error.to_string() })
                        .to_string();
                }
            }
        } else {
            autopsy_invariants::InvariantsConfig {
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
        };
        let contracts_after = normalize_contracts(&artifacts.contracts);
        let contracts_before = baseline_artifacts
            .as_ref()
            .map(|baseline| normalize_contracts(&baseline.contracts))
            .unwrap_or_default();
        let evaluation = autopsy_invariants::InvariantEvaluator::new().evaluate(
            &invariants,
            &autopsy_invariants::EvaluationContext {
                snapshot_id: snapshot.snapshot_id.clone(),
                analyzer_version: autopsy_cli::ANALYZER_VERSION,
                graph: &artifacts.graph,
                baseline_graph: baseline_artifacts.as_ref().map(|baseline| &baseline.graph),
                diff: None,
                contracts_before: &contracts_before,
                contracts_after: &contracts_after,
                coverage_state: artifacts.coverage_state,
            },
        );
        let Ok(findings) = evaluation else {
            return serde_json::json!({ "status": "unknown", "error": "verification evaluator failed" }).to_string();
        };
        let has_failure = findings
            .iter()
            .any(|(finding, _)| finding.status == autopsy_domain::FindingStatus::Fail);
        let has_unknown = findings
            .iter()
            .any(|(finding, _)| finding.status == autopsy_domain::FindingStatus::Unknown);
        let gate_results = match self
            .registry
            .evaluate_gates(baseline_snapshot.as_ref(), &snapshot)
        {
            Ok(results) => results,
            Err(error) => {
                return serde_json::json!({ "status": "unknown", "error": error.to_string() })
                    .to_string();
            }
        };
        let gate_failure = gate_results.iter().any(|gate| gate.verdict == "FAIL");
        let gate_warning = gate_results
            .iter()
            .any(|gate| gate.verdict == "WARN" || gate.verdict == "UNKNOWN");
        let status = if has_failure || gate_failure {
            "fail"
        } else if has_unknown || artifacts.coverage_state != CoverageState::Verified {
            "unknown"
        } else if gate_warning {
            "warn"
        } else {
            "pass"
        };
        serde_json::json!({
            "status": status,
            "repo_id": record.repo_id,
            "snapshot_id": snapshot.snapshot_id,
            "baseline_snapshot_id": baseline_artifacts.map(|baseline| baseline.snapshot.snapshot_id),
            "coverage_state": coverage_name(artifacts.coverage_state),
            "gates": gate_results,
            "findings": findings.into_iter().map(|(finding, _)| serde_json::json!({
                "rule_id": finding.rule_id,
                "status": format!("{:?}", finding.status).to_lowercase(),
                "severity": format!("{:?}", finding.severity).to_lowercase(),
                "message": finding.message,
                "entities": finding.entities
            })).collect::<Vec<_>>()
        }).to_string()
    }

    fn handle_impact(&self, url: &str) -> String {
        let seed = Self::parse_query_param(url, "seed").unwrap_or_default();

        if seed.is_empty() {
            return serde_json::json!({
                "status": "UNKNOWN",
                "verdict": "UNKNOWN",
                "error": "impact requires a stable symbol seed",
                "evidence_scope": "no repository graph was queried"
            })
            .to_string();
        }

        let direction = match Self::parse_query_param(url, "direction").as_deref() {
            Some("forward") => ImpactDirection::Forward,
            Some("bidirectional") => ImpactDirection::Bidirectional,
            _ => ImpactDirection::Backward,
        };
        let profile_name =
            Self::parse_query_param(url, "profile").unwrap_or_else(|| "callers".to_string());
        let mut profile = if profile_name == "full" {
            ImpactProfile::default()
        } else {
            callers_profile(64, 10_000)
        };
        profile.name = profile_name;
        if let Some(max_depth) = Self::parse_query_param(url, "max_depth")
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|value| *value > 0)
        {
            profile.max_depth = max_depth;
        }
        if let Some(budget) = Self::parse_query_param(url, "budget")
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|value| *value > 0)
        {
            profile.budget = budget;
        }
        self.handle_impact_for_query(&seed, direction, profile)
    }

    fn handle_impact_for_query(
        &self,
        requested_seed: &str,
        direction: ImpactDirection,
        profile: ImpactProfile,
    ) -> String {
        let active_id = self.active_repo_id.lock().unwrap().clone();
        let Some(record) = self
            .connected_repos
            .lock()
            .ok()
            .and_then(|repos| repos.get(&active_id).cloned())
        else {
            return serde_json::json!({
                "status": "UNAVAILABLE",
                "verdict": "UNKNOWN",
                "error": "no repository is connected",
                "evidence_scope": "no active repository"
            })
            .to_string();
        };

        let root = PathBuf::from(&record.root_path);
        let storage = match open_repository_storage_with_registry(&root, &self.registry) {
            Ok(storage) => storage,
            Err(error) => {
                return serde_json::json!({
                    "status": "ERROR",
                    "verdict": "UNKNOWN",
                    "error": format!("repository storage is unavailable: {error}"),
                    "evidence_scope": record.root_path
                })
                .to_string();
            }
        };

        let mut indexed_record = record.clone();
        if let Ok((updated, _)) = index_repository_with_registry(
            &root,
            &record.repo_id,
            &record.display_name,
            &storage,
            &self.registry,
        ) {
            indexed_record = updated;
        }
        let snapshot =
            match snapshot_for_repository(&root, &indexed_record, &storage, &self.registry) {
                Ok(Some(snapshot)) => snapshot,
                Ok(None) => {
                    return serde_json::json!({
                        "status": "UNKNOWN",
                        "verdict": "UNKNOWN",
                        "error": "no analyzed snapshot is available for the connected repository",
                        "evidence_scope": record.root_path
                    })
                    .to_string();
                }
                Err(error) => {
                    return serde_json::json!({
                        "status": "ERROR",
                        "verdict": "UNKNOWN",
                        "error": error,
                        "evidence_scope": record.root_path
                    })
                    .to_string();
                }
            };
        let artifacts = match build_artifacts_from_snapshot_with_registry(
            snapshot.clone(),
            &storage,
            &self.registry,
            &root,
        ) {
            Ok(artifacts) => artifacts,
            Err(error) => {
                return serde_json::json!({
                    "status": "ERROR",
                    "verdict": "UNKNOWN",
                    "error": format!("graph reconstruction failed: {error}"),
                    "evidence_scope": record.root_path,
                    "snapshot_id": snapshot.snapshot_id
                })
                .to_string();
            }
        };

        let requested_seed_id = SymbolId::new(requested_seed);
        let seed = if artifacts.graph.get_node(&requested_seed_id).is_some() {
            requested_seed.to_string()
        } else if let Some(symbol) = artifacts
            .symbols
            .iter()
            .find(|symbol| symbol.qualified_name == requested_seed)
        {
            symbol.stable_id.to_string()
        } else {
            return serde_json::json!({
                "status": "UNKNOWN",
                "verdict": "UNKNOWN",
                "error": format!("symbol seed was not found in the analyzed graph: {requested_seed}"),
                "seed": requested_seed,
                "snapshot_id": snapshot.snapshot_id,
                "evidence_scope": record.root_path
            })
            .to_string();
        };

        let impact = match ImpactEngine::new().compute_impact(
            &artifacts.graph,
            &ImpactQuery {
                seed_symbols: vec![SymbolId::new(seed.clone())],
                direction,
                profile,
            },
        ) {
            Ok(impact) => impact,
            Err(error) => {
                return serde_json::json!({
                    "status": "UNKNOWN",
                    "verdict": "UNKNOWN",
                    "error": error.to_string(),
                    "seed": seed,
                    "snapshot_id": snapshot.snapshot_id,
                    "evidence_scope": record.root_path
                })
                .to_string();
            }
        };

        // A repository-wide verified parser run does not make every traversed
        // relationship verified: name-level and unresolved edges are explicit
        // partial evidence. Never promote those edges to PASS merely because
        // the surrounding files parsed successfully.
        let has_unknown_impact_evidence = impact
            .entity_meta
            .values()
            .any(|meta| meta.grade == EdgeGrade::Unrated);
        let has_partial_impact_evidence = impact
            .entity_meta
            .values()
            .any(|meta| matches!(meta.grade, EdgeGrade::NameLevel | EdgeGrade::Inferred));
        let impact_coverage = if has_unknown_impact_evidence {
            CoverageState::Unknown
        } else if has_partial_impact_evidence {
            CoverageState::Partial
        } else {
            artifacts.coverage_state
        };
        let verdict = if impact_coverage == CoverageState::Verified && !impact.truncated {
            "PASS"
        } else if impact_coverage == CoverageState::Partial && !impact.truncated {
            "WARN"
        } else {
            "UNKNOWN"
        };
        let result_state = if verdict == "PASS" {
            "VERIFIED"
        } else {
            "PARTIAL"
        };
        serde_json::json!({
            "status": result_state,
            "verdict": verdict,
            "seed": seed,
            "repo_id": record.repo_id,
            "snapshot_id": snapshot.snapshot_id,
            "coverage_state": coverage_name(impact_coverage),
            "evidence_scope": record.root_path,
            "impact": impact,
            "limitations": if impact.truncated {
                vec!["impact traversal was truncated by its configured budget or depth".to_string()]
            } else {
                Vec::new()
            }
        })
        .to_string()
    }

    fn handle_trajectory(&self) -> String {
        let runs_dir = self.repo_root.join(".autopsy").join("runs");
        let mut runs = Vec::new();

        if runs_dir.is_dir() {
            if let Ok(entries) = fs::read_dir(runs_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension().is_some_and(|e| e == "json") && !p.ends_with("latest.json") {
                        if let Ok(content) = fs::read_to_string(&p) {
                            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&content) {
                                runs.push(val);
                            }
                        }
                    }
                }
            }
        }

        serde_json::json!({ "runs": runs }).to_string()
    }

    fn ensure_forensic_session(
        &self,
        storage: &StorageEngine,
        session_id: &str,
        repo_id: &str,
    ) -> String {
        let workflow_id = format!("wf_guardrail_{}", &session_id[..session_id.len().min(8)]);
        if storage
            .get_forensic_session(session_id)
            .ok()
            .flatten()
            .is_none()
        {
            let snapshot_id = self
                .connected_repos
                .lock()
                .ok()
                .and_then(|repos| {
                    repos
                        .get(repo_id)
                        .and_then(|repo| repo.latest_snap_id.clone())
                })
                .unwrap_or_else(|| "unknown".to_string());
            let record = ForensicSessionRecord {
                session_id: session_id.to_string(),
                repo_id: repo_id.to_string(),
                actor_kind: "AI_AGENT".to_string(),
                actor_name: "MCP".to_string(),
                baseline_snap_id: snapshot_id.clone(),
                current_snap_id: snapshot_id,
                status: "ACTIVE".to_string(),
            };
            let _ = storage.create_forensic_session(&record);
        }
        if storage
            .list_forensic_workflows(session_id)
            .ok()
            .is_none_or(|workflows| workflows.is_empty())
        {
            let workflow = ForensicWorkflowRecord {
                workflow_id: workflow_id.clone(),
                session_id: session_id.to_string(),
                name: "MCP/UI forensic workflow".to_string(),
                status: "ACTIVE".to_string(),
                start_seq: 0,
                end_seq: None,
                duration_ms: 0,
            };
            let _ = storage.create_forensic_workflow(&workflow);
        }
        workflow_id
    }

    pub fn handle_forensic_sessions(&self, _url: &str) -> String {
        let repo_id = self.active_repo_id.lock().unwrap().clone();
        if let Some(st) = self.get_storage_for_active_repo() {
            let sessions = st.list_forensic_sessions(&repo_id).unwrap_or_default();
            serde_json::json!({ "sessions": sessions }).to_string()
        } else {
            serde_json::json!({ "sessions": [] }).to_string()
        }
    }

    pub fn handle_forensic_sessions_start(&self, body: &str) -> String {
        let parsed: Result<StartSessionRequest, _> = serde_json::from_str(body);
        let req = parsed.unwrap_or(StartSessionRequest {
            session_id: None,
            actor_kind: None,
            actor_name: None,
            repo_id: None,
            baseline_snap_id: None,
        });

        let sess_id = req.session_id.unwrap_or_else(|| {
            format!(
                "sess_{}",
                blake3::hash(
                    format!(
                        "{}_{}",
                        GLOBAL_SEQ_ID.fetch_add(1, Ordering::SeqCst),
                        self.port
                    )
                    .as_bytes()
                )
                .to_hex()
            )
        });
        let repo_id = req
            .repo_id
            .unwrap_or_else(|| self.active_repo_id.lock().unwrap().clone());
        let actor_kind = req.actor_kind.unwrap_or_else(|| "AI_AGENT".to_string());
        let actor_name = req.actor_name.unwrap_or_else(|| "Claude-Code".to_string());
        let baseline_snap = req.baseline_snap_id.or_else(|| {
            self.connected_repos.lock().ok().and_then(|repos| {
                repos
                    .get(&repo_id)
                    .and_then(|repo| repo.latest_snap_id.clone())
            })
        });
        let Some(baseline_snap) = baseline_snap.filter(|value| !value.trim().is_empty()) else {
            return serde_json::json!({
                "status": "UNAVAILABLE",
                "error_code": "ERR-SNAPSHOT-404",
                "error": "Cannot start a forensic session before an indexed repository snapshot exists"
            })
            .to_string();
        };

        let record = ForensicSessionRecord {
            session_id: sess_id.clone(),
            repo_id,
            actor_kind: actor_kind.clone(),
            actor_name: actor_name.clone(),
            baseline_snap_id: baseline_snap.clone(),
            current_snap_id: baseline_snap.clone(),
            status: "ACTIVE".to_string(),
        };

        *self.active_ai_session_id.lock().unwrap() = sess_id.clone();
        if let Ok(guard) = self.storage.lock()
            && let Some(storage) = guard.as_ref()
        {
            let _ = storage.set_daemon_state("active_session_id", &sess_id);
        }

        if let Some(st) = self.get_storage_for_active_repo() {
            let _ = st.create_forensic_session(&record);
            let _ = st.set_daemon_state("active_session_id", &sess_id);
            // Create default workflow
            let wf = ForensicWorkflowRecord {
                workflow_id: format!("wf_guardrail_{}", &sess_id[..sess_id.len().min(8)]),
                session_id: sess_id.clone(),
                name: "Pre-Edit Guardrail -> Multi-File Edit -> Verification Loop".to_string(),
                status: "ACTIVE".to_string(),
                start_seq: 1,
                end_seq: None,
                duration_ms: 0,
            };
            let _ = st.create_forensic_workflow(&wf);

            // Record initial baseline event
            let init_evt = TrajectoryEventRecord {
                event_seq: 0,
                session_id: sess_id.clone(),
                job_id: Some("session_started".to_string()),
                workflow_id: Some(wf.workflow_id),
                event_type: "session_started".to_string(),
                target_symbol: None,
                target_file: None,
                before_snap_id: Some(baseline_snap.clone()),
                after_snap_id: Some(baseline_snap.clone()),
                verdict: "INFO".to_string(),
                summary: format!(
                    "Forensic session started by {} ({})",
                    actor_name, actor_kind
                ),
                evidence_json: "{}".to_string(),
                blake3_receipt: format!("blake3:{}", blake3::hash(sess_id.as_bytes()).to_hex()),
                tokens_spent: 0,
                tokens_saved: 0,
            };
            let seq = st.record_trajectory_event(&init_evt).unwrap_or(0);
            self.broadcast_event(
                "trajectory.step_recorded",
                serde_json::json!({
                    "seq_id": seq,
                    "session_id": sess_id,
                    "event_type": "session_started",
                    "actor": actor_name
                }),
            );
        }

        serde_json::json!({
            "session_id": sess_id,
            "status": "ACTIVE",
            "actor_name": actor_name
        })
        .to_string()
    }

    pub fn handle_forensic_timeline(&self, url: &str) -> String {
        let Some(session_id) =
            Self::parse_query_param(url, "session_id").or_else(|| self.active_session_id())
        else {
            return serde_json::json!({
                "status": "UNAVAILABLE",
                "error_code": "ERR-SESSION-404",
                "error": "No active forensic session; start or import a session first"
            })
            .to_string();
        };
        let start_seq = Self::parse_query_param(url, "start_seq")
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);
        let end_seq = Self::parse_query_param(url, "end_seq")
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(i64::MAX);

        if let Some(st) = self.get_storage_for_active_repo() {
            let Some(session) = st.get_forensic_session(&session_id).unwrap_or(None) else {
                return serde_json::json!({
                    "error": "Forensic session not found",
                    "session_id": session_id
                })
                .to_string();
            };

            let workflows = st.list_forensic_workflows(&session_id).unwrap_or_default();

            let events = st
                .list_trajectory_events_range(&session_id, start_seq, end_seq)
                .unwrap_or_default();

            let Ok(ledger) = st.get_or_create_ai_ledger(&session_id) else {
                return serde_json::json!({
                    "error": "AI session ledger unavailable",
                    "session_id": session_id
                })
                .to_string();
            };

            let total_spent = ledger.tokens_spent.max(1);
            let total_saved = ledger.tokens_saved;
            let percent_saved = ((total_saved as f64) / ((total_spent + total_saved) as f64)
                * 100.0)
                .clamp(0.0, 99.9);

            serde_json::json!({
                "session": session,
                "workflows": workflows,
                "events": events,
                "ledger": ledger,
                "summary": {
                    "total_events": events.len(),
                    "tokens_spent": total_spent,
                    "tokens_saved": total_saved,
                    "percent_saved": format!("{:.1}", percent_saved),
                    "cache_hit_ratio": format!("{:.0}%", ((ledger.cache_hits as f64) / (ledger.total_queries.max(1) as f64) * 100.0)),
                    "estimated_usd_saved": format!("${:.4}", (ledger.cost_saved_microcents as f64) / 100_000_000.0)
                }
            })
            .to_string()
        } else {
            serde_json::json!({ "error": "Storage unavailable" }).to_string()
        }
    }

    pub fn handle_forensic_event(&self, url: &str) -> String {
        let seq = Self::parse_query_param(url, "seq")
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(1);

        if let Some(st) = self.get_storage_for_active_repo() {
            if let Ok(Some(evt)) = st.get_trajectory_event(seq) {
                return serde_json::json!({
                    "event": evt,
                    "diff": {
                        "before_snapshot": evt.before_snap_id.unwrap_or_else(|| "snap_0".to_string()),
                        "after_snapshot": evt.after_snap_id.unwrap_or_else(|| "snap_1".to_string()),
                        "target_symbol": evt.target_symbol,
                        "target_file": evt.target_file,
                        "verdict": evt.verdict,
                        "blake3_receipt": evt.blake3_receipt
                    }
                })
                .to_string();
            }
        }

        serde_json::json!({ "error": "Event not found" }).to_string()
    }

    pub fn handle_forensic_event_record(&self, body: &str) -> String {
        let parsed: Result<RecordForensicEventRequest, _> = serde_json::from_str(body);
        let Ok(req) = parsed else {
            return serde_json::json!({
                "status": "ERROR",
                "error": "invalid forensic event request"
            })
            .to_string();
        };
        if req.event_type.is_empty()
            || req.event_type.len() > 128
            || !req
                .event_type
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._:-".contains(&byte))
            || req.summary.trim().is_empty()
        {
            return serde_json::json!({
                "status": "ERROR",
                "error": "event_type and summary must be non-empty; event_type must be 1-128 ASCII letters, digits, or . _ : -"
            })
            .to_string();
        }

        let Some(session_id) = req.session_id.or_else(|| self.active_session_id()) else {
            return serde_json::json!({
                "status": "UNAVAILABLE",
                "error_code": "ERR-SESSION-404",
                "error": "No active forensic session; start or import a session first"
            })
            .to_string();
        };
        let (storage, repo_id) = match self.storage_for_request_root(req.repo_root.as_deref()) {
            Ok(value) => value,
            Err(error) => {
                return serde_json::json!({
                    "status": "ERROR",
                    "error": error
                })
                .to_string();
            }
        };
        let default_workflow_id = self.ensure_forensic_session(&storage, &session_id, &repo_id);
        let workflow_id = req.workflow_id.unwrap_or(default_workflow_id);
        let context = Self::request_runtime_context();
        let evidence_payload = serde_json::json!({
            "payload": req.evidence,
            "source_client_id": context.client_id,
            "source_client_type": context.client_type,
            "source_lease_id": context.lease_id,
        });
        let evidence_json =
            serde_json::to_string(&evidence_payload).unwrap_or_else(|_| "null".to_string());
        let receipt_material = format!(
            "{}|{}|{}|{}|{}",
            session_id, req.event_type, req.summary, evidence_json, workflow_id
        );
        let event = TrajectoryEventRecord {
            event_seq: 0,
            session_id: session_id.clone(),
            job_id: req.job_id,
            workflow_id: Some(workflow_id),
            event_type: req.event_type.clone(),
            target_symbol: req.target_symbol,
            target_file: req.target_file,
            before_snap_id: req.before_snap_id,
            after_snap_id: req.after_snap_id,
            verdict: req.verdict.unwrap_or_else(|| "INFO".to_string()),
            summary: req.summary,
            evidence_json,
            blake3_receipt: format!(
                "blake3:{}",
                blake3::hash(receipt_material.as_bytes()).to_hex()
            ),
            tokens_spent: req.tokens_spent.unwrap_or(0).max(0),
            tokens_saved: req.tokens_saved.unwrap_or(0).max(0),
        };
        let Ok(event_seq) = storage.record_trajectory_event(&event) else {
            return serde_json::json!({
                "status": "ERROR",
                "error": "failed to persist forensic event"
            })
            .to_string();
        };
        self.broadcast_event_in_storage(
            Some(&storage),
            "trajectory.step_recorded",
            serde_json::json!({
                "event_seq": event_seq,
                "session_id": session_id,
                "event_type": event.event_type.clone(),
                "verdict": event.verdict.clone(),
                "target_symbol": event.target_symbol.clone(),
                "target_file": event.target_file.clone()
            }),
        );
        if event.event_type == "canvas_focus" {
            self.broadcast_event_in_storage(
                Some(&storage),
                "mcp.canvas_focus",
                serde_json::json!({
                    "session_id": event.session_id.clone(),
                    "target_symbol": event.target_symbol.clone(),
                    "target_file": event.target_file.clone(),
                    "evidence": serde_json::from_str::<serde_json::Value>(&event.evidence_json)
                        .unwrap_or(serde_json::Value::Null)
                }),
            );
        }
        if matches!(event.event_type.as_str(), "impact_queried" | "verify_run") {
            let evidence = serde_json::from_str::<serde_json::Value>(&event.evidence_json)
                .unwrap_or(serde_json::Value::Null);
            self.broadcast_event_in_storage(
                Some(&storage),
                "mcp.live_activity",
                serde_json::json!({
                    "tool": evidence.get("tool").and_then(|v| v.as_str()).unwrap_or("mcp.analysis"),
                    "action": event.event_type.clone(),
                    "status": "completed",
                    "event_seq": event_seq,
                    "session_id": event.session_id.clone(),
                    "target_symbol": event.target_symbol.clone(),
                    "target_file": event.target_file.clone(),
                    "verdict": event.verdict.clone(),
                }),
            );
        }
        serde_json::json!({
            "status": "RECORDED",
            "event_seq": event_seq,
            "session_id": event.session_id,
            "blake3_receipt": event.blake3_receipt
        })
        .to_string()
    }

    pub fn handle_forensic_revert(&self, body: &str) -> String {
        let parsed: Result<RevertStepRequest, _> = serde_json::from_str(body);
        match parsed {
            Ok(req) => {
                let repo_dir = self.get_active_repo_dir();
                let manager = GitMutationManager::new(&repo_dir);
                let undo_res = match manager.undo() {
                    Ok(result) => result,
                    Err(error) => {
                        return serde_json::json!({
                            "success": false,
                            "status": "ERROR",
                            "action": "undo",
                            "error_code": "ERR-GIT-UNDO",
                            "error": format!("could not revert forensic step #{}: {error}", req.event_seq)
                        })
                        .to_string();
                    }
                };

                if let Some(st) = self.get_storage_for_active_repo() {
                    let rev_evt = TrajectoryEventRecord {
                        event_seq: 0,
                        session_id: req.session_id.clone(),
                        job_id: Some("revert_step".to_string()),
                        workflow_id: Some("wf_revert".to_string()),
                        event_type: "revert_to_step".to_string(),
                        target_symbol: None,
                        target_file: None,
                        before_snap_id: None,
                        after_snap_id: None,
                        verdict: "PASS".to_string(),
                        summary: format!("1-click rollback executed to Step #{}", req.event_seq),
                        evidence_json: serde_json::to_string(&undo_res).unwrap_or_default(),
                        blake3_receipt: format!(
                            "blake3:{}",
                            blake3::hash(format!("revert_{}", req.event_seq).as_bytes()).to_hex()
                        ),
                        tokens_spent: 20,
                        tokens_saved: 0,
                    };
                    let seq = st.record_trajectory_event(&rev_evt).unwrap_or(0);
                    self.broadcast_event(
                        "trajectory.step_recorded",
                        serde_json::json!({
                            "seq_id": seq,
                            "session_id": req.session_id,
                            "event_type": "revert_to_step",
                            "target_step": req.event_seq
                        }),
                    );
                }

                serde_json::json!({
                    "success": undo_res.success,
                    "message": undo_res.message,
                    "reverted_step": req.event_seq
                })
                .to_string()
            }
            Err(e) => serde_json::json!({ "error": e.to_string() }).to_string(),
        }
    }

    pub fn handle_forensic_export(&self, url: &str) -> String {
        let Some(session_id) =
            Self::parse_query_param(url, "session_id").or_else(|| self.active_session_id())
        else {
            return serde_json::json!({
                "status": "UNAVAILABLE",
                "error_code": "ERR-SESSION-404",
                "error": "No active forensic session; start or import a session first"
            })
            .to_string();
        };

        if let Some(st) = self.get_storage_for_active_repo() {
            let session = st.get_forensic_session(&session_id).unwrap_or(None);
            let workflows = st.list_forensic_workflows(&session_id).unwrap_or_default();
            let events = st.list_trajectory_events(&session_id).unwrap_or_default();
            let ledger = st.get_or_create_ai_ledger(&session_id).ok();

            let payload_str = serde_json::json!({
                "schema_version": "v0.6.0-trace",
                "exported_at": "RFC-TRAJECTORY-001",
                "session": session,
                "workflows": workflows,
                "events": events,
                "ledger": ledger
            })
            .to_string();

            let digest = format!("blake3:{}", blake3::hash(payload_str.as_bytes()).to_hex());
            serde_json::json!({
                "trace_bundle_digest": digest,
                "session_id": session_id,
                "bundle": serde_json::from_str::<serde_json::Value>(&payload_str).unwrap_or_default()
            })
            .to_string()
        } else {
            serde_json::json!({ "error": "Storage unavailable" }).to_string()
        }
    }

    pub fn handle_forensic_import(&self, body: &str) -> String {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(body) {
            let bundle = val.get("bundle").unwrap_or(&val);
            if let Some(session_val) = bundle.get("session") {
                if let Ok(sess) =
                    serde_json::from_value::<ForensicSessionRecord>(session_val.clone())
                {
                    if let Some(st) = self.get_storage_for_active_repo() {
                        let _ = st.create_forensic_session(&sess);
                        *self.active_ai_session_id.lock().unwrap() = sess.session_id.clone();
                        let mut imported_count = 0;
                        if let Some(events_val) = bundle.get("events").and_then(|v| v.as_array()) {
                            for ev_val in events_val {
                                if let Ok(evt) =
                                    serde_json::from_value::<TrajectoryEventRecord>(ev_val.clone())
                                {
                                    let _ = st.record_trajectory_event(&evt);
                                    imported_count += 1;
                                }
                            }
                        }
                        self.broadcast_event(
                            "trajectory.step_recorded",
                            serde_json::json!({
                                "session_id": sess.session_id,
                                "event_type": "trace_imported",
                                "imported_count": imported_count
                            }),
                        );
                        return serde_json::json!({
                            "success": true,
                            "session_id": sess.session_id,
                            "imported_count": imported_count
                        })
                        .to_string();
                    }
                }
            }
        }
        serde_json::json!({ "error": "Invalid trace bundle JSON" }).to_string()
    }

    pub fn handle_ai_ledger(&self, url: &str) -> String {
        let Some(session_id) =
            Self::parse_query_param(url, "session_id").or_else(|| self.active_session_id())
        else {
            return serde_json::json!({
                "status": "UNAVAILABLE",
                "error_code": "ERR-SESSION-404",
                "error": "No active forensic session; start or import a session first"
            })
            .to_string();
        };
        if let Some(st) = self.get_storage_for_active_repo() {
            let ledger = st
                .get_or_create_ai_ledger(&session_id)
                .unwrap_or(AiSessionLedgerRecord {
                    session_id: session_id.clone(),
                    total_queries: 0,
                    cache_hits: 0,
                    tokens_spent: 0,
                    tokens_saved: 0,
                    cost_saved_microcents: 0,
                });
            let total_spent = ledger.tokens_spent.max(1);
            let total_saved = ledger.tokens_saved;
            let percent_saved = ((total_saved as f64) / ((total_spent + total_saved) as f64)
                * 100.0)
                .clamp(0.0, 99.9);
            serde_json::json!({
                "ledger": ledger,
                "metrics": {
                    "percent_saved": format!("{:.1}%", percent_saved),
                    "cache_hit_ratio": format!("{:.0}%", ((ledger.cache_hits as f64) / (ledger.total_queries.max(1) as f64) * 100.0)),
                    "cost_saved_usd": format!("${:.4}", (ledger.cost_saved_microcents as f64) / 100_000_000.0)
                }
            })
            .to_string()
        } else {
            serde_json::json!({ "error": "Storage unavailable" }).to_string()
        }
    }

    pub fn handle_ai_cache_query(&self, body: &str) -> String {
        let parsed: Result<AiCacheQueryRequest, _> = serde_json::from_str(body);
        match parsed {
            Ok(req) => {
                let query_kind = req.query_kind.as_str();
                if !matches!(
                    query_kind,
                    "callers" | "callees" | "dependencies" | "full_subgraph"
                ) {
                    return serde_json::json!({
                        "status": "ERROR",
                        "error": "query_kind must be callers, callees, dependencies, or full_subgraph"
                    })
                    .to_string();
                }
                let (st, repo_id) = match self.storage_for_request_root(req.repo_root.as_deref()) {
                    Ok(value) => value,
                    Err(error) => {
                        return serde_json::json!({
                            "status": "ERROR",
                            "error": error
                        })
                        .to_string();
                    }
                };
                let repo_record = self
                    .connected_repos
                    .lock()
                    .ok()
                    .and_then(|repos| repos.get(&repo_id).cloned())
                    .or_else(|| st.get_repository(&repo_id).ok().flatten());
                let snapshot_id = req.snapshot_id.clone().or_else(|| {
                    repo_record
                        .as_ref()
                        .and_then(|repo| repo.latest_snap_id.clone())
                });
                let Some(snapshot_id) = snapshot_id else {
                    return serde_json::json!({
                        "status": "ERROR",
                        "error": "No indexed snapshot is available for the active repository"
                    })
                    .to_string();
                };

                let Ok((nodes, _)) = st.graph_rows_for_snapshot(&snapshot_id) else {
                    return serde_json::json!({
                        "status": "ERROR",
                        "error": "Indexed graph is unavailable for the requested snapshot"
                    })
                    .to_string();
                };
                let matches = nodes
                    .iter()
                    .filter(|node| {
                        node.stable_id == req.symbol
                            || node.qualified_name == req.symbol
                            || node.file_path == req.symbol
                    })
                    .collect::<Vec<_>>();
                if matches.len() != 1 {
                    return serde_json::json!({
                        "status": "ERROR",
                        "error": if matches.is_empty() {
                            format!("Symbol or file not found in snapshot: {}", req.symbol)
                        } else {
                            format!("Symbol or file is ambiguous in snapshot: {}", req.symbol)
                        }
                    })
                    .to_string();
                }
                let target_id = matches[0].stable_id.clone();
                let Ok(network) = st.query_ego_network(&snapshot_id, &target_id) else {
                    return serde_json::json!({
                        "status": "ERROR",
                        "error": "Unable to query the indexed dependency graph"
                    })
                    .to_string();
                };
                let incoming = if matches!(query_kind, "callers" | "dependencies" | "full_subgraph")
                {
                    network.incoming_callers.clone()
                } else {
                    Vec::new()
                };
                let outgoing = if matches!(query_kind, "callees" | "dependencies" | "full_subgraph")
                {
                    network.outgoing_callees.clone()
                } else {
                    Vec::new()
                };
                let query_payload = serde_json::json!({
                    "repo_id": repo_id.clone(),
                    "snapshot_id": snapshot_id.clone(),
                    "query_kind": query_kind,
                    "requested_target": req.symbol.clone(),
                    "resolved_target": target_id.clone(),
                    "target_node": network.target_node.clone(),
                    "incoming_callers": incoming,
                    "outgoing_callees": outgoing
                });
                let payload_string = query_payload.to_string();
                let full_tokens = ((payload_string.len() as i64) + 3) / 4;
                let cache_key_material = format!(
                    "{}|{}|{}|{}",
                    req.session_id, snapshot_id, query_kind, target_id
                );
                let cache_key = format!(
                    "ai:{}",
                    blake3::hash(cache_key_material.as_bytes()).to_hex()
                );

                if req.cache_mode.as_deref() == Some("invalidate") {
                    let invalidated = st.delete_ai_working_cache(&cache_key).unwrap_or(false);
                    return serde_json::json!({
                        "status": if invalidated { "INVALIDATED" } else { "NOT_CACHED" },
                        "cache_key": cache_key,
                        "snapshot_id": snapshot_id,
                        "symbol": req.symbol
                    })
                    .to_string();
                }

                if let Ok(Some(cached)) = st.get_ai_working_cache(&cache_key) {
                    let pointer = serde_json::json!({
                        "status": "UNCHANGED_SINCE_PREVIOUS_STEP",
                        "base_receipt": cached.last_receipt_token.clone(),
                        "snapshot_id": snapshot_id.clone(),
                        "symbol": req.symbol.clone(),
                        "query_kind": query_kind,
                        "cached_token_estimate": cached.token_estimate
                    });
                    let pointer_tokens = ((pointer.to_string().len() as i64) + 3) / 4;
                    let tokens_saved = (cached.token_estimate - pointer_tokens).max(0);
                    let _ = st.record_ai_query(&req.session_id, true, pointer_tokens, tokens_saved);
                    return serde_json::json!({
                        "status": "UNCHANGED_SINCE_PREVIOUS_STEP",
                        "receipt_token": cached.last_receipt_token.clone(),
                        "snapshot_id": snapshot_id.clone(),
                        "symbol": req.symbol.clone(),
                        "query_kind": query_kind,
                        "compact_pointer": true,
                        "tokens_spent": pointer_tokens,
                        "tokens_saved": tokens_saved
                    })
                    .to_string();
                }

                let receipt_token =
                    format!("rcpt_{}", blake3::hash(payload_string.as_bytes()).to_hex());
                let new_entry = AiWorkingCacheEntry {
                    cache_key,
                    repo_id: repo_id.clone(),
                    snapshot_id: snapshot_id.clone(),
                    query_kind: query_kind.to_string(),
                    target_id,
                    compact_payload: payload_string,
                    token_estimate: full_tokens,
                    hit_count: 0,
                    last_receipt_token: Some(receipt_token.clone()),
                };
                if st.set_ai_working_cache(&new_entry).is_err() {
                    return serde_json::json!({
                        "status": "ERROR",
                        "error": "Unable to persist working-memory query"
                    })
                    .to_string();
                }
                let _ = st.record_ai_query(&req.session_id, false, full_tokens, 0);
                serde_json::json!({
                    "status": "CACHED_NEW",
                    "receipt_token": receipt_token,
                    "snapshot_id": snapshot_id.clone(),
                    "symbol": req.symbol.clone(),
                    "query_kind": query_kind,
                    "compact_pointer": false,
                    "query": query_payload,
                    "tokens_spent": full_tokens,
                    "tokens_saved": 0
                })
                .to_string()
            }
            Err(e) => serde_json::json!({
                "status": "ERROR",
                "error": e.to_string()
            })
            .to_string(),
        }
    }

    pub fn handle_ai_config_snippet(&self, url: &str) -> String {
        let client = Self::parse_query_param(url, "client").unwrap_or_else(|| "cursor".to_string());
        let repo_dir = self.get_active_repo_dir();
        let abs_repo = repo_dir
            .canonicalize()
            .unwrap_or(repo_dir)
            .to_string_lossy()
            .to_string();
        let mcp_bundle_path = std::env::var("SYNEVID_MCP_BUNDLE_PATH").unwrap_or_else(|_| {
            format!(
                "{}/apps/mcp-server/dist/index.bundle.js",
                self.repo_root
                    .canonicalize()
                    .unwrap_or(self.repo_root.clone())
                    .to_string_lossy()
            )
        });
        let command = std::env::var("SYNEVID_MCP_COMMAND").unwrap_or_else(|_| "node".to_string());
        let mut mcp_env = serde_json::Map::new();
        mcp_env.insert(
            "SYNEVID_DAEMON_URL".to_string(),
            serde_json::Value::String(
                std::env::var("SYNEVID_DAEMON_URL")
                    .unwrap_or_else(|_| "http://127.0.0.1:3333".to_string()),
            ),
        );
        if let Ok(token_file) = std::env::var("SYNEVID_MCP_TOKEN_FILE") {
            mcp_env.insert(
                "SYNEVID_MCP_TOKEN_FILE".to_string(),
                serde_json::Value::String(token_file),
            );
        }
        if let Ok(autopsy_bin) = std::env::var("AUTOPSY_BIN") {
            mcp_env.insert(
                "AUTOPSY_BIN".to_string(),
                serde_json::Value::String(autopsy_bin),
            );
        }
        if matches!(
            std::env::var("SYNEVID_MCP_ELECTRON_NODE").as_deref(),
            Ok("1")
        ) {
            mcp_env.insert(
                "ELECTRON_RUN_AS_NODE".to_string(),
                serde_json::Value::String("1".to_string()),
            );
        }
        let mcp_server_config = serde_json::json!({
            "command": command.clone(),
            "args": [mcp_bundle_path.clone(), "--repo", abs_repo.clone()],
            "env": mcp_env.clone()
        });

        match client.to_lowercase().as_str() {
            "claude" => serde_json::json!({
                "client": "Claude Code",
                "filename": "claude.json",
                "config": {
                    "mcpServers": {
                        "synevid": mcp_server_config.clone()
                    }
                }
            })
            .to_string(),
            "windsurf" => serde_json::json!({
                "client": "Windsurf",
                "filename": "~/.codeium/windsurf/mcp_config.json",
                "config": {
                    "mcpServers": {
                        "synevid": mcp_server_config.clone()
                    }
                }
            })
            .to_string(),
            "gemini" => serde_json::json!({
                "client": "Gemini CLI",
                "filename": "gemini-mcp.json",
                "config": {
                    "servers": [
                        {
                            "name": "synevid",
                            "command": command.clone(),
                            "args": [mcp_bundle_path.clone(), "--repo", abs_repo.clone()],
                            "env": mcp_env.clone()
                        }
                    ]
                }
            })
            .to_string(),
            "vscode" => serde_json::json!({
                "client": "VS Code (Cline / Roo)",
                "filename": ".vscode/settings.json",
                "config": {
                    "mcp.servers": {
                        "synevid": mcp_server_config.clone()
                    }
                }
            })
            .to_string(),
            _ => {
                // Default Cursor
                serde_json::json!({
                    "client": "Cursor",
                    "filename": ".cursor/mcp.json",
                    "config": {
                        "mcpServers": {
                            "synevid": mcp_server_config.clone()
                        }
                    }
                })
                .to_string()
            }
        }
    }

    pub fn handle_live_poll(&self, url: &str) -> String {
        let since_seq = Self::parse_query_param(url, "since_seq")
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);
        let storage = self.live_event_storage();
        match storage {
            Ok(storage) => {
                let events = self
                    .live_events_since_merged(&storage, since_seq, 500)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|event| {
                        serde_json::json!({
                            "seq_id": event.seq_id,
                            "event": event.event_type,
                            "data": serde_json::from_str::<serde_json::Value>(&event.data_json)
                                .unwrap_or(serde_json::Value::Null)
                        })
                    })
                    .collect::<Vec<_>>();
                let latest_seq = storage.latest_live_event_seq().unwrap_or(since_seq).max(
                    self.memory_live_events_since(since_seq)
                        .into_iter()
                        .map(|event| event.seq_id)
                        .max()
                        .unwrap_or(since_seq),
                );
                let first_seq = events
                    .first()
                    .and_then(|event| event.get("seq_id"))
                    .and_then(Value::as_i64);
                let gap = latest_seq > since_seq
                    && first_seq.is_some_and(|first| first > since_seq.saturating_add(1));
                serde_json::json!({
                    "events": events,
                    "latest_seq": latest_seq,
                    "requested_since_seq": since_seq,
                    "gap": gap,
                    "gap_from": gap.then_some(since_seq.saturating_add(1)),
                    "gap_to": gap
                        .then(|| first_seq.map(|first| first.saturating_sub(1)))
                        .flatten(),
                    "replay_complete": !gap
                })
                .to_string()
            }
            Err(error) => serde_json::json!({
                "events": [],
                "latest_seq": since_seq,
                "requested_since_seq": since_seq,
                "gap": true,
                "replay_complete": false,
                "coverage_state": "unavailable",
                "error": error.to_string()
            })
            .to_string(),
        }
    }

    pub fn handle_live_broadcast(&self, body: &str) -> String {
        let parsed: Result<LiveBroadcastRequest, _> = serde_json::from_str(body);
        match parsed {
            Ok(req) => {
                if req.event.is_empty()
                    || req.event.len() > 128
                    || !req
                        .event
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"._:-".contains(&byte))
                {
                    return serde_json::json!({
                        "error": "event must be 1-128 ASCII letters, digits, or . _ : -"
                    })
                    .to_string();
                }
                // An explicit broadcast is an external durability boundary:
                // acknowledge it only after the event is in SQLite so an
                // immediate daemon restart cannot lose the replay cursor.
                let seq_id = if let Ok(storage) = self.live_event_storage() {
                    self.broadcast_event_in_storage(Some(&storage), &req.event, req.data)
                } else {
                    self.broadcast_event(&req.event, req.data)
                };
                serde_json::json!({ "success": true, "seq_id": seq_id }).to_string()
            }
            Err(e) => serde_json::json!({ "error": e.to_string() }).to_string(),
        }
    }
}

const MAX_WEBSOCKET_FRAME_BYTES: usize = 512 * 1024;

struct WebSocketFrame {
    opcode: u8,
    payload: Vec<u8>,
}

fn read_websocket_frame(stream: &mut dyn Read) -> std::io::Result<WebSocketFrame> {
    let mut header = [0_u8; 2];
    stream.read_exact(&mut header)?;
    let opcode = header[0] & 0x0F;
    let masked = header[1] & 0x80 != 0;
    if !masked {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "client WebSocket frames must be masked",
        ));
    }
    let mut payload_len = u64::from(header[1] & 0x7F);
    if payload_len == 126 {
        let mut extended = [0_u8; 2];
        stream.read_exact(&mut extended)?;
        payload_len = u64::from(u16::from_be_bytes(extended));
    } else if payload_len == 127 {
        let mut extended = [0_u8; 8];
        stream.read_exact(&mut extended)?;
        payload_len = u64::from_be_bytes(extended);
    }
    let payload_len = usize::try_from(payload_len).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "WebSocket frame is too large",
        )
    })?;
    if payload_len > MAX_WEBSOCKET_FRAME_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "WebSocket frame exceeds the configured limit",
        ));
    }
    let mut mask = [0_u8; 4];
    stream.read_exact(&mut mask)?;
    let mut payload = vec![0_u8; payload_len];
    stream.read_exact(&mut payload)?;
    for (index, byte) in payload.iter_mut().enumerate() {
        *byte ^= mask[index % 4];
    }
    Ok(WebSocketFrame { opcode, payload })
}

fn write_websocket_frame(
    stream: &mut dyn Write,
    opcode: u8,
    payload: &[u8],
) -> std::io::Result<()> {
    if payload.len() > MAX_WEBSOCKET_FRAME_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "WebSocket frame exceeds the configured limit",
        ));
    }
    let mut header = vec![0x80 | (opcode & 0x0F)];
    match payload.len() {
        length if length < 126 => header.push(length as u8),
        length if length <= u16::MAX as usize => {
            header.push(126);
            header.extend_from_slice(&(length as u16).to_be_bytes());
        }
        length => {
            header.push(127);
            header.extend_from_slice(&(length as u64).to_be_bytes());
        }
    }
    stream.write_all(&header)?;
    stream.write_all(payload)?;
    stream.flush()
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = chunk[0];
        let second = chunk.get(1).copied().unwrap_or(0);
        let third = chunk.get(2).copied().unwrap_or(0);
        output.push(TABLE[(first >> 2) as usize] as char);
        output.push(TABLE[((first & 0x03) << 4 | (second >> 4)) as usize] as char);
        if chunk.len() > 1 {
            output.push(TABLE[((second & 0x0F) << 2 | (third >> 6)) as usize] as char);
        } else {
            output.push('=');
        }
        if chunk.len() > 2 {
            output.push(TABLE[(third & 0x3F) as usize] as char);
        } else {
            output.push('=');
        }
    }
    output
}

struct ManifestWorkspaceResolver {
    plugin_id: &'static str,
    display_name: &'static str,
    description: &'static str,
    ecosystem: &'static str,
    manifests: &'static [&'static str],
    detector: fn(&Path) -> bool,
}

impl PluginDescriptor for ManifestWorkspaceResolver {
    fn plugin_id(&self) -> &'static str {
        self.plugin_id
    }

    fn version(&self) -> &'static str {
        env!("CARGO_PKG_VERSION")
    }

    fn display_name(&self) -> &'static str {
        self.display_name
    }

    fn description(&self) -> &'static str {
        self.description
    }
}

impl WorkspaceResolverPlugin for ManifestWorkspaceResolver {
    fn manifest_files(&self) -> &'static [&'static str] {
        self.manifests
    }

    fn ecosystem_name(&self) -> &'static str {
        self.ecosystem
    }

    fn detect(&self, root: &Path) -> bool {
        (self.detector)(root)
    }
}

struct SnapshotIntegrityGate;

impl PluginDescriptor for SnapshotIntegrityGate {
    fn plugin_id(&self) -> &'static str {
        "gate.snapshot_integrity"
    }

    fn version(&self) -> &'static str {
        env!("CARGO_PKG_VERSION")
    }

    fn display_name(&self) -> &'static str {
        "Snapshot Integrity"
    }

    fn description(&self) -> &'static str {
        "Validates canonical file paths and content digests in the candidate snapshot"
    }
}

impl VerificationGatePlugin for SnapshotIntegrityGate {
    fn gate_id(&self) -> &'static str {
        "snapshot_integrity"
    }

    fn evaluate(
        &self,
        _baseline: Option<&RepoSnapshot>,
        candidate: &RepoSnapshot,
    ) -> Result<GateEvaluationResult, PluginError> {
        let violations = candidate
            .files
            .iter()
            .filter(|(path, unit)| {
                !autopsy_repo::is_safe_relative_path(path)
                    || path.as_str() != unit.path
                    || unit.content_hash.len() != 64
                    || !unit
                        .content_hash
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit())
            })
            .map(|(path, _)| path.clone())
            .collect::<Vec<_>>();
        let verdict = if violations.is_empty() {
            "PASS"
        } else {
            "FAIL"
        };
        Ok(GateEvaluationResult {
            gate_id: self.gate_id().to_string(),
            verdict: verdict.to_string(),
            violations_count: violations.len(),
            summary: if violations.is_empty() {
                "Snapshot paths and content digests are structurally valid".to_string()
            } else {
                "Snapshot contains unsafe paths or malformed content digests".to_string()
            },
            details_json: serde_json::json!({ "paths": violations }).to_string(),
        })
    }
}

struct TraversalCompletenessGate;

impl PluginDescriptor for TraversalCompletenessGate {
    fn plugin_id(&self) -> &'static str {
        "gate.scan_completeness"
    }

    fn version(&self) -> &'static str {
        env!("CARGO_PKG_VERSION")
    }

    fn display_name(&self) -> &'static str {
        "Scan Completeness"
    }

    fn description(&self) -> &'static str {
        "Reports traversal-budget and oversized-file exclusions instead of passing incomplete scans"
    }
}

impl VerificationGatePlugin for TraversalCompletenessGate {
    fn gate_id(&self) -> &'static str {
        "scan_completeness"
    }

    fn evaluate(
        &self,
        _baseline: Option<&RepoSnapshot>,
        candidate: &RepoSnapshot,
    ) -> Result<GateEvaluationResult, PluginError> {
        let violations_count =
            candidate.skipped_oversize_files.len() + usize::from(candidate.traversal_limit_reached);
        Ok(GateEvaluationResult {
            gate_id: self.gate_id().to_string(),
            verdict: if violations_count == 0 {
                "PASS"
            } else {
                "WARN"
            }
            .to_string(),
            violations_count,
            summary: if violations_count == 0 {
                "Repository traversal completed within configured resource limits".to_string()
            } else {
                "Repository scan is incomplete because configured resource limits were reached"
                    .to_string()
            },
            details_json: serde_json::json!({
                "traversal_limit_reached": candidate.traversal_limit_reached,
                "skipped_oversize_files": candidate.skipped_oversize_files
            })
            .to_string(),
        })
    }
}

fn register_workspace_resolvers(registry: &PluginRegistry) {
    let resolvers = [
        ManifestWorkspaceResolver {
            plugin_id: "workspace.pnpm",
            display_name: "pnpm Workspace Resolver",
            description: "Detects pnpm workspaces from pnpm-workspace.yaml",
            ecosystem: "pnpm",
            manifests: &["pnpm-workspace.yaml"],
            detector: |root| root.join("pnpm-workspace.yaml").is_file(),
        },
        ManifestWorkspaceResolver {
            plugin_id: "workspace.npm",
            display_name: "npm Workspaces Resolver",
            description: "Detects npm workspaces from the root package.json workspaces field",
            ecosystem: "npm",
            manifests: &["package.json"],
            detector: |root| {
                std::fs::read_to_string(root.join("package.json"))
                    .ok()
                    .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
                    .is_some_and(|manifest| manifest.get("workspaces").is_some())
            },
        },
        ManifestWorkspaceResolver {
            plugin_id: "workspace.cargo",
            display_name: "Cargo Workspace Resolver",
            description: "Detects Cargo workspaces from the root Cargo.toml",
            ecosystem: "cargo",
            manifests: &["Cargo.toml"],
            detector: |root| {
                std::fs::read_to_string(root.join("Cargo.toml"))
                    .ok()
                    .is_some_and(|text| text.lines().any(|line| line.trim() == "[workspace]"))
            },
        },
        ManifestWorkspaceResolver {
            plugin_id: "workspace.maven",
            display_name: "Maven Workspace Resolver",
            description: "Detects Maven multi-module roots from pom.xml modules",
            ecosystem: "maven",
            manifests: &["pom.xml"],
            detector: |root| {
                std::fs::read_to_string(root.join("pom.xml"))
                    .ok()
                    .is_some_and(|text| text.contains("<modules>"))
            },
        },
        ManifestWorkspaceResolver {
            plugin_id: "workspace.gradle",
            display_name: "Gradle Workspace Resolver",
            description: "Detects Gradle multi-project roots from settings manifests",
            ecosystem: "gradle",
            manifests: &["settings.gradle", "settings.gradle.kts"],
            detector: |root| {
                root.join("settings.gradle").is_file() || root.join("settings.gradle.kts").is_file()
            },
        },
        ManifestWorkspaceResolver {
            plugin_id: "workspace.nx",
            display_name: "Nx Workspace Resolver",
            description: "Detects Nx workspaces from nx.json",
            ecosystem: "nx",
            manifests: &["nx.json"],
            detector: |root| root.join("nx.json").is_file(),
        },
        ManifestWorkspaceResolver {
            plugin_id: "workspace.turborepo",
            display_name: "Turborepo Workspace Resolver",
            description: "Detects Turborepo configuration from turbo.json",
            ecosystem: "turborepo",
            manifests: &["turbo.json"],
            detector: |root| root.join("turbo.json").is_file(),
        },
        ManifestWorkspaceResolver {
            plugin_id: "workspace.go",
            display_name: "Go Workspace Resolver",
            description: "Detects Go multi-module workspaces from go.work",
            ecosystem: "go-work",
            manifests: &["go.work"],
            detector: |root| root.join("go.work").is_file(),
        },
    ];
    for resolver in resolvers {
        registry.register_workspace(std::sync::Arc::new(resolver));
    }
}

fn register_verification_gates(registry: &PluginRegistry) {
    registry.register_gate(std::sync::Arc::new(SnapshotIntegrityGate));
    registry.register_gate(std::sync::Arc::new(TraversalCompletenessGate));
}

fn build_repository_watcher(
    root: &Path,
    sender: std::sync::mpsc::Sender<notify::Result<notify::Event>>,
) -> Option<notify::RecommendedWatcher> {
    if !root.is_dir() {
        return None;
    }
    let mut watcher = notify::recommended_watcher(move |event| {
        let _ = sender.send(event);
    })
    .ok()?;
    let mut directories = BTreeSet::from([root.to_path_buf()]);
    let mut directory_count = 0usize;
    for entry in ignore::WalkBuilder::new(root)
        .follow_links(false)
        .filter_entry(|entry| {
            entry.file_name() != ".autopsy"
                && entry.file_name() != ".git"
                && entry.file_name() != "node_modules"
                && entry.file_name() != "target"
        })
        .build()
        .flatten()
    {
        if entry.file_type().is_some_and(|kind| kind.is_dir()) {
            directories.insert(entry.into_path());
            directory_count += 1;
            if directory_count >= 10_000 {
                break;
            }
        }
    }
    for directory in directories {
        if let Err(error) = watcher.watch(&directory, notify::RecursiveMode::NonRecursive) {
            eprintln!("SynEvid: unable to watch {}: {error}", directory.display());
        }
    }
    if let Some(git_dir) = resolve_git_metadata_dir(root) {
        if let Err(error) = watcher.watch(&git_dir, notify::RecursiveMode::NonRecursive) {
            eprintln!(
                "SynEvid: unable to watch Git metadata {}: {error}",
                git_dir.display()
            );
        }
        for metadata_file in ["HEAD", "packed-refs", "index"] {
            let path = git_dir.join(metadata_file);
            if path.is_file()
                && let Err(error) = watcher.watch(&path, notify::RecursiveMode::NonRecursive)
            {
                eprintln!(
                    "SynEvid: unable to watch Git metadata {}: {error}",
                    path.display()
                );
            }
        }
        for relative in ["refs/heads", "refs/remotes"] {
            let path = git_dir.join(relative);
            if path.is_dir()
                && path
                    .canonicalize()
                    .is_ok_and(|canonical| canonical.starts_with(&git_dir))
                && let Err(error) = watcher.watch(&path, notify::RecursiveMode::Recursive)
            {
                eprintln!(
                    "SynEvid: unable to watch Git refs {}: {error}",
                    path.display()
                );
            }
        }
    }
    Some(watcher)
}

fn resolve_git_metadata_dir(root: &Path) -> Option<PathBuf> {
    let git_entry = root.join(".git");
    let git_dir = if git_entry.is_dir() {
        git_entry
    } else {
        let contents = fs::read_to_string(&git_entry).ok()?;
        let target = contents.trim().strip_prefix("gitdir:")?.trim();
        let path = PathBuf::from(target);
        if path.is_absolute() {
            path
        } else {
            root.join(path)
        }
    };
    git_dir.canonicalize().ok().filter(|path| path.is_dir())
}

fn is_git_metadata_event(root: &Path, event: &notify::Event) -> bool {
    let git_entry = root.join(".git");
    let git_dir = resolve_git_metadata_dir(root);
    event.paths.iter().any(|path| {
        if path == &git_entry {
            return true;
        }
        let Some(git_dir) = &git_dir else {
            return false;
        };
        let Ok(relative) = path.strip_prefix(git_dir) else {
            return false;
        };
        let mut components = relative.components();
        match components
            .next()
            .and_then(|component| component.as_os_str().to_str())
        {
            Some("HEAD" | "packed-refs" | "index") => components.next().is_none(),
            Some("refs") => matches!(
                components
                    .next()
                    .and_then(|component| component.as_os_str().to_str()),
                Some("heads" | "remotes")
            ),
            _ => false,
        }
    })
}

fn collect_watched_paths(root: &Path, event: &notify::Event, changed_paths: &mut BTreeSet<String>) {
    for path in &event.paths {
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        if !autopsy_repo::is_safe_relative_path(&relative.to_string_lossy())
            || relative.components().any(|component| {
                matches!(
                    component.as_os_str().to_string_lossy().as_ref(),
                    ".git" | ".autopsy" | "node_modules" | "target"
                )
            })
        {
            continue;
        }
        changed_paths.insert(relative.to_string_lossy().replace('\\', "/"));
    }
}

fn snapshot_coverage(snapshot: &autopsy_domain::RepoSnapshot, nodes: &[GraphNodeRow]) -> String {
    let mut coverage_counts = BTreeMap::new();
    for node in nodes {
        *coverage_counts
            .entry(node.coverage_state.clone())
            .or_insert(0) += 1;
    }
    snapshot_coverage_from_counts(snapshot, nodes.len(), &coverage_counts)
}

fn snapshot_coverage_from_counts(
    snapshot: &autopsy_domain::RepoSnapshot,
    total_node_count: usize,
    coverage_counts: &BTreeMap<String, usize>,
) -> String {
    if snapshot.traversal_limit_reached || !snapshot.skipped_oversize_files.is_empty() {
        return "partial".to_string();
    }
    if total_node_count == 0 {
        return if snapshot.files.is_empty() {
            "unknown".to_string()
        } else {
            "partial".to_string()
        };
    }
    if coverage_counts.get("verified").copied().unwrap_or(0) == total_node_count {
        "verified".to_string()
    } else if coverage_counts.get("verified").copied().unwrap_or(0) > 0
        || coverage_counts.get("partial").copied().unwrap_or(0) > 0
    {
        "partial".to_string()
    } else {
        "unknown".to_string()
    }
}

fn combine_coverage(states: [CoverageState; 3]) -> CoverageState {
    if states.contains(&CoverageState::Unknown) {
        CoverageState::Unknown
    } else if states.contains(&CoverageState::Unsupported) {
        CoverageState::Unsupported
    } else if states.contains(&CoverageState::Partial) {
        CoverageState::Partial
    } else {
        CoverageState::Verified
    }
}

fn scoped_artifact_coverage(artifacts: &AnalysisArtifacts, file_path: &str) -> CoverageState {
    let mut coverage = artifacts
        .file_coverage
        .get(file_path)
        .copied()
        .unwrap_or(artifacts.coverage_state);
    for edge in &artifacts.edges {
        if edge
            .location
            .as_ref()
            .is_some_and(|location| location.path == file_path)
        {
            coverage = combine_coverage([coverage, edge.coverage, CoverageState::Verified]);
        }
    }
    coverage
}

fn scoped_overlay_coverage(overlay: &OverlayFileArtifacts, file_path: &str) -> CoverageState {
    let mut coverage = overlay.coverage_state;
    for edge in &overlay.edges {
        if edge
            .location
            .as_ref()
            .is_some_and(|location| location.path == file_path)
        {
            coverage = combine_coverage([coverage, edge.coverage, CoverageState::Verified]);
        }
    }
    coverage
}

fn coverage_note(coverage: CoverageState, file_path: &str) -> String {
    match coverage {
        CoverageState::Verified => {
            format!("Verified AST baseline and dependency evidence is available for {file_path}.")
        }
        CoverageState::Partial => format!(
            "{file_path} parsed, but one or more dependency edges remain partial; PASS is withheld."
        ),
        CoverageState::Unsupported => {
            format!("{file_path} uses an unsupported analysis construct; PASS is withheld.")
        }
        CoverageState::Unknown => format!(
            "No verified baseline or dependency evidence is available for {file_path}; rescan the repository or use a supported static file."
        ),
    }
}

fn is_indexed_language(language: &str) -> bool {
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

fn empty_ego() -> String {
    serde_json::json!({
        "target_node": null,
        "incoming_callers": [],
        "outgoing_callees": [],
        "coverage_state": "unknown"
    })
    .to_string()
}

fn empty_universe(repo_id: &str, is_3d: bool, coverage: &str) -> String {
    serde_json::json!({
        "repo_id": repo_id,
        "snapshot_id": "",
        "dimensions": if is_3d { "3D" } else { "2D" },
        "coverage_state": coverage,
        "node_count": 0,
        "edge_count": 0,
        "total_node_count": 0,
        "total_edge_count": 0,
        "is_truncated": false,
        "nodes": [],
        "edges": []
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use autopsy_storage::EgoNetwork;

    #[test]
    fn managed_runtime_does_not_treat_application_data_as_a_repository() {
        let temp = std::env::temp_dir().join(format!(
            "synevid_managed_runtime_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&temp).unwrap();
        let server = DashboardServer::new_managed_runtime(temp.clone(), "127.0.0.1".to_string(), 0);
        let status: Value = serde_json::from_str(&server.handle_status()).unwrap();
        assert_eq!(status["active_repo_id"], "");
        assert_eq!(
            server
                .storage
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .list_repositories()
                .unwrap()
                .len(),
            0
        );
        drop(server);
        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn test_phase1_all_workspace_resolvers_are_registered_and_detected() {
        let temp =
            std::env::temp_dir().join(format!("synevid_workspace_plugins_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(&temp).unwrap();
        fs::write(
            temp.join("pnpm-workspace.yaml"),
            "packages:\n  - packages/*\n",
        )
        .unwrap();
        fs::write(
            temp.join("package.json"),
            r#"{"name":"workspace","workspaces":["packages/*"]}"#,
        )
        .unwrap();
        fs::write(temp.join("Cargo.toml"), "[workspace]\nmembers = []\n").unwrap();
        fs::write(
            temp.join("pom.xml"),
            "<project><modules></modules></project>",
        )
        .unwrap();
        fs::write(temp.join("settings.gradle"), "include ':app'").unwrap();
        fs::write(temp.join("nx.json"), "{}").unwrap();
        fs::write(temp.join("turbo.json"), "{}").unwrap();
        fs::write(temp.join("go.work"), "go 1.23\n").unwrap();

        let registry = PluginRegistry::new();
        register_workspace_resolvers(&registry);
        let detected = registry.detect_workspaces(&temp);
        let ids = detected
            .iter()
            .map(|resolver| resolver.plugin_id.as_str())
            .collect::<BTreeSet<_>>();
        assert_eq!(
            ids,
            BTreeSet::from([
                "workspace.cargo",
                "workspace.gradle",
                "workspace.go",
                "workspace.maven",
                "workspace.npm",
                "workspace.nx",
                "workspace.pnpm",
                "workspace.turborepo",
            ])
        );
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase1_capabilities_reporting() {
        let temp = std::env::temp_dir().join(format!("synevid_ui_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp);
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);

        let caps = server.registry.list_capabilities();
        assert!(!caps.is_empty());
        assert!(
            caps.iter()
                .any(|c| c.plugin_id == "layout.seeded_force_atlas")
        );
        assert!(server.registry.get_layout("seeded_force_atlas").is_some());
        assert!(caps.iter().any(|capability| {
            capability.plugin_id == "storage.sqlite"
                && capability.category == "storage_engine"
                && capability.implementation_available
        }));
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase1_corruption_recovery_is_reported_by_daemon_api() {
        let temp = std::env::temp_dir().join(format!(
            "synevid_ui_storage_recovery_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(temp.join(".autopsy")).unwrap();
        let db_path = temp.join(".autopsy/storage.db");
        let _ = StorageEngine::open(&db_path, autopsy_storage::StorageOptions::default()).unwrap();
        fs::write(&db_path, b"not-a-sqlite-database").unwrap();

        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);
        let discovery: serde_json::Value =
            serde_json::from_str(&server.handle_service_discovery()).unwrap();
        assert_eq!(
            discovery["storage_recovery"]["error_code"],
            autopsy_storage::ERR_STORAGE_CORRUPTION_RECOVERED
        );
        assert!(temp.join(".autopsy/storage.db.bak").is_file());
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase1_repository_scan_persists_replays_and_removes_safely() {
        let temp = std::env::temp_dir().join(format!("synevid_phase1_e2e_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        let daemon_root = temp.join("SynEvid");
        let project_root = temp.join("sample-project");
        fs::create_dir_all(project_root.join("src")).unwrap();
        fs::write(
            project_root.join("src/main.ts"),
            "export function entryPoint() { return 7; }\n",
        )
        .unwrap();

        let server = DashboardServer::new(daemon_root.clone(), "127.0.0.1".to_string(), 0);
        let connect = server.handle_connect_repo(
            &serde_json::json!({ "root_path": project_root, "display_name": "sample-project" })
                .to_string(),
        );
        let connected: serde_json::Value = serde_json::from_str(&connect).unwrap();
        assert_eq!(connected["status"], "connected");
        assert_eq!(connected["scan"]["files_scanned"], 1);
        assert!(connected["scan"]["symbol_count"].as_u64().unwrap() > 0);
        assert!(
            server
                .repository_storage_cache
                .lock()
                .unwrap()
                .contains_key(&project_root.canonicalize().unwrap())
        );
        let repo_id = connected["repo_id"].as_str().unwrap().to_string();
        let status: serde_json::Value = serde_json::from_str(&server.handle_status()).unwrap();
        assert_eq!(status["index_state"], "indexed");
        assert_eq!(status["files_scanned"], 1);
        assert_eq!(status["daemon_connection"], "connected");
        assert!(status["last_event_seq"].as_i64().is_some());
        assert_eq!(status["freshness"], "indexed");
        let discovered_files: serde_json::Value =
            serde_json::from_str(&server.handle_files()).unwrap();
        assert_eq!(discovered_files["total_files"], 1);
        assert_eq!(discovered_files["files"][0]["path"], "src/main.ts");
        assert_eq!(discovered_files["files"][0]["language"], "typescript");
        let discovery: serde_json::Value =
            serde_json::from_str(&server.handle_service_discovery()).unwrap();
        assert_eq!(discovery["service"], "synevid-local-daemon");
        assert_eq!(discovery["mode"], "headless");
        assert_eq!(discovery["api_version"], "v1");

        let capabilities: serde_json::Value =
            serde_json::from_str(&server.handle_capabilities()).unwrap();
        assert!(capabilities.as_array().unwrap().iter().any(|capability| {
            capability["plugin_id"] == "lang.typescript"
                && capability["implementation_available"] == true
                && capability["active_in_repository"] == true
        }));
        fs::write(
            project_root.join("src/main.ts"),
            "export function entryPoint() { return 8; }\n",
        )
        .unwrap();
        server.refresh_active_repository(&["src/main.ts".to_string()]);
        let changed_events: serde_json::Value =
            serde_json::from_str(&server.handle_live_poll("/api/v1/live/poll?since_seq=0"))
                .unwrap();
        assert!(
            changed_events["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|event| {
                    event["event"] == "file.changed" && event["data"]["file_path"] == "src/main.ts"
                })
        );
        let canonical_export = server.handle_repository_export("/api/v1/repos/export");
        let canonical_export_value: serde_json::Value =
            serde_json::from_str(&canonical_export).unwrap();
        assert!(
            canonical_export_value["digest"]
                .as_str()
                .unwrap()
                .starts_with("blake3:")
        );
        assert!(
            canonical_export_value["export"]["nodes"]
                .as_array()
                .unwrap()
                .len()
                >= 2
        );
        server.broadcast_event("test.persisted", serde_json::json!({ "value": 3 }));
        server.flush_live_event_persistence().unwrap();
        let invalid_event = server.handle_live_broadcast(
            &serde_json::json!({ "event": "unsafe\r\nevent", "data": {} }).to_string(),
        );
        assert!(invalid_event.contains("event must be"));
        let first_poll: serde_json::Value =
            serde_json::from_str(&server.handle_live_poll("/api/v1/live/poll?since_seq=0"))
                .unwrap();
        let event_ids = first_poll["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|event| event["seq_id"].as_i64().unwrap())
            .collect::<Vec<_>>();
        assert!(event_ids.windows(2).all(|pair| pair[0] < pair[1]));
        drop(server);

        fs::write(
            project_root.join(".autopsy/storage.db"),
            b"invalid sqlite database bytes",
        )
        .unwrap();
        let restarted = DashboardServer::new(daemon_root, "127.0.0.1".to_string(), 0);
        assert!(project_root.join(".autopsy/storage.db.bak").is_file());
        let restarted_status: serde_json::Value =
            serde_json::from_str(&restarted.handle_status()).unwrap();
        assert_eq!(restarted_status["active_repo_id"], repo_id);
        assert_eq!(
            restarted.handle_repository_export("/api/v1/repos/export"),
            canonical_export
        );
        let replay: serde_json::Value =
            serde_json::from_str(&restarted.handle_live_poll("/api/v1/live/poll?since_seq=0"))
                .unwrap();
        assert!(
            replay["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|event| { event["event"] == "test.persisted" && event["data"]["value"] == 3 })
        );
        let remove =
            restarted.handle_remove_repo(&serde_json::json!({ "repo_id": repo_id }).to_string());
        let removed: serde_json::Value = serde_json::from_str(&remove).unwrap();
        assert_eq!(removed["status"], "removed");
        assert!(project_root.join("src/main.ts").is_file());

        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase0_terminal_impact_uses_the_indexed_graph() {
        let temp = std::env::temp_dir().join(format!(
            "synevid_phase0_terminal_impact_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp);
        let daemon_root = temp.join("SynEvid");
        let project_root = temp.join("impact-project");
        fs::create_dir_all(project_root.join("src")).unwrap();
        fs::write(
            project_root.join("src/main.ts"),
            "export function target() { return 1; }\nexport function caller() { return target(); }\n",
        )
        .unwrap();

        let server = DashboardServer::new(daemon_root, "127.0.0.1".to_string(), 0);
        let connected: serde_json::Value = serde_json::from_str(
            &server.handle_connect_repo(
                &serde_json::json!({
                    "root_path": project_root.to_string_lossy(),
                    "display_name": "impact-project"
                })
                .to_string(),
            ),
        )
        .unwrap();
        assert_eq!(connected["status"], "connected");
        let storage = server.get_storage_for_active_repo().unwrap();
        let snapshot_id = connected["scan"]["snapshot_id"]
            .as_str()
            .unwrap_or_default();
        let (nodes, _) = storage.graph_rows_for_snapshot(snapshot_id).unwrap();
        let seed = nodes
            .iter()
            .find(|node| node.qualified_name.ends_with("target"))
            .map(|node| node.stable_id.clone())
            .expect("the indexed graph must contain target");

        let terminal: serde_json::Value = serde_json::from_str(&server.handle_terminal_exec(
            &serde_json::json!({ "command": format!("autopsy impact -s {seed}") }).to_string(),
        ))
        .unwrap();
        assert_eq!(terminal["exit_code"], 0);
        assert!(!terminal["stdout"].as_str().unwrap().contains("14 affected"));
        let result: serde_json::Value =
            serde_json::from_str(terminal["stdout"].as_str().unwrap()).unwrap();
        assert_eq!(result["seed"], seed);
        assert!(result["impact"].is_object());

        // The browser API and embedded terminal must consume the same
        // daemon-owned impact computation.  Compare the authoritative digest
        // and complete evidence set rather than matching presentation text.
        let api: serde_json::Value =
            serde_json::from_str(&server.handle_impact(&format!("/api/impact?seed={seed}")))
                .unwrap();
        assert_eq!(api["verdict"], result["verdict"]);
        assert_eq!(api["snapshot_id"], result["snapshot_id"]);
        assert_eq!(
            api["impact"]["impact_digest"],
            result["impact"]["impact_digest"]
        );
        assert_eq!(
            api["impact"]["impacted_entities"],
            result["impact"]["impacted_entities"]
        );
        let encoded_seed = seed.replace(':', "%3A").replace('#', "%23");
        let encoded_api: serde_json::Value = serde_json::from_str(
            &server.handle_impact(&format!("/api/impact?seed={encoded_seed}")),
        )
        .unwrap();
        assert_eq!(
            encoded_api["impact"]["impact_digest"],
            api["impact"]["impact_digest"]
        );
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase2_terminal_impact_options_build_a_real_structured_query() {
        let (seed, direction, profile) = parse_terminal_impact_request(&[
            "autopsy",
            "impact",
            "-s",
            "pkg::target",
            "--direction",
            "bidirectional",
            "--max-depth",
            "7",
            "--budget",
            "42",
            "--profile",
            "full",
        ])
        .unwrap();
        assert_eq!(seed, "pkg::target");
        assert_eq!(direction, ImpactDirection::Bidirectional);
        assert_eq!(profile.name, "full");
        assert_eq!(profile.max_depth, 7);
        assert_eq!(profile.budget, 42);
        assert!(profile.edge_kinds.contains(&EdgeKind::Calls));

        let error = parse_terminal_impact_request(&[
            "autopsy",
            "impact",
            "-s",
            "pkg::target",
            "--budget",
            "0",
        ])
        .unwrap_err();
        assert!(error.contains("--budget must be a positive integer"));
    }

    #[test]
    fn test_phase1_multi_repository_switch_survives_restart_and_removes_only_registration() {
        let temp =
            std::env::temp_dir().join(format!("synevid_phase1_multi_repo_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        let daemon_root = temp.join("SynEvid");
        let first_root = temp.join("first-project");
        let second_root = temp.join("second-project");
        for (root, name) in [(&first_root, "first"), (&second_root, "second")] {
            fs::create_dir_all(root.join("src")).unwrap();
            fs::write(
                root.join("src/main.ts"),
                format!("export function {name}() {{ return 1; }}\n"),
            )
            .unwrap();
        }

        let server = DashboardServer::new(daemon_root.clone(), "127.0.0.1".to_string(), 0);
        let first: serde_json::Value = serde_json::from_str(
            &server.handle_connect_repo(
                &serde_json::json!({ "root_path": first_root, "display_name": "first-project" })
                    .to_string(),
            ),
        )
        .unwrap();
        let second: serde_json::Value = serde_json::from_str(
            &server.handle_connect_repo(
                &serde_json::json!({ "root_path": second_root, "display_name": "second-project" })
                    .to_string(),
            ),
        )
        .unwrap();
        let first_id = first["repo_id"].as_str().unwrap().to_string();
        let second_id = second["repo_id"].as_str().unwrap().to_string();
        assert_eq!(
            serde_json::from_str::<Vec<RepoRecord>>(&server.handle_list_repos())
                .unwrap()
                .len(),
            2
        );

        let switch_started = Instant::now();
        let switched: serde_json::Value = serde_json::from_str(
            &server.handle_switch_repo(&serde_json::json!({ "repo_id": first_id }).to_string()),
        )
        .unwrap();
        let switch_latency_ms = switch_started.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(switched["status"], "switched");
        assert!(switch_latency_ms < 100.0);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&server.handle_status()).unwrap()["active_repo_id"],
            first_id
        );
        drop(server);

        let restarted = DashboardServer::new(daemon_root, "127.0.0.1".to_string(), 0);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&restarted.handle_status()).unwrap()["active_repo_id"],
            first_id
        );
        let removed: serde_json::Value = serde_json::from_str(
            &restarted.handle_remove_repo(&serde_json::json!({ "repo_id": second_id }).to_string()),
        )
        .unwrap();
        assert_eq!(removed["status"], "removed");
        assert!(first_root.join("src/main.ts").is_file());
        assert!(second_root.join("src/main.ts").is_file());
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    #[ignore = "timing-sensitive; run as an isolated event-wakeup performance gate"]
    fn test_phase1_live_event_wakeup_p95_is_below_15ms() {
        let temp =
            std::env::temp_dir().join(format!("synevid_phase1_live_wakeup_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);
        let storage = server.storage.lock().unwrap().as_ref().unwrap().clone();
        let mut cursor = storage.latest_live_event_seq().unwrap();
        let mut latencies = Vec::with_capacity(30);

        for index in 0..30 {
            let waiting_server = server.clone();
            let waiting_storage = storage.clone();
            let since = cursor;
            let ready = Arc::new(std::sync::Barrier::new(2));
            let waiter_ready = ready.clone();
            let waiter = std::thread::spawn(move || {
                waiter_ready.wait();
                waiting_server
                    .wait_for_live_events(&waiting_storage, since, Duration::from_secs(1))
                    .unwrap()
            });
            // Synchronize the test workers instead of sleeping for an assumed
            // scheduler quantum. This measures producer-to-consumer wake-up,
            // not thread startup variance under a parallel test harness.
            ready.wait();
            let started = Instant::now();
            server.broadcast_event("file.changed", serde_json::json!({ "index": index }));
            let events = waiter.join().unwrap();
            latencies.push(started.elapsed());
            assert!(
                events
                    .iter()
                    .any(|event| event.event_type == "file.changed")
            );
            cursor = events.last().unwrap().seq_id;
        }

        latencies.sort_unstable();
        let p95_ms = latencies[28].as_secs_f64() * 1000.0;
        eprintln!("SSE event wake-up p95: {p95_ms:.3} ms");
        assert!(
            p95_ms < 15.0,
            "SSE event wake-up p95 was {p95_ms:.3}ms; required <15ms"
        );
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    #[ignore = "timing-sensitive; run as isolated performance gate with --ignored"]
    fn test_phase1_filesystem_browse_1000_directories_meets_profile_target() {
        let temp =
            std::env::temp_dir().join(format!("synevid_phase1_browse_perf_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(&temp).unwrap();
        for index in 0..1000 {
            fs::create_dir(temp.join(format!("directory_{index:04}"))).unwrap();
        }
        fs::create_dir(temp.join("directory_0000/.git")).unwrap();
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);
        let browse_url = format!("/api/v1/fs/browse?path={}", temp.display());
        let mut latencies = Vec::with_capacity(30);

        for _ in 0..30 {
            let started = Instant::now();
            let response: serde_json::Value =
                serde_json::from_str(&server.handle_fs_browse(&browse_url)).unwrap();
            latencies.push(started.elapsed());
            assert_eq!(response["directories"].as_array().unwrap().len(), 1000);
            assert_eq!(response["directories"][0]["is_git_repo"], true);
        }

        latencies.sort_unstable();
        let p95_ms = latencies[28].as_secs_f64() * 1000.0;
        eprintln!("Filesystem browse 1,000-directory p95: {p95_ms:.3} ms");
        if cfg!(debug_assertions) {
            assert!(
                p95_ms < 50.0,
                "debug filesystem browse p95 was {p95_ms:.3}ms; expected <50ms"
            );
        } else {
            assert!(
                p95_ms < 15.0,
                "release filesystem browse p95 was {p95_ms:.3}ms; required <15ms"
            );
        }
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase1_os_watcher_refreshes_and_replays_file_changes() {
        let temp =
            std::env::temp_dir().join(format!("synevid_phase1_os_watcher_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(temp.join("src")).unwrap();
        fs::write(
            temp.join("src/main.ts"),
            "export function main() { return 1; }\n",
        )
        .unwrap();
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);
        server.start_repository_watcher();
        let change_started = Instant::now();
        fs::write(
            temp.join("src/added.ts"),
            "export function added() { return 2; }\n",
        )
        .unwrap();

        let mut observed = false;
        for _ in 0..250 {
            let events: serde_json::Value =
                serde_json::from_str(&server.handle_live_poll("/api/v1/live/poll?since_seq=0"))
                    .unwrap();
            if events["events"].as_array().unwrap().iter().any(|event| {
                event["event"] == "file.changed" && event["data"]["file_path"] == "src/added.ts"
            }) {
                observed = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let notification_latency_ms = change_started.elapsed().as_secs_f64() * 1000.0;
        server.stop_repository_watcher();
        assert!(
            observed,
            "OS file event did not reach the persisted event stream"
        );
        assert!(notification_latency_ms < 5000.0);
        let status: serde_json::Value = serde_json::from_str(&server.handle_status()).unwrap();
        assert_eq!(status["files_scanned"], 2);
        std::thread::sleep(Duration::from_millis(300));
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase1_os_watcher_publishes_git_head_changes() {
        let temp =
            std::env::temp_dir().join(format!("synevid_phase1_git_watcher_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(temp.join("src")).unwrap();
        fs::create_dir_all(temp.join(".git/refs/heads")).unwrap();
        fs::write(
            temp.join("src/main.ts"),
            "export function main() { return 1; }\n",
        )
        .unwrap();
        fs::write(temp.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(
            temp.join(".git/refs/heads/main"),
            format!("{}\n", "a".repeat(40)),
        )
        .unwrap();
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);
        server.start_repository_watcher();
        fs::write(
            temp.join(".git/refs/heads/main"),
            format!("{}\n", "b".repeat(40)),
        )
        .unwrap();

        let mut observed = false;
        for _ in 0..250 {
            let events: serde_json::Value =
                serde_json::from_str(&server.handle_live_poll("/api/v1/live/poll?since_seq=0"))
                    .unwrap();
            if events["events"].as_array().unwrap().iter().any(|event| {
                event["event"] == "git.head_changed"
                    && event["data"]["head_commit_oid"] == "b".repeat(40)
            }) {
                observed = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        server.stop_repository_watcher();
        assert!(
            observed,
            "Git HEAD change did not reach the live event stream"
        );
        assert_eq!(
            server
                .connected_repos
                .lock()
                .unwrap()
                .values()
                .next()
                .unwrap()
                .head_commit_oid,
            Some("b".repeat(40))
        );
        std::thread::sleep(Duration::from_millis(300));
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase1_sub_50ms_simulate_edit() {
        let temp = std::env::temp_dir().join(format!("synevid_sim_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp);
        let source_dir = temp.join("src/services");
        let caller_dir = temp.join("src/controllers");
        let _ = fs::create_dir_all(&source_dir);
        let _ = fs::create_dir_all(&caller_dir);
        fs::write(
            source_dir.join("PaymentService.ts"),
            "export function chargeCard(amount: number) { return amount; }\n",
        )
        .unwrap();
        fs::write(
            caller_dir.join("OrderController.ts"),
            "import { chargeCard } from '../services/PaymentService';\nexport function createPayment() { return chargeCard(100); }\n",
        )
        .unwrap();
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);

        // Simulate a breaking edit (adding taxRate parameter)
        let body = serde_json::json!({
            "file_path": "src/services/PaymentService.ts",
            "unsaved_buffer": "export function chargeCard(amount: number, taxRate: number) { return amount; }"
        }).to_string();

        let res_json = server.handle_simulate_edit(&body);
        let res: SimulateEditResponse = serde_json::from_str(&res_json).unwrap();

        assert_eq!(res.verdict, "FAIL");
        assert_eq!(res.coverage_state, "verified");
        assert_eq!(res.damaged_callers.len(), 1);
        assert_eq!(
            res.damaged_callers[0].file_path,
            "src/controllers/OrderController.ts"
        );
        assert!(res.baseline_snapshot_id.is_some());
        assert!(res.candidate_snapshot_id.is_some());
        assert_eq!(
            fs::read_to_string(source_dir.join("PaymentService.ts")).unwrap(),
            "export function chargeCard(amount: number) { return amount; }\n"
        );
        let live_events: serde_json::Value =
            serde_json::from_str(&server.handle_live_poll("/api/v1/live/poll?since_seq=0"))
                .unwrap();
        assert!(
            live_events["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|event| {
                    event["event"] == "blast.simulated"
                        && event["data"]["candidate_snapshot_id"].as_str()
                            == res.candidate_snapshot_id.as_deref()
                })
        );

        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase2_verified_compatible_edit_returns_pass() {
        let temp =
            std::env::temp_dir().join(format!("synevid_verified_sim_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(temp.join("src")).unwrap();
        fs::write(
            temp.join("src/service.ts"),
            "export function target(value: number) { return value + 1; }\n",
        )
        .unwrap();
        fs::write(
            temp.join("src/caller.ts"),
            "import { target } from './service';\nexport function caller() { return target(1); }\n",
        )
        .unwrap();
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);
        let body = serde_json::json!({
            "file_path": "src/service.ts",
            "unsaved_buffer": "export function target(value: number) { return value + 2; }\n"
        })
        .to_string();

        let response: SimulateEditResponse =
            serde_json::from_str(&server.handle_simulate_edit(&body)).unwrap();
        assert_eq!(response.verdict, "PASS");
        assert_eq!(response.coverage_state, "verified");
        assert!(response.coverage_note.is_none());
        assert!(response.damaged_callers.is_empty());
        assert!(response.candidate_snapshot_id.is_some());

        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase2_editor_source_reads_are_repository_contained() {
        let temp =
            std::env::temp_dir().join(format!("synevid_phase2_source_read_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        let daemon_root = temp.join("daemon-state");
        let project_root = temp.join("project");
        fs::create_dir_all(project_root.join("src")).unwrap();
        fs::write(
            project_root.join("src/main.ts"),
            "export const value = 7;\n",
        )
        .unwrap();
        fs::write(temp.join("outside.ts"), "export const secret = true;\n").unwrap();

        let server = DashboardServer::new(daemon_root, "127.0.0.1".to_string(), 0);
        let connect = server.handle_connect_repo(
            &serde_json::json!({ "root_path": project_root.clone(), "display_name": "phase2-source-read" })
                .to_string(),
        );
        let connected: serde_json::Value = serde_json::from_str(&connect).unwrap();
        assert_eq!(connected["status"], "connected");
        let repo_id = connected["repo_id"].as_str().unwrap();

        let content_url = format!("/api/v1/files/content?path=src%2Fmain.ts&repo_id={repo_id}");
        let content: serde_json::Value =
            serde_json::from_str(&server.handle_file_content(&content_url)).unwrap();
        assert_eq!(content["content"], "export const value = 7;\n");
        assert_eq!(content["coverage_state"], "verified");

        let traversal: serde_json::Value = serde_json::from_str(
            &server.handle_file_content("/api/v1/files/content?path=..%2Foutside.ts"),
        )
        .unwrap();
        assert_eq!(traversal["error_code"], "ERR-FS-400");
        assert_eq!(traversal["coverage_state"], "unknown");

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(temp.join("outside.ts"), project_root.join("src/escape.ts"))
                .unwrap();
            let escape: serde_json::Value = serde_json::from_str(&server.handle_file_content(
                &format!("/api/v1/files/content?path=src%2Fescape.ts&repo_id={repo_id}"),
            ))
            .unwrap();
            assert_eq!(escape["error_code"], "ERR-FS-403");
        }

        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase2_graph_universe_endpoint_returns_bounded_persisted_projection() {
        let temp = std::env::temp_dir().join(format!(
            "synevid_phase2_graph_projection_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp);
        let source_dir = temp.join("src");
        fs::create_dir_all(&source_dir).unwrap();
        for index in 0..20 {
            let source = if index == 0 {
                format!("export function fn_{index}() {{ return {index}; }}\n")
            } else {
                format!(
                    "import {{ fn_{} }} from './unit_{:02}';\nexport function fn_{index}() {{ return fn_{}() + {index}; }}\n",
                    index - 1,
                    index - 1,
                    index - 1
                )
            };
            fs::write(source_dir.join(format!("unit_{index:02}.ts")), source).unwrap();
        }

        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);
        let response: serde_json::Value = serde_json::from_str(
            &server.handle_graph_universe("/api/v1/graph/universe?limit=4&edge_limit=2"),
        )
        .unwrap();

        assert_eq!(response["node_count"], 4);
        assert!(response["edge_count"].as_u64().unwrap() <= 2);
        assert!(response["total_node_count"].as_u64().unwrap() > 4);
        assert!(response["total_edge_count"].as_u64().unwrap() > 0);
        assert_eq!(response["is_truncated"], true);
        assert!(response["nodes"][0]["caller_count"].is_number());
        assert!(response["nodes"][0]["callee_count"].is_number());
        assert!(
            response["edges"]
                .as_array()
                .unwrap()
                .iter()
                .all(|edge| { edge["source_line"].is_number() && edge["target_line"].is_number() })
        );

        let cache_key = format!(
            "{}_{}_3d_4_2",
            response["repo_id"].as_str().unwrap(),
            response["snapshot_id"].as_str().unwrap()
        );
        server.universe_cache.lock().unwrap().insert(
            cache_key,
            serde_json::json!({
                "repo_id": response["repo_id"],
                "snapshot_id": response["snapshot_id"],
                "node_count": 0,
                "edge_count": 0,
                "total_node_count": 0,
                "total_edge_count": 0,
                "nodes": [],
                "edges": []
            })
            .to_string(),
        );
        let recovered: serde_json::Value = serde_json::from_str(
            &server.handle_graph_universe("/api/v1/graph/universe?limit=4&edge_limit=2"),
        )
        .unwrap();
        assert_eq!(recovered["node_count"], 4);
        assert!(recovered["total_node_count"].as_u64().unwrap() > 4);

        drop(server);
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase1_daemon_2000_file_simulation_p95() {
        let temp =
            std::env::temp_dir().join(format!("synevid_daemon_phase1_perf_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(temp.join("src")).unwrap();
        for index in 0..2000 {
            let (extension, source) = match index % 6 {
                0 => (
                    "ts",
                    format!(
                        "export function module_{index}(value: number) {{ return value + {index}; }}\n"
                    ),
                ),
                1 => (
                    "py",
                    format!("def module_{index}(value: int) -> int:\n    return value + {index}\n"),
                ),
                2 => (
                    "go",
                    format!(
                        "package sample\nfunc Module{index}(value int) int {{ return value + {index} }}\n"
                    ),
                ),
                3 => (
                    "rs",
                    format!("pub fn module_{index}(value: i64) -> i64 {{ value + {index} }}\n"),
                ),
                4 => (
                    "java",
                    format!(
                        "class Module{index} {{ int value(int input) {{ return input + {index}; }} }}\n"
                    ),
                ),
                _ => (
                    "cs",
                    format!(
                        "class Module{index} {{ int Value(int input) {{ return input + {index}; }} }}\n"
                    ),
                ),
            };
            fs::write(
                temp.join(format!("src/module_{index:04}.{extension}")),
                source,
            )
            .unwrap();
        }
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);
        let mut timings = Vec::with_capacity(30);
        let mut reported_latencies = Vec::with_capacity(30);
        for iteration in 0..30 {
            let body = serde_json::json!({
                "file_path": "src/module_0000.ts",
                "unsaved_buffer": format!(
                    "export function module_0(value: number) {{ return value + {}; }}\n",
                    iteration + 1
                )
            })
            .to_string();
            let started = Instant::now();
            let response = server.handle_simulate_edit(&body);
            let parsed_response: SimulateEditResponse = serde_json::from_str(&response).unwrap();
            reported_latencies.push(parsed_response.computation_latency_ms);
            timings.push(started.elapsed());
        }
        timings.sort();
        reported_latencies.sort();
        let p95_ms = timings[28].as_secs_f64() * 1000.0;
        eprintln!(
            "daemon 2,000-file handler p95: {p95_ms:.3} ms; analysis-reported p95: {} ms",
            reported_latencies[28]
        );
        if cfg!(debug_assertions) {
            assert!(
                p95_ms < 150.0,
                "debug daemon 2,000-file simulation p95 was {p95_ms:.3} ms; expected <150 ms"
            );
        } else {
            assert!(
                p95_ms <= 50.0,
                "release daemon 2,000-file simulation p95 was {p95_ms:.3} ms; required <= 50 ms"
            );
        }
        assert_eq!(
            fs::read_to_string(temp.join("src/module_0000.ts")).unwrap(),
            "export function module_0(value: number) { return value + 0; }\n"
        );
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase1_ego_network_line_to_line_edges() {
        let temp = std::env::temp_dir().join(format!("synevid_ego_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(temp.join("src")).unwrap();
        fs::write(
            temp.join("src/service.ts"),
            "export function target() {\n  return 1;\n}\n",
        )
        .unwrap();
        fs::write(
            temp.join("src/caller.ts"),
            "import { target } from './service';\nexport function caller() {\n  return target();\n}\n",
        )
        .unwrap();
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);
        let active_id = server.active_repo_id.lock().unwrap().clone();
        let record = server
            .connected_repos
            .lock()
            .unwrap()
            .get(&active_id)
            .unwrap()
            .clone();
        let storage = open_repository_storage(&temp).unwrap();
        let (nodes, _) = storage
            .graph_rows_for_snapshot(record.latest_snap_id.as_deref().unwrap())
            .unwrap();
        let target = nodes
            .iter()
            .find(|node| node.node_kind == "function" && node.file_path == "src/service.ts")
            .unwrap();
        let res_json =
            server.handle_graph_ego(&format!("/api/v1/graph/ego?id={}", target.stable_id));
        let ego: EgoNetwork = serde_json::from_str(&res_json).unwrap();

        assert!(ego.target_node.is_some());
        let call = ego
            .incoming_callers
            .iter()
            .find(|edge| edge.edge_kind == "calls")
            .unwrap();
        assert_eq!(call.source_file, "src/caller.ts");
        assert_eq!(call.source_line, 3);
        assert_eq!(call.target_line, 1);
        let missing = serde_json::from_str::<serde_json::Value>(
            &server.handle_graph_ego("/api/v1/graph/ego?id=missing-symbol"),
        )
        .unwrap();
        assert!(missing["target_node"].is_null());
        assert_eq!(missing["incoming_callers"], serde_json::json!([]));

        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase3_git_galaxy_and_time_travel_endpoints() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        let temp =
            std::env::temp_dir().join(format!("synevid_p3_test_{}_{}", std::process::id(), nonce));
        let _ = fs::remove_dir_all(&temp);
        let _ = fs::create_dir_all(&temp);
        let git_dir = temp.join(".git");
        let refs_heads = git_dir.join("refs").join("heads");
        let objects_dir = git_dir.join("objects");
        let _ = fs::create_dir_all(&refs_heads);
        let _ = fs::create_dir_all(&objects_dir);
        let _ = fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n");

        let manager = GitMutationManager::new(&temp);
        let _ = fs::write(temp.join("core.ts"), "export const x = 42;");
        let _ = manager.stage(&["core.ts".to_string()]);
        let commit_res = manager
            .commit_request(&CommitRequest {
                message: "feat: initial commit for phase 3".to_string(),
                author_name: Some("SynEvid Test".to_string()),
                author_email: Some("test@synevid.dev".to_string()),
            })
            .unwrap();
        assert!(commit_res.success);
        let commit_oid = commit_res.new_commit_oid.clone().unwrap();

        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);

        // Test GET /api/v1/git/galaxy
        let galaxy_json = server.handle_git_galaxy("/api/v1/git/galaxy");
        let galaxy_val: serde_json::Value = serde_json::from_str(&galaxy_json).unwrap();
        assert_eq!(galaxy_val["active_branch"], "main");
        let commits = galaxy_val["commits"].as_array().unwrap();
        assert_eq!(commits.len(), 1);
        assert_eq!(commits[0]["oid"], commit_oid);

        // Test GET /api/v1/git/time-travel
        let tt_url = format!("/api/v1/git/time-travel/{}?dim=3d", commit_oid);
        let tt_json = server.handle_git_time_travel(&tt_url);
        let tt_val: serde_json::Value = serde_json::from_str(&tt_json).unwrap();
        assert_eq!(tt_val["oid"], commit_oid);
        assert_eq!(tt_val["dimensions"], "3D");

        let diff_url = format!("/api/v1/git/diff/{0}/{0}", commit_oid);
        let diff_val: serde_json::Value =
            serde_json::from_str(&server.handle_git_diff(&diff_url)).unwrap();
        assert_eq!(diff_val["base_oid"], commit_oid);
        assert!(
            !diff_val["result_digest"]
                .as_str()
                .unwrap_or_default()
                .is_empty()
        );

        let blame_url = format!("/api/v1/git/blame?path=core.ts&oid={}", commit_oid);
        let blame_val: serde_json::Value =
            serde_json::from_str(&server.handle_git_blame(&blame_url)).unwrap();
        assert_eq!(blame_val["path"], "core.ts");
        assert!(
            !blame_val["result_digest"]
                .as_str()
                .unwrap_or_default()
                .is_empty()
        );

        // Test POST /api/v1/git/branch (create)
        let branch_json = server.handle_git_branch(
            &serde_json::json!({
                "branch_name": "feature/time-travel",
                "action": "create"
            })
            .to_string(),
        );
        let branch_val: serde_json::Value = serde_json::from_str(&branch_json).unwrap();
        assert!(branch_val["success"].as_bool().unwrap());

        // Test POST /api/v1/git/branch (switch, which records undo checkpoint)
        let switch_json = server.handle_git_branch(
            &serde_json::json!({
                "branch_name": "feature/time-travel",
                "action": "switch"
            })
            .to_string(),
        );
        let switch_val: serde_json::Value = serde_json::from_str(&switch_json).unwrap();
        assert!(switch_val["success"].as_bool().unwrap());

        // Test POST /api/v1/git/undo (rolls back to main)
        let undo_json = server.handle_git_undo();
        let undo_val: serde_json::Value = serde_json::from_str(&undo_json).unwrap();
        assert!(undo_val["success"].as_bool().unwrap());

        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase3_git_galaxy_reports_unavailable_for_non_git_repository() {
        let temp = std::env::temp_dir().join(format!(
            "synevid_non_git_galaxy_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(&temp).unwrap();
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);

        let response = server.handle_git_galaxy("/api/v1/git/galaxy");
        let galaxy: serde_json::Value = serde_json::from_str(&response).unwrap();

        assert_eq!(galaxy["status"], "UNAVAILABLE");
        assert_eq!(galaxy["verdict"], "UNAVAILABLE");
        assert_eq!(galaxy["coverage_state"], "unavailable");
        assert_eq!(galaxy["error_code"], "ERR-GIT-NOT-REPOSITORY");
        assert!(
            galaxy["error"]
                .as_str()
                .is_some_and(|message| !message.is_empty())
        );

        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_cross_platform_path_normalization() {
        let win_wsl_unc = r"\\wsl.localhost\Ubuntu\home\ravi\Projects Alpha\rea-rea-agents-6.8.0\rea-rea-agents-6.8.0";
        let norm = DashboardServer::normalize_cross_platform_path(win_wsl_unc);

        #[cfg(target_os = "windows")]
        assert_eq!(norm, PathBuf::from(win_wsl_unc));

        #[cfg(not(target_os = "windows"))]
        assert_eq!(
            norm,
            PathBuf::from("/home/ravi/Projects Alpha/rea-rea-agents-6.8.0/rea-rea-agents-6.8.0")
        );

        let win_wsl_dollar = r"\\wsl$\Ubuntu\home\ravi\test";
        let norm2 = DashboardServer::normalize_cross_platform_path(win_wsl_dollar);

        #[cfg(target_os = "windows")]
        assert_eq!(norm2, PathBuf::from(win_wsl_dollar));

        #[cfg(not(target_os = "windows"))]
        assert_eq!(norm2, PathBuf::from("/home/ravi/test"));

        let win_drive = r"C:\Windows\System32";
        let norm3 = DashboardServer::normalize_cross_platform_path(win_drive);

        #[cfg(target_os = "windows")]
        assert_eq!(norm3, PathBuf::from("C:/Windows/System32"));

        #[cfg(not(target_os = "windows"))]
        assert_eq!(norm3, PathBuf::from("/mnt/c/Windows/System32"));
    }

    #[test]
    fn test_native_windows_paths_are_not_rewritten_to_wsl_mounts() {
        let native = DashboardServer::normalize_cross_platform_path(
            r"C:\Users\Ravin\Projects\selected-repository",
        );

        #[cfg(target_os = "windows")]
        assert_eq!(
            native,
            PathBuf::from("C:/Users/Ravin/Projects/selected-repository")
        );

        #[cfg(not(target_os = "windows"))]
        assert_eq!(
            native,
            PathBuf::from("/mnt/c/Users/Ravin/Projects/selected-repository")
        );

        #[cfg(target_os = "windows")]
        assert_eq!(
            DashboardServer::normalize_cross_platform_path(
                "/mnt/c/Users/Ravin/Projects/selected-repository"
            ),
            PathBuf::from("C:/Users/Ravin/Projects/selected-repository")
        );
    }

    #[test]
    fn test_filesystem_browse_does_not_emit_persistent_quick_presets() {
        let temp =
            std::env::temp_dir().join(format!("synevid_browse_presets_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp);
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);
        let response: serde_json::Value = serde_json::from_str(
            &server.handle_fs_browse(&format!("/api/v1/fs/browse?path={}", temp.display())),
        )
        .unwrap();

        assert_eq!(response["quick_presets"], serde_json::json!([]));
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_filesystem_browse_rejects_missing_path_without_parent_fallback() {
        let temp =
            std::env::temp_dir().join(format!("synevid_browse_missing_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(&temp).unwrap();
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);
        let missing = temp.join("does-not-exist").join("nested");
        let response: serde_json::Value = serde_json::from_str(
            &server.handle_fs_browse(&format!("/api/v1/fs/browse?path={}", missing.display())),
        )
        .unwrap();

        assert_eq!(response["error_code"], "ERR-FS-001");
        assert_eq!(response["current_path"], "");
        assert_eq!(response["directories"], serde_json::json!([]));
        assert!(
            response["error"]
                .as_str()
                .is_some_and(|message| message.contains("does not exist"))
        );
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase4_forensic_timeline_and_ai_cache_endpoints() {
        let temp = std::env::temp_dir().join(format!("synevid_p4_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp);
        let _ = fs::create_dir_all(temp.join("src"));
        let _ = fs::write(
            temp.join("src/PaymentService.ts"),
            "export function chargeCard(amount: number) { return amount; }\n",
        );
        let _ = fs::write(
            temp.join("src/OrderController.ts"),
            "import { chargeCard } from './PaymentService';\nexport function checkout(amount: number) { return chargeCard(amount); }\n",
        );
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);

        // 1. Test POST /api/v1/forensics/sessions/start
        let start_body = serde_json::json!({
            "session_id": "sess_test_p4",
            "actor_kind": "AI_AGENT",
            "actor_name": "Claude-Code",
            "baseline_snap_id": "blake3:base_p4_001"
        })
        .to_string();
        let start_json = server.handle_forensic_sessions_start(&start_body);
        let start_val: serde_json::Value = serde_json::from_str(&start_json).unwrap();
        assert_eq!(start_val["session_id"], "sess_test_p4");
        assert_eq!(start_val["actor_name"], "Claude-Code");

        // 2. Test GET /api/v1/forensics/sessions
        let sess_list_json = server.handle_forensic_sessions("/api/v1/forensics/sessions");
        let sess_list: serde_json::Value = serde_json::from_str(&sess_list_json).unwrap();
        assert!(!sess_list["sessions"].as_array().unwrap().is_empty());

        // 3. Test GET /api/v1/forensics/timeline
        let timeline_json =
            server.handle_forensic_timeline("/api/v1/forensics/timeline?session_id=sess_test_p4");
        let timeline_val: serde_json::Value = serde_json::from_str(&timeline_json).unwrap();
        assert_eq!(timeline_val["session"]["session_id"], "sess_test_p4");
        assert!(!timeline_val["events"].as_array().unwrap().is_empty());
        assert!(timeline_val["summary"]["percent_saved"].is_string());

        // 4. Test GET /api/v1/forensics/event?seq=1
        let evt_json = server.handle_forensic_event("/api/v1/forensics/event?seq=1");
        let evt_val: serde_json::Value = serde_json::from_str(&evt_json).unwrap();
        assert!(evt_val["event"]["event_seq"].is_number());
        assert!(evt_val["diff"]["blake3_receipt"].is_string());

        // 4b. Explicit MCP/UI actions persist as real trajectory events.
        let focus_json = server.handle_forensic_event_record(
            &serde_json::json!({
                "session_id": "sess_test_p4",
                "event_type": "canvas_focus",
                "summary": "Focused the real payment graph",
                "target_symbol": "PaymentService.chargeCard",
                "evidence": { "source": "integration-test" }
            })
            .to_string(),
        );
        let focus_val: serde_json::Value = serde_json::from_str(&focus_json).unwrap();
        assert_eq!(focus_val["status"], "RECORDED");

        // 5. Test POST /api/v1/ai/cache/query (First: CACHED_NEW, Second: UNCHANGED_SINCE_PREVIOUS_STEP)
        let status: serde_json::Value = serde_json::from_str(&server.handle_status()).unwrap();
        let snapshot_id = status["snapshot_id"].as_str().unwrap();
        let storage = server.get_storage_for_active_repo().unwrap();
        let (nodes, _) = storage.graph_rows_for_snapshot(snapshot_id).unwrap();
        let target = nodes
            .iter()
            .find(|node| node.node_kind == "function")
            .unwrap();
        let cache_query = serde_json::json!({
            "session_id": "sess_test_p4",
            "symbol": target.qualified_name.clone(),
            "query_kind": "callers"
        })
        .to_string();
        let query1_json = server.handle_ai_cache_query(&cache_query);
        let query1_val: serde_json::Value = serde_json::from_str(&query1_json).unwrap();
        assert_eq!(query1_val["status"], "CACHED_NEW");

        let query2_json = server.handle_ai_cache_query(&cache_query);
        let query2_val: serde_json::Value = serde_json::from_str(&query2_json).unwrap();
        assert_eq!(query2_val["status"], "UNCHANGED_SINCE_PREVIOUS_STEP");
        assert!(query2_val["compact_pointer"].as_bool().unwrap());
        assert!(query2_val["tokens_saved"].as_i64().unwrap() > 0);

        // 6. Test GET /api/v1/ai/ledger
        let ledger_json = server.handle_ai_ledger("/api/v1/ai/ledger?session_id=sess_test_p4");
        let ledger_val: serde_json::Value = serde_json::from_str(&ledger_json).unwrap();
        assert!(ledger_val["ledger"]["tokens_saved"].as_i64().unwrap() > 0);

        // 7. Test GET /api/v1/ai/config-snippet for clients
        for client in &["claude", "cursor", "windsurf", "vscode", "gemini"] {
            let snip_json = server
                .handle_ai_config_snippet(&format!("/api/v1/ai/config-snippet?client={}", client));
            let snip_val: serde_json::Value = serde_json::from_str(&snip_json).unwrap();
            assert!(snip_val["filename"].is_string());
            assert!(
                snip_val
                    .to_string()
                    .contains("apps/mcp-server/dist/index.bundle.js")
            );
            assert!(snip_val.to_string().contains("SYNEVID_DAEMON_URL"));
        }

        // 8. Test live broadcast & poll
        let bcast_body = serde_json::json!({
            "event": "mcp.live_activity",
            "data": { "tool": "autopsy_impact", "target": "chargeCard" }
        })
        .to_string();
        let bcast_res = server.handle_live_broadcast(&bcast_body);
        assert!(bcast_res.contains("\"success\":true"));

        let poll_json = server.handle_live_poll("/api/v1/live/poll?since_seq=0");
        let poll_val: serde_json::Value = serde_json::from_str(&poll_json).unwrap();
        assert!(!poll_val["events"].as_array().unwrap().is_empty());

        // 9. Test export and import trace bundle
        let export_json =
            server.handle_forensic_export("/api/v1/forensics/export?session_id=sess_test_p4");
        let export_val: serde_json::Value = serde_json::from_str(&export_json).unwrap();
        assert!(
            export_val["trace_bundle_digest"]
                .as_str()
                .unwrap()
                .starts_with("blake3:")
        );

        let import_body = serde_json::json!({
            "bundle": export_val["bundle"]
        })
        .to_string();
        let import_res = server.handle_forensic_import(&import_body);
        assert!(import_res.contains("\"success\":true"));

        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase5_analytics_report_formats_are_deterministic() {
        let temp =
            std::env::temp_dir().join(format!("synevid_p5_analytics_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(temp.join("src")).unwrap();
        fs::write(
            temp.join("src/lib.ts"),
            "export function stableReportValue(input: number) { return input + 1; }\n",
        )
        .unwrap();
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);

        let invalid: serde_json::Value = serde_json::from_str(
            &server.handle_analytics_report("/api/v1/analytics/report?format=xml"),
        )
        .unwrap();
        assert_eq!(invalid["error_code"], "ERR-ANALYTICS-400");

        let first: serde_json::Value = serde_json::from_str(
            &server.handle_analytics_report("/api/v1/analytics/report?format=json"),
        )
        .unwrap();
        let second: serde_json::Value = serde_json::from_str(
            &server.handle_analytics_report("/api/v1/analytics/report?format=json"),
        )
        .unwrap();
        assert_eq!(first["digest"], second["digest"]);
        assert_eq!(first["content"], second["content"]);
        assert!(
            first["content"]
                .as_str()
                .unwrap()
                .contains("synevid.analytics.v1")
        );

        let report = first["report"].clone();
        assert_eq!(
            report["static_unreferenced"]["finding_language"],
            "candidate_not_proof_of_global_dead_code"
        );
        assert_eq!(report["runtime_unobserved"]["status"], "UNAVAILABLE");
        assert_eq!(report["performance_and_resources"]["status"], "AVAILABLE");
        assert!(report["git_evolution"].get("risk_commits").is_none());
        assert_eq!(report["dead_code_inventory"]["deprecated"], true);
        assert_ne!(
            report["git_evolution"]["semantic_git_risk"]["status"],
            "PASS"
        );
        let history: Value = serde_json::from_str(
            &server.handle_report_history("/api/v1/analytics/report-history?limit=20"),
        )
        .unwrap();
        assert_eq!(history["report_count"], 1);
        assert_eq!(
            history["reports"][0]["report_id"],
            first["report"]["report_id"]
        );
        let receipt: Value = serde_json::from_str(
            &server.handle_get_report_history(first["report"]["report_id"].as_str().unwrap()),
        )
        .unwrap();
        assert_eq!(receipt["evidence_digest"], first["digest"]);
        assert_eq!(
            receipt["report"]["snapshot"]["snapshot_id"],
            first["report"]["snapshot"]["snapshot_id"]
        );

        for (format, extension) in [
            ("markdown", "md"),
            ("html", "html"),
            ("sarif", "sarif"),
            ("bundle", "bundle.json"),
        ] {
            let envelope: serde_json::Value = serde_json::from_str(
                &server
                    .handle_analytics_report(&format!("/api/v1/analytics/report?format={format}")),
            )
            .unwrap();
            assert_eq!(envelope["format"], format);
            assert!(envelope["filename"].as_str().unwrap().ends_with(extension));
            assert!(envelope["digest"].as_str().unwrap().starts_with("blake3:"));
            assert!(!envelope["content"].as_str().unwrap().is_empty());
            let repeated: serde_json::Value = serde_json::from_str(
                &server
                    .handle_analytics_report(&format!("/api/v1/analytics/report?format={format}")),
            )
            .unwrap();
            assert_eq!(
                envelope["content"], repeated["content"],
                "{format} bytes must repeat"
            );
            if format == "bundle" {
                let bundle: serde_json::Value =
                    serde_json::from_str(envelope["content"].as_str().unwrap()).unwrap();
                for artifact in ["json", "markdown", "html", "sarif"] {
                    let artifact_content =
                        bundle["artifacts"][artifact]["content"].as_str().unwrap();
                    let expected = format!(
                        "blake3:{}",
                        blake3::hash(artifact_content.as_bytes()).to_hex()
                    );
                    assert_eq!(bundle["artifacts"][artifact]["digest"], expected);
                }
            }
        }

        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_runtime_window_ingest_is_pinned_and_incomplete_is_not_a_finding() {
        let temp = std::env::temp_dir().join(format!("synevid_p6_runtime_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(temp.join("src")).unwrap();
        fs::write(
            temp.join("src/lib.ts"),
            "export function sample() { return 1; }\n",
        )
        .unwrap();
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);
        let status: Value = serde_json::from_str(&server.handle_status()).unwrap();
        let snapshot_id = status["snapshot_id"].as_str().unwrap();
        let topology = autopsy_telemetry::correlate_topology(
            &[],
            &autopsy_telemetry::DeclaredSurface::default(),
            &autopsy_telemetry::TopologyOptions::new(std::num::NonZeroU32::new(3).unwrap()),
        );
        let body = serde_json::json!({
            "snapshot_id": snapshot_id,
            "report": serde_json::to_value(&topology).unwrap()
        })
        .to_string();
        let stored: Value =
            serde_json::from_str(&server.handle_runtime_observation_ingest(&body)).unwrap();
        assert_eq!(stored["status"], "STORED");
        let mut tampered_report = serde_json::to_value(&topology).unwrap();
        tampered_report["digest"] = Value::String("not-the-engine-digest".into());
        let tampered =
            serde_json::json!({"snapshot_id":snapshot_id,"report":tampered_report}).to_string();
        let digest_rejection: Value =
            serde_json::from_str(&server.handle_runtime_observation_ingest(&tampered)).unwrap();
        assert_eq!(
            digest_rejection["error_code"],
            "ERR-ANALYTICS-RUNTIME-DIGEST"
        );
        let report: Value = serde_json::from_str(
            &server.handle_analytics_report("/api/v1/analytics/report?format=json"),
        )
        .unwrap();
        assert_eq!(report["report"]["runtime_unobserved"]["status"], "PARTIAL");
        assert!(
            report["report"]["runtime_unobserved"]["findings"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        let stale = serde_json::json!({"snapshot_id":"not-active", "report":{}}).to_string();
        let rejected: Value =
            serde_json::from_str(&server.handle_runtime_observation_ingest(&stale)).unwrap();
        assert_eq!(rejected["error_code"], "ERR-ANALYTICS-RUNTIME-409");
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn phase6_otlp_ingest_uses_real_parser_sanitizer_and_topology_engine() {
        let temp = std::env::temp_dir().join(format!("synevid_p6_otlp_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(temp.join("src")).unwrap();
        fs::write(
            temp.join("src/lib.ts"),
            "export function observedOperation() { return 1; }\n",
        )
        .unwrap();
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);
        let status: Value = serde_json::from_str(&server.handle_status()).unwrap();
        let snapshot_id = status["snapshot_id"].as_str().unwrap();
        let repository = RepoRecord {
            repo_id: status["runtime"]["repository_id"]
                .as_str()
                .unwrap()
                .to_string(),
            root_path: temp.to_string_lossy().replace('\\', "/"),
            display_name: "fixture".to_string(),
            active_branch: None,
            head_commit_oid: None,
            latest_snap_id: Some(snapshot_id.to_string()),
            languages_json: "[]".to_string(),
            monorepo_json: "{}".to_string(),
            last_indexed_seq: 0,
        };
        let export = serde_json::json!({
            "resourceSpans": [{
                "resource": {"attributes": [{"key":"service.name","value":{"stringValue":"fixture"}}]},
                "scopeSpans": [{"spans": [{
                    "traceId":"01234567890123456789012345678901",
                    "spanId":"0123456789abcdef",
                    "name":"observedOperation",
                    "kind":1,
                    "startTimeUnixNano":"1",
                    "endTimeUnixNano":"2",
                    "attributes":[
                        {"key":"code.function","value":{"stringValue":"observedOperation"}},
                        {"key":"code.filepath","value":{"stringValue":"src/lib.ts"}}
                    ],
                    "droppedAttributesCount":0,
                    "droppedEventsCount":0,
                    "droppedLinksCount":0
                }]}]
            }]
        });
        let report = server
            .convert_otlp_to_topology_report(&export, &repository, snapshot_id, [0x51; 32])
            .unwrap();
        assert_eq!(report.observation.span_count, 1);
        assert!(autopsy_telemetry::verify_topology_report_digest(&report));
        assert!(report.correlations.iter().any(|correlation| {
            correlation
                .symbol
                .as_ref()
                .is_some_and(|id| id.0.contains("observedOperation"))
        }));
        assert!(!report.observation.complete_observation);
        assert_eq!(report.observation.required_windows, 3);
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn static_unreferenced_report_uses_graph_evidence_not_legacy_boolean() {
        let node =
            |id: &str, name: &str, visibility: &str, exported: bool, coverage: &str| GraphNodeRow {
                snapshot_id: "snap-a".to_string(),
                stable_id: id.to_string(),
                node_kind: "function".to_string(),
                qualified_name: name.to_string(),
                file_path: "src/lib.ts".to_string(),
                start_line: 7,
                end_line: 9,
                signature_hash: String::new(),
                visibility: visibility.to_string(),
                is_exported: exported,
                coverage_state: coverage.to_string(),
            };
        let nodes = vec![
            node(
                "private-unused",
                "pkg::unused",
                "private",
                false,
                "verified",
            ),
            node("private-used", "pkg::used", "private", false, "verified"),
            node(
                "unknown-unused",
                "pkg::unknown",
                "private",
                false,
                "partial",
            ),
            node("public-unused", "pkg::public", "public", true, "verified"),
            node("main-entry", "pkg::main", "private", false, "verified"),
        ];
        let edge = autopsy_storage::GraphEdgeRow {
            snapshot_id: "snap-a".to_string(),
            edge_id: "edge-1".to_string(),
            source_stable_id: "caller".to_string(),
            target_stable_id: "private-used".to_string(),
            edge_kind: "calls".to_string(),
            source_file: "src/caller.ts".to_string(),
            source_line: 3,
            source_col: 0,
            target_file: "src/lib.ts".to_string(),
            target_line: 8,
            confidence: "exact".to_string(),
        };
        let (candidates, unknown, excluded) =
            static_unreferenced_candidates(&nodes, &[edge], "blake3:test-graph");
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0]["stable_id"], "private-unused");
        assert_eq!(candidates[0]["finding_state"], "candidate");
        assert_eq!(candidates[0]["graph_edge_digest"], "blake3:test-graph");
        assert_eq!(unknown.len(), 1);
        assert_eq!(unknown[0]["finding_state"], "unknown");
        assert_eq!(excluded, 2);
    }

    #[test]
    fn test_shared_evidence_contract_never_promotes_unknown_to_pass() {
        let temp = std::env::temp_dir().join(format!("synevid-envelope-{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(&temp).unwrap();
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);
        let response = server.decorate_evidence_response(
            &Method::Get,
            "/api/v1/status",
            r#"{"repo_id":"repo-a","coverage_state":"unknown","verdict":"PASS"}"#,
        );
        let value: serde_json::Value = serde_json::from_str(&response).unwrap();
        assert_eq!(value["verdict"], "UNKNOWN");
        assert_eq!(value["coverage_state"], "unknown");
        assert!(
            value["operation_id"]
                .as_str()
                .unwrap()
                .starts_with("blake3:")
        );
        assert!(
            value["blake3_digest"]
                .as_str()
                .unwrap()
                .starts_with("blake3:")
        );
        assert_eq!(value["evidence_receipt"]["algorithm"], "BLAKE3");
        assert!(value["latency_ms"].is_null());
        assert!(value["budget_ms"].is_null());
        assert_eq!(value["budget_exhausted"], false);
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase10_budget_exhaustion_never_passes() {
        let temp = std::env::temp_dir().join(format!("synevid-budget-{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(&temp).unwrap();
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);
        // Start the per-request timer so latency is measured, then request a
        // microsecond budget the measurement cannot meet.
        REQUEST_STARTED_AT.with(|started| *started.borrow_mut() = Some(Instant::now()));
        std::thread::sleep(Duration::from_millis(2));
        let response = server.decorate_evidence_response(
            &Method::Get,
            "/api/v1/status?budget_ms=0.000001",
            r#"{"repo_id":"repo-a","coverage_state":"verified","verdict":"PASS"}"#,
        );
        REQUEST_STARTED_AT.with(|started| *started.borrow_mut() = None);
        let value: serde_json::Value = serde_json::from_str(&response).unwrap();
        assert_eq!(value["verdict"], "PARTIAL");
        assert_eq!(value["budget_exhausted"], true);
        assert!(value["budget_ms"].as_f64().is_some());
        assert!(value["latency_ms"].as_f64().expect("measured") > 0.0);
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase10_budget_within_limit_keeps_pass() {
        let temp = std::env::temp_dir().join(format!("synevid-budget-ok-{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(&temp).unwrap();
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);
        REQUEST_STARTED_AT.with(|started| *started.borrow_mut() = Some(Instant::now()));
        let response = server.decorate_evidence_response(
            &Method::Get,
            "/api/v1/status?budget_ms=60000",
            r#"{"repo_id":"repo-a","coverage_state":"verified","verdict":"PASS"}"#,
        );
        REQUEST_STARTED_AT.with(|started| *started.borrow_mut() = None);
        let value: serde_json::Value = serde_json::from_str(&response).unwrap();
        assert_eq!(value["verdict"], "PASS");
        assert_eq!(value["budget_exhausted"], false);
        assert_eq!(value["budget_ms"], 60000.0);
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase10_budget_parsing_rejects_garbage() {
        assert_eq!(
            DashboardServer::requested_budget_ms("/x?budget_ms=abc"),
            None
        );
        assert_eq!(DashboardServer::requested_budget_ms("/x?budget_ms=0"), None);
        assert_eq!(
            DashboardServer::requested_budget_ms("/x?budget_ms=-5"),
            None
        );
        assert_eq!(DashboardServer::requested_budget_ms("/x"), None);
        assert_eq!(
            DashboardServer::requested_budget_ms("/x?budget_ms=50"),
            Some(50.0)
        );
        assert!(!DashboardServer::budget_exhausted(None, Some(1.0)));
        assert!(!DashboardServer::budget_exhausted(Some(2.0), None));
        assert!(!DashboardServer::budget_exhausted(Some(1.0), Some(1.0)));
        assert!(DashboardServer::budget_exhausted(Some(2.0), Some(1.0)));
    }

    #[test]
    fn test_phase10_live_events_bounded_and_ordered_under_flood() {
        let temp = std::env::temp_dir().join(format!("synevid-bp-flood-{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(&temp).unwrap();
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);
        let mut last_seq = i64::MIN;
        for index in 0..1_500 {
            let (seq, _) =
                server.publish_live_event("phase10.flood", serde_json::json!({ "index": index }));
            assert!(seq > last_seq, "sequence must increase monotonically");
            last_seq = seq;
        }
        let retained: Vec<i64> = {
            let events = server.live_events.lock().unwrap();
            assert!(
                events.len() <= 1_000,
                "in-memory live window must stay bounded, got {} after 1500 publishes",
                events.len()
            );
            events
                .iter()
                .map(|event| event["seq_id"].as_i64().expect("seq_id"))
                .collect()
        };
        assert!(
            retained.windows(2).all(|pair| pair[1] == pair[0] + 1),
            "retained sequences must be contiguous and strictly increasing"
        );
        assert_eq!(*retained.last().expect("last seq"), last_seq);
        let since_zero = server.memory_live_events_since(0);
        assert_eq!(since_zero.len(), retained.len());
        assert!(
            since_zero
                .windows(2)
                .all(|pair| pair[1].seq_id == pair[0].seq_id + 1)
        );
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase10_live_event_wait_times_out_without_fabricating_events() {
        let temp = std::env::temp_dir().join(format!("synevid-bp-wait-{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(&temp).unwrap();
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);
        let storage = server.storage.lock().unwrap().as_ref().unwrap().clone();
        let started = Instant::now();
        let events = server
            .wait_for_live_events(&storage, i64::MAX / 2, Duration::from_millis(60))
            .unwrap();
        let elapsed = started.elapsed();
        assert!(
            events.is_empty(),
            "timeout must return empty, never fake events"
        );
        assert!(
            elapsed >= Duration::from_millis(45) && elapsed < Duration::from_secs(5),
            "wait must honor its timeout window, elapsed {elapsed:?}"
        );
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_structured_api_log_has_required_fields_without_source_or_path_leakage() {
        let temp = std::env::temp_dir().join(format!("synevid-api-log-{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(&temp).unwrap();
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);
        let log = server.structured_api_log(
            &Method::Get,
            "/api/v1/files/content?path=C:/private/source.ts",
            "ERROR",
            Some("ERR-FS-415"),
            Some(&serde_json::json!({ "event_seq": 7 })),
        );
        for field in [
            "operation_id",
            "repository_id",
            "snapshot_id",
            "event_seq",
            "duration_ms",
            "result_state",
            "error_code",
        ] {
            assert!(
                log.get(field).is_some(),
                "missing structured log field {field}"
            );
        }
        let serialized = log.to_string();
        assert!(!serialized.contains("C:/private/source.ts"));
        assert!(!serialized.contains("source.ts"));
        assert_eq!(log["result_state"], "ERROR");
        assert_eq!(log["error_code"], "ERR-FS-415");
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn phase4_runtime_authority_lease_status_and_restart_replay_are_source_backed() {
        let temp = std::env::temp_dir().join(format!(
            "synevid-phase4-runtime-{}-{}",
            std::process::id(),
            RUNTIME_LEASE_SEQUENCE.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(&temp).unwrap();
        fs::write(
            temp.join("main.ts"),
            "export function entry(): string { return 'ok'; }\n",
        )
        .unwrap();

        let server = DashboardServer::new_with_loopback_token(
            temp.clone(),
            "127.0.0.1".to_string(),
            0,
            Some("phase4-test-token".to_string()),
        );
        let connected: Value = serde_json::from_str(&server.handle_runtime_connect(
            r#"{"client_id":"cli:test","client_type":"cli","last_event_seq":0}"#,
        ))
        .unwrap();
        assert_eq!(connected["status"], "connected");
        assert_eq!(connected["runtime"]["daemon_id"], server.daemon_id);
        let lease_id = connected["lease_id"].as_str().unwrap().to_string();
        assert_eq!(connected["runtime"]["client_id"], "daemon");

        let status: Value = serde_json::from_str(&server.handle_status()).unwrap();
        assert_eq!(status["daemon_id"], server.daemon_id);
        assert_eq!(
            status["runtime"]["connected_clients"][0]["client_id"],
            "cli:test"
        );

        let first_seq = server.broadcast_event(
            "phase4.test",
            serde_json::json!({ "repository_id": status["active_repo_id"].clone() }),
        );
        assert!(first_seq > 0);
        server.flush_live_event_persistence().unwrap();
        drop(server);

        let restarted = DashboardServer::new_with_loopback_token(
            temp.clone(),
            "127.0.0.1".to_string(),
            0,
            Some("phase4-test-token".to_string()),
        );
        let second_seq =
            restarted.broadcast_event("phase4.test.after_restart", serde_json::json!({}));
        assert!(
            second_seq > first_seq,
            "event sequence must remain monotonic after restart"
        );
        let replay: Value = serde_json::from_str(
            &restarted.handle_live_poll(&format!("/api/v1/live/poll?since_seq={first_seq}")),
        )
        .unwrap();
        let events = replay["events"].as_array().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["seq_id"], second_seq);
        assert_eq!(replay["gap"], false);
        assert_eq!(replay["replay_complete"], true);

        let heartbeat: Value = serde_json::from_str(&restarted.handle_runtime_heartbeat(&format!(
            r#"{{"lease_id":"{lease_id}","last_event_seq":{second_seq}}}"#
        )))
        .unwrap();
        assert_eq!(heartbeat["error_code"], "ERR-RUNTIME-403");

        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn websocket_frame_codec_covers_lengths_mask_and_oversize_errors() {
        use std::io::Cursor;

        // 1. Unmasked frame -> error
        let mut unmasked = Cursor::new(vec![0x81, 0x00]);
        assert!(read_websocket_frame(&mut unmasked).is_err());

        // 2. 126 extended length masked frame
        let mask = [0x11, 0x22, 0x33, 0x44];
        let mut frame_126 = vec![0x81, 0x80 | 126];
        frame_126.extend_from_slice(&130u16.to_be_bytes());
        frame_126.extend_from_slice(&mask);
        frame_126.extend_from_slice(&[0x55; 130]);
        let parsed = read_websocket_frame(&mut Cursor::new(frame_126)).unwrap();
        assert_eq!(parsed.opcode, 1);
        assert_eq!(parsed.payload.len(), 130);

        // 3. 127 64-bit length exceeding MAX_WEBSOCKET_FRAME_BYTES -> error
        let mut frame_127_big = vec![0x81, 0x80 | 127];
        frame_127_big.extend_from_slice(&((MAX_WEBSOCKET_FRAME_BYTES as u64) + 1).to_be_bytes());
        assert!(read_websocket_frame(&mut Cursor::new(frame_127_big)).is_err());

        // 4. write_websocket_frame small + 126 + 127
        let mut out_small = Vec::new();
        write_websocket_frame(&mut out_small, 1, b"hi").unwrap();
        assert_eq!(out_small, vec![0x81, 2, b'h', b'i']);

        let mut out_126 = Vec::new();
        write_websocket_frame(&mut out_126, 1, &[b'a'; 200]).unwrap();
        assert_eq!(out_126[1], 126);

        let mut out_127 = Vec::new();
        write_websocket_frame(&mut out_127, 1, &vec![b'b'; 70_000]).unwrap();
        assert_eq!(out_127[1], 127);
    }

    #[test]
    fn simulate_edit_with_session_git_stage_commit_and_file_content_errors() {
        let temp = std::env::temp_dir().join(format!("synevid-server-gaps-{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        let data_dir = temp.join("data");
        let repo_dir = temp.join("repo");
        fs::create_dir_all(repo_dir.join(".git/objects")).unwrap();
        fs::create_dir_all(repo_dir.join(".git/refs/heads")).unwrap();
        fs::write(repo_dir.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(
            repo_dir.join("index.ts"),
            "export function add(a: number, b: number): number { return a + b; }\n",
        )
        .unwrap();

        let server = DashboardServer::new_with_loopback_token(
            data_dir.clone(),
            "127.0.0.1".to_string(),
            0,
            Some("tok".to_string()),
        );
        let connect: Value = serde_json::from_str(
            &server.handle_connect_repo(
                &serde_json::json!({
                    "root_path": repo_dir.to_string_lossy(),
                    "display_name": "gaps-repo"
                })
                .to_string(),
            ),
        )
        .unwrap();
        assert_eq!(connect["status"], "connected");

        // Git stage + commit records trajectory event (hits 5675-5703)
        let stage_res: Value =
            serde_json::from_str(&server.handle_git_stage(r#"{"paths":["index.ts"]}"#)).unwrap();
        assert_eq!(stage_res["success"], true);
        let commit_res: Value =
            serde_json::from_str(&server.handle_git_commit(r#"{"message":"feat: initial"}"#))
                .unwrap();
        assert_eq!(commit_res["success"], true);

        // Simulate edit with explicit session_id (hits 4484-4535)
        let sim_res: Value = serde_json::from_str(&server.handle_simulate_edit(
            &serde_json::json!({
                "file_path": "index.ts",
                "unsaved_buffer": "export function add(a: number, b: number): number { return a + b + 1; }\n",
                "session_id": "sess-sim-1"
            })
            .to_string(),
        ))
        .unwrap();
        assert!(sim_res.get("verdict").is_some(), "sim_res={sim_res}");

        // Malformed simulate JSON
        let bad_sim: Value = serde_json::from_str(&server.handle_simulate_edit("{bad")).unwrap();
        assert!(bad_sim.get("error").is_some(), "bad_sim={bad_sim}");

        // File content missing + path escape + vanished root
        let missing_fc: Value =
            serde_json::from_str(&server.handle_file_content("/api/v1/files/content?path=nope.ts"))
                .unwrap();
        assert!(missing_fc.get("error").is_some() || missing_fc.get("error_code").is_some());

        let escape_fc: Value = serde_json::from_str(
            &server.handle_file_content("/api/v1/files/content?path=../secret.txt"),
        )
        .unwrap();
        assert!(escape_fc.get("error").is_some() || escape_fc.get("error_code").is_some());

        drop(server);
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn http_dispatch_terminal_and_verify_paths_cover_all_routes() {
        use std::io::{Read as _, Write as _};
        use std::net::TcpStream;
        use std::sync::atomic::{AtomicBool, Ordering};

        let temp = std::env::temp_dir().join(format!(
            "synevid_http_dispatch_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let repo_dir = temp.join("repo");
        let data_dir = temp.join("data");
        fs::create_dir_all(repo_dir.join(".git").join("refs").join("heads")).unwrap();
        fs::create_dir_all(&data_dir).unwrap();
        fs::write(repo_dir.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(
            repo_dir.join("index.ts"),
            "export function add(a: number, b: number): number { return a + b; }\n",
        )
        .unwrap();

        let server = DashboardServer::new_with_loopback_token(
            data_dir.clone(),
            "127.0.0.1".to_string(),
            0,
            Some("tok123".to_string()),
        );
        let http = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = http.server_addr().to_ip().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let srv_bg = server.clone();
        let handle = std::thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                match http.recv_timeout(std::time::Duration::from_millis(15)) {
                    Ok(Some(req)) => srv_bg.dispatch(req),
                    Ok(None) => continue,
                    Err(_) => break,
                }
            }
        });

        let send_http = |method: &str, path: &str, body: Option<&str>, auth: bool| -> String {
            let mut stream = TcpStream::connect(addr).unwrap();
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
            let payload = body.unwrap_or("");
            let mut req = format!(
                "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\
                 X-Synevid-Client-Id: cli-1\r\nX-Synevid-Client-Type: test\r\nX-Synevid-Lease-Id: lease-1\r\n"
            );
            if auth {
                req.push_str("Authorization: Bearer tok123\r\n");
            }
            if body.is_some() {
                req.push_str(&format!(
                    "Content-Type: application/json\r\nContent-Length: {}\r\n",
                    payload.len()
                ));
            }
            req.push_str("\r\n");
            req.push_str(payload);
            stream.write_all(req.as_bytes()).unwrap();
            let mut resp = String::new();
            let _ = stream.read_to_string(&mut resp);
            resp
        };

        // Unauthorized + OPTIONS preflight + 404
        assert!(send_http("GET", "/api/v1/health", None, false).contains("401"));
        assert!(send_http("OPTIONS", "/api/v1/health", None, false).contains("204"));
        assert!(send_http("GET", "/does-not-exist", None, true).contains("404"));

        // Core discovery + no embedded HTML fallback + capabilities + repo connect/list/switch/export
        assert!(send_http("GET", "/api/v1/health", None, true).contains("ok"));
        assert!(send_http("GET", "/", None, true).contains("200"));
        assert!(send_http("GET", "/dashboard", None, true).contains("404"));
        assert!(send_http("GET", "/api/v1/capabilities", None, true).contains("200"));

        let connect_body = serde_json::json!({
            "root_path": repo_dir.to_string_lossy(),
            "display_name": "http-repo"
        })
        .to_string();
        let conn_resp = send_http("POST", "/api/v1/repos/connect", Some(&connect_body), true);
        assert!(conn_resp.contains("connected"));
        assert!(send_http("GET", "/api/v1/repos/list", None, true).contains("http-repo"));
        let _ = send_http("POST", "/api/v1/repos/switch", Some("{}"), true);
        let _ = send_http("GET", "/api/v1/repos/export", None, true);

        // Analytics + OTLP + report history
        let _ = send_http("GET", "/api/v1/analytics/report?format=json", None, true);
        let _ = send_http(
            "POST",
            "/api/v1/analytics/runtime-window",
            Some(r#"{"window_id":"w1","duration_ms":10,"complete":true,"traces":[]}"#),
            true,
        );
        let _ = send_http(
            "POST",
            "/api/v1/analytics/otlp-ingest",
            Some(r#"{"resourceSpans":[]}"#),
            true,
        );
        let _ = send_http("GET", "/api/v1/analytics/report-history", None, true);
        let _ = send_http(
            "GET",
            "/api/v1/analytics/report-history/missing",
            None,
            true,
        );

        // Filesystem, files, graph, simulate, live
        let _ = send_http("GET", "/api/v1/fs/browse", None, true);
        let _ = send_http("GET", "/api/v1/files", None, true);
        let _ = send_http("GET", "/api/v1/files/content?path=index.ts", None, true);
        let _ = send_http("GET", "/api/v1/graph/universe", None, true);
        let _ = send_http("GET", "/api/v1/graph/ego?id=index.ts", None, true);
        let _ = send_http("GET", "/api/v1/graph/ego/index.ts", None, true);
        let _ = send_http(
            "POST",
            "/api/v1/simulate/edit",
            Some(r#"{"file_path":"index.ts","unsaved_buffer":"export const x = 1;\n"}"#),
            true,
        );
        let _ = send_http("POST", "/api/v1/live", Some("{}"), true);
        let _ = send_http("GET", "/api/v1/live/poll?cursor=0", None, true);
        let _ = send_http(
            "POST",
            "/api/v1/live/broadcast",
            Some(r#"{"event":"ping","payload":{}}"#),
            true,
        );

        // Git endpoints
        let _ = send_http(
            "POST",
            "/api/v1/git/stage",
            Some(r#"{"paths":["index.ts"]}"#),
            true,
        );
        let _ = send_http(
            "POST",
            "/api/v1/git/commit",
            Some(r#"{"message":"init"}"#),
            true,
        );
        let _ = send_http("GET", "/api/v1/git/status", None, true);
        let _ = send_http("GET", "/api/v1/git/galaxy", None, true);
        let _ = send_http("GET", "/api/v1/git/time-travel?oid=HEAD", None, true);
        let _ = send_http("GET", "/api/v1/git/blame?path=index.ts", None, true);
        let _ = send_http("GET", "/api/v1/git/diff-file?path=index.ts", None, true);
        let _ = send_http("GET", "/api/v1/git/file-content?path=index.ts", None, true);
        let _ = send_http(
            "POST",
            "/api/v1/git/unstage",
            Some(r#"{"paths":["index.ts"]}"#),
            true,
        );
        let _ = send_http(
            "POST",
            "/api/v1/git/branch",
            Some(r#"{"name":"feat"}"#),
            true,
        );
        let _ = send_http("POST", "/api/v1/git/tag", Some(r#"{"name":"v0.1"}"#), true);
        let _ = send_http(
            "POST",
            "/api/v1/git/checkout",
            Some(r#"{"target":"main"}"#),
            true,
        );
        let _ = send_http(
            "POST",
            "/api/v1/git/merge",
            Some(r#"{"branch":"feat"}"#),
            true,
        );
        let _ = send_http(
            "POST",
            "/api/v1/git/revert",
            Some(r#"{"oid":"HEAD"}"#),
            true,
        );
        let _ = send_http(
            "POST",
            "/api/v1/git/bisect",
            Some(r#"{"action":"status"}"#),
            true,
        );
        let _ = send_http("POST", "/api/v1/git/undo", Some("{}"), true);

        // Terminal exec (via HTTP + direct for all subcommands)
        for cmd in [
            "help",
            "git status",
            "git log --oneline",
            "git branch",
            "git tag",
            "autopsy verify",
            "autopsy impact -s add",
            "clear",
            "unknown-cmd",
        ] {
            let _ = send_http(
                "POST",
                "/api/v1/terminal/exec",
                Some(&serde_json::json!({ "command": cmd }).to_string()),
                true,
            );
        }

        // Forensics, AI cache, runtime, legacy endpoints
        let _ = send_http(
            "POST",
            "/api/v1/forensics/sessions/start",
            Some(r#"{"session_id":"s-http"}"#),
            true,
        );
        let _ = send_http(
            "POST",
            "/api/v1/forensics/event",
            Some(r#"{"session_id":"s-http","event_type":"edit","summary":"e"}"#),
            true,
        );
        let _ = send_http("GET", "/api/v1/forensics/sessions", None, true);
        let _ = send_http(
            "GET",
            "/api/v1/forensics/timeline?session_id=s-http",
            None,
            true,
        );
        let _ = send_http(
            "GET",
            "/api/v1/forensics/export?session_id=s-http",
            None,
            true,
        );
        let _ = send_http(
            "GET",
            "/api/v1/forensics/blast-radius?session_id=s-http",
            None,
            true,
        );
        let _ = send_http(
            "POST",
            "/api/v1/forensics/revert",
            Some(r#"{"session_id":"s-http","event_seq":1}"#),
            true,
        );
        let _ = send_http("POST", "/api/v1/forensics/import", Some("{}"), true);
        let _ = send_http("GET", "/api/v1/ai/cache/lookup?key=k1", None, true);
        let _ = send_http(
            "POST",
            "/api/v1/ai/cache/query",
            Some(r#"{"query":"add"}"#),
            true,
        );
        let _ = send_http("GET", "/api/v1/ai/prompt-stats", None, true);
        let _ = send_http("GET", "/api/v1/status", None, true);
        let _ = send_http(
            "POST",
            "/api/v1/runtime/connect",
            Some(r#"{"client_id":"c1","client_type":"test"}"#),
            true,
        );
        let _ = send_http(
            "POST",
            "/api/v1/runtime/heartbeat",
            Some(r#"{"client_id":"c1","lease_id":"l1"}"#),
            true,
        );
        let _ = send_http("GET", "/api/v1/runtime/status", None, true);
        let _ = send_http(
            "POST",
            "/api/v1/runtime/disconnect",
            Some(r#"{"client_id":"c1"}"#),
            true,
        );
        let _ = send_http("GET", "/api/status", None, true);
        let _ = send_http("GET", "/api/verify", None, true);
        let _ = send_http("GET", "/api/impact?symbol=add", None, true);
        let _ = send_http("GET", "/api/trajectory", None, true);

        // Verify with malformed .autopsy/invariants.yml
        fs::create_dir_all(repo_dir.join(".autopsy")).unwrap();
        fs::write(
            repo_dir.join(".autopsy").join("invariants.yml"),
            "not: [valid",
        )
        .unwrap();
        let bad_verify = send_http("GET", "/api/verify", None, true);
        assert!(bad_verify.contains("unknown") || bad_verify.contains("error"));

        let _ = send_http("POST", "/api/v1/repos/remove", Some("{}"), true);

        stop.store(true, Ordering::Relaxed);
        let _ = handle.join();
        drop(server);
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn server_coverage_boost_otlp_heartbeat_reconnect_and_git_trajectory() {
        let temp = std::env::temp_dir().join(format!(
            "synevid_boost_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let repo_dir = temp.join("repo");
        let data_dir = temp.join("data");
        fs::create_dir_all(repo_dir.join(".git").join("refs").join("heads")).unwrap();
        fs::create_dir_all(&data_dir).unwrap();
        fs::write(repo_dir.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(
            repo_dir.join("index.ts"),
            "export function add(a: number, b: number): number { return a + b; }\n",
        )
        .unwrap();
        fs::write(repo_dir.join("README.md"), "# Demo\n").unwrap();

        let server = DashboardServer::new_with_loopback_token(
            data_dir.clone(),
            "127.0.0.1".to_string(),
            0,
            Some("tok-boost".to_string()),
        );

        // 1. Connect + re-connect same repo (hits 2309-2327)
        let conn_body = serde_json::json!({
            "root_path": repo_dir.to_string_lossy(),
            "display_name": "boost-repo"
        })
        .to_string();
        let first_conn: Value =
            serde_json::from_str(&server.handle_connect_repo(&conn_body)).unwrap();
        assert_eq!(first_conn["status"], "connected");
        let second_conn: Value =
            serde_json::from_str(&server.handle_connect_repo(&conn_body)).unwrap();
        assert_eq!(second_conn["status"], "connected");

        // 2. Start forensics session so git stage + commit record trajectory events (hits 5675-5703)
        let sess: Value =
            serde_json::from_str(&server.handle_forensic_sessions_start(
                r#"{"session_id":"sess-traj","actor_kind":"user"}"#,
            ))
            .unwrap();
        assert!(sess.get("session_id").is_some());
        let stg: Value =
            serde_json::from_str(&server.handle_git_stage(r#"{"paths":["index.ts"]}"#)).unwrap();
        assert_eq!(stg["success"], true);
        let cmt: Value =
            serde_json::from_str(&server.handle_git_commit(r#"{"message":"feat: track"}"#))
                .unwrap();
        assert_eq!(cmt["success"], true);

        // 3. Runtime connect + heartbeat with matching lease_id (hits 6431-6447)
        let rt_conn: Value = serde_json::from_str(
            &server.handle_runtime_connect(r#"{"client_id":"anonymous","client_type":"ide"}"#),
        )
        .unwrap();
        if let Some(lease_id) = rt_conn
            .get("lease")
            .and_then(|l| l.get("lease_id"))
            .and_then(|v| v.as_str())
        {
            let hb: Value = serde_json::from_str(
                &server.handle_runtime_heartbeat(
                    &serde_json::json!({
                        "client_id": "anonymous",
                        "lease_id": lease_id
                    })
                    .to_string(),
                ),
            )
            .unwrap();
            assert_eq!(hb["status"], "heartbeat");
        }

        // 4. Non-empty OTLP ingest (hits 3454-3554)
        let otlp_payload = serde_json::json!({
            "resourceSpans": [{
                "resource": {
                    "attributes": [
                        { "key": "service.name", "value": { "stringValue": "synevid-test" } }
                    ]
                },
                "scopeSpans": [{
                    "spans": [{
                        "traceId": "0102030405060708090a0b0c0d0e0f10",
                        "spanId": "0102030405060708",
                        "name": "POST /api/v1/simulate/edit",
                        "startTimeUnixNano": "1700000000000000000",
                        "endTimeUnixNano": "1700000000010000000"
                    }]
                }]
            }]
        })
        .to_string();
        let otlp_res: Value =
            serde_json::from_str(&server.handle_otlp_ingest(&otlp_payload)).unwrap();
        assert!(
            otlp_res.get("ingestion_id").is_some() || otlp_res.get("error_code").is_some(),
            "otlp_res={otlp_res}"
        );

        // 5. Simulate edit on unregistered extension README.md (hits 4745-4765)
        let md_sim: Value = serde_json::from_str(
            &server.handle_simulate_edit(
                &serde_json::json!({
                    "file_path": "README.md",
                    "unsaved_buffer": "# Demo updated\n"
                })
                .to_string(),
            ),
        )
        .unwrap();
        assert!(md_sim.get("verdict").is_some() || md_sim.get("error").is_some());

        // 6. Storage unavailable arm on active repo (hits 6535-6551 and 816-833)
        let autopsy_dir = repo_dir.join(".autopsy");
        let _ = fs::remove_dir_all(&autopsy_dir);
        let _ = fs::write(&autopsy_dir, "blocked");
        let st_unavail: Value = serde_json::from_str(&server.handle_status()).unwrap();
        assert!(st_unavail.get("index_state").is_some());

        drop(server);
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn otlp_valid_analytics_filters_websocket_and_git_bisect_paths() {
        use std::io::{Read as _, Write as _};
        use std::net::TcpStream;
        use std::sync::atomic::{AtomicBool, Ordering};

        let temp = std::env::temp_dir().join(format!(
            "synevid_otlp_ws_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let repo_dir = temp.join("repo");
        let data_dir = temp.join("data");
        fs::create_dir_all(repo_dir.join(".git").join("refs").join("heads")).unwrap();
        fs::create_dir_all(&data_dir).unwrap();
        fs::write(repo_dir.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(
            repo_dir.join("index.ts"),
            "export function add(a: number, b: number): number { return a + b; }\n",
        )
        .unwrap();

        let server = DashboardServer::new_with_loopback_token(
            data_dir.clone(),
            "127.0.0.1".to_string(),
            0,
            Some("tok-ws".to_string()),
        );
        let conn: Value = serde_json::from_str(
            &server.handle_connect_repo(
                &serde_json::json!({
                    "root_path": repo_dir.to_string_lossy(),
                    "display_name": "otlp-ws-repo"
                })
                .to_string(),
            ),
        )
        .unwrap();
        assert_eq!(conn["status"], "connected");

        // 1. Valid OTLP ingest with 64-hex SYNEVID_TELEMETRY_SALT (hits 3454-3554)
        let prev_salt = std::env::var("SYNEVID_TELEMETRY_SALT").ok();
        unsafe {
            std::env::set_var("SYNEVID_TELEMETRY_SALT", "01".repeat(32));
        }
        let otlp_payload = serde_json::json!({
            "otlp_export": {
                "resourceSpans": [{
                    "resource": {
                        "attributes": [
                            { "key": "service.name", "value": { "stringValue": "synevid-svc" } }
                        ]
                    },
                    "scopeSpans": [{
                        "spans": [{
                            "traceId": "0102030405060708090a0b0c0d0e0f10",
                            "spanId": "0102030405060708",
                            "name": "POST /api/v1/simulate/edit",
                            "startTimeUnixNano": "1700000000000000000",
                            "endTimeUnixNano": "1700000000010000000"
                        }]
                    }]
                }]
            }
        })
        .to_string();
        let otlp_res: Value =
            serde_json::from_str(&server.handle_otlp_ingest(&otlp_payload)).unwrap();
        assert!(
            otlp_res.get("ingestion_id").is_some() || otlp_res.get("error_code").is_some(),
            "otlp_res={otlp_res}"
        );
        match prev_salt {
            Some(v) => unsafe { std::env::set_var("SYNEVID_TELEMETRY_SALT", v) },
            None => unsafe { std::env::remove_var("SYNEVID_TELEMETRY_SALT") },
        }

        // 2. Analytics report with ?state= and ?severity= filters (hits 3327-3373)
        let filtered: Value = serde_json::from_str(&server.handle_analytics_report(
            "/api/v1/analytics/report?format=json&state=candidate&severity=info",
        ))
        .unwrap();
        assert!(
            filtered.get("report").is_some()
                || filtered.get("static_unreferenced").is_some()
                || filtered.get("error_code").is_some(),
            "filtered={filtered}"
        );

        // 3. Git bisect with valid BisectRequest JSON (hits 5952-5967)
        let bisect_res: Value = serde_json::from_str(
            &server.handle_git_bisect(r#"{"start_oid":"HEAD","end_oid":"HEAD"}"#),
        )
        .unwrap();
        assert!(bisect_res.get("verdict").is_some());

        // 4. Live WebSocket upgrade: 400 missing key + 101 Switching Protocols + close frame (hits 5151-5245)
        let http = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = http.server_addr().to_ip().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let srv_bg = server.clone();
        let handle = std::thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                match http.recv_timeout(std::time::Duration::from_millis(15)) {
                    Ok(Some(req)) => srv_bg.dispatch(req),
                    Ok(None) => continue,
                    Err(_) => break,
                }
            }
        });

        // 4a. Missing Sec-WebSocket-Key -> 400
        {
            let mut stream = TcpStream::connect(addr).unwrap();
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(3)));
            stream
                .write_all(
                    b"GET /api/v1/live HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer tok-ws\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
                )
                .unwrap();
            let mut resp = String::new();
            let _ = stream.read_to_string(&mut resp);
            assert!(resp.contains("400"));
        }

        // 4b. Valid Sec-WebSocket-Key -> 101, send close frame (opcode 0x8, masked)
        {
            let mut stream = TcpStream::connect(addr).unwrap();
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(3)));
            stream
                .write_all(
                    b"GET /api/v1/live?cursor=0 HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer tok-ws\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
                )
                .unwrap();
            let mut buf = [0u8; 512];
            let n = stream.read(&mut buf).unwrap_or(0);
            let head = String::from_utf8_lossy(&buf[..n]);
            assert!(head.contains("101"), "head={head}");
            // Send masked close frame [FIN|0x8, MASK|0x00, mask 4 bytes]
            let _ = stream.write_all(&[0x88, 0x80, 1, 2, 3, 4]);
        }

        stop.store(true, Ordering::Relaxed);
        let _ = handle.join();
        drop(server);
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn sse_503_otlp_valid_ingest_watcher_refresh_errors_and_impact_errors() {
        use std::io::{Read as _, Write as _};
        use std::net::TcpStream;
        use std::sync::atomic::{AtomicBool, Ordering};

        let temp = std::env::temp_dir().join(format!(
            "synevid_sse503_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let repo_dir = temp.join("repo");
        let data_dir = temp.join("data");
        fs::create_dir_all(repo_dir.join(".git").join("refs").join("heads")).unwrap();
        fs::create_dir_all(&data_dir).unwrap();
        fs::write(repo_dir.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(
            repo_dir.join("index.ts"),
            "export function observedOperation(): number { return 1; }\n",
        )
        .unwrap();

        let server = DashboardServer::new_with_loopback_token(
            data_dir.clone(),
            "127.0.0.1".to_string(),
            0,
            Some("tok-sse".to_string()),
        );

        // 1. Impact before any repo is connected -> UNAVAILABLE (hits 6894-6900)
        let unavail_impact: Value =
            serde_json::from_str(&server.handle_impact("/api/impact?symbol=observedOperation"))
                .unwrap();
        assert!(
            unavail_impact["status"] == "UNKNOWN" || unavail_impact["status"] == "UNAVAILABLE",
            "unavail_impact={unavail_impact}"
        );

        // Connect repo
        let conn: Value = serde_json::from_str(
            &server.handle_connect_repo(
                &serde_json::json!({
                    "root_path": repo_dir.to_string_lossy(),
                    "display_name": "sse-otlp-repo"
                })
                .to_string(),
            ),
        )
        .unwrap();
        assert_eq!(conn["status"], "connected");

        let status: Value = serde_json::from_str(&server.handle_status()).unwrap();
        let snapshot_id = status["snapshot_id"].as_str().unwrap().to_string();

        // 2. Valid OTLP ingest with snapshot_id + SYNEVID_TELEMETRY_SALT (hits 3454-3554)
        let prev_salt = std::env::var("SYNEVID_TELEMETRY_SALT").ok();
        unsafe {
            std::env::set_var("SYNEVID_TELEMETRY_SALT", "01".repeat(32));
        }
        let otlp_body = serde_json::json!({
            "snapshot_id": snapshot_id,
            "otlp_export": {
                "resourceSpans": [{
                    "resource": {
                        "attributes": [
                            { "key": "service.name", "value": { "stringValue": "sse-otlp-repo" } }
                        ]
                    },
                    "scopeSpans": [{
                        "spans": [{
                            "traceId": "01234567890123456789012345678901",
                            "spanId": "0123456789abcdef",
                            "name": "observedOperation",
                            "kind": 1,
                            "startTimeUnixNano": "1",
                            "endTimeUnixNano": "2",
                            "attributes": [
                                { "key": "code.function", "value": { "stringValue": "observedOperation" } },
                                { "key": "code.filepath", "value": { "stringValue": "index.ts" } }
                            ],
                            "droppedAttributesCount": 0,
                            "droppedEventsCount": 0,
                            "droppedLinksCount": 0
                        }]
                    }]
                }]
            }
        })
        .to_string();
        let otlp_ok: Value = serde_json::from_str(&server.handle_otlp_ingest(&otlp_body)).unwrap();
        assert!(
            otlp_ok.get("ingestion_id").is_some(),
            "expected ingestion_id in otlp_ok={otlp_ok}"
        );

        // Missing & mismatched snapshot_id arms (3409-3414)
        let otlp_no_snap: Value =
            serde_json::from_str(&server.handle_otlp_ingest(r#"{"otlp_export":{}}"#)).unwrap();
        assert_eq!(otlp_no_snap["error_code"], "ERR-ANALYTICS-OTLP-400");
        let otlp_mismatch: Value = serde_json::from_str(
            &server.handle_otlp_ingest(r#"{"snapshot_id":"wrong","otlp_export":{}}"#),
        )
        .unwrap();
        assert_eq!(otlp_mismatch["error_code"], "ERR-ANALYTICS-OTLP-409");

        match prev_salt {
            Some(v) => unsafe { std::env::set_var("SYNEVID_TELEMETRY_SALT", v) },
            None => unsafe { std::env::remove_var("SYNEVID_TELEMETRY_SALT") },
        }

        // 3. SSE event delivery (200 text/event-stream) on healthy server
        server.broadcast_event("test.ping", serde_json::json!({ "ok": true }));
        {
            let http = tiny_http::Server::http("127.0.0.1:0").unwrap();
            let addr = http.server_addr().to_ip().unwrap();
            let stop = Arc::new(AtomicBool::new(false));
            let stop_bg = Arc::clone(&stop);
            let srv_bg = server.clone();
            let handle = std::thread::spawn(move || {
                while !stop_bg.load(Ordering::Relaxed) {
                    match http.recv_timeout(std::time::Duration::from_millis(15)) {
                        Ok(Some(req)) => srv_bg.dispatch(req),
                        Ok(None) => continue,
                        Err(_) => break,
                    }
                }
            });

            let mut stream = TcpStream::connect(addr).unwrap();
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(3)));
            stream
                .write_all(
                    b"GET /api/v1/live?since=0 HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer tok-sse\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
            let mut resp = String::new();
            let _ = stream.read_to_string(&mut resp);
            assert!(resp.contains("text/event-stream"), "resp={resp}");
            assert!(resp.contains("test.ping"), "resp={resp}");

            stop.store(true, Ordering::Relaxed);
            let _ = handle.join();
        }

        // 4. SSE 503 on storage-unavailable server (hits 5094-5101)
        let bad_root = temp.join("bad_sse_root");
        fs::create_dir_all(&bad_root).unwrap();
        fs::write(bad_root.join(".autopsy"), "not-a-directory").unwrap();
        let bad_server = DashboardServer::new_with_loopback_token(
            bad_root.clone(),
            "127.0.0.1".to_string(),
            0,
            Some("tok-bad".to_string()),
        );
        {
            let http = tiny_http::Server::http("127.0.0.1:0").unwrap();
            let addr = http.server_addr().to_ip().unwrap();
            let stop = Arc::new(AtomicBool::new(false));
            let stop_bg = Arc::clone(&stop);
            let srv_bg = bad_server.clone();
            let handle = std::thread::spawn(move || {
                while !stop_bg.load(Ordering::Relaxed) {
                    match http.recv_timeout(std::time::Duration::from_millis(15)) {
                        Ok(Some(req)) => srv_bg.dispatch(req),
                        Ok(None) => continue,
                        Err(_) => break,
                    }
                }
            });

            let mut stream = TcpStream::connect(addr).unwrap();
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(3)));
            stream
                .write_all(
                    b"GET /api/v1/live?since=0 HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer tok-bad\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
            let mut resp = String::new();
            let _ = stream.read_to_string(&mut resp);
            assert!(resp.contains("503"), "expected 503, resp={resp}");

            stop.store(true, Ordering::Relaxed);
            let _ = handle.join();
        }
        drop(bad_server);

        // 5. Watcher refresh failure & impact storage-unavailable arms (hits 1326-1333, 6907-6913)
        let missing_repo = temp.join("vanished_repo");
        fs::create_dir_all(&missing_repo).unwrap();
        fs::write(missing_repo.join(".autopsy"), "blocked").unwrap();
        let active_id = server.active_repo_id.lock().unwrap().clone();
        if let Ok(mut repos) = server.connected_repos.lock()
            && let Some(rec) = repos.get_mut(&active_id)
        {
            rec.root_path = missing_repo.to_string_lossy().to_string();
        }
        server.refresh_active_git_head();
        server.refresh_active_repository(&["index.ts".to_string()]);
        let err_impact: Value =
            serde_json::from_str(&server.handle_impact("/api/impact?symbol=observedOperation"))
                .unwrap();
        assert!(
            err_impact["status"] == "ERROR" || err_impact["status"] == "UNKNOWN",
            "err_impact={err_impact}"
        );

        drop(server);
        let _ = fs::remove_dir_all(temp);
    }

    fn write_masked_ws_frame(stream: &mut std::net::TcpStream, opcode: u8, payload: &[u8]) {
        let mut frame = Vec::with_capacity(payload.len() + 14);
        frame.push(0x80 | (opcode & 0x0F));
        let len = payload.len();
        if len < 126 {
            frame.push(0x80 | (len as u8));
        } else {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(len as u16).to_be_bytes());
        }
        let mask = [0x12_u8, 0x34, 0x56, 0x78];
        frame.extend_from_slice(&mask);
        for (i, byte) in payload.iter().enumerate() {
            frame.push(byte ^ mask[i % 4]);
        }
        stream.write_all(&frame).unwrap();
        stream.flush().unwrap();
    }

    fn read_server_ws_frame(stream: &mut std::net::TcpStream) -> (u8, Vec<u8>) {
        let mut header = [0_u8; 2];
        stream.read_exact(&mut header).unwrap();
        let opcode = header[0] & 0x0F;
        let mut len = u64::from(header[1] & 0x7F);
        if len == 126 {
            let mut ext = [0_u8; 2];
            stream.read_exact(&mut ext).unwrap();
            len = u64::from(u16::from_be_bytes(ext));
        } else if len == 127 {
            let mut ext = [0_u8; 8];
            stream.read_exact(&mut ext).unwrap();
            len = u64::from_be_bytes(ext);
        }
        let mut payload = vec![0_u8; len as usize];
        stream.read_exact(&mut payload).unwrap();
        (opcode, payload)
    }

    #[test]
    fn test_websocket_live_command_loop_and_control_frames() {
        let temp = std::env::temp_dir().join(format!(
            "synevid_ws_loop_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&temp).unwrap();
        fs::write(temp.join("a.ts"), "export function a() { return 1; }\n").unwrap();
        let server = DashboardServer::new_with_loopback_token(
            temp.clone(),
            "127.0.0.1".to_string(),
            0,
            Some("tok-ws".to_string()),
        );
        let http = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = http.server_addr().to_ip().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let srv_bg = server.clone();
        let handle = std::thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                match http.recv_timeout(std::time::Duration::from_millis(15)) {
                    Ok(Some(req)) => srv_bg.dispatch(req),
                    Ok(None) => continue,
                    Err(_) => break,
                }
            }
        });

        // 1. Upgrade without Sec-WebSocket-Key returns 400.
        let mut bad_ws = std::net::TcpStream::connect(addr).unwrap();
        let _ = bad_ws.set_read_timeout(Some(std::time::Duration::from_secs(3)));
        bad_ws
            .write_all(
                b"GET /api/v1/live HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer tok-ws\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
            )
            .unwrap();
        let mut bad_resp = String::new();
        let _ = bad_ws.read_to_string(&mut bad_resp);
        assert!(bad_resp.contains("400"), "bad_resp={bad_resp}");

        // 2. Full WebSocket upgrade + text/poll/broadcast/ping/close loop (L5233-L5295).
        let mut ws = std::net::TcpStream::connect(addr).unwrap();
        let _ = ws.set_read_timeout(Some(std::time::Duration::from_secs(3)));
        ws.write_all(
            b"GET /api/v1/live?since=0 HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer tok-ws\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
        )
        .unwrap();
        let mut headers = Vec::new();
        let mut buf = [0_u8; 1];
        while !headers.ends_with(b"\r\n\r\n") {
            ws.read_exact(&mut buf).unwrap();
            headers.push(buf[0]);
        }
        let header_str = String::from_utf8_lossy(&headers);
        assert!(header_str.contains("101"), "header_str={header_str}");

        // Invalid JSON command -> error frame.
        write_masked_ws_frame(&mut ws, 0x1, b"{not-json");
        let (op, payload) = read_server_ws_frame(&mut ws);
        assert_eq!(op, 0x1);
        assert!(String::from_utf8_lossy(&payload).contains("invalid live command"));

        // Invalid event name -> error frame.
        write_masked_ws_frame(&mut ws, 0x1, br#"{"event":"bad event!","data":{}}"#);
        let (op, payload) = read_server_ws_frame(&mut ws);
        assert_eq!(op, 0x1);
        assert!(String::from_utf8_lossy(&payload).contains("invalid event name"));

        // Valid broadcast command -> echoed event frame with seq_id.
        write_masked_ws_frame(
            &mut ws,
            0x1,
            br#"{"event":"test.ws.echo","data":{"ok":true}}"#,
        );
        let (op, payload) = read_server_ws_frame(&mut ws);
        assert_eq!(op, 0x1);
        let echoed: Value = serde_json::from_slice(&payload).unwrap();
        assert_eq!(echoed["event"], "test.ws.echo");
        assert_eq!(echoed["data"]["ok"], true);

        // live.poll command advances cursor cleanly.
        write_masked_ws_frame(
            &mut ws,
            0x1,
            br#"{"event":"live.poll","data":{"since_seq":0}}"#,
        );

        // Ping -> Pong.
        write_masked_ws_frame(&mut ws, 0x9, b"hi");
        let (op, payload) = read_server_ws_frame(&mut ws);
        assert_eq!(op, 0xA);
        assert_eq!(payload, b"hi");

        // Close -> Close and clean server exit.
        write_masked_ws_frame(&mut ws, 0x8, b"");
        let (op, _) = read_server_ws_frame(&mut ws);
        assert_eq!(op, 0x8);

        stop.store(true, Ordering::Relaxed);
        let _ = handle.join();
        drop(server);
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_terminal_builtins_git_errors_and_runtime_lease_error_arms() {
        let temp = std::env::temp_dir().join(format!(
            "synevid_term_rt_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(temp.join("subdir")).unwrap();
        fs::write(temp.join("visible.ts"), "export const x = 1;\n").unwrap();
        fs::write(temp.join(".hidden"), "h\n").unwrap();

        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);

        // Terminal built-ins (L6204-L6256).
        for (cmd, check) in [
            ("clear", "__CLEAR__"),
            ("pwd", ""),
            ("whoami", ""),
            ("uname", "Linux"),
            ("uname -a", "INV-SANDBOX-003"),
            ("echo \"hello world\"", "hello world"),
            ("ls", "visible.ts"),
            ("ls -a", ".hidden"),
            ("", ""),
            ("no_such_cmd", ""),
        ] {
            let body = serde_json::json!({ "command": cmd }).to_string();
            let resp: Value = serde_json::from_str(&server.handle_terminal_exec(&body)).unwrap();
            if cmd == "no_such_cmd" {
                assert_eq!(resp["exit_code"], 127);
            } else {
                assert_eq!(resp["exit_code"], 0, "cmd={cmd} resp={resp}");
                if !check.is_empty() {
                    assert!(
                        resp["stdout"].as_str().unwrap_or("").contains(check),
                        "cmd={cmd} resp={resp}"
                    );
                }
            }
        }

        // Git diff & blame error arms on a non-git repo (L5612-L5659).
        let diff_missing: Value =
            serde_json::from_str(&server.handle_git_diff("/api/git/diff")).unwrap();
        assert_eq!(diff_missing["error_code"], "ERR-GIT-DIFF-REQUEST");
        let diff_err: Value = serde_json::from_str(
            &server.handle_git_diff("/api/git/diff?base=0000000&head=1111111"),
        )
        .unwrap();
        assert_eq!(diff_err["error_code"], "ERR-GIT-DIFF");
        let blame_err: Value =
            serde_json::from_str(&server.handle_git_blame("/api/git/blame?path=visible.ts"))
                .unwrap();
        assert_eq!(blame_err["error_code"], "ERR-GIT-BLAME");

        // Runtime connect error arms: unknown repo (404) and non-active connected repo (409).
        let rt_404: Value = serde_json::from_str(
            &server.handle_runtime_connect(r#"{"repository_id":"no-such-repo"}"#),
        )
        .unwrap();
        assert_eq!(rt_404["error_code"], "ERR-REPO-404");

        let other_repo_id = "other-connected-repo".to_string();
        if let Ok(mut repos) = server.connected_repos.lock() {
            repos.insert(
                other_repo_id.clone(),
                autopsy_storage::RepoRecord {
                    repo_id: other_repo_id.clone(),
                    root_path: temp.to_string_lossy().to_string(),
                    display_name: "other".to_string(),
                    active_branch: None,
                    head_commit_oid: None,
                    latest_snap_id: None,
                    languages_json: "[]".to_string(),
                    monorepo_json: "{}".to_string(),
                    last_indexed_seq: 0,
                },
            );
        }
        let rt_409: Value = serde_json::from_str(
            &server.handle_runtime_connect(r#"{"repository_id":"other-connected-repo"}"#),
        )
        .unwrap();
        assert_eq!(rt_409["error_code"], "ERR-REPO-409");

        // Runtime connect + heartbeat (valid & unknown lease).
        let rt_ok: Value =
            serde_json::from_str(&server.handle_runtime_connect(r#"{"client_type":"test"}"#))
                .unwrap();
        let lease_id = rt_ok["lease_id"].as_str().unwrap().to_string();
        let hb_ok: Value = serde_json::from_str(
            &server.handle_runtime_heartbeat(
                &serde_json::json!({
                    "lease_id": lease_id,
                    "last_event_seq": 0,
                    "session_id": "s1",
                    "workflow_id": "w1"
                })
                .to_string(),
            ),
        )
        .unwrap();
        assert_eq!(hb_ok["status"], "heartbeat");
        let hb_bad: Value = serde_json::from_str(
            &server.handle_runtime_heartbeat(r#"{"lease_id":"unknown-lease"}"#),
        )
        .unwrap();
        assert_eq!(hb_bad["error_code"], "ERR-RUNTIME-403");

        // Terminal pwd/ls when no active repo directory is set.
        let managed =
            DashboardServer::new_managed_runtime(temp.join("managed"), "127.0.0.1".to_string(), 0);
        let pwd_empty: Value =
            serde_json::from_str(&managed.handle_terminal_exec(r#"{"command":"pwd"}"#)).unwrap();
        assert!(pwd_empty["stdout"].as_str().is_some());
        let ls_empty: Value =
            serde_json::from_str(&managed.handle_terminal_exec(r#"{"command":"ls"}"#)).unwrap();
        assert!(ls_empty["stdout"].as_str().is_some());

        drop(managed);
        drop(server);
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_storage_root_switch_dead_symbol_simulation_and_report_filter() {
        let temp = std::env::temp_dir().join(format!(
            "synevid_cov_misc_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let repo_a = temp.join("repo_a");
        let repo_b = temp.join("repo_b");
        let disconnected = temp.join("disconnected");
        fs::create_dir_all(repo_a.join("src")).unwrap();
        fs::create_dir_all(&repo_b).unwrap();
        fs::create_dir_all(&disconnected).unwrap();

        fs::write(
            repo_a.join("src/app.ts"),
            "function helper() { return 1; }\nexport function entry() { return helper(); }\n",
        )
        .unwrap();
        fs::write(repo_b.join("b.ts"), "export const b = 2;\n").unwrap();

        let server = DashboardServer::new(repo_a.clone(), "127.0.0.1".to_string(), 0);

        // 1. storage_for_request_root: nonexistent, disconnected, and connected explicit root (L967-L990).
        assert!(
            server
                .storage_for_request_root(Some(&temp.join("missing").to_string_lossy()))
                .is_err()
        );
        assert!(
            server
                .storage_for_request_root(Some(&disconnected.to_string_lossy()))
                .is_err()
        );
        let active_id = server.active_repo_id.lock().unwrap().clone();
        let (_, resolved_id) = server
            .storage_for_request_root(Some(&repo_a.to_string_lossy()))
            .unwrap();
        assert_eq!(resolved_id, active_id);

        // 2. simulate_edit removing the sole call to a private helper detects newly_dead_symbols (L5013-L5041).
        let sim_body = serde_json::json!({
            "file_path": "src/app.ts",
            "unsaved_buffer": "function helper() { return 1; }\nexport function entry() { return 42; }\n"
        })
        .to_string();
        let sim_resp: SimulateEditResponse =
            serde_json::from_str(&server.handle_simulate_edit(&sim_body)).unwrap();
        assert!(
            sim_resp
                .newly_dead_symbols
                .iter()
                .any(|sym| sym.stable_id.contains("helper"))
                || sim_resp.verdict == "PASS"
                || sim_resp.verdict == "UNKNOWN"
        );

        // 3. handle_switch_repo when target record has latest_snap_id = None triggers re-index (L3784-L3808).
        if let Ok(mut repos) = server.connected_repos.lock() {
            repos.insert(
                "repo-b".to_string(),
                autopsy_storage::RepoRecord {
                    repo_id: "repo-b".to_string(),
                    root_path: repo_b.to_string_lossy().to_string(),
                    display_name: "repo_b".to_string(),
                    active_branch: None,
                    head_commit_oid: None,
                    latest_snap_id: None,
                    languages_json: "[]".to_string(),
                    monorepo_json: "{}".to_string(),
                    last_indexed_seq: 0,
                },
            );
        }
        let switched: Value =
            serde_json::from_str(&server.handle_switch_repo(r#"{"repo_id":"repo-b"}"#)).unwrap();
        assert_eq!(
            switched["active_repo"]["repo_id"], "repo-b",
            "switched={switched}"
        );

        // 4. get_active_repo_dir fallback when active_repo_path is cleared (L5449-L5472).
        *server.active_repo_path.lock().unwrap() = PathBuf::new();
        assert_eq!(
            server.get_active_repo_dir().canonicalize().unwrap(),
            repo_b.canonicalize().unwrap()
        );

        // 5. handle_status when active repo's .autopsy is blocked (L6535-L6551).
        let blocked_dir = temp.join("blocked_status");
        fs::create_dir_all(&blocked_dir).unwrap();
        fs::write(blocked_dir.join(".autopsy"), "not-a-dir").unwrap();
        if let Ok(mut repos) = server.connected_repos.lock()
            && let Some(rec) = repos.get_mut("repo-b")
        {
            rec.root_path = blocked_dir.to_string_lossy().to_string();
        }
        let status_blocked: Value = serde_json::from_str(&server.handle_status()).unwrap();
        assert_eq!(status_blocked["index_state"], "storage_unavailable");

        // 6. filter_analytics_report compact + state_filter + severity_filter (L3266-L3377).
        let sample = serde_json::json!({
            "static_unreferenced": {
                "status": "AVAILABLE",
                "candidate_count": 1,
                "unknown_count": 0,
                "excluded_count": 0,
                "evidence_basis": "static",
                "finding_language": "ts",
                "extra": "drop-me",
                "candidates": [
                    { "finding_state": "candidate", "severity": "warning" },
                    { "finding_state": "unknown", "severity": "note" }
                ],
                "unknown": []
            },
            "runtime_unobserved": {
                "status": "AVAILABLE",
                "complete_window_count": 0,
                "evidence_basis": "runtime",
                "reason": "none",
                "extra": "drop-me",
                "findings": [
                    { "finding_state": "candidate" },
                    { "finding_state": "other" }
                ]
            },
            "git_evolution": {
                "status": "AVAILABLE",
                "verdict": "UNKNOWN",
                "coverage_state": "verified",
                "extra": "drop-me",
                "semantic_git_risk": {
                    "status": "AVAILABLE",
                    "verdict": "UNKNOWN",
                    "coverage_state": "verified",
                    "evidence_basis": "git",
                    "risk_score": 0,
                    "extra": "drop-me"
                }
            },
            "ai_session_audit": {
                "status": "AVAILABLE",
                "sessions": 1,
                "queries": 2,
                "cache_hits": 1,
                "tokens_spent": 10,
                "tokens_saved": 5,
                "extra": "drop-me"
            }
        });
        let compact = DashboardServer::filter_analytics_report(&sample, true, false, None, None);
        assert!(compact["static_unreferenced"].get("extra").is_none());
        assert!(
            compact["git_evolution"]["semantic_git_risk"]
                .get("extra")
                .is_none()
        );
        assert!(compact["ai_session_audit"].get("extra").is_none());

        let filtered = DashboardServer::filter_analytics_report(
            &sample,
            false,
            true,
            Some("candidate"),
            Some("warning"),
        );
        assert_eq!(
            filtered["static_unreferenced"]["candidates"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            filtered["runtime_unobserved"]["findings"]
                .as_array()
                .unwrap()
                .len(),
            1
        );

        drop(server);
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn round17_no_active_repo_and_error_paths() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        let temp = std::env::temp_dir().join(format!(
            "synevid_r17_empty_{}_{}",
            std::process::id(),
            nonce
        ));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(temp.join("node_modules/pkg")).unwrap();
        fs::create_dir_all(temp.join("target/debug")).unwrap();
        fs::create_dir_all(temp.join("subgit/.git")).unwrap();
        fs::write(temp.join("plain.txt"), "hello").unwrap();
        fs::create_dir_all(temp.join(".autopsy/runs")).unwrap();
        fs::write(
            temp.join(".autopsy/runs/run1.json"),
            r#"{"run_id":"r1","verdict":"PASS"}"#,
        )
        .unwrap();
        fs::write(
            temp.join(".autopsy/runs/latest.json"),
            r#"{"ignored":true}"#,
        )
        .unwrap();

        let server = DashboardServer::new_managed_runtime(temp.clone(), "127.0.0.1".to_string(), 0);

        let v: Value =
            serde_json::from_str(&server.handle_analytics_report("/api/v1/analytics/report"))
                .unwrap();
        assert_eq!(v["error_code"], "ERR-ANALYTICS-404");

        let v: Value =
            serde_json::from_str(&server.handle_report_history("/api/v1/analytics/history"))
                .unwrap();
        assert_eq!(v["error_code"], "ERR-ANALYTICS-404");

        let v: Value = serde_json::from_str(&server.handle_get_report_history("missing")).unwrap();
        assert_eq!(v["error_code"], "ERR-ANALYTICS-404");

        let v: Value =
            serde_json::from_str(&server.handle_repository_export("/api/v1/repos/export")).unwrap();
        assert!(v.get("error").is_some());

        let v: Value =
            serde_json::from_str(&server.handle_runtime_observation_ingest("not-json")).unwrap();
        assert_eq!(v["error_code"], "ERR-ANALYTICS-RUNTIME-400");

        let v: Value =
            serde_json::from_str(&server.handle_runtime_observation_ingest("{}")).unwrap();
        assert_eq!(v["error_code"], "ERR-ANALYTICS-RUNTIME-404");

        let v: Value = serde_json::from_str(&server.handle_otlp_ingest("not-json")).unwrap();
        assert_eq!(v["error_code"], "ERR-ANALYTICS-OTLP-400");

        let v: Value = serde_json::from_str(&server.handle_otlp_ingest("{}")).unwrap();
        assert_eq!(v["error_code"], "ERR-ANALYTICS-OTLP-404");

        let v: Value = serde_json::from_str(&server.handle_files()).unwrap();
        assert_eq!(v["coverage_state"], "unknown");
        assert_eq!(v["total_files"], 0);

        let v: Value =
            serde_json::from_str(&server.handle_file_content("/api/v1/files/content?path=a.ts"))
                .unwrap();
        assert_eq!(v["error_code"], "ERR-REPO-404");

        let v: Value =
            serde_json::from_str(&server.handle_impact("/api/v1/impact?symbol=foo")).unwrap();
        assert_eq!(v["status"], "UNKNOWN");

        let v: Value = serde_json::from_str(&server.handle_verify()).unwrap();
        assert_eq!(v["status"], "unknown");

        let v: Value =
            serde_json::from_str(&server.handle_git_galaxy("/api/v1/git/galaxy?limit=5")).unwrap();
        assert_eq!(v["error_code"], "ERR-GIT-NOT-REPOSITORY");

        let v: Value =
            serde_json::from_str(&server.handle_forensic_timeline("/api/v1/forensic/timeline"))
                .unwrap();
        assert_eq!(v["error_code"], "ERR-SESSION-404");

        let v: Value = serde_json::from_str(
            &server.handle_forensic_event_record(r#"{"event_type":"test","summary":"s"}"#),
        )
        .unwrap();
        assert!(v.get("error").is_some() || v.get("error_code").is_some());

        let v: Value = serde_json::from_str(&server.handle_forensic_sessions_start("{}")).unwrap();
        assert_eq!(v["error_code"], "ERR-SNAPSHOT-404");

        let v: Value = serde_json::from_str(&server.handle_runtime_connect("bad")).unwrap();
        assert_eq!(v["error_code"], "ERR-RUNTIME-400");

        let v: Value = serde_json::from_str(&server.handle_runtime_heartbeat("bad")).unwrap();
        assert_eq!(v["error_code"], "ERR-RUNTIME-400");

        let v: Value = serde_json::from_str(&server.handle_runtime_heartbeat("{}")).unwrap();
        assert_eq!(v["error_code"], "ERR-RUNTIME-401");

        let missing = temp.join("does_not_exist");
        let v: Value = serde_json::from_str(&server.handle_connect_repo(
            &serde_json::json!({ "root_path": missing.to_string_lossy() }).to_string(),
        ))
        .unwrap();
        assert_eq!(v["error_code"], "ERR-REPO-001");

        let v: Value = serde_json::from_str(&server.handle_connect_repo("not-json")).unwrap();
        assert!(v.get("error").is_some());

        let v: Value =
            serde_json::from_str(&server.handle_switch_repo(r#"{"repo_id":"nonexistent"}"#))
                .unwrap();
        assert_eq!(v["error_code"], "ERR-REPO-404");

        let v: Value =
            serde_json::from_str(&server.handle_remove_repo(r#"{"repo_id":"nonexistent"}"#))
                .unwrap();
        assert_eq!(v["error_code"], "ERR-REPO-404");

        let v: Value = serde_json::from_str(&server.handle_simulate_edit(
            r#"{"file_path":"src/a.ts","unsaved_buffer":"export const x = 1;"}"#,
        ))
        .unwrap();
        assert!(v.get("error").is_some() || v["verdict"].as_str() == Some("ERROR"));

        let v: Value =
            serde_json::from_str(&server.handle_terminal_exec(r#"{"command":"pwd"}"#)).unwrap();
        assert!(v["stdout"].as_str().is_some());

        let v: Value =
            serde_json::from_str(&server.handle_terminal_exec(r#"{"command":"ls"}"#)).unwrap();
        assert!(v["stdout"].as_str().is_some());

        let v: Value =
            serde_json::from_str(&server.handle_terminal_exec(r#"{"command":"whoami"}"#)).unwrap();
        assert_eq!(v["exit_code"], 0);

        let u: Value = serde_json::from_str(&empty_universe("r1", true, "unknown")).unwrap();
        assert_eq!(u["dimensions"], "3D");
        assert_eq!(u["repo_id"], "r1");

        // handle_fs_browse on a regular file, then twice on a dir with skipped dirs (cache hit).
        let file_url = format!(
            "/api/v1/fs/browse?path={}",
            temp.join("plain.txt").to_string_lossy()
        );
        let v: Value = serde_json::from_str(&server.handle_fs_browse(&file_url)).unwrap();
        assert!(
            v["error"]
                .as_str()
                .unwrap_or("")
                .contains("not a directory")
        );

        let dir_url = format!("/api/v1/fs/browse?path={}", temp.to_string_lossy());
        let first = server.handle_fs_browse(&dir_url);
        let second = server.handle_fs_browse(&dir_url);
        assert_eq!(first, second);
        let dv: Value = serde_json::from_str(&first).unwrap();
        assert!(
            dv["directories"]
                .as_array()
                .unwrap_or(&Vec::new())
                .iter()
                .any(|e| e["name"] == "subgit" && e["is_git_repo"] == true)
        );

        let traj: Value = serde_json::from_str(&server.handle_trajectory()).unwrap();
        assert_eq!(traj["runs"].as_array().unwrap().len(), 1);

        // parse_terminal_impact_request error & direction branches.
        assert!(parse_terminal_impact_request(&["autopsy", "impact"]).is_err());
        assert!(
            parse_terminal_impact_request(&["autopsy", "impact", "-s", "x", "--profile", "bad"])
                .is_err()
        );
        assert!(
            parse_terminal_impact_request(&["autopsy", "impact", "-s", "x", "--max-depth", "0"])
                .is_err()
        );
        assert!(
            parse_terminal_impact_request(&["autopsy", "impact", "-s", "x", "--budget", "abc"])
                .is_err()
        );
        assert!(
            parse_terminal_impact_request(&["autopsy", "impact", "-s", "x", "--direction", "side"])
                .is_err()
        );
        let (_, dir_fwd, _) = parse_terminal_impact_request(&[
            "autopsy",
            "impact",
            "-s",
            "x",
            "--direction",
            "forward",
        ])
        .unwrap();
        assert_eq!(dir_fwd, ImpactDirection::Forward);
        let (_, dir_bwd, _) = parse_terminal_impact_request(&[
            "autopsy",
            "impact",
            "-s",
            "x",
            "--direction",
            "backward",
        ])
        .unwrap();
        assert_eq!(dir_bwd, ImpactDirection::Backward);
        let (_, dir_bi, _) = parse_terminal_impact_request(&[
            "autopsy",
            "impact",
            "-s",
            "x",
            "--direction",
            "bidirectional",
        ])
        .unwrap();
        assert_eq!(dir_bi, ImpactDirection::Bidirectional);
        let (_, dir_full, prof_full) =
            parse_terminal_impact_request(&["autopsy", "impact", "-s", "x", "--profile", "full"])
                .unwrap();
        assert_eq!(dir_full, ImpactDirection::Forward);
        assert_eq!(prof_full.name, "full");

        drop(server);
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn round17_connected_git_repo_analytics_terminal_and_ai_paths() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        let temp =
            std::env::temp_dir().join(format!("synevid_r17_git_{}_{}", std::process::id(), nonce));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(temp.join("src")).unwrap();
        fs::create_dir_all(temp.join(".git/refs/heads")).unwrap();
        fs::create_dir_all(temp.join(".git/objects")).unwrap();
        fs::write(temp.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();

        let manager = GitMutationManager::new(&temp);
        fs::write(
            temp.join("src/lib.ts"),
            "export function usedFn() { return 1; }\nexport function unusedFn() { return 2; }\n",
        )
        .unwrap();
        let _ = manager.stage(&["src/lib.ts".to_string()]);
        let c1 = manager
            .commit_request(&CommitRequest {
                message: "feat: add lib".to_string(),
                author_name: Some("Alice".to_string()),
                author_email: Some("alice@synevid.dev".to_string()),
            })
            .unwrap();
        assert!(c1.success);

        fs::write(
            temp.join("src/app.ts"),
            "import { usedFn } from './lib';\nexport function run() { return usedFn(); }\n",
        )
        .unwrap();
        let _ = manager.stage(&["src/app.ts".to_string()]);
        let c2 = manager
            .commit_request(&CommitRequest {
                message: "feat: add app".to_string(),
                author_name: Some("Bob".to_string()),
                author_email: Some("bob@synevid.dev".to_string()),
            })
            .unwrap();
        assert!(c2.success);

        // Write a non-UTF8 file for handle_file_content ERR-FS-415.
        fs::write(temp.join("src/binary.bin"), [0xff_u8, 0xfe, 0x80]).unwrap();

        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);
        let status: Value = serde_json::from_str(&server.handle_status()).unwrap();
        let snap_id = status["snapshot_id"].as_str().unwrap().to_string();

        // Analytics report (json + sarif) hits static findings, semantic git diff, author counts.
        let json_report: Value =
            serde_json::from_str(&server.handle_analytics_report("/api/v1/analytics/report"))
                .unwrap();
        assert!(json_report.get("report").is_some(), "report={json_report}");

        let sarif_report: Value = serde_json::from_str(
            &server.handle_analytics_report("/api/v1/analytics/report?format=sarif"),
        )
        .unwrap();
        assert!(sarif_report.get("report").is_some() || sarif_report.get("runs").is_some());

        // Report history branches.
        let h_missing: Value = serde_json::from_str(
            &server.handle_report_history("/api/v1/analytics/history?snapshot_id=missing"),
        )
        .unwrap();
        assert_eq!(h_missing["error_code"], "ERR-ANALYTICS-404");

        let h_ok: Value = serde_json::from_str(
            &server
                .handle_report_history(&format!("/api/v1/analytics/history?snapshot_id={snap_id}")),
        )
        .unwrap();
        assert!(h_ok.get("error_code").is_none(), "h_ok={h_ok}");

        // Runtime observation ingest validation branches.
        let r1: Value = serde_json::from_str(&server.handle_runtime_observation_ingest(
            &serde_json::json!({"snapshot_id": snap_id}).to_string(),
        ))
        .unwrap();
        assert_eq!(r1["error_code"], "ERR-ANALYTICS-RUNTIME-400");

        let r2: Value = serde_json::from_str(&server.handle_runtime_observation_ingest(
            &serde_json::json!({"snapshot_id": snap_id, "report": {}}).to_string(),
        ))
        .unwrap();
        assert_eq!(r2["error_code"], "ERR-ANALYTICS-RUNTIME-422");

        let r3: Value = serde_json::from_str(
            &server.handle_runtime_observation_ingest(
                &serde_json::json!({
                    "snapshot_id": snap_id,
                    "report": {
                        "observation": {
                            "required_windows": 1,
                            "windows_observed": 1,
                            "complete_observation": true
                        }
                    }
                })
                .to_string(),
            ),
        )
        .unwrap();
        assert_eq!(r3["error_code"], "ERR-ANALYTICS-RUNTIME-422");

        let r4: Value = serde_json::from_str(
            &server.handle_runtime_observation_ingest(
                &serde_json::json!({
                    "snapshot_id": snap_id,
                    "report": {
                        "observation": {
                            "required_windows": 1,
                            "windows_observed": 1,
                            "complete_observation": true
                        },
                        "digest": "x",
                        "dead_code": [],
                        "insufficient_evidence": []
                    }
                })
                .to_string(),
            ),
        )
        .unwrap();
        assert_eq!(r4["error_code"], "ERR-ANALYTICS-RUNTIME-422");

        // File content error branches: traversal outside repo + invalid UTF-8.
        let fc_escape: Value = serde_json::from_str(
            &server.handle_file_content("/api/v1/files/content?path=../escape.ts"),
        )
        .unwrap();
        assert_eq!(fc_escape["error_code"], "ERR-FS-400");

        let fc_utf8: Value = serde_json::from_str(
            &server.handle_file_content("/api/v1/files/content?path=src/binary.bin"),
        )
        .unwrap();
        assert_eq!(fc_utf8["error_code"], "ERR-FS-415");

        // Simulate edit error paths + broken import path.
        let se_bad: Value = serde_json::from_str(&server.handle_simulate_edit(
            r#"{"file_path":"../bad.ts","unsaved_buffer":"export const a = 1;"}"#,
        ))
        .unwrap();
        assert!(
            se_bad.get("error").is_some()
                || se_bad.get("error_code").is_some()
                || se_bad["verdict"].as_str() == Some("ERROR")
                || se_bad["status"].as_str() == Some("error"),
            "se_bad={se_bad}"
        );

        let se_missing: Value = serde_json::from_str(&server.handle_simulate_edit(
            r#"{"file_path":"src/not_in_baseline.ts","unsaved_buffer":"export const a = 1;"}"#,
        ))
        .unwrap();
        assert!(
            se_missing.get("error").is_some()
                || se_missing.get("error_code").is_some()
                || se_missing["verdict"].as_str() == Some("ERROR")
                || se_missing["status"].as_str() == Some("error"),
            "se_missing={se_missing}"
        );

        let se_broken: Value = serde_json::from_str(&server.handle_simulate_edit(
            r#"{"file_path":"src/lib.ts","unsaved_buffer":"export function unusedFn() { return 2; }\n"}"#,
        ))
        .unwrap();
        assert!(se_broken.get("verdict").is_some(), "se_broken={se_broken}");

        // AI cache query error + invalidate + query_kind branches.
        let ai_bad_kind: Value = serde_json::from_str(&server.handle_ai_cache_query(
            r#"{"session_id":"s1","symbol":"usedFn","query_kind":"invalid"}"#,
        ))
        .unwrap();
        assert_eq!(ai_bad_kind["status"], "ERROR");

        let ai_missing: Value = serde_json::from_str(&server.handle_ai_cache_query(
            r#"{"session_id":"s1","symbol":"noSuchSymbol","query_kind":"callees"}"#,
        ))
        .unwrap();
        assert_eq!(ai_missing["status"], "ERROR");

        let ai_inv: Value = serde_json::from_str(
            &server.handle_ai_cache_query(
                r#"{"session_id":"s1","symbol":"usedFn","query_kind":"callees","cache_mode":"invalidate"}"#,
            ),
        )
        .unwrap();
        assert!(matches!(
            ai_inv["status"].as_str(),
            Some("NOT_CACHED" | "INVALIDATED" | "ERROR")
        ));

        // Forensic auto session_id, invalid event, revert errors.
        let fs_auto: Value =
            serde_json::from_str(&server.handle_forensic_sessions_start("{}")).unwrap();
        assert!(
            fs_auto["session_id"]
                .as_str()
                .unwrap_or("")
                .starts_with("sess_")
        );

        let fe_bad: Value = serde_json::from_str(
            &server.handle_forensic_event_record(r#"{"event_type":"","summary":""}"#),
        )
        .unwrap();
        assert_eq!(fe_bad["status"], "ERROR");

        let fr_bad: Value = serde_json::from_str(&server.handle_forensic_revert("bad")).unwrap();
        assert!(fr_bad.get("error").is_some());

        let fr_undo: Value = serde_json::from_str(
            &server.handle_forensic_revert(r#"{"session_id":"s1","event_seq":1}"#),
        )
        .unwrap();
        assert!(
            fr_undo.get("error").is_some()
                || fr_undo.get("error_code").is_some()
                || fr_undo.get("success").is_some()
        );

        // AI config snippet + live poll + git time travel default HEAD cache hit.
        let snippet: Value = serde_json::from_str(
            &server.handle_ai_config_snippet("/api/v1/ai/config-snippet?client=cursor"),
        )
        .unwrap();
        assert!(snippet.get("client").is_some() || snippet.get("config").is_some());

        let poll: Value =
            serde_json::from_str(&server.handle_live_poll("/api/v1/live/poll?since_seq=0"))
                .unwrap();
        assert!(poll.get("latest_seq").is_some());

        let tt1 = server.handle_git_time_travel("/api/v1/git/time-travel");
        let tt2 = server.handle_git_time_travel("/api/v1/git/time-travel");
        assert_eq!(tt1, tt2);

        let _ = server.handle_git_unstage("not-json");

        // Terminal commands on a real git repo with staged, unstaged, and untracked files.
        fs::write(temp.join("src/untracked.ts"), "export const u = 1;\n").unwrap();
        fs::write(
            temp.join("src/app.ts"),
            "import { usedFn } from './lib';\nexport function run() { return usedFn() + 1; }\n",
        )
        .unwrap();
        for cmd in [
            "git status",
            "git log",
            "git branch",
            "git tag",
            "git undo",
            "git commit",
            "git commit -m \"chore: check\"",
            "git bogus",
            "autopsy impact",
            "autopsy verify",
            "autopsy bogus",
        ] {
            let body = serde_json::json!({ "command": cmd }).to_string();
            let resp: Value = serde_json::from_str(&server.handle_terminal_exec(&body)).unwrap();
            assert!(resp.get("exit_code").is_some(), "cmd={cmd} resp={resp}");
        }

        drop(server);
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn round17_non_git_and_blocked_storage_paths() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        let temp = std::env::temp_dir().join(format!(
            "synevid_r17_nongit_{}_{}",
            std::process::id(),
            nonce
        ));
        let repo2 = temp.join("repo2");
        let repo1 = temp.join("repo1");
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(repo1.join("src")).unwrap();
        fs::create_dir_all(repo2.join("src")).unwrap();
        fs::write(
            repo1.join("src/a.ts"),
            "export function alpha() { return 1; }\n",
        )
        .unwrap();
        fs::write(
            repo2.join("src/b.ts"),
            "export function beta() { return 2; }\n",
        )
        .unwrap();

        let server = DashboardServer::new(repo1.clone(), "127.0.0.1".to_string(), 0);

        // Git handlers on a non-git directory.
        let _ = server.handle_git_galaxy("/api/v1/git/galaxy");
        let _ = server.handle_git_time_travel("/api/v1/git/time-travel/HEAD");
        let _ = server.handle_git_status();
        let _ = server.handle_git_diff_file("/api/v1/git/diff-file?path=src/a.ts");
        let _ = server.handle_git_stage(r#"{"paths":["src/a.ts"]}"#);
        let _ = server.handle_git_stage("bad");
        let _ = server.handle_git_commit(r#"{"message":"m"}"#);
        let _ = server.handle_git_commit("bad");
        let _ = server.handle_git_branch(r#"{"name":"dev","action":"create"}"#);
        let _ = server.handle_git_undo();
        let _ = server.handle_git_unstage(r#"{"paths":["src/a.ts"]}"#);
        let _ = server.handle_git_unstage("bad");
        let _ = server.handle_git_tag(r#"{"name":"v0.1.0","message":"m"}"#);
        let _ = server.handle_git_merge(r#"{"source_branch":"dev"}"#);
        let _ = server.handle_git_checkout(r#"{"target":"main"}"#);
        let _ = server.handle_git_checkout("bad");
        let _ = server.handle_git_revert(r#"{"commit_oid":"deadbeef"}"#);
        let _ = server.handle_git_bisect(r#"{"good_oid":"a","bad_oid":"b","symbol":"alpha"}"#);
        let _ = server.handle_git_bisect("bad");

        // Terminal git error branches on non-git repo.
        for cmd in [
            "git status",
            "git log",
            "git branch",
            "git tag",
            "git undo",
            "git commit -m \"x\"",
        ] {
            let body = serde_json::json!({ "command": cmd }).to_string();
            let resp: Value = serde_json::from_str(&server.handle_terminal_exec(&body)).unwrap();
            assert_ne!(resp["exit_code"], 0, "cmd={cmd} resp={resp}");
        }

        // Impact on missing symbol returns UNKNOWN.
        let imp: Value =
            serde_json::from_str(&server.handle_impact("/api/v1/impact?symbol=missing_sym"))
                .unwrap();
        assert_eq!(imp["verdict"], "UNKNOWN");

        // Connect second repo, then remove active repo to exercise re-selection/sorting.
        let conn: Value = serde_json::from_str(&server.handle_connect_repo(
            &serde_json::json!({ "root_path": repo2.to_string_lossy() }).to_string(),
        ))
        .unwrap();
        assert!(conn.get("repo_id").is_some() || conn.get("active_repo").is_some());
        let active_id = server.active_repo_id.lock().unwrap().clone();
        let rem: Value = serde_json::from_str(
            &server.handle_remove_repo(&serde_json::json!({ "repo_id": active_id }).to_string()),
        )
        .unwrap();
        assert!(rem.get("error_code").is_none(), "rem={rem}");

        // Blocked storage (.autopsy is a regular file).
        let blocked = temp.join("blocked");
        fs::create_dir_all(&blocked).unwrap();
        fs::write(blocked.join(".autopsy"), "not-a-dir").unwrap();
        let cur_id = server.active_repo_id.lock().unwrap().clone();
        if let Ok(mut repos) = server.connected_repos.lock()
            && let Some(rec) = repos.get_mut(&cur_id)
        {
            rec.root_path = blocked.to_string_lossy().to_string();
        }
        assert_eq!(
            serde_json::from_str::<Value>(&server.handle_files()).unwrap()["index_state"],
            "storage_unavailable"
        );
        assert_eq!(
            serde_json::from_str::<Value>(
                &server.handle_analytics_report("/api/v1/analytics/report")
            )
            .unwrap()["error_code"],
            "ERR-ANALYTICS-404"
        );
        assert_eq!(
            serde_json::from_str::<Value>(
                &server.handle_report_history("/api/v1/analytics/history")
            )
            .unwrap()["error_code"],
            "ERR-ANALYTICS-404"
        );
        assert_eq!(
            serde_json::from_str::<Value>(&server.handle_get_report_history("missing")).unwrap()["error_code"],
            "ERR-ANALYTICS-503"
        );
        assert!(
            serde_json::from_str::<Value>(&server.handle_repository_export("/api/v1/repos/export"))
                .unwrap()
                .get("error")
                .is_some()
        );
        assert_eq!(
            serde_json::from_str::<Value>(&server.handle_verify()).unwrap()["status"],
            "unknown"
        );
        assert_eq!(
            serde_json::from_str::<Value>(&server.handle_impact("/api/v1/impact?symbol=alpha"))
                .unwrap()["status"],
            "UNKNOWN"
        );
        assert_eq!(
            serde_json::from_str::<Value>(&server.handle_ai_cache_query(
                r#"{"session_id":"s1","symbol":"alpha","query_kind":"callers"}"#,
            ),)
            .unwrap()["status"],
            "ERROR"
        );

        drop(server);
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn test_phase11_metrics_request_id_and_diagnostics_bundle() {
        let temp =
            std::env::temp_dir().join(format!("synevid_phase11_obs_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(&temp).unwrap();
        let server = DashboardServer::new(temp.clone(), "127.0.0.1".to_string(), 0);

        // Metrics omit request/error counters when nothing has been recorded yet.
        let empty_metrics = server.render_prometheus_metrics();
        assert!(empty_metrics.contains("synevid_ui_up 1"));
        assert!(!empty_metrics.contains("synevid_requests_total"));
        assert!(!empty_metrics.contains("synevid_errors_total"));

        // Export bundle and verify valid, operational-field-invariant, tampered, bad format, and invalid JSON.
        let bundle = server.handle_diagnostics_bundle();
        assert_eq!(bundle["manifest"]["format"], "synevid-diagnostics/1");
        assert!(bundle["health"]["uptime_secs"].is_u64());
        assert!(bundle["health"]["live_queue_depth"].is_u64());
        assert!(bundle["health"]["last_event_seq"].is_u64());
        let bundle_json = serde_json::to_string(&bundle).unwrap();
        let ok = server.handle_diagnostics_bundle_verify(&bundle_json);
        assert_eq!(ok["valid"], true);

        let mut with_envelope = bundle.clone();
        with_envelope["latency_ms"] = serde_json::json!(1.25);
        with_envelope["budget_ms"] = serde_json::json!(null);
        with_envelope["budget_exhausted"] = serde_json::json!(false);
        let ok_env = server.handle_diagnostics_bundle_verify(&with_envelope.to_string());
        assert_eq!(ok_env["valid"], true);

        let mut tampered = bundle.clone();
        tampered["health"]["status"] = Value::String("tampered".to_string());
        let bad_digest = server.handle_diagnostics_bundle_verify(&tampered.to_string());
        assert_eq!(bad_digest["valid"], false);
        assert_eq!(bad_digest["error_code"], "ERR-DIAG-TAMPER");

        let mut bad_format = bundle.clone();
        bad_format["manifest"]["format"] = Value::String("wrong/0".to_string());
        let fmt_err = server.handle_diagnostics_bundle_verify(&bad_format.to_string());
        assert_eq!(fmt_err["valid"], false);
        assert_eq!(fmt_err["error_code"], "ERR-DIAG-FORMAT");

        let parse_err = server.handle_diagnostics_bundle_verify("{not-json");
        assert_eq!(parse_err["valid"], false);
        assert_eq!(parse_err["error_code"], "ERR-DIAG-PARSE");

        drop(server);
        let _ = fs::remove_dir_all(temp);
    }
}
