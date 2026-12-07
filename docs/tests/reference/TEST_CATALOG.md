# Test Catalog

Complete catalog of all test implementations in the SynEvid codebase.

---

## Test Inventory Summary

| Layer | Test Files | Test Cases | Coverage Target |
|-------|------------|------------|-----------------|
| Unit Tests (Rust) | 14 modules | ~50 functions | 100% public API |
| Integration Tests (Rust) | 8 modules | ~25 scenarios | All fixtures |
| Chaos/Falsification | 12 scenarios | 12 cases | 11 falsification paths |
| Stress/Performance | 4 modules | 4 cases | Memory, CPU, concurrency |
| SOAP Protocol | 5 modules | 10 cases | Envelope, fault, attachment, WS-* |
| Security/Sandboxing | 5 modules | 6 cases | Path traversal, symlink, bounds |
| CLI/TUI/MCP E2E | 4 modules | 7 cases | Cross-client digest parity |
| Browser E2E (Playwright) | 9 spec files | 47 cases | 16 browser configurations |
| Electron E2E | 8 test files | 22 cases | Smoke, E2E, packaged, stress |
| Schema Validation | 1 module | 5 cases | JSON schema compliance |

**Total: 62 test modules, 185+ test cases**

---

## Unit Tests (Rust) — `tests/unit/src/`

| Module | Test Functions | Coverage |
|--------|----------------|----------|
| `symbol_tests.rs` | 7 | Symbol ID creation, kinds, visibility |
| `graph_tests.rs` | 5 | Graph creation, edges, serialization |
| `storage_tests.rs` | 4 | Storage engine open, recovery |
| `git_tests.rs` | 4 | Git object hash, round-trip |
| `diff_tests.rs` | 4 | File/symbol deltas, serialization |
| `envelope_tests.rs` | 3 | Builder, hard boundaries, JSON serialization |
| `verify_tests.rs` | 2 | Invariant evaluator, findings |
| `catalog_tests.rs` | 2 | Catalog creation, serialization |
| `temporal_tests.rs` | 2 | Timeline, events |
| `contract_tests.rs` | 2 | Contract creation, serialization |
| `cli_tests.rs` | 3 | Help, version, invalid command |
| `daemon_tests.rs` | 2 | Config, state |
| `diff_tests.rs` | 4 | Diff engine, deltas |
| `schema_validation_tests.rs` | 5 | Schema compilation, validation |

**Total: ~50 test functions**

---

## Integration Tests (Rust) — `tests/integration/src/`

| Module | Scenarios | Fixtures Used |
|--------|-----------|---------------|
| `repo_lifecycle.rs` | 3 | minimal, rust_lib, ts_monorepo |
| `git_integration.rs` | 2 | git_complex |
| `daemon_lifecycle.rs` | 1 | minimal |
| `impact_analysis.rs` | 3 | impact_baseline, impact_add_function, impact_delete_function |
| `verify_engine.rs` | 3 | verify_invariants_pass, verify_partial |
| `session_timeline.rs` | 2 | session_basic, session_replay |
| `evidence_receipts.rs` | 2 | (envelope round-trip) |
| `storage_bounds.rs` | 2 | minimal, large project |
| `cross_client.rs` | 1 | cross_client |

**Total: 17 integration scenarios**

---

## Chaos/Falsification Tests — `tests/chaos/src/`

| Scenario | Implementation | Verification |
|----------|----------------|--------------|
| `corrupt_sqlite.rs` | Truncate WAL, flip bytes | Graceful error handling |
| `truncate_git_pack.rs` | Truncate pack/index | Detection without crash |
| `delete_referenced_objects.rs` | Delete blobs/trees | Graceful error |
| `kill_daemon_during_scan.rs` | SIGKILL during scan | State recovery |
| `disconnect_during_replay.rs` | Client disconnect | State preservation |
| `expire_auth.rs` | Token expiration | Re-auth flow |
| `modify_during_analysis.rs` | File changes mid-scan | Consistency |
| `dynamic_imports.rs` | Generated code, eval | Partial/Unknown coverage |
| `exceed_budget.rs` | Budget exceeded | Graceful degradation |
| `dirty_worktree.rs` | Uncommitted/untracked | Warning emission |
| `read_only_permissions.rs` | Read-only repo | Graceful degradation |

---

## Stress/Performance Tests — `tests/stress/src/`

| Module | Target | Threshold |
|--------|--------|-----------|
| `memory_stress.rs` | 200+ files | Memory bound |
| `cpu_stress.rs` | 10 rapid baselines | No deadlock |
| `large_repo.rs` | 500 files | Time bound |
| `concurrent_clients.rs` | 5 concurrent | No data races |

---

## SOAP Protocol Tests — `tests/soap/src/`

| Module | Cases | Coverage |
|--------|-------|----------|
| `soap_envelope.rs` | 2 | Creation, JSON serialization |
| `soap_fault.rs` | 2 | Server/client faults |
| `soap_attachment.rs` | 2 | MTOM/XOP references |
| `ws_addressing.rs` | 2 | MessageID, RelatesTo |
| `ws_security.rs` | 2 | UsernameToken, BinarySecurityToken |

---

## Security/Sandboxing Tests — `tests/security/src/`

| Module | Cases | Threat Model |
|--------|-------|--------------|
| `path_traversal.rs` | 1 | `../../../etc/passwd` blocked |
| `symlink_escape.rs` | 1 | Symlink outside repo root |
| `resource_bounds.rs` | 2 | Max nodes, max file bytes |
| `subprocess_execution.rs` | 1 | Zero subprocesses |
| `network_socket.rs` | 1 | Zero outbound sockets |

---

## CLI/TUI/MCP E2E Tests — `tests/cli-e2e/src/`

| Module | Cases | Verification |
|--------|-------|--------------|
| `cli_cross_client.rs` | 3 | Digest parity CLI ↔ MCP |
| `mcp_protocol.rs` | 2 | Tool calls, resources |
| `tui_interaction.rs` | 1 | Help command |
| `cli_output_format.rs` | 3 | JSON, text, SARIF |

---

## Browser E2E Tests (Playwright) — `apps/web/e2e/`

| Spec File | Tests | Browser Configs |
|-----------|-------|-----------------|
| `a11y/accessibility.spec.ts` | 9 | 16 |
| `states/ui-states.spec.ts` | 14 | 16 |
| `states/interactions.spec.ts` | 7 | 16 |
| `visual/canvas-regression.spec.ts` | 15 | 16 |
| `soap/soap-integration.spec.ts` | 10 | 16 |
| `stress/ui-stress.spec.ts` | 10 | 16 |
| `stress/system-stress.spec.ts` | 10 | 16 |
| `chaos/falsification.spec.ts` | 20 | 16 |

**Total: 110 test cases × 16 browser configs = 1,760 executions**

---

## Electron E2E Tests — `apps/desktop-electron/test/`

| Test File | Cases | Coverage |
|-----------|-------|----------|
| `smoke.test.js` | 1 | Launch, health |
| `desktop.test.js` | 8 | Full lifecycle |
| `package-runtime.test.js` | 9 | Packaged vs source |
| `runtime-manifest.test.js` | 2 | Manifest validation |
| `security.test.js` | 2 | Sandbox |
| `soap.test.js` | 5 | SOAP in Electron |
| `stress.test.js` | 5 | Memory, CPU, FPS |

**Total: 32 test cases**

---

## Schema Validation Tests — `tests/schema_validation/src/`

| Test | Schema | Cases |
|------|--------|-------|
| `test_evidence_envelope_schema` | evidence-envelope.schema.json | Valid/invalid envelope |
| `test_receipt_schema` | receipt.schema.json | Valid/invalid receipt |
| `test_all_golden_envelopes_match_schema` | evidence-envelope.schema.json | Binary fixture existence |
| `test_all_golden_receipts_match_schema` | receipt.schema.json | All JSON receipts |
| `test_sha256sums_format` | SHA256SUMS.txt | Format validation |

---

## Fixture Inventory — `tests/fixtures/repos/`

| Fixture | Language | Purpose |
|---------|----------|---------|
| `minimal` | Rust | 1 file, 1 symbol, 0 edges |
| `rust_lib` | Rust | Serde subset |
| `ts_monorepo` | TypeScript | Nx-style monorepo |
| `python_pkg` | Python | Package with C extensions |
| `go_module` | Go | Module with CGO |
| `git_complex` | Rust | 100 commits, 5 branches |
| `impact_baseline` | Rust | Baseline for impact |
| `impact_add_function` | Rust | Add function → blast |
| `impact_delete_function` | Rust | Delete function → blast |
| `impact_change_signature` | Rust | Signature change → blast |
| `impact_add_import` | Rust | Add import → blast |
| `verify_invariants_pass` | Rust | All invariants pass |
| `verify_invariants_fail` | Rust | Known violations |
| `verify_partial` | Rust | Dynamic imports |
| `verify_unknown` | Rust | eval, FFI |
| `session_basic` | Rust | Simple edit session |
| `session_complex` | Rust | Multi-file, multi-commit |
| `session_replay` | Rust | Replay with divergence |
| `cross_client` | Multi | Identical repo for CLI/TUI/MCP/Web |

**Total: 19 fixtures, each with MANIFEST.json + source code**

---

## Golden Fixtures — `tests/fixtures/golden/`

| Category | Files | Purpose |
|----------|-------|---------|
| `envelopes/` | 5 `.bin` files | Baseline, impact, verify pass/fail/partial |
| `receipts/` | 3 `.json` files | Baseline, impact, verify receipts |
| `digests/` | `SHA256SUMS.txt` | Integrity verification |
| `schemas/` | 2 `.json` files | Envelope & receipt schemas |

---

## Browser Matrix (Playwright)

| Browser | Modes |
|---------|-------|
| Chromium | Default, Reduced Motion, High Contrast, Reduced Motion + High Contrast |
| Firefox | Default, Reduced Motion |
| WebKit | Default, Reduced Motion |
| Chromium Headless Shell | Default, Reduced Motion, High Contrast, Reduced Motion + High Contrast |

**Total: 16 browser configurations**

---

## Test Execution Commands

```bash
# Unit tests
cargo test --workspace --lib -- --nocapture

# Integration tests
cargo test --workspace --test integration -- --nocapture

# Chaos tests
cargo test --workspace --test chaos -- --nocapture

# Stress tests
cargo test --workspace --test stress -- --nocapture

# SOAP tests
cargo test --workspace --test soap -- --nocapture

# Security tests
cargo test --workspace --test security -- --nocapture

# CLI E2E tests
cargo test --workspace --test cli-e2e -- --nocapture

# Schema validation
cargo test -p schema_validation --lib -- --nocapture

# Browser E2E (requires dev server)
cd apps/web && npx playwright test

# Electron tests
cd apps/desktop-electron && npm test

# Full CI suite
make ci
```

---

## Coverage Requirements

| Layer | Line | Branch | Mutation |
|-------|------|--------|----------|
| Unit (Rust) | ≥95% | ≥90% | ≥80% |
| Integration (Rust) | ≥90% | ≥85% | N/A |
| Browser E2E | N/A | N/A | 14 states × 16 configs |
| Electron E2E | N/A | N/A | Smoke + lifecycle |

**Behavioral Scenario Coverage Dimensions:**
- Platform: Linux, macOS, Windows
- Language: Rust, TypeScript, Python, Go, C, C++
- Repository size: 1 file → 1M files
- Git layout: loose, packed, alternate, shallow
- Worktree state: clean, staged, unstaged, untracked, stashed
- Syntax support: valid, invalid, dynamic, eval, FFI
- Client: Web, Electron, CLI, TUI, MCP
- Connection: connected, stale, reconnecting, unavailable
- Result: verified, partial, unknown, unavailable, error
- Recovery: retry, rebaseline, reconnect, reauth, manual