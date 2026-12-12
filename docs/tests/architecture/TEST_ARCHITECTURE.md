# Test Architecture Reference

Technical reference for the SynEvid test architecture and design principles.

---

## Design Principles

### 1. Behavioral Testing Over Source Assertions
Tests verify **observable behavior**, not source code patterns.
- No string matching on source code
- No AST pattern matching as proof
- Evidence-based verification via digests

### 2. Real Processes at Every Boundary
- No mocks for process boundaries
- Real daemon subprocesses
- Real SQLite databases
- Real filesystem operations
- Real Git operations

### 3. Deterministic by Default
- 100/100 run determinism guarantee
- BLAKE3 digests for all evidence
- Canonical serialization (BTreeMap)
- No timestamps in canonical output
- No HashMap/HashSet in canonical paths

### 3. Honest Coverage
- `UNKNOWN`/`PARTIAL` never become `PASS`
- Dynamic constructs → `CoverageState::Unknown`
- Metaprogramming → `CoverageState::Partial`
- Never collapse uncertainty into confidence

### 4. Evidence-Based Verification
- Every test produces evidence bundle
- BLAKE3 digest verification
- Inspectable artifacts (traces, logs, digests)
- Reproducible on any machine

---

## Test Suite Organization

```
tests/
├── unit/                    # Pure unit tests (no I/O)
│   ├── src/
│   │   ├── symbol_tests.rs
│   │   ├── graph_tests.rs
│   │   ├── envelope_tests.rs
│   │   └── ...
│   └── Cargo.toml
├── integration/             # Cross-crate, real I/O
│   ├── src/
│   │   ├── repo_lifecycle.rs
│   │   ├── git_integration.rs
│   │   └── ...
│   └── Cargo.toml
├── chaos/                   # Falsification
│   ├── src/
│   │   ├── corrupt_sqlite.rs
│   │   └── ...
│   └── Cargo.toml
├── stress/                  # Performance, concurrency
├── soap/                    # SOAP protocol
├── security/                # Sandboxing, bounds
├── cli-e2e/                 # Cross-client digest parity
├── schema_validation/       # JSON schema compliance
├── support/                 # Shared utilities
│   ├── daemon.rs
│   ├── temp_repo.rs
│   ├── evidence.rs
│   └── fixtures.rs
└── fixtures/
    ├── repos/               # 19 repository fixtures
    ├── golden/              # Golden envelopes, receipts, schemas
    └── invariants/          # Invariant configurations
```

---

## Test Execution Model

### Unit Tests
- **Process**: In-process, single-threaded by default
- **Isolation**: No external dependencies
- **Determinism**: 100% required
- **Parallelism**: Full `cargo test` parallelism

### Integration Tests
- **Process**: Spawns real `autopsy-daemon` subprocess
- **Storage**: Real SQLite databases in temp dirs
- **Fixtures**: Cloned from `tests/fixtures/repos/`
- **Cleanup**: Temp dirs auto-dropped

### Chaos Tests
- **Techniques**: File corruption, truncation, resource exhaustion
- **Verification**: Graceful degradation, not crashes
- **Isolation**: Each test in isolated temp directory

### Browser E2E (Playwright)
- **Framework**: Playwright Test
- **Browsers**: 16 configurations (4 browsers × 4 modes)
- **Evidence**: Traces, screenshots, videos, network logs
- **Server**: Real daemon + Next.js dev server

### Electron E2E
- **Framework**: Node.js test runner
- **Runtime**: Real Electron + packaged app
- **Parity**: Source vs packaged runtime

---

## Fixture Management

### Repository Fixtures
```
tests/fixtures/repos/<name>/
├── MANIFEST.json          # Expected analysis results
├── src/                   # Source code
├── Cargo.toml / package.json / pyproject.toml / go.mod
└── .git/                  # Pre-initialized git repo
```

### Golden Fixtures
```
tests/fixtures/golden/
├── envelopes/             # Binary EvidenceEnvelope (BLAKE3)
├── receipts/              # JSON EvidenceReceipt
├── digests/
│   └── SHA256SUMS.txt    # Integrity manifest
└── schemas/
    ├── evidence-envelope.schema.json
    └── receipt.schema.json
```

### Fixture Lifecycle
1. **Creation**: Add source + MANIFEST.json
2. **Golden Generation**: `make generate-golden`
3. **Verification**: `cargo test -p schema_validation`
4. **Immutability**: Never edit `.bin` files manually

---

## Evidence Verification Pipeline

```
┌─────────────┐    ┌─────────────┐    ┌─────────────┐
│   Execute   │───►│  Evidence   │───►│  Verify     │
│   Test      │    │  Envelope   │    │  Digest     │
└─────────────┘    └─────────────┘    └──────┬──────┘
                                              │
                    ┌─────────────────────────┘
                    ▼
            ┌─────────────┐
            │  Compare    │
            │  Golden     │
            └─────────────┘
```

### Evidence Bundle
Per-test artifact directory:
```
test-results/evidence/<test-name>/
├── trace.zip              # Playwright trace
├── screenshot-*.png       # Failure screenshots
├── video.webm             # Failure video
├── network.log            # Network requests
├── console.log            # Console errors
├── daemon.log             # Daemon logs
├── envelope.bin           # EvidenceEnvelope (bincode)
├── receipt.json           # EvidenceReceipt (JSON)
└── envelope.json          # Human-readable envelope
```

---

## Determinism Guarantees

| Layer | Mechanism |
|-------|-----------|
| **Serialization** | BTreeMap/BTreeSet, canonical JSON |
| **Digests** | BLAKE3 over canonical bytes |
| **Timestamps** | Excluded from canonical payloads |
| **Ordering** | Stable sort on stable IDs |
| **Randomness** | Fixed seeds, no `rand` in tests |
| **Filesystem** | Temp dirs, canonical paths |
| **Git** | Fixed author, no timestamps in objects |

### 100-Run Verification
```bash
./scripts/verify/verify-determinism.sh
# 1. autopsy-repo: test_compute_snapshot_id_golden_100_runs
# 2. autopsy-tests: test_e2e_snapshot_id_100_runs_determinism
# 3. autopsy-cli: gate_a_history_report_is_byte_identical_across_one_hundred_runs
```

---

## Evidence Verification

### Digest Verification
```rust
pub fn verify_receipt(envelope: &EvidenceEnvelope) -> Result<()> {
    let canonical = envelope.canonical_bytes()?;
    let computed = blake3::hash(&canonical);
    ensure!(computed.as_bytes() == envelope.evidence_receipt().digest.as_bytes());
    Ok(())
}
```

### Schema Validation
```bash
cargo test -p schema_validation --lib
```

### Golden Fixture Verification
```bash
# Verify all digests
sha256sum -c tests/fixtures/golden/digests/SHA256SUMS.txt

# Verify envelope schemas
cargo test -p schema_validation --lib
```

---

## Cross-Client Consistency

### Digest Parity
CLI, TUI, MCP, Web, Electron must produce **identical** envelope digests for identical operations.

```bash
# CLI baseline
autopsy --offline --repo-root <path> baseline --format json

# MCP call
curl -X POST http://localhost:3333/api/v1/baseline ...

# Compare digests → must be byte-identical
```

### Gate G7 Verification
```bash
./scripts/verify/gate-g7.sh
```

---

## Performance Baselines

| Operation | Target | Alert Threshold |
|-----------|--------|-----------------|
| Unit tests | < 30s | 60s |
| Integration | < 60s | 120s |
| Chaos | < 30s | 60s |
| Stress | < 60s | 120s |
| Playwright (16 browsers) | < 300s | 600s |
| Electron | < 60s | 120s |

---

## Continuous Integration

### GitHub Actions Matrix
```yaml
jobs:
  rust:
    runs-on: ubuntu-latest
    steps: [lint, format, unit, integration, chaos, stress, soap, security, cli-e2e]
  web:
    runs-on: ubuntu-latest
    needs: rust
    steps: [playwright: 16 browsers]
  electron:
    runs-on: windows-latest
    needs: rust
    steps: [electron tests]
  gate:
    needs: [rust, web, electron]
    if: github.ref == 'refs/heads/main'
```

### Pre-Commit
```bash
pre-commit run --all-files
# cargo fmt, clippy, test --lib, shellcheck, ruff, license headers, gitleaks
```

---

## Debugging

### Test Artifacts
```bash
# Playwright traces
apps/web/playwright-report/

# Electron results
apps/desktop-electron/test-results/

# Evidence bundles
test-results/evidence/<test-name>/
```

### Debug Commands
```bash
# Playwright debug
npx playwright test --debug

# Electron debug
npm run test:debug

# Rust debug
RUST_BACKTRACE=1 cargo test -- --nocapture

# Daemon logs
RUST_LOG=debug cargo run --bin autopsy-daemon
```

---

## Maintenance

### Adding Tests
1. Choose correct layer (unit/integration/chaos/stress)
2. Add to appropriate `tests/<layer>/src/`
3. Add fixture if needed (`tests/fixtures/repos/`)
4. Update `TEST_CATALOG.md`
5. Run `make generate-golden` if new golden fixture

### Updating Golden Fixtures
```bash
make generate-golden
cargo test -p schema_validation --lib
sha256sum tests/fixtures/golden/envelopes/*.bin > tests/fixtures/golden/digests/SHA256SUMS.txt
```

### Adding Fixtures
1. Create `tests/fixtures/repos/new-fixture/`
2. Add source code + `MANIFEST.json`
3. Add test in appropriate layer
4. Run `make generate-golden`
5. Update `TEST_CATALOG.md` and `FIXTURE_REFERENCE.md`