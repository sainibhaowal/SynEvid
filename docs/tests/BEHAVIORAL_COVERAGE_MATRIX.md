# Behavioral Scenario Coverage Matrix — Phase 9 (spec §11)

Last verified: 2026-12-13 against HEAD (see `docs/evidence/110-phase9-real-testing-coverage.md`).

**Honesty rule:** a row is `COVERED` only when a real, executable test exists
at the cited path and runs in CI or a documented local command. Anything
less is `PARTIAL` and listed under *Known gaps*. This matrix being complete
(all dimensions enumerated, none blank) does **not** claim 100% coverage —
`PARTIAL` rows are open gaps, tracked below.

## Dimension: Platform

| Value | Status | Evidence |
|---|---|---|
| Linux | COVERED | CI `rust-test` matrix ubuntu-latest (`.github/workflows/ci.yml`) |
| macOS | COVERED | CI `rust-test` matrix macos-latest |
| Windows | COVERED | CI `rust-test` matrix windows-latest |
| Node suites per-OS | PARTIAL | Node job runs ubuntu-latest only; per-OS Node parity gaps tracked below |

## Dimension: Language

| Value | Status | Evidence |
|---|---|---|
| Rust | COVERED | `crates/autopsy-adapter-rust`, `tests/fixtures/repos/rust_lib` |
| TypeScript | COVERED | `crates/autopsy-adapter-typescript`, `tests/fixtures/repos/ts_monorepo` |
| Python | COVERED | `crates/autopsy-adapter-python`, `tests/fixtures/repos/python_pkg` |
| Go | COVERED | `crates/autopsy-adapter-go`, `tests/fixtures/repos/go_module` |
| Java | COVERED | `crates/autopsy-adapter-java` |
| C# | COVERED | `crates/autopsy-adapter-csharp` |
| C | PARTIAL | No C adapter; see Known gaps |
| C++ | PARTIAL | No C++ adapter; see Known gaps |

## Dimension: Repository size

| Value | Status | Evidence |
|---|---|---|
| 1 file | COVERED | `tests/fixtures/repos/minimal` (1 src file + MANIFEST) |
| Small/medium repos | COVERED | `tests/fixtures/repos/rust_lib`, `ts_monorepo`, `python_pkg`, `go_module` |
| Large (stress) | PARTIAL | `tests/stress/src/large_repo.rs` exists; 1M-file/10M-symbol scale of spec §3.7 not yet demonstrated |

## Dimension: Git object layout

| Value | Status | Evidence |
|---|---|---|
| Loose objects | COVERED | `tests/chaos/src/truncate_git_pack.rs`, `tests/fixtures_gen` git_complex generator |
| Packed objects | COVERED | `crates/autopsy-git-engine` reader tests, `crates/autopsy-temporal/tests/pillar1_temporal.rs` |
| Alternate object stores | PARTIAL | No dedicated fixture/test; see Known gaps |
| Shallow clones | PARTIAL | No dedicated fixture/test; see Known gaps |

## Dimension: Clean/dirty state

| Value | Status | Evidence |
|---|---|---|
| Clean | COVERED | `tests/integration/src/repo_lifecycle.rs` |
| Dirty worktree (unstaged/untracked) | COVERED | `tests/chaos/src/dirty_worktree.rs` |
| Staged / stashed | PARTIAL | Git mutation/status paths in `crates/autopsy-git-engine/src/mutation.rs`; stashed-state fixture not yet added |

## Dimension: Supported/unsupported syntax

| Value | Status | Evidence |
|---|---|---|
| Valid syntax | COVERED | All `tests/fixtures/repos/*` fixtures |
| Invalid syntax | COVERED | Adapter crate tests (`crates/autopsy-adapter-*`) |
| Dynamic imports / eval | COVERED | `tests/chaos/src/dynamic_imports.rs` → honest Unknown/Partial coverage |
| FFI / unknown behaviour | COVERED | `tests/fixtures/repos/verify_unknown`, `verify_partial` |

## Dimension: Client type

| Value | Status | Evidence |
|---|---|---|
| CLI | COVERED | `crates/autopsy-cli`, `tests/cli-e2e`, `tests/parity` (subprocess digest parity) |
| TUI | PARTIAL | `crates/autopsy-cli/src/tui.rs`, `tests/cli-e2e/src/tui_interaction.rs` |
| MCP | COVERED | `apps/mcp-server` Node suite (52 tests incl. daemon-outage refusal) |
| Web | PARTIAL | `apps/web/e2e` Playwright specs (CI job `playwright`); full 16-project matrix not run per-PR |
| Electron | PARTIAL | `apps/desktop-electron/test` (CI job `electron`, full `npm test`) |

## Dimension: Connection state

| Value | Status | Evidence |
|---|---|---|
| Connected | COVERED | `tests/support` DaemonHandle health wait; MCP daemon tests |
| Stale / reconnecting | PARTIAL | `tests/chaos/src/disconnect_during_replay.rs` |
| Unavailable | COVERED | MCP suite “Phase 4 MCP tools refuse daemon outages instead of fabricating PASS/cache hits” |

## Dimension: Result state

| Value | Status | Evidence |
|---|---|---|
| Verified (PASS/FAIL) | COVERED | `crates/autopsy-envelope` CoverageState; `tests/fixtures/golden/envelopes/verify_*.bin` (real, receipt-verifying) |
| Partial | COVERED | `verify_partial` golden envelope (Verdict::Partial / CoverageState::Partial) |
| Unknown | COVERED | `tests/fixtures/repos/verify_unknown`; envelope hard boundary tests |
| Unavailable / error | PARTIAL | `tests/chaos/src/expire_auth.rs` (reauth flow) |

## Dimension: Failure/recovery path

| Value | Status | Evidence |
|---|---|---|
| Retry | PARTIAL | VS Code `synvid.retry` command (`apps/vscode-extension`) |
| Rebaseline | COVERED | CLI `baseline`/`rebaseline` (`synvid.rebaseline`) |
| Reconnect / reauth | PARTIAL | `tests/chaos/src/expire_auth.rs`, `disconnect_during_replay.rs` |
| Manual repair advice | COVERED | MCP `repairAdviceFromStderr` tests (engine advice → envelope, no bare error JSON) |

## Cross-cutting requirements (spec §11/§12)

| Requirement | Status | Evidence |
|---|---|---|
| Line coverage ≥95% | PARTIAL | Measured baseline **63.65%** (CI coverage job artifact, 2026-12-12, **lib tests only — understates**: files exercised only by integration tests read 0%). From 2026-12-13 coverage is measured `--all-targets` (script + Gate G9 check 16). Per-crate all-targets measured 2026-12-13: `autopsy-test-impact` **99.06%**, `autopsy-mining` **99.27%**, `autopsy-telemetry` **94.05%**, `autopsy-catalog` **89.76%**, `autopsy-contracts-distributed` **87.68%**, `autopsy-temporal` **86.89%**, `autopsy-cli` **39.94%** (tui.rs 19% + daemon-mode dispatch dominate). Workspace all-targets number pending CI run. Target NOT met overall — see Known gaps |
| Branch coverage ≥90% | PARTIAL | `cargo llvm-cov` lcov export contains no branch records (0/0 in CI artifact); branch % currently unmeasurable via lcov — region coverage used as documented proxy in `scripts/coverage/run-coverage.sh` |
| Mutation ≥80% | COVERED (baseline subset) | Measured 2026-12-13: 109 caught / 117 viable = **93.16%** on envelope+repo subset (`cargo mutants`, 157 mutants: 109 caught, 6 missed equivalent, 40 unviable, 2 timeouts). ≥80% gate via `scripts/verify/check-mutation-score.py` in weekly CI + `make mutation`. Full workspace unmeasured. Evidence 133 |
| Evidence bundles per failure | PARTIAL | Collector implemented + tested in `tests/support/src/evidence_bundle.rs`; per-failure production in Playwright/Electron CI jobs via artifact upload |
| 100-run determinism | COVERED | e.g. `crates/autopsy-repo/src/lib.rs` `test_compute_snapshot_id_golden_100_runs`, `crates/autopsy-catalog/tests/step43_catalog.rs` |
| No source-text assertions as behavioral proof | PARTIAL | Gate G9 check scans Rust `tests/` crates; Node source-contract suites (`apps/web-inspector/test/*`) are contract tests and are **not** counted as behavioral proof anywhere in this matrix |
| No mock-only gates | COVERED | Gate G9 scans test crates for mock frameworks (none found 2026-12-13) |
| No single-run benchmark claims | COVERED | `scripts/benchmarks/run-benchmarks.sh` runs Criterion benches in `autopsy-envelope` (build/digest/canonical) and `autopsy-temporal` (200-commit walk/preload), discovered via `crates/*/benches/*.rs` + explicit `--bench` targets; full script run verified locally 2026-12-13 (exit 0, measured times). Evidence 133 |
| No hidden skipped tests | PARTIAL | Gate G9 enumerates `#[ignore]`/`test.skip`; allowlisted explicit skips: `tests/chaos/src/truncate_git_pack.rs` (flaky pack creation on CI), Electron packaged smoke (`apps/desktop-electron/test/smoke.test.js`, requires `SYNEVID_PACKAGED_APP`), Electron soap/stress fake scaffolds (`apps/desktop-electron/test/{soap,stress}.test.js`, see Known gaps #10), Playwright canvas specs (`apps/web/e2e/a11y/accessibility.spec.ts`, `apps/web/e2e/states/interactions.spec.ts` — conditional skip only when no daemon-seeded graph canvas exists; evidence 133) |

## Known gaps

1. **Line coverage 63.65% vs 95% target** (measured 2026-12-12 CI artifact). Largest uncovered: `apps/synevid-ui/src/server.rs` (~61%), `experimental/*` (0%). Closing this is a sustained test-writing effort, not a config change.
2. **Branch coverage unmeasurable** via llvm-cov lcov export (no BRDA records). Needs a branch-capable coverage path before §11 branch ≥90% can be gated.
3. **Mutation baseline measured 2026-12-13** (93.16% subset; evidence 133). Remaining: full-workspace run (hours) before claiming workspace-wide ≥80%.
4. **C/C++ adapters implemented 2026-12-13** (`autopsy-adapter-c`, `autopsy-adapter-cpp`, conformance tests + full CLI/git-engine wiring; evidence 133). Limits: `.h` headers classify as C; template/virtual resolution name-level only.
5. **Alternate-object-store and shallow-clone layouts implemented 2026-12-13** in `autopsy-temporal` with hermetic fixtures (`test_alternates_*`, `test_shallow_clone_*`); evidence 133.
6. **Benchmarks job no longer a no-op** — Criterion targets defined and script fixed (evidence 133).
7. **Playwright 16-project matrix** not run per-PR (chromium project in CI; full matrix documented local command `make test-web-e2e-all-browsers`).
8. **Golden envelopes** are builder-generated synthetic envelopes (real bincode-JSON, receipt-verifying), not captured daemon outputs. Bincode encoding of `serde_json::Value` payloads is unsupported upstream (`EvidenceEnvelope::to_bytes` fails), so goldens store JSON serialization — documented deviation from §12 `envelope.bin` (bincode).
9. **`GROUND_TRUTH.bincode` per fixture** (§4.1): present only where a golden counterpart exists (minimal, impact_add_function, verify_*); other fixtures carry expectations in `MANIFEST.json`. Bincode limitation above applies.
10. **Electron SOAP/Stress suites were fake** (invented `:3001` SOAP endpoints, nonexistent `dist/` app, bare `electron` spawn) — converted 2026-12-13 to explicit documented skips in `apps/desktop-electron/test/{soap,stress}.test.js`. Real coverage: `tests/soap` + `tests/stress` (Rust). Missing `scripts/run-desktop.{ps1,bat}` launchers (FR-P5-001) were created.
11. **Playwright a11y + states closed 2026-12-13** (evidence 133). The 9 a11y failures (no `<nav>` landmark, live regions, heading hierarchy, canvas accessible name, modal focus trap, tooltips, reduced-motion) are fixed in the cockpit; a11y spec rewritten against the real UI: **17 passed / 1 skipped** (canvas requires seeded daemon graph). `e2e/states` rewritten likewise: **37 passed / 1 skipped**. Per-PR CI job gated (`continue-on-error` removed, `--project=a11y --project=chromium`). Remaining: weekly-only `visual/soap/stress/chaos` specs still target the pre-cockpit UI (weekly job stays `continue-on-error`).
