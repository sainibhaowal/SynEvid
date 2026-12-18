<p align="center">
  <a href="https://github.com/sainibhaowal/SynEvid">
    <img src="assets/logo.svg" alt="SynEvid Logo" width="130">
  </a>
</p>

<h1 align="center">SynEvid</h1>

<p align="center">
  <strong>Deterministic Software Verification & Change-Impact Engine</strong><br>
  <em>Offline Ground-Truth Verification for Autonomous AI Coding Agents & Safety-Critical Systems</em>
</p>

<p align="center">
  <a href="https://github.com/sainibhaowal/SynEvid">
    <img src="assets/banner.jpg" alt="SynEvid Banner" width="100%">
  </a>
</p>

<p align="center">
  <a href="https://github.com/sainibhaowal/SynEvid/stargazers"><img src="https://img.shields.io/github/stars/sainibhaowal/SynEvid?style=for-the-badge&logo=github&color=00f0ff" alt="GitHub Stars"></a>
  <a href="https://github.com/sainibhaowal/SynEvid/network/members"><img src="https://img.shields.io/github/forks/sainibhaowal/SynEvid?style=for-the-badge&logo=github&color=7928ca" alt="GitHub Forks"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache%202.0-blue.svg?style=for-the-badge" alt="License: Apache 2.0"></a>
  <a href="SECURITY.md"><img src="https://img.shields.io/badge/Security-Policy%20Active-00f0ff?style=for-the-badge" alt="Security Policy"></a>
  <a href="#deterministic-pipeline"><img src="https://img.shields.io/badge/Determinism-100%2F100%20BLAKE3-00f0ff?style=for-the-badge&logo=rust" alt="100/100 Determinism"></a>
  <a href="#hard-boundaries"><img src="https://img.shields.io/badge/Core%20Engine-Zero%20LLM%20%2F%20Offline-9d00ff?style=for-the-badge" alt="Zero LLM in Core"></a>
  <a href="#quality-matrix"><img src="https://img.shields.io/badge/Rust-1.90%2B%20(2024%20Edition)-orange?style=for-the-badge&logo=rust" alt="Rust 2024"></a>
  <a href="#test-coverage"><img src="https://img.shields.io/badge/Verification-Phase%201%20E2E%20Green-00e676?style=for-the-badge" alt="Phase 1 end-to-end verification"></a>
  <a href="#7-benchmark-harness--empirical-evaluation-architecture"><img src="https://img.shields.io/badge/Impact%20evaluation-WITHDRAWN%20(not%20evaluable)-b45309?style=for-the-badge" alt="Impact benchmark withdrawn: not evaluable"></a>
</p>

---

## 1. Overview & Core Philosophy

**SynEvid** (internally known as *Code Autopsy*) is an offline, mathematically deterministic software verification and change-impact engine.

### What SynEvid Is
SynEvid is **not** a chatbot, code synthesizer, or LLM wrapper. It is a forensic verification oracle engineered in Rust to calculate bounded, evidence-backed semantic blast radius, enforce architectural invariants, and generate verifiable cryptographic evidence receipts across code revisions. Blast-radius output is a recall-first transitive closure with explicit coverage states — over-approximation is disclosed, not tuned away (see §7).

Frontier AI coding agents (Claude, Codex, Gemini, Cursor) produce non-deterministic proposals and cannot reliably self-verify subtle architectural regressions. SynEvid acts as their external, deterministic verification ground truth:

$$\text{Baseline Snapshot } A \xrightarrow[\text{Impact Query}]{\text{Blast Radius}} \text{Agent Edit } A \to B \xrightarrow[\text{Invariant Check}]{\text{Verify}} \text{Pass / Evidence Receipt}$$

---

## 2. Hard Boundaries & Invariants

SynEvid enforces strict architectural axioms (governed by [`AGENTS.md`](AGENTS.md) and [`docs/requirements/TRACEABILITY.md`](docs/requirements/TRACEABILITY.md)):

* **Zero LLM in Correctness Crates:** The core engine (`crates/*`) never imports or calls LLM APIs. Invariants, graph traversals, and contract checks are 100% deterministic code.
* **100/100 Deterministic Repeatability (NFR-001, FR-028):** Every run on identical inputs produces byte-identical BLAKE3 digests. No timestamps or unordered hash-map iterations exist in canonical serialization paths (strictly using `BTreeMap` and `BTreeSet`).
* **Read-Only Analyzer Engine (FR-026):** Commands strictly inspect repository state and change deltas; they **never mutate source code or git history**.
* **Honest Semantic Coverage (FR-014, FR-030):** Unsupported or dynamic constructs (reflection, dynamic imports, generated code) emit explicit `CoverageState::Unknown` or `Partial`. **`UNKNOWN` never collapses into `PASS`**.
* **Clean Architectural Inversion (`ARCH_NO_CORE_TO_MCP`):** Presentation, GUI, MCP, and LSP layers depend on core public interfaces, never the reverse.

---

## 3. Architecture, Use Cases & Business Value Model

### A. Multi-Tier UML Component Architecture

SynEvid implements a strict clean architectural inversion (`ARCH_NO_CORE_TO_MCP`). Correctness crates never import presentation layers, LLM libraries, or network transports. All operations execute strictly offline with 100/100 BLAKE3 determinism:

```mermaid
flowchart TD
    subgraph Tier1["1. Integration & Interaction Tier"]
        CLI["autopsy-cli<br/>(Deterministic CLI Binary)"]
        MCP["apps/mcp-server<br/>(Model Context Protocol Stdio)"]
        WEB["apps/web-inspector<br/>(Forensic Graph Visualizer)"]
        LSP["apps/synevid-lsp<br/>(IDE Impact Hovers, Tier 3.2)"]
        VSC["apps/vscode-extension<br/>(VS Code / Cursor / Windsurf Plugin)"]
        ACT["action.yml<br/>(Composite GitHub Action)"]
        PRG["ci.yml<br/>(PR Verification Gate)"]
    end

    subgraph Tier2["2. Diagnostics, Telemetry & Storage Tier"]
        REP["autopsy-report<br/>(SARIF 2.1.0, JSON, Terminal)"]
        STO["autopsy-storage<br/>(SQLite + Content-Addressed Store)"]
        TEL["autopsy-telemetry<br/>(OTLP Tracing & Span Ingestion)"]
        CAT["autopsy-catalog<br/>(Service Registry & Asset Catalog)"]
    end

    subgraph Tier3["3. Deterministic Verification Core"]
        IMP["autopsy-impact<br/>(SCC Condensation, Bounded BFS, Top-K)"]
        INV["autopsy-invariants<br/>(Layer Invariants, Cycle & Forbidden Rules)"]
        DIF["autopsy-diff<br/>(Semantic AST & Contract Deltas)"]
        CON["autopsy-contracts<br/>(Callable Interface Normalization)"]
        DIS["autopsy-contracts-distributed<br/>(OpenAPI, AsyncAPI & Pact Compatibility)"]
        TEM["autopsy-temporal<br/>(Git Object Store, Bi-Temporal Fact DAG)"]
        TST["autopsy-test-impact<br/>(Predictive Test Selection & Coverage Mapping)"]
        MIN["autopsy-mining<br/>(Git Co-Change Coupling & Association Rules)"]
        EVI["autopsy-evidence<br/>(BLAKE3 Tamper-Proof Receipts)"]
    end

    subgraph Tier4["4. Graph & Symbol Substrate"]
        GRA["autopsy-graph<br/>(Petgraph Multigraph & Edge Provenance)"]
        SYM["autopsy-symbols<br/>(Stable Identities & Identity/Shape Split)"]
        DOM["autopsy-domain<br/>(Strict Typed IDs & Canonical BTree Models)"]
    end

    subgraph Tier5["5. Polyglot Adapters & Sandboxed Infrastructure"]
        API["autopsy-adapter-api<br/>(Extensible Language Parser Traits)"]
        ATS["autopsy-adapter-typescript<br/>(Tree-Sitter TypeScript/JS Compiler)"]
        APY["autopsy-adapter-python<br/>(Tree-Sitter Python Compiler)"]
        AGO["autopsy-adapter-go<br/>(Tree-Sitter Go Compiler)"]
        ARS["autopsy-adapter-rust<br/>(Tree-Sitter Rust Compiler)"]
        REP_SCAN["autopsy-repo<br/>(Ignore Scanner, Path Sanitization, Symlink Guard, BLAKE3)"]
    end

    %% Tier 1 to Tier 2 & 3
    CLI & MCP & WEB & LSP & PRG --> REP & STO & TEL & CAT
    CLI & MCP & WEB & LSP & PRG --> IMP & INV & DIF & TEM & TST

    %% Tier 2 to Tier 3
    STO & CAT & TEL --> EVI & GRA

    %% Tier 3 Verification Core interconnections
    DIF --> IMP & CON & DIS
    IMP & CON & DIS & TEM & TST & MIN --> INV
    INV --> EVI
    TEM --> STO

    %% Tier 3 to Tier 4
    IMP & DIF & INV & TEM --> GRA
    GRA & DIF --> SYM
    SYM --> DOM

    %% Tier 4 to Tier 5
    SYM --> API
    API --> ATS & APY
    ATS & APY & AGO & ARS --> REP_SCAN
```

---

### B. Enterprise Use Case Model (Actors & Operational Journeys)

SynEvid bridges autonomous coding agents, platform architects, CI/CD gates, and compliance auditors through deterministic mathematical verification:

```mermaid
flowchart LR
    subgraph Actors["Operational Actors"]
        Agent["🤖 Autonomous AI Agent<br/>(Claude Code, Cursor, Windsurf, Gemini)"]
        Architect["🧑‍💻 Staff Systems Architect<br/>(System Tech Lead, Core Platform)"]
        DevOps["🚀 DevOps & CI/CD Pipeline<br/>(GitHub Actions, Merge Queue)"]
        Auditor["🛡️ Compliance & Security Auditor<br/>(Zero-Trust, Air-Gapped Verification)"]
    end

    subgraph UseCases["Forensic Verification Use Cases"]
        UC1["UC-01: In-Session Blast Radius & Caller Profiling<br/>(Bounded BFS, Ranked Top-K)"]
        UC2["UC-02: Pre-Commit & In-Session Invariant Gate<br/>(Prevent Layer & Cycle Regressions)"]
        UC3["UC-03: Automated PR Merge Gate & SARIF Ingestion<br/>(Fail-Closed Merge Gating)"]
        UC4["UC-04: Bi-Temporal Lineage & Symbol Rename Forensics<br/>(Zero False-Positive Identity Tracking)"]
        UC5["UC-05: Distributed API Contract Compatibility<br/>(OpenAPI, AsyncAPI, Pact Verification)"]
        UC6["UC-06: Predictive Test Selection<br/>(Run Only Semantically Impacted Tests)"]
        UC7["UC-07: Co-Change Coupling & Mining<br/>(Detect Hidden Architectural Dependencies)"]
        UC8["UC-08: Tamper-Proof Cryptographic Receipts<br/>(100/100 BLAKE3 Hash Verification)"]
    end

    Agent --> UC1
    Agent --> UC2
    DevOps --> UC3
    DevOps --> UC6
    Architect --> UC2
    Architect --> UC4
    Architect --> UC5
    Architect --> UC7
    Auditor --> UC8
    Auditor --> UC3
```

---

### C. Enterprise Business & Value Model (The "Why" & Deployment Topologies)

#### The Problem: The AI Hallucination-Fragility Gap
Frontier AI coding agents generate code with remarkable velocity, but suffer from three fatal weaknesses in enterprise codebases:
1. **Believable Hallucinations:** AI agents cannot foresee non-local, transitive blast radius across deep dependency chains.
2. **Silent Architectural Rot:** Agents introduce circular dependencies, layer violations, and contract drifts that compile cleanly but break production systems.
3. **Non-Deterministic Flakiness:** Because LLM outputs fluctuate across runs, autonomous systems cannot serve as their own verification oracle.

#### The SynEvid Value Stream: Mathematical Ground Truth
SynEvid acts as an external, immutable **Flight Recorder & Forensic Oracle**:
* **100/100 Repeatability:** Identical inputs yield byte-identical BLAKE3 receipts.
* **Zero Subprocess / Zero Network Sockets:** Completely safe for air-gapped, zero-trust enterprise enclaves.
* **Honest Semantic Coverage:** Dynamic constructs emit explicit `UNKNOWN` states—**`UNKNOWN` never silently passes**.

```mermaid
flowchart TD
    subgraph Problem["Enterprise Fragility Gap"]
        P1["Fast AI Code Synthesis"] --> P2["Silent Transitive Breakage"]
        P2 --> P3["Circular Dependencies & Layer Drifts"]
        P3 --> P4["Production Outages & Security Regressions"]
    end

    subgraph Solution["SynEvid Forensic Foundation"]
        S1["Deterministic AST Multigraph"] --> S2["Bounded Blast Radius Closure"]
        S2 --> S3["Declarative Architectural Invariants"]
        S3 --> S4["Cryptographic BLAKE3 Evidence Receipts"]
    end

    subgraph Topologies["4 Production Deployment Topologies"]
        D1["1. Local Developer / Agent CLI<br/>(Binary run on workstation)"]
        D2["2. Stdio MCP Sidecar<br/>(Integrated into Claude Code, Cursor, Windsurf)"]
        D3["3. Headless CI/CD PR Gate<br/>(GitHub Actions / GitLab Merge Gate)"]
        D4["4. Air-Gapped Secure Enclave<br/>(Offline Defense, Zero Network Sockets)"]
    end

    Problem -.->|"Solved By"| Solution
    Solution --> Topologies
```

---

### D. Agent In-Session Verification Lifecycle Protocol (4.1 Ch.4.2)

$$\text{Baseline Snapshot } A \xrightarrow[\text{autopsy impact}]{\text{Blast Radius}} \text{Agent Edit } A \to B \xrightarrow[\text{autopsy verify}]{\text{Policy Verification}} \begin{cases} \textbf{PASS (Exit 0):} & \text{BLAKE3 Tamper-Proof Evidence Receipt} \\ \textbf{FAIL (Exit 2):} & \text{Evidence Path Guidance} \to \text{Self-Repair Loop} \\ \textbf{UNKNOWN (Exit 4):} & \text{Strict Gate Enforcement (UNKNOWN } \ne \text{ PASS)} \end{cases}$$

```mermaid
flowchart LR
    BaseA["Baseline Snapshot A<br/>(autopsy baseline)"] --> ImpactQ["Impact Assessment<br/>(autopsy impact -s &lt;sym&gt;)"]
    ImpactQ --> AgentEdit["Agent Edit A &rarr; B<br/>(Code Modifications)"]
    AgentEdit --> VerifyStep["autopsy verify<br/>(Invariant & Contract Check)"]
    VerifyStep --> Check{"Gate Decision"}
    Check -- "PASS (Exit 0)" --> Receipt["Evidence Receipt<br/>BLAKE3 Tamper-Proof Digest"]
    Check -- "FAIL (Exit 2)" --> Trace["Repair via Evidence Paths<br/>(autopsy explain &lt;finding&gt;)"]
    Trace --> AgentEdit
    Check -- "UNKNOWN (Exit 4)" --> StrictCheck["Strict Enforcement<br/>UNKNOWN != PASS"]
```

---

## 4. Foundation Command Interface

```bash
# 1. Snapshot repository baseline state into SQLite & content-addressed cache
autopsy baseline --format json

# 2. Compute semantic change-set between a stored snapshot and the worktree
autopsy diff --before <snapshot_id> --format json

# 3. Traverse bounded blast radius for a symbol with ranked shortest paths
autopsy impact -s "src/index.ts::main" --direction forward --max-depth 5
# Narrow traversal to call edges only (operator precision control)
autopsy impact -s "src/index.ts::main" --direction backward --edge-kinds calls
# Recommended precision-first query: caller closure + top-10 shortlist
autopsy impact -s "src/index.ts::main" --profile callers --top-k 10
# Incremental baseline: reuse cached per-file analyses for unchanged files
autopsy baseline --incremental --baseline-id <snapshot_id>

# 4. Verify architectural policies and contract compatibility (exit: 0 pass, 2 fail, 4 unknown)
autopsy verify --strict --invariants-file .autopsy/invariants.yml

# 5. Bi-temporal Git commit DAG timeline & file identity lineage forensics
autopsy temporal --max-commits 25 --compact --top-k 20 --format json
autopsy lineage --from HEAD~1 --to HEAD --format json

# 6. Conservative test selection for a changed file set
autopsy test-select --changed src/index.ts --fail-if-all-tests-required --format json

# 7. Trace exact evidence derivation, line spans, and paths for a finding
autopsy explain <finding_id>

# 8. Run environment, storage integrity, adapter, and offline diagnostics
autopsy doctor

# 9. Print engine version and adapter capabilities
autopsy version

# 10. Zero-config onboarding, agent surfaces & task forensic trajectory
autopsy init                                             # auto-detect languages/layers -> autopsy.toml + invariants.yml (Tier 3.6)
autopsy find "UserService.create" --format json          # partial name -> ranked stable IDs (Tier 1.1)
autopsy map --top 25 --format json                       # bounded whole-graph counts + top-N (Tier 1.3)
autopsy tools --format json                              # machine-readable toolspec for agents (Tier 3.1)
autopsy session start --format json                      # repair-loop receipts (Tier 2.5)
autopsy session report --format json                     # task-completion forensic trajectory report (Tier 3.5)
```

---

## 5. Monorepo Crate Substrate

The Synevid engine is organized into 33 modular Rust crates with strict compiler-enforced boundary isolation:

```
SynEvid/
├── crates/
│   ├── [Integration & CLI]
│   │   ├── autopsy-cli/                # Deterministic CLI binary entrypoint & dispatch
│   │   ├── autopsy-daemon/             # Local authenticated daemon (sessions, events, storage)
│   │   ├── autopsy-protocol/           # Wire protocol & shared request/response models
│   │   └── autopsy-envelope/           # Canonical result envelope & serialization
│   ├── [Presentation & Diagnostics]
│   │   ├── autopsy-report/             # Canonical JSON, human text & SARIF 2.1.0 reporting
│   │   ├── autopsy-storage/            # SQLite & content-addressed local disk cache
│   │   ├── autopsy-telemetry/          # OpenTelemetry trace ingestion & span correlation
│   │   └── autopsy-catalog/            # Enterprise service catalog & asset registry
│   ├── [Forensic Verification Core]
│   │   ├── autopsy-impact/             # Bounded traversal, SCC cycle condensation, top-k ranking
│   │   ├── autopsy-invariants/         # Invariant YAML evaluators (layers, cycles, forbidden)
│   │   ├── autopsy-diff/               # Semantic symbol, edge, and contract deltas
│   │   ├── autopsy-contracts/          # Callable/interface normalized contract models
│   │   ├── autopsy-contracts-distributed/ # OpenAPI, AsyncAPI & Pact distributed contract diff
│   │   ├── autopsy-temporal/           # Git object store, bi-temporal fact DAG & lineage
│   │   ├── autopsy-test-impact/        # Predictive test impact & coverage mapping
│   │   ├── autopsy-mining/             # Git co-change mining & implicit coupling detection
│   │   └── autopsy-evidence/           # Verifiable finding receipts & path sequences
│   ├── [Graph & Symbol Substrate]
│   │   ├── autopsy-graph/              # Petgraph-backed typed multigraph with edge provenance
│   │   ├── autopsy-graph-layout/       # Deterministic graph layout for visualizers
│   │   ├── autopsy-symbols/            # Stable symbol identities across line shifts (ADR-0009)
│   │   └── autopsy-domain/             # Core typed IDs, entities, BTreeMap canonical models
│   ├── [Plugin & Federation]
│   │   ├── autopsy-plugin-api/         # Sandboxed plugin trait surface
│   │   ├── autopsy-wasm-plugin/        # Wasm sandboxed plugin runtime (wasmi)
│   │   └── autopsy-workspace-registry/ # Multi-repo / tenant federation metadata (FR-ADV-010..012)
│   ├── [Polyglot Adapters & Infrastructure]
│   │   ├── autopsy-adapter-api/        # Extensible language AST & symbol parser traits
│   │   ├── autopsy-adapter-typescript/ # TypeScript AST compiler & tree-sitter bridge
│   │   ├── autopsy-adapter-python/     # Python AST compiler & tree-sitter bridge
│   │   ├── autopsy-adapter-go/         # Go AST compiler & tree-sitter bridge
│   │   ├── autopsy-adapter-rust/       # Rust AST compiler & tree-sitter bridge
│   │   ├── autopsy-adapter-java/       # Java AST compiler & tree-sitter bridge
│   │   ├── autopsy-adapter-csharp/     # C# AST compiler & tree-sitter bridge
│   │   └── autopsy-repo/               # Discovery, ignore rules, sandboxing & BLAKE3 digests
├── experimental/                       # Isolated research prototypes — NOT part of the core engine surface
│   ├── autopsy-hidden-coupling/        # Conservative env/config/topic/table extractors (partial coverage, non-causal)
│   ├── autopsy-incidents/              # Read-only incident correlation, candidate ranking only
│   ├── autopsy-behavior-research/      # Confidence-scored behavioral analyzers
│   └── autopsy-schema-registry/        # Schema registry compatibility policies
├── apps/
│   ├── mcp-server/                     # Model Context Protocol adapter (11 read-only tools, 7 resources, stdio)
│   ├── synevid-lsp/                    # LSP stdio server: inline impact hovers (Tier 3.2)
│   ├── synevid-ui/                     # Embedded zero-dependency web inspector binary
│   ├── vscode-extension/               # VS Code / Cursor / Windsurf extension (CodeLens, Hover, Trajectory Sidebar)
│   ├── web/                            # Next.js forensic graph visualizer
│   ├── web-inspector/                  # Local evidence & dependency graph inspector
│   └── desktop-electron/               # Electron desktop shell
├── packaging/                          # Homebrew formula, Scoop manifest, Winget manifest
├── benchmarks/                         # Phase 6 Enterprise Benchmark Evaluation Harness
├── schemas/                            # Frozen public JSON Schemas (Draft-07)
├── scripts/                            # Automated verification, installers (install.sh / install.ps1) & .deb/.rpm builder
├── docs/                               # Evidence dossiers, ADRs, requirements, and traceability
└── assets/                             # Visual emblems, diagrams, and identity assets
```

---

## 6. Verification Quality Matrix & Pre-Commit Enforcement

SynEvid maintains a zero-tolerance policy for compiler warnings, test regressions, and non-deterministic behavior.

### Automated Pre-Commit Stack
All commits are verified locally via `.pre-commit-config.yaml` (`pre-commit run --all-files`):
```bash
$ pre-commit run --all-files

Rust Format Check (rustfmt --check).............................................Passed
Rust Clippy Strict Lints (-D warnings)..........................................Passed
Workspace Unit & Integration Tests..............................................Passed
JSON Schema & Config Validation................................................Passed
ShellCheck (all shell scripts)..................................................Passed
Ruff Lint & Format (Python benchmarks/scripts)..................................Passed
TypeScript Typecheck & Lint (web / mcp-server / vscode-extension)...............Passed
Whitespace, EOF, YAML/TOML/JSON Syntax, Merge-Conflict & Secret (gitleaks)......Passed
Large-File & License-Header Guards..............................................Passed
```
Determinism goldens, architecture-boundary gates, and cross-platform checks run in CI (below) and via `make check` / the `scripts/verify/` suite.

### GitHub Actions Pre-Merge Gate
Every pull request to `main` executes the verification matrix in [`.github/workflows/ci.yml`](.github/workflows/ci.yml) (runs once per PR):
1. **`rust-format`**: `cargo fmt --all -- --check`
2. **`rust-clippy`**: `cargo clippy --workspace --all-targets -- -D warnings`
3. **`cargo-audit`**: RustSec advisory scan (known false-positives documented in-workflow)
4. **`coverage`**: `cargo-llvm-cov` coverage report (non-blocking)
5. **`benchmarks`**: benchmark harness checks
6. **`rust-test`**: workspace unit/integration/doc tests on Linux, Windows, and macOS
7. **`build-release`** + **`node-test`**: release-profile binary build feeding MCP/web/vscode-extension tests
8. **`verify-arch`**: zero-LLM / architecture boundary gate
9. **`verify-determinism`**: golden determinism verification

Releases are automated separately: `release-please.yml` opens a version-bump PR on every merge to `main` (you merge it to cut a tag), and `release.yml` builds the full multi-platform artifact matrix for a given tag.

---

## 7. Benchmark Harness & Empirical Evaluation Architecture (FR-025, UC-08, RQ1–RQ5)

Phase 6 introduces a rigorous, offline benchmark evaluation suite comparing autonomous agent change-impact strategies across 50 realistic tasks and 5 TypeScript repositories:

### A. Benchmark Evaluation Architecture

```mermaid
flowchart TD
    subgraph Corpus["Benchmark Corpus (5 Repositories)"]
        R1["repo-api<br/>(Layered REST)"]
        R2["repo-migration<br/>(Adapter Migration)"]
        R3["repo-relayer<br/>(Hexagonal Architecture)"]
        R4["repo-cross-package<br/>(Monorepo Packages)"]
        R5["repo-dead-call<br/>(Reachability & Dynamic)"]
    end

    subgraph Tasks["Task Suite (50 Tasks, Draft-07 Schema)"]
        T1["api_change (10 Tasks)"]
        T2["migration (10 Tasks)"]
        T3["relayer (10 Tasks)"]
        T4["cross_package (10 Tasks)"]
        T5["dead_call (10 Tasks)"]
    end

    Corpus --> Tasks

    subgraph Execution["Parallel Baseline Execution"]
        BaseA["Baseline A: Agent + Grep<br/>(Textual Regex / Keyword Search)"]
        BaseB["Baseline B: Agent + LSP<br/>(1-Hop Compiler AST References)"]
        BaseC["Baseline C: Agent + Autopsy<br/>(Deterministic Multigraph Blast Radius)"]
    end

    Tasks --> BaseA & BaseB & BaseC

    subgraph MetricsEngine["Metrics & Gate Evaluation"]
        M["Metrics Engine<br/>Recall, Precision, F1, Tokens, Tool Calls, Latency"]
        Gate{"Pre-Registered Gate (Ch.12)<br/>Lift &ge; +10pp OR Cut &ge; 40% OR New Classes"}
        RepJSON["benchmarks/results/reproduction_report.json"]
        RepMD["benchmarks/results/reproduction_report.md"]
    end

    BaseA & BaseB & BaseC --> M
    M --> Gate
    Gate --> RepJSON & RepMD
```

### B. Comparative Empirical Telemetry — WITHDRAWN / NOT EVALUABLE

> **Do not interpret the historical numbers in this section as valid accuracy
> estimates or a passing promotion gate.** The task labels are not independently
> adjudicated or declared exhaustive, query scope is missing, the “LSP” baseline
> is a text heuristic that reads expected-answer fields, and the broad engine
> closure is scored against incomplete task lists. The historical artifact is
> retained for audit only. The benchmark runner now refuses to emit scores until
> these integrity conditions are repaired. See
> [`docs/evidence/release/117-impact-benchmark-integrity-audit.md`](docs/evidence/release/117-impact-benchmark-integrity-audit.md).

| Metric | Baseline A (Agent + Grep) | Baseline B (Agent + LSP) | Baseline C (Agent + Autopsy) | Autopsy Advantage |
| :--- | :---: | :---: | :---: | :--- |
| **Accuracy metrics** | Withdrawn | Withdrawn | Withdrawn | No complete, independently reviewed oracle |
| **Baseline comparison** | Withdrawn | Withdrawn | Withdrawn | Baselines are not independent; answer-key leakage found |
| **Latency / cost** | Historical raw values only | Historical raw values only | Historical raw values only | Not a valid comparative result |
| **Failure-class comparison** | Withdrawn | Withdrawn | Withdrawn | Label vocabularies do not align |

*Source of truth: committed [`benchmarks/results/reproduction_report.md`](benchmarks/results/reproduction_report.md)
(+ `.json`). Every number above is reproduced from that artifact — not from this README.*

> **Honesty note (2026-10-09):** Baseline-C executes the real engine binary
> per task (see `benchmarks/engine/baseline_autopsy.py`). Earlier 100%
> precision / 353-token figures came from a simulated baseline that copied
> ground truth and are withdrawn. Full telemetry and limitations in
> `docs/evidence/agents/013-forensic-benchmark-closure.md`.

### C. Historical Pre-Registered Gate — WITHDRAWN

The legacy gate outcome below is retained as historical telemetry only. It is
not a valid promotion decision and must not be cited as evidence of impact
quality or production readiness.

$$\text{Gate Decision} = (\Delta\text{Recall} \ge +10\text{pp}) \lor (\Delta\text{Cost} \ge 40\% \land \text{Acc}_C \ge \text{Acc}_{\text{base}}) \lor (\text{New Failure Class} > 0)$$

```
+-----------------------------------------------------------------------------------------+
|                         HISTORICAL GATE: WITHDRAWN / NOT EVALUABLE                      |
+-----------------------------------------------------------------------------------------+
|  Gate Criterion       | Pre-Registered Threshold | Observed Telemetry | Gate Decision   |
+-----------------------+--------------------------+--------------------+-----------------+
|  Recall Lift          | >= +10.00pp              | NOT EVALUABLE      | WITHDRAWN       |
|  Cost Reduction       | >= 40.00% (equal acc)    | NOT EVALUABLE      | WITHDRAWN       |
|  New Failure Classes  | Discovery of new classes | NOT EVALUABLE      | WITHDRAWN       |
+-----------------------+--------------------------+--------------------+-----------------+
```

---

## 8. Developer & Agent Workflow

### Install as a user (one-time setup, then it stays out of your way)

**Where it installs:** per-user and system-wide — never inside a repository.
One installation serves every repo on the machine. A repository only ever
gains a `.autopsy/` analysis store (like `.git/`), and only when a command
writes one.

| What | Where (default) |
| :--- | :--- |
| `autopsy` engine | `~/.local/bin/autopsy` |
| `synevid-lsp` IDE server | `~/.local/bin/synevid-lsp` |
| MCP server — agent bridge (single file, zero-build) | `~/.local/share/synevid/mcp-server/index.js` |
| Host-wiring helper + advisory hooks | `~/.local/share/synevid/` |

**A. One-line installer (Linux, macOS, WSL, ARM64, Alpine/musl, and Windows PowerShell).**
Downloads the prebuilt release for your OS/arch (`linux-x86_64` GNU & static `musl`, `linux-arm64` GNU & static `musl`, `macos-arm64`, `macos-x86_64`, `windows-x86_64`) and verifies its SHA-256 against the release's `SHA256SUMS.txt` (plus SLSA Build Provenance attestation and cosign signatures bundled in `synevid-<tag>-signatures.zip`); falls back to a source build if needed; adds `~/.local/bin` to `PATH`; installs the MCP server; and wires every detected agent host (backup-first, re-run safe).

* **Linux / macOS / WSL / ARM64 / Alpine (`musl` auto-detected):**
```bash
curl -fsSL https://raw.githubusercontent.com/sainibhaowal/SynEvid/main/scripts/install/install.sh | bash
# then open a new terminal
autopsy init                                     # scaffold autopsy.toml + .autopsy/invariants.yml in any repo
autopsy doctor                                   # expect: Overall Status: HEALTHY
```
* **Native Windows PowerShell (no Git Bash required):**
```powershell
irm https://raw.githubusercontent.com/sainibhaowal/SynEvid/main/scripts/install/install.ps1 | iex
# then open a new terminal
autopsy init
autopsy doctor
```
* **Modern Package Managers & Distribution Channels:**
  * **Homebrew (macOS & Linux):**
    ```bash
    brew install sainibhaowal/synevid/synevid
    # or using local formula: brew install Formula/synevid.rb
    ```
  * **Cargo Binstall (instant pre-compiled binary):**
    ```bash
    cargo binstall autopsy-cli
    ```
  * **Zero-Install MCP Server (`npx @synevid/mcp`):**
    ```bash
    npx @synevid/mcp
    ```
  * **Python / `uvx` Wrapper:**
    ```bash
    pip install synevid    # installs console scripts: autopsy, synevid, synevid-ui
    uvx synevid doctor     # zero-install instant execution via uv
    ```
  * **System Packages (`.deb`, `.rpm`, Scoop, Winget):**
    * **Debian / Ubuntu (`.deb`):** `sudo dpkg -i synevid_0.7.0_amd64.deb` (or `arm64.deb`)
    * **Fedora / RHEL / Rocky (`.rpm`):** `sudo rpm -Uvh synevid-0.7.0-1.x86_64.rpm` (or `aarch64.rpm`)
    * **Windows Scoop / Winget:** Manifests shipped in [`packaging/scoop/synevid.json`](packaging/scoop/synevid.json) and [`packaging/winget/sainibhaowal.SynEvid.yaml`](packaging/winget/sainibhaowal.SynEvid.yaml).

**Manual download per platform** (from [Releases](https://github.com/sainibhaowal/SynEvid/releases) — pick the file for your OS/arch):

| Platform | Asset | Install |
| :--- | :--- | :--- |
| Linux x86_64 (Intel/AMD) | `autopsy-x86_64-unknown-linux-gnu` | `chmod +x autopsy-* && ./autopsy-*` — **chmod is required**: GitHub strips the execute bit on raw downloads |
| Linux ARM64 | `autopsy-aarch64-unknown-linux-gnu` | same as above |
| Linux any distro, no install | `synevid-vX.Y.Z-linux-x86_64.AppImage` / `-aarch64.AppImage` | `chmod +x *.AppImage && ./synevid-*.AppImage` |
| Debian / Ubuntu | `synevid_0.7.0_amd64.deb` / `_arm64.deb` | `sudo dpkg -i synevid_*.deb` (permissions set by package — no chmod needed) |
| Fedora / RHEL / openSUSE | `synevid-0.7.0-1.x86_64.rpm` / `-1.aarch64.rpm` | `sudo dnf install ./synevid-*.rpm` |
| macOS Apple Silicon | `autopsy-aarch64-apple-darwin` | `chmod +x autopsy-* && ./autopsy-*` |
| macOS Intel | `autopsy-x86_64-apple-darwin` | same as above |
| Windows x86_64 | `autopsy-x86_64-pc-windows-msvc.exe` | double-click or run in terminal — no chmod concept on Windows |
| Windows ARM64 | `autopsy-aarch64-pc-windows-msvc.exe` | same |

> **Verify before running** (recommended): every release ships `SHA256SUMS.txt` and `SHA512SUMS.txt`, SLSA provenance, two global SBOMs (CycloneDX + SPDX), and a `synevid-<tag>-signatures.zip` archive with cosign signatures for every payload. Check with `sha256sum -c SHA256SUMS.txt` (Linux/macOS) or `Get-FileHash` (Windows). Or skip all of this and use the one-line installer above — it downloads, verifies the checksum, restores `+x`, and wires everything automatically.

- **Update:** re-run the same one-liner (or `install.sh --update` / `install.ps1 -Update`). Idempotent and takes seconds. New versions ship when you merge a release-please PR (tagged `v*`) and run `release.yml` for that tag. No silent auto-update by design — SynEvid never phones home.
- **Inspect / remove:** `install.sh --check` · `install.sh --uninstall` (or `install.ps1 -Check` · `install.ps1 -Uninstall` on Windows).
- **Knobs:** `SYNEVID_PREFIX=~/.local` · `SYNEVID_LIBC=musl` (`--musl`) · `AUTOPSY_SKIP_HOSTS=1` · `AUTOPSY_SKIP_MCP=1` · `AUTOPSY_SKIP_BUILD=1` · `SYNEVID_NO_PATH=1` · `SYNEVID_STRICT=1` (require checksum verification).

**B. Presentation & Real-Time Observation Suite (Web UI, TUI, Live Watch).**
* **Local Web Dashboard (`autopsy ui` / `synevid-ui`):** Standalone, embedded zero-npm web inspector served directly from binary memory with live REST API (`/api/status`, `/api/verify`, `/api/impact`, `/api/graph`, `/api/contracts`, `/api/trajectory`):
  ```bash
  autopsy ui --port 3333 --open
  ```
* **Interactive Terminal Dashboard (`autopsy tui`):** Full-screen dark-mode keyboard-navigable terminal dashboard built on `ratatui` with live coverage meters, findings inspector, and blast-radius search bar (`/`):
  ```bash
  autopsy tui
  ```
* **Real-Time Watch Mode (`autopsy watch`):** Filesystem watcher with 200ms debouncing, live pass/fail ticker, and interactive hotkeys (`v` for force-verify, `b` for new baseline, `c` for clear, `q` for quit):
  ```bash
  autopsy watch
  ```

**C. CLI binary from source.** Prerequisites: Rust 1.90+.
```bash
git clone https://github.com/sainibhaowal/SynEvid.git && cd SynEvid
cargo build --release -p autopsy-cli -p synevid-lsp
export PATH="$PWD/target/release:$PATH"
autopsy --repo-root /path/to/your/repo version
```

**D. Pre-Commit Hook Repository Integration.**
Add SynEvid's offline, deterministic architectural verification to your project in one line:
```yaml
# .pre-commit-config.yaml
repos:
  - repo: https://github.com/sainibhaowal/synevid
    rev: v0.7.0
    hooks:
      - id: synevid-verify    # validates invariants and contracts on every commit
      - id: synevid-doctor    # verifies repository coverage and engine configuration
```

**E. Wire your agents (Claude Code, Claude Desktop, Cursor, Windsurf, VS Code, opencode, Gemini CLI).**
See the complete [**Master Integration & Connection Guide**](docs/agents/INTEGRATION_AND_USAGE_GUIDE.md) for detailed JSON configurations, host file locations, and MCP stdio protocols.
The installer wires them automatically; to (re)wire from a checkout — backup-first, unwire-able:
```bash
python3 scripts/install/setup-agent-hosts.py --check            # dry run: what would change
python3 scripts/install/setup-agent-hosts.py --hooks            # MCP + advisory safe-edit hook
python3 scripts/install/setup-agent-hosts.py --unwire           # remove the entries again
```
Manual alternative for any MCP client (Node 22+; or `npx @synevid/mcp`):
```json
{
  "mcpServers": {
    "synevid": {
      "command": "npx",
      "args": ["-y", "@synevid/mcp"],
      "env": { "AUTOPSY_BIN": "autopsy" }
    }
  }
}
```

**F. IDE Plugin (`apps/vscode-extension`) & GitHub Action (`action.yml`).**
* **VS Code / Cursor / Windsurf Extension:** Located in [`apps/vscode-extension/`](apps/vscode-extension/).
  - **Inline CodeLens:** Live caller and test metrics right above functions and classes (e.g. `$(pulse) 12 callers · 3 tests`).
  - **Semantic Hover:** Real-time blast radius breakdown, edge confidence grades, and cryptographic digests.
  - **Status Bar & Trajectory Sidebar:** One-click invariant verification and task-completion forensic trajectory inspection.
* **Marketplace GitHub Action (`action.yml`):**
  Add SynEvid to any GitHub Actions workflow (the action lives in this repository):
  ```yaml
  - name: SynEvid Invariant Verification
    uses: sainibhaowal/SynEvid@v0.7.0
    with:
      strict: "true"
      sarif-output: autopsy.sarif
  ```
  Automatically appends an actionable Markdown report to `$GITHUB_STEP_SUMMARY` and uploads SARIF 2.1.0 to GitHub Code Scanning.

**G. Automatic Task-Completion Forensic Trajectory Ledger (`.autopsy/runs/`).**
Every time an AI coding session closes (`autopsy session close`) or the Claude Code `Stop` hook ([`agents/hooks/autopsy-task-complete.sh`](agents/hooks/autopsy-task-complete.sh)) runs at the end of an agentic task, SynEvid generates a deterministic, BLAKE3-signed forensic trajectory report at:
* `.autopsy/runs/<session_id>.json` & `.autopsy/runs/<session_id>.md`
* `.autopsy/runs/latest.json` & `.autopsy/runs/latest.md` (also exposed via MCP resource `autopsy://runs/latest`)

Both human developers and subsequent AI agent turns read `.autopsy/runs/latest.md` (or `autopsy session report`) to inspect the exact starting snapshot, ending snapshot, ordered verification steps, verdict (`PASS` / `FAIL` / `INCOMPLETE`), and concrete `next_agent_guidance` so subsequent turns never repeat prior mistakes.

**Language coverage:** TypeScript/JavaScript, Python, Go, Rust, Java/Kotlin,
C#, **C, and C++** adapters (all deterministic, tree-sitter, conformance-tested;
C/C++ added 2026-12-13, see `docs/evidence/133-phase11-playwright-mutation-adapters.md`).
Breadth still follows the one-deep-first rule — each language ships with
conformance suites and honest `Unknown`/`Partial` coverage before the next.

### Prove it's working on your machine (60-second self-check)
Run these verbatim against any supported-language repo. Every step has an
unmistakable pass signal — no trust required:

```bash
R=/path/to/your/repo
autopsy --repo-root $R doctor            # expect: Overall Status: HEALTHY
autopsy --repo-root $R baseline --format json > /tmp/a.json
autopsy --repo-root $R baseline --format json > /tmp/b.json
python3 -c "import json; a=json.load(open('/tmp/a.json')); b=json.load(open('/tmp/b.json')); assert a['result_digest']==b['result_digest'], 'NON-DETERMINISTIC'; print('deterministic: identical digest', a['result_digest'][:16])"
autopsy --repo-root $R impact -s "<file>::<symbol>" --profile callers --format json
autopsy --repo-root $R verify --format json   # expect exit 0, or exit 2 naming a real rule
```

### How to tell engine output apart from AI output — on every call

This is the most important section for users. **SynEvid never calls any AI
model — not on install, not per call, not ever.** The direction is always:

> **Agent (Claude/Cursor/you) → MCP tool → `autopsy` CLI → canonical JSON → back**

On every single call you can verify which side spoke:

| Signal | Engine (forensic lab) | AI model (agent chat) |
|---|---|---|
| Exit code | `0` pass, `2` policy-fail, `3` error, `4` unknown — always printed | No exit codes |
| Digest | Every JSON carries `result_digest` (BLAKE3); rerun → byte-identical | Text changes every run |
| Errors | Machine JSON on stdout, human diagnostics on stderr | Prose only |
| Network | Zero sockets — pull your cable and rerun; identical output | Fails offline |
| Unknowns | Reported as `"unknown"`, never hidden | May confidently guess |

Concretely: if your agent shows you a blast-radius list, ask it for the
`result_digest` and rerun `autopsy impact -s …` yourself. Same digest =
the lab said it. Different or missing = the agent improvised it.

### Prerequisites
* **Rust**: `1.90+` (2024 Edition)
* **Python**: `3.12+` for the benchmark harness (`benchmarks/pyproject.toml`); `3.11+` suffices for schema validation
* **Pre-commit**: `pre-commit` binary installed

### Quick Start
```bash
# 1. Clone repository
git clone git@github.com:sainibhaowal/SynEvid.git
cd SynEvid

# 2. Install pre-commit hooks
pre-commit install --hook-type pre-commit --hook-type pre-push

# 3. Run full verification suite (fmt, clippy, goldens, schemas, boundaries)
make check

# 4. Run workspace unit and E2E integration tests
make test

# 5. Run Phase 6 Benchmark Evaluation Suite (50 tasks across 5 TS repos)
python3 benchmarks/run_benchmarks.py --check-gate
```

### PR Forensic Gate & Design-Partner Kit
Every pull request to `main` runs the verification matrix in
[`.github/workflows/ci.yml`](.github/workflows/ci.yml) — format, clippy,
cargo-audit, workspace tests on three OSes, Node tests (MCP/web/vscode),
architecture-boundary and determinism gates. The composite
[`action.yml`](action.yml) can additionally gate *any* repository's PRs with
`autopsy verify` (exit 2 fails the merge) and emits SARIF + step-summary
reports.

To run SynEvid on a partner's historical change (base ref → worktree):
```bash
./scripts/evidence/forensic-case.sh /path/to/repo <base-ref> /tmp/case-dir [seed ...]
# → case bundle: baselines, diff, verify + SARIF, per-seed impacts, verdict
```

---

## 9. Requirements Traceability & Forensic Evidence Suite

Synevid enforces strict, verifiable evidence documentation for every subsystem and invariant. Complete documentation index is available at [`docs/README.md`](docs/README.md).

* **Formal Requirements Traceability:** [`docs/requirements/TRACEABILITY.md`](docs/requirements/TRACEABILITY.md) (FR-001–FR-030, FR-ADV, plus the agent rows `AGENT-T1.*`–`T3.*` and `AGENT-GATE-1`).
* **Specification Coverage Appendix:** [`docs/requirements/COVERAGE_APPENDIX.md`](docs/requirements/COVERAGE_APPENDIX.md).
* **Architecture Decision Records:** [`docs/adr/`](docs/adr/) (ADR-0001 through ADR-0009).
* **AI Coding Agent Engineering Rules:** [`AGENTS.md`](AGENTS.md) and [`.agents/rules/agent-engineering-rules.md`](.agents/rules/agent-engineering-rules.md).

### Verification Evidence Suite

The canonical evidence index lives at [`docs/evidence/README.md`](docs/evidence/README.md) — the suite has grown well beyond the original 40 reports (UI/desktop milestones 042–093, release/CI records 094–119, and evaluation records 120–131 now live alongside the core set below, organized by pillar under `docs/evidence/{core,agents,security,git,benchmarks,verification,release,ui}/`).

| Phase / Pillar | Evidence Record | Focus Area & Verified Invariants |
| :--- | :--- | :--- |
| **Foundation & Core (01–06)** | [`001-core-foundation-verification.md`](docs/evidence/core/001-core-foundation-verification.md) | Domain types, canonical BTreeMap models, snapshot BLAKE3 hashing |
| | [`002-typescript-adapter-verification.md`](docs/evidence/core/002-typescript-adapter-verification.md) | Tree-sitter TypeScript/JS grammar, normalized AST & contracts |
| | [`003-dependency-graph-and-diff.md`](docs/evidence/core/003-dependency-graph-and-diff.md) | Petgraph multigraph, typed edge provenance & semantic diff |
| | [`004-impact-contracts-and-invariants.md`](docs/evidence/core/004-impact-contracts-and-invariants.md) | Bounded BFS, SCC cycle condensation, invariant policy engine |
| | [`005-cli-and-storage-engine.md`](docs/evidence/core/005-cli-and-storage-engine.md) | SQLite persistence, content-addressed cache, deterministic CLI |
| | [`006-benchmark-harness-verification.md`](docs/evidence/core/006-benchmark-harness-verification.md) | 50 benchmark tasks across 5 repositories, recall & precision gates |
| **Hardening & Defense (07–10)** | [`007-cross-platform-hardening.md`](docs/evidence/core/007-cross-platform-hardening.md) | Windows/Linux/macOS CRLF normalization & path determinism |
| | [`008-hardware-and-multi-arch-determinism.md`](docs/evidence/core/008-hardware-and-multi-arch-determinism.md) | x86_64 and aarch64 cross-architecture hash repeatability |
| | [`009-dual-cicd-and-release-lifecycle.md`](docs/evidence/core/009-dual-cicd-and-release-lifecycle.md) | Dual CI/CD pipeline, pre-commit enforcement, release matrix |
| | [`010-enterprise-sandboxing-and-defense.md`](docs/evidence/core/010-enterprise-sandboxing-and-defense.md) | Air-gapped containment, symlink escape guard, zero network sockets |
| **Protocol & Ecosystem (11–16)** | [`011-mcp-server-and-web-inspector.md`](docs/evidence/agents/011-mcp-server-and-web-inspector.md) | Model Context Protocol stdio server & local web visualizer |
| | [`012-agent-lifecycle-protocol.md`](docs/evidence/agents/012-agent-lifecycle-protocol.md) | Autonomous agent verification lifecycle (Baseline → Edit → Verify) |
| | [`013-forensic-benchmark-closure.md`](docs/evidence/agents/013-forensic-benchmark-closure.md) | Real-binary Baseline-C execution & empirical recall advantage |
| | [`014-precision-incremental-pr-gate.md`](docs/evidence/core/014-precision-incremental-pr-gate.md) | Callers profiling, top-k ranking, incremental baseline caching |
| | [`015-security-and-compliance-audit.md`](docs/evidence/security/015-security-and-compliance-audit.md) | Fail-open config fix, graph pagination, deny audit, SBOM compliance |
| | [`016-python-adapter-and-installer.md`](docs/evidence/core/016-python-adapter-and-installer.md) | Tree-sitter Python adapter, universal installer & host configurator |
| **Advanced Verification (17–25)** | [`017-temporal-semantic-graph.md`](docs/evidence/core/017-temporal-semantic-graph.md) | Git object store, bi-temporal fact DAG & commit history walk |
| | [`018-predictive-test-selection.md`](docs/evidence/benchmarks/018-predictive-test-selection.md) | Test impact analysis, coverage ingestion & targeted execution |
| | [`019-openapi-contract-diff.md`](docs/evidence/core/019-openapi-contract-diff.md) | Distributed REST API contract drift & breaking change detection |
| | [`020-asyncapi-contract-diff.md`](docs/evidence/core/020-asyncapi-contract-diff.md) | Event-driven schema compatibility & message payload drift |
| | [`021-pact-contract-diff.md`](docs/evidence/core/021-pact-contract-diff.md) | Consumer-driven contract verification & consumer/provider safety |
| | [`022-opentelemetry-trace-ingestion.md`](docs/evidence/core/022-opentelemetry-trace-ingestion.md) | Distributed OTLP trace ingestion & runtime call graph correlation |
| | [`023-runtime-static-topology-fusion.md`](docs/evidence/core/023-runtime-static-topology-fusion.md) | Static AST graph fused with runtime observability topology |
| | [`024-git-cochange-mining.md`](docs/evidence/git/024-git-cochange-mining.md) | Association rule mining, implicit coupling & co-change frequency |
| | [`025-enterprise-service-catalog.md`](docs/evidence/core/025-enterprise-service-catalog.md) | Unified service registry, catalog schema conformance & metadata |
| **Orchestration & Lineage (26–33)**| [`026-unified-cli-orchestration.md`](docs/evidence/core/026-unified-cli-orchestration.md) | CLI subcommand dispatch, exit codes & consolidated flags |
| | [`027-blast-radius-visual-views.md`](docs/evidence/core/027-blast-radius-visual-views.md) | Mermaid, SVG, and interactive graph blast radius visualizers |
| | [`028-msrv-and-schema-closure.md`](docs/evidence/core/028-msrv-and-schema-closure.md) | Rust 1.90+ MSRV guarantees & Draft-07 JSON schema closure |
| | [`029-symbol-lineage-protocol.md`](docs/evidence/core/029-symbol-lineage-protocol.md) | Exact digest + token-set Jaccard rename detection protocol |
| | [`030-version-consistency-audit.md`](docs/evidence/core/030-version-consistency-audit.md) | Workspace version synchronization & schema compatibility check |
| | [`031-cochange-coupling-inspector.md`](docs/evidence/security/031-cochange-coupling-inspector.md) | Historical coupling forensics & unexpected correlation detection |
| | [`032-storage-writeback-persistence.md`](docs/evidence/core/032-storage-writeback-persistence.md) | Write-through cache invariants & database compaction |
| | [`033-verification-procedures.md`](docs/evidence/verification/033-verification-procedures.md) | Canonical test suite execution & release sign-off checklist |
| **Agent Experience & Closure (34–38)** | [`034-hidden-coupling-incidents-behavior.md`](docs/evidence/security/034-hidden-coupling-incidents-behavior.md) | Hidden-coupling extractors, incident correlation & behavioral research (confidence-scored, non-causal) |
| | [`035-tier1-agent-experience.md`](docs/evidence/agents/035-tier1-agent-experience.md) | Symbol resolution (`find`), one evidence envelope, bounded graph `map`, snapshot pinning, token budgets |
| | [`036-tier2-agent-quality.md`](docs/evidence/agents/036-tier2-agent-quality.md) | Deterministic repair advice, Go/Rust adapters, workspace registry, pinned browse, session receipts |
| | [`037-tier3-polish.md`](docs/evidence/agents/037-tier3-polish.md) | Machine-readable toolspec, `synevid-lsp` editor surface, suggestion receipts, performance ceilings |
| | [`038-agent-gate-closure.md`](docs/evidence/agents/038-agent-gate-closure.md) | Protocol-level MCP agent-loop tests (real stdio JSON-RPC) & honest promotion-gate status |
| **Install & Lifecycle (39–40)** | [`039-install-update-lifecycle.md`](docs/evidence/release/039-install-update-lifecycle.md) | One-command install/update/check/uninstall, checksum-verified releases, bundled zero-build MCP server, offline installer self-test |
| | [`040-p0-release-plugin-and-forensic-trajectory.md`](docs/evidence/release/040-p0-release-plugin-and-forensic-trajectory.md) | Multi-arch GNU/musl + `.deb`/`.rpm` release matrix, SLSA/Sigstore provenance, `install.ps1`, `autopsy init`, VS Code plugin, composite `action.yml`, and `.autopsy/runs/` forensic trajectory ledger |

---

## 10. Governance & Community

* **Security Policy:** [`SECURITY.md`](SECURITY.md) — Vulnerability reporting protocol and cryptographic invariants.
* **Contributing Guide:** [`CONTRIBUTING.md`](CONTRIBUTING.md) — Local development workflow, branch naming, and determinism standards.
* **Code of Conduct:** [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md) — Contributor Covenant v2.1.
* **Notice:** [`NOTICE`](NOTICE) — Apache-2.0 copyright and attribution notices.

---

## 11. License

Licensed under the Apache License, Version 2.0 (the "License"). You may obtain a copy of the License at [`LICENSE`](LICENSE) or at [http://www.apache.org/licenses/LICENSE-2.0](http://www.apache.org/licenses/LICENSE-2.0).

#   C I   t r i g g e r 
 
 #   C I   t r i g g e r 
 
 #   t r i g g e r   c i 
 
 #   t r i g g e r   c i 
 
 #   C I   t r i g g e r  
 #   C I   t r i g g e r   1 2 / 1 2 / 2 0 2 6   1 5 : 4 0 : 3 1  
 