# Test Architecture

Technical architecture of the SynEvid test infrastructure.

---

## Overview

The test infrastructure follows a layered architecture with strict separation between test types, clear dependency boundaries, and deterministic execution guarantees.

---

## Test Layer Hierarchy

```
┌─────────────────────────────────────────────────────────────┐
│                    Test Execution Layer                      │
│  (Makefile, CI scripts, orchestration)                      │
├─────────────────────────────────────────────────────────────┤
│                    Test Suites Layer                         │
│  ┌──────────┬──────────┬────────┬────────┬──────────────┐   │
│  │  Unit    │ Integ.   │ Chaos  │ Stress │   SOAP       │   │
│  │  Tests   │ Tests    │ Tests  │ Tests  │  Tests       │   │
│  └──────────┴──────────┴────────┴────────┴──────────────┘   │
├─────────────────────────────────────────────────────────────┤
│                    Test Support Layer                        │
│  (Daemon management, Temp repos, Evidence, Fixtures)        │
├─────────────────────────────────────────────────────────────┤
│                    Core Engine Layer                         │
│  (autopsy-*, crates, adapters, storage, graph)              │
└─────────────────────────────────────────────────────────────┘
```

---

## Test Types

### Unit Tests (`tests/unit/`)
- **Scope**: Individual crate public APIs
- **Isolation**: No process boundaries, no I/O
- **Determinism**: 100% required
- **Parallel**: Full parallelism

### Integration Tests (`tests/integration/`)
- **Scope**: Cross-crate workflows, real I/O
- **Processes**: Real daemon subprocesses
- **Storage**: Real SQLite databases
- **Fixtures**: Real repository fixtures

### Chaos/Falsification Tests (`tests/chaos/`)
- **Scope**: Failure injection, boundary testing
- **Techniques**: Corruption, truncation, resource exhaustion
- **Verification**: Graceful degradation, not crashes

### Stress/Performance Tests (`tests/stress/`)
- **Scope**: Resource bounds, concurrency, scale
- **Metrics**: Memory, CPU, latency, throughput
- **Thresholds**: Explicit budgets, not soft limits

### Browser E2E Tests (`apps/web/e2e/`)
- **Framework**: Playwright
- **Browsers**: 16 configurations (4 browsers × 4 modes)
- **Evidence**: Traces, screenshots, videos, network logs

### Electron E2E Tests (`apps/desktop-electron/test/`)
- **Framework**: Node.js test runner
- **Scenarios**: Smoke, lifecycle, packaged, stress, SOAP
- **Runtime**: Packaged and source parity

---

## Support Infrastructure (`tests/support/`)

| Utility | Purpose |
|---------|---------|
| `daemon.rs` | Daemon spawn, health check, lifecycle |
| `temp_repo.rs` | Fixture cloning, git initialization |
| `evidence.rs` | Digest verification, envelope loading |
| `fixtures.rs` | Fixture loading helpers |

### Daemon Management (`daemon.rs`)
```rust
pub struct DaemonHandle {
    pub child: Child,
    pub url: String,
    pub token: String,
}

impl DaemonHandle {
    pub async fn spawn() -> Result<Self> { ... }
    async fn wait_healthy(&self) -> Result<()> { ... }
    pub fn kill(&mut self) { ... }
}
```

- Spawns `autopsy-daemon` on random port
- Waits for `/api/v1/health` endpoint
- Auto-kill on drop

### Temp Repo (`temp_repo.rs`)
```rust
pub struct TempRepo {
    pub path: PathBuf,
    _tempdir: tempfile::TempDir,
}

impl TempRepo {
    pub fn from_fixture(name: &str) -> Result<Self> { ... }
    pub fn empty() -> Result<Self> { ... }
    pub fn init_git(&self) -> Result<()> { ... }
}
```

- Clones fixture to temp directory
- Initializes git with test identity
- Auto-cleanup on drop

---

## Fixture Architecture

### Repository Fixtures (`tests/fixtures/repos/`)
```
fixtures/repos/
├── minimal/              # 1 file, 1 symbol
├── rust_lib/             # Real crate
├── ts_monorepo/          # TypeScript monorepo
├── python_pkg/           # Python + C extensions
├── go_module/            # Go + CGO
├── git_complex/          # 100 commits, 5 branches
├── impact_baseline/      # Impact analysis baseline
├── impact_add_function/  # Add function
├── impact_delete_function/ # Delete function
├── impact_change_signature/ # Signature change
├── impact_add_import/    # Add import
├── verify_invariants_pass/   # All pass
├── verify_invariants_fail/   # Known violations
├── verify_partial/         # Dynamic imports
├── verify_unknown/         # eval, FFI
├── session_basic/        # Simple session
├── session_complex/      # Multi-file session
├── session_replay/       # Replay with divergence
├── cross_client/         # Cross-client parity
└── chaos/                # Chaos fixtures
```

Each fixture:
- `MANIFEST.json` — Expected symbols, edges, invariants
- `src/` — Source code (language-appropriate)
- Language configs: `Cargo.toml`, `package.json`, `pyproject.toml`, `go.mod`

---

## Golden Fixtures Architecture

```
tests/fixtures/golden/
├── envelopes/
│   ├── baseline_minimal.bin
│   ├── impact_add_function.bin
│   ├── verify_pass.bin
│   ├── verify_fail.bin
│   └── verify_partial.bin
├── receipts/
│   ├── baseline_receipt.json
│   ├── impact_receipt.json
│   └── verify_receipt.json
├── digests/
│   └── SHA256SUMS.txt
└── schemas/
    ├── evidence-envelope.schema.json
    └── receipt.schema.json
```

### Properties
- **Immutable**: Never modified after creation
- **Deterministic**: Produced by real execution
- **Verified**: BLAKE3 digest matches receipt
- **Schema-validated**: Against JSON schemas
- **Integrity**: SHA256SUMS.txt integrity manifest

---

## Evidence Architecture

### Evidence Envelope
```rust
struct EvidenceEnvelope {
    operation_id: String,           // BLAKE3 over canonical request
    repository_id: Option<String>,
    canonical_path: Option<String>,
    snapshot_id: Option<String>,
    session_id: Option<String>,
    workflow_id: Option<String>,
    event_seq: Option<i64>,
    verdict: Verdict,
    coverage_state: CoverageState,
    warnings: Vec<String>,
    latency_ms: Option<f64>,
    blake3_digest: String,
    evidence_receipt: EvidenceReceipt,
    payload: serde_json::Value,
}
```

### Evidence Receipt
```rust
struct EvidenceReceipt {
    algorithm: String,      // "blake3"
    digest: String,         // BLAKE3 digest
    source: String,         // "baseline" | "impact" | "verify" | ...
    test_reference: String, // Schema reference
    timestamp: DateTime<Utc>,
    engine_version: String,
    adapter_versions: BTreeMap<String, String>,
}
```

### Verification
```rust
pub fn verify_receipt(envelope: &EvidenceEnvelope) -> Result<()> {
    let digest = blake3::hash(envelope.canonical_bytes()?);
    ensure!(digest.as_bytes() == envelope.evidence_receipt().digest.as_bytes(),
            "Receipt digest mismatch");
    Ok(())
}
```

---

## CI/CD Architecture

### GitHub Actions Workflow (`.github/workflows/ci.yml`)

```
┌─────────────┐
│   rust      │ ──► lint, format, unit, integration, chaos, stress, SOAP, security, CLI E2E
└─────────────┘
       │
       ▼
┌─────────────┐
│   web       │ ──► npm ci, playwright install, daemon, Playwright per-PR scope (a11y + states, gated); weekly full suite separate
└─────────────┘
       │
       ▼
┌─────────────┐
│  electron   │ ──► build, test (Windows)
└─────────────┘
       │
       ▼
┌─────────────┐
│  coverage   │ ──► genhtml, upload
└─────────────┘
       │
       ▼
┌─────────────┐
│    gate     │ ──► Final gate on main
└─────────────┘
```

### Jobs
| Job | Runner | Dependencies |
|-----|--------|--------------|
| `rust-format` / `rust-clippy` / `static-analysis` | ubuntu-latest | — |
| `rust-test` (3-OS matrix) / `doc-test` | ubuntu/windows/macos | — |
| `coverage` | ubuntu-latest | — |
| `benchmarks` | ubuntu-latest | — |
| `build-release` | ubuntu-latest | — |
| `node-test` | ubuntu-latest | `build-release` |
| `playwright` (per-PR: a11y + states, gated) | ubuntu-latest | `build-release` |
| `electron` | windows-latest | — |
| `verify-arch` / `verify-determinism` | ubuntu-latest | — |
| `gate-g9` | ubuntu-latest | `build-release` |

Weekly/scheduled (separate workflows): `mutation.yml` (≥80% gate,
evidence 133), `playwright-full.yml` (full suites, `continue-on-error`
until weekly-only specs are rewritten).

---

## Test Data Flow

```
┌──────────────┐     ┌──────────────┐     ┌──────────────┐
│   Fixture    │────►│   Execute    │────►│  Evidence    │
│  (Source)    │     │  (Engine)    │     │  Envelope    │
└──────────────┘     └──────────────┘     └──────┬───────┘
                                                  │
                    ┌─────────────────────────────┘
                    ▼
            ┌──────────────┐
            │  Golden      │
            │  Fixture     │
            │  (Golden)    │
            └──────┬───────┘
                   │
          ┌────────┴────────┐
          ▼                 ▼
    ┌───────────┐     ┌───────────┐
    │  Verify   │     │  Compare  │
    │  Digest   │     │  Golden   │
    └───────────┘     └───────────┘
```

---

## Determinism Guarantees

| Layer | Mechanism |
|-------|-----------|
| **Unit** | No I/O, no randomness, BTreeMap ordering |
| **Integration** | Temp dirs, fixed seeds, canonical paths |
| **Golden Fixtures** | BLAKE3 digests, 100-run verification |
| **Evidence** | BLAKE3 digests, canonical serialization |
| **CI** | Fixed toolchains, cache keys, no network |

### 100-Run Verification
```bash
./scripts/verify/verify-determinism.sh
# Runs:
# 1. autopsy-repo: test_compute_snapshot_id_golden_100_runs
# 2. autopsy-tests: test_e2e_snapshot_id_100_runs_determinism
# 3. autopsy-cli: gate_a_history_report_is_byte_identical_across_one_hundred_runs
```

---

## Architectural Invariants

### Zero LLM in Core
- No `openai`, `anthropic`, `llm` dependencies in `crates/*`
- Verified by `scripts/verify/verify-arch-boundaries.sh`

### Zero Network I/O
- No `reqwest`, `hyper`, `tokio-net` in core crates
- Offline mode enforced by `--offline` flag

### Read-Only Engine
- Commands never mutate source or git history
- `baseline`, `diff`, `impact`, `verify`, `explain` are read-only

### Deterministic Serialization
- `BTreeMap`/`BTreeSet` for canonical ordering
- No `HashMap`/`HashSet` in canonical paths
- Timestamps excluded from canonical payloads

### Honest Coverage
- `UNKNOWN`/`PARTIAL` never collapsed to `PASS`
- Dynamic constructs → `CoverageState::Unknown`
- Metaprogramming → `CoverageState::Partial`

---

## Dependency Graph

```
crates/autopsy-domain          ◄── Core types (SymbolId, Verdict, CoverageState)
       │
       ├──► autopsy-symbols     (Symbol extraction)
       ├──► autopsy-graph       (DependencyGraph, petgraph)
       ├──► autopsy-envelope    (EvidenceEnvelope, EvidenceReceipt)
       ├──► autopsy-storage     (SQLite, content-addressed)
       ├──► autopsy-diff        (SemanticDiff, DiffEngine)
       ├──► autopsy-impact      (ImpactEngine, blast radius)
       ├──► autopsy-invariants  (InvariantEvaluator)
       ├──► autopsy-evidence    (EvidenceReceipt, verification)
       ├──► autopsy-git-engine  (Git objects, temporal)
       ├──► autopsy-catalog     (Backstage catalog)
       ├──► autopsy-contracts   (CallableContract, NormalizedContract)
       ├──► autopsy-temporal    (TemporalEngine, Timeline)
       ├──► autopsy-repo        (AutopsyConfig, scan)
       ├──► autopsy-verify      (Verification engine)
       ├──► autopsy-cli         (CLI entry, commands)
       └──► autopsy-daemon      (HTTP server, WebSocket)

adapter crates (independent):
  ├──► autopsy-adapter-typescript
  ├──► autopsy-adapter-python
  ├──► autopsy-adapter-go
  ├──► autopsy-adapter-rust
  ├──► autopsy-adapter-java
  ├──► autopsy-adapter-csharp
  └──► autopsy-adapter-rust
```

---

## Extension Points

### Language Adapters
Implement `LanguageAdapter` trait (see `docs/tests/guides/ADAPTER_GUIDE.md`
for the full contract + wiring checklist):
```rust
pub trait LanguageAdapter: Send + Sync {
    fn language_id(&self) -> &str;
    fn version(&self) -> &str;
    fn capabilities(&self) -> &AdapterCapabilities;
    fn discover(&self, path: &Path) -> bool;
    fn parse(&self, context: &ParseContext, file: &FileUnit, content: &str)
        -> Result<ParsedFile, AdapterError>;
    fn extract_symbols(&self, parsed: &ParsedFile) -> Result<Vec<Symbol>, AdapterError>;
    fn extract_edges(&self, parsed: &ParsedFile,
        symbol_index: &BTreeMap<String, SymbolId>) -> Result<Vec<Edge>, AdapterError>;
    fn extract_contracts(&self, parsed: &ParsedFile) -> Result<Vec<Contract>, AdapterError>;
}
```

Registered adapters: TypeScript/JavaScript, Python, Go, Rust,
Java/Kotlin, C#, C, C++ (evidence 133 for C/C++).

### Storage Engines
Implement `StorageEnginePlugin`:
```rust
pub trait StorageEnginePlugin {
    fn backend_name(&self) -> &str;
    fn open(&self, config: &StorageEngineConfig) -> Result<StorageEngine>;
}
```

### Invariant Rules
Add to `.autopsy/invariants.yml`:
```yaml
invariants:
  - id: "CUSTOM_RULE"
    kind: "custom_kind"
    description: "Custom invariant"
    severity: "warning"
    config: {}
```

---

## Performance Characteristics

| Operation | Complexity | Typical Time |
|-----------|------------|--------------|
| Symbol extraction | O(files × symbols) | ~100 files/s |
| Graph construction | O(symbols + edges) | ~50K nodes/s |
| Incremental update | O(changed files) | ~10x faster |
| Blast radius | O(reachable nodes) | ~10K nodes/s |
| Verification | O(invariants × symbols) | ~10K checks/s |
| Serialization | O(envelope size) | ~1 MB/ms |

---

## Security Boundaries

| Boundary | Enforcement |
|----------|-------------|
| Path traversal | Canonicalization, root check |
| Symlink escape | `follow_links(false)`, root containment |
| Resource bounds | `max_traversal_nodes`, `max_file_bytes` |
| Subprocess execution | Zero in core, test-only in fixtures |
| Network sockets | Zero in core, daemon isolated |

---

## Observability

### Structured Logging
```rust
tracing::info!(operation_id = %id, verdict = ?verdict, "baseline complete");
```

### Metrics
- `autopsy_baseline_duration_ms`
- `autopsy_verify_findings_total`
- `autopsy_impact_nodes_visited`
- `autopsy_storage_query_duration_ms`

### Tracing
- OpenTelemetry compatible
- OTLP export configurable
- Correlation IDs across CLI/daemon