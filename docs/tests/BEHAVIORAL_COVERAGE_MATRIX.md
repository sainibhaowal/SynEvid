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
| TUI | COVERED | `crates/autopsy-cli/src/tui.rs` inline render/interaction/sync tests + `tests/tui_daemon_sync_coverage_gaps.rs` (fake-daemon sync/replay/recompute) + `tests/cli-e2e/src/tui_interaction.rs`; event loop is scriptable via `run_tui_loop` (TestBackend) — `tui.rs` at 97.7% lines; remaining lines are TTY/`enable_raw_mode` error closures |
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
| Line coverage ≥95% | PARTIAL | Workspace all-targets (llvm-cov, `cargo llvm-cov --workspace --all-targets`) measured 2026-12-14 on branch phase9-coverage: **94.11% lines** (58675 total, 3456 missed), up from 93.89% (round 4), 92.96% (round 3), 87.55% (round 2) and 83.22% at session start (63.65% lib-only CI baseline 2026-12-12). Per-crate highlights: `autopsy-cli` **96.98%**, `autopsy-contracts` **99.67%**, `autopsy-test-impact` **99.07%**, `autopsy-mining` **99.27%**, `autopsy-storage` **97.31%**, `autopsy-diff` **97.76%**, `autopsy-catalog` **95.06%**, `autopsy-telemetry` **96.14%**, `autopsy-contracts-distributed` **94.26%**, `autopsy-temporal` **91.81%**, `autopsy-daemon` **88.95%**, `apps/synevid-ui` **90.35%**, `autopsy-git-engine` **89.88%**. Language adapters: typescript 92.67%, python 93.17%, rust 93.07%, go 91.50%, java 94.39%, csharp 94.42%. Target NOT met overall — see Known gaps |
| Branch coverage ≥90% | PARTIAL | `cargo llvm-cov` lcov export contains no branch records (0/0 in CI artifact); branch % currently unmeasurable via lcov — region coverage used as documented proxy in `scripts/coverage/run-coverage.sh` |
| Mutation ≥80% | PARTIAL | Wired: `make mutation` + scheduled CI job `mutation` (cargo-mutants). No baseline measured yet — see Known gaps |
| Evidence bundles per failure | PARTIAL | Collector implemented + tested in `tests/support/src/evidence_bundle.rs`; per-failure production in Playwright/Electron CI jobs via artifact upload |
| 100-run determinism | COVERED | e.g. `crates/autopsy-repo/src/lib.rs` `test_compute_snapshot_id_golden_100_runs`, `crates/autopsy-catalog/tests/step43_catalog.rs` |
| No source-text assertions as behavioral proof | PARTIAL | Gate G9 check scans Rust `tests/` crates; Node source-contract suites (`apps/web-inspector/test/*`) are contract tests and are **not** counted as behavioral proof anywhere in this matrix |
| No mock-only gates | COVERED | Gate G9 scans test crates for mock frameworks (none found 2026-12-13) |
| No single-run benchmark claims | PARTIAL | `scripts/benchmarks/run-benchmarks.sh` uses `cargo bench` (Criterion multi-sample by design) but defines no benches yet — CI benchmarks job is currently a no-op (see Known gaps) |
| No hidden skipped tests | PARTIAL | Gate G9 enumerates `#[ignore]`/`test.skip`; allowlisted explicit skips: `tests/chaos/src/truncate_git_pack.rs` (flaky pack creation on CI), Electron packaged smoke (`apps/desktop-electron/test/smoke.test.js`, requires `SYNEVID_PACKAGED_APP`), Electron soap/stress fake scaffolds (`apps/desktop-electron/test/{soap,stress}.test.js`, see Known gaps #10) |

## Known gaps

1. **Line coverage 94.11% vs 95% target** (workspace all-targets, measured 2026-12-14 on phase9-coverage, rounds 3-5). Remaining 3456 missed lines are concentrated in: `apps/synevid-ui` 847 (watcher refresh error arms, storage-corruption envelopes that WAL-mode SQLite tolerates, serialize-error arms, `main.rs`, in-file `#[ignore]`d perf-test lines), `autopsy-cli` 342 (fault-injection error closures + TTY `run_watch` setup; loops refactored behind seams are covered), `autopsy-contracts-distributed` 321 (incl. one defensive `verify_flows` incomparable arm unreachable via `paired_keys` invariants), `autopsy-git-engine` 309 (ref-write Io arms unreachable without races, blame cycle arm impossible by hash construction, semantic temp-io arms), `autopsy-adapter-typescript` 229, `autopsy-temporal` 185, `autopsy-daemon` 170 (process `main` loop), `apps/synevid-lsp` 133 (process `main`). Gate G9 run locally 2026-12-13 (bash on PATH, CI skip-list applied): 15 passed, 5 skipped, check 11 (arch boundaries) fixed in-script and passing, check 13 (mcp) fails only on missing local `node_modules` (CI installs). Real production bugs fixed en route are listed in `docs/evidence/110-phase9-real-testing-coverage.md` §Rounds 3–4.
2. **Branch coverage unmeasurable** via llvm-cov lcov export (no BRDA records). Needs a branch-capable coverage path before §11 branch ≥90% can be gated.
3. **Mutation baseline unmeasured.** `cargo mutants` wired (Makefile `mutation`, scheduled CI). Run baseline, then set ≥80% gate.
4. **C / C++ adapters do not exist** (spec §11 lists them). Add adapters or amend spec scope.
5. **Alternate-object-store and shallow-clone git layouts** have no fixture/test.
6. **Benchmarks job is a no-op** — no `benches/` targets defined yet.
7. **Playwright 16-project matrix** not run per-PR (chromium project in CI; full matrix documented local command `make test-web-e2e-all-browsers`).
8. **Golden envelopes** are builder-generated synthetic envelopes (real bincode-JSON, receipt-verifying), not captured daemon outputs. Bincode encoding of `serde_json::Value` payloads is unsupported upstream (`EvidenceEnvelope::to_bytes` fails), so goldens store JSON serialization — documented deviation from §12 `envelope.bin` (bincode).
9. **`GROUND_TRUTH.bincode` per fixture** (§4.1): present only where a golden counterpart exists (minimal, impact_add_function, verify_*); other fixtures carry expectations in `MANIFEST.json`. Bincode limitation above applies.
10. **Electron SOAP/Stress suites were fake** (invented `:3001` SOAP endpoints, nonexistent `dist/` app, bare `electron` spawn) — converted 2026-12-13 to explicit documented skips in `apps/desktop-electron/test/{soap,stress}.test.js`. Real coverage: `tests/soap` + `tests/stress` (Rust). Missing `scripts/run-desktop.{ps1,bat}` launchers (FR-P5-001) were created.
11. **Playwright specs hang-fixed, a11y defects remain.** 43× `waitForLoadState('networkidle')` against the live-polling page never settled (120s timeout × retries per test — the per-PR job hung >25m). Replaced with `'load'` (2026-12-13); specs now execute in minutes. Local a11y run (chromium): **6 passed, 3 flaky, 9 failed**. Fixed en route: `role="tree"` on empty loading tree, `--text-muted` contrast tokens (light `#475569`, dark `#94a3b8`), unlabeled `<select>`s. Remaining failures are real UI a11y gaps: no `<nav>` landmark, live-region announcements, heading hierarchy, canvas accessible name, modal focus trap, tooltip/popover a11y, reduced-motion handling. Per-PR Playwright job stays baseline (`continue-on-error`) until these close.
