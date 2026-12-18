# Evidence 110 — Phase 9 Real Testing & Coverage (honest baseline)

> **Update 2026-12-13 (evidence 133):** the "Measured baselines" and
> "Remaining to reach spec targets" sections below are superseded for
> Playwright (a11y/states green + gated), mutation (measured **93.16%**
> subset, ≥80% CI gate), C/C++ adapters, alternate/shallow git layouts,
> and benches (no longer a no-op). Line coverage re-measured at **65.46%**
> (lib) — target still not met. See `docs/evidence/133-phase11-playwright-mutation-adapters.md`.
> The rest of this file stands as the baseline record.

Date: 2026-12-13. Spec: `Resource/6.1 Fixing/10_PHASE_9_REAL_TESTING_COVERAGE.md`.
Matrix: `docs/tests/BEHAVIORAL_COVERAGE_MATRIX.md` (single source for row-level status).

## What was implemented and verified locally (2026-12-13)

| Item | Implementation | Local verification |
|---|---|---|
| `tests/support` crate (§9) | Real workspace crate `tests_support`: daemon spawn (single-token const, `--port` verified against `autopsy-daemon` clap), temp repo (fixture path relative to crate; empty-repo seed), evidence verify (`blake3:<hex>` over canonical payload — matches builder at `crates/autopsy-envelope/src/lib.rs:360`), evidence-bundle collector (copies artifacts, bundle-relative manifest) | `cargo test -p tests_support` — **8 passed** (incl. golden receipt verify + tamper detection, bundle copy test, temp-repo git test) |
| `tests/parity` crate (§3.5 CLI scope) | Subprocess CLI parity with real grammar `--offline --repo-root <p> baseline/impact --symbol/verify --format json`; digest from real `result_digest` field (measured: CLI JSON has no `blake3_digest`) | `cargo test -p tests_parity` — **3 passed** (baseline/impact digest reproducibility across processes, verify) |
| `tests/fixtures_gen` crate (§4/§5) | Deterministic generators into caller dest (never overwrites committed fixtures); no timestamp in manifests; git_complex generator (fixed GIT dates, 5 branches, merge); golden envelope generator via production `EnvelopeBuilder` | `cargo test -p tests_fixtures_gen` — **4 passed** (determinism byte-compare, git branches/merge count, golden real+verify) |
| Golden fixtures (§4.2) | Replaced placeholder `.bin` text files + empty-hash receipts with real serialized envelopes (JSON encoding — see deviation below), production-format receipts, real BLAKE3 sums | `cargo test -p tests_support` golden tests + `schema_validation` receipt-schema test pass |
| `schema_validation` | Un-ignored digests/chaos tests; fixed fixture paths (were resolving to nonexistent dirs, vacuously passing); deps moved to `[dependencies]` (lib-root code could not link dev-deps); receipt schema corrected to production format (`BLAKE3`, `blake3:<hex>`, integer ts) | `cargo test -p schema_validation` — **5 passed, 0 ignored** |
| Gate G9 (§13) | Rewritten: 22 checks, unique ids 1–22, correct package commands (`-p tests_integration` etc.), real scans (behavioral matrix, evidence-bundle probe via `tests_support`, mock-framework scan, hidden-skip scan with explicit allowlist, benchmark harness check). `run_all()` invoked by ignored test `gate_g9_all_checks_pass`; CI gate job runs it with `--ignored` and env-skips only checks that have separate CI jobs (printed as SKIPPED) | `cargo test -p gate_g9` — **5 passed, 1 ignored** (ignored = full run entry point, by design) |
| Fixtures (§4.1) | Added `git_complex/` fixture (static snapshot of generated 100-commit/5-branch history; regenerate with `generate-fixtures`), `README.md` per fixture, `GROUND_TRUTH.bincode` for the 5 fixtures with golden counterparts | Files present in tree; generation via `cargo run -p tests_fixtures_gen --bin generate-fixtures` verified locally |
| CI (§10) | Real Gate G9 job; new `playwright` (chromium) and `electron` (windows, full `npm test`) jobs with evidence artifact upload; `mutation.yml` (weekly/dispatch); coverage script fixed (was parsing awk $6 = line-count column, gate could never fail — now $7 lines% / $10 regions% vs 95/90); removed `continue-on-error` from doc-test and node-test (both passing) | To be confirmed by CI run on this commit (record run id below after push) |

## Measured baselines (not targets)

- **Line coverage: 63.65%** (36159/56812), regions 62.39% — CI coverage artifact, run 48998607707 (2026-12-12, lib tests, `cargo llvm-cov`). Spec target 95% line / 90% branch **NOT met**. Branch records: 0/0 in lcov export (llvm-cov emits no BRDA) — branch % unmeasurable via current path; regions used as documented proxy.
- **Mutation score: unmeasured.** Wired via `make mutation` + `mutation.yml` baseline subset. No ≥80% claim.
- **Behavioral matrix:** complete enumeration, `PARTIAL` rows tracked in matrix Known gaps (C/C++ adapters, alternate/shallow git layouts, large-repo scale, Playwright full matrix, benches defined-but-empty).

## Deviations found (measured, not assumed)

1. `EvidenceEnvelope::to_bytes()` (bincode v1) **fails** on `serde_json::Value` payloads (“Bincode can only encode sequences and maps that have a knowable size ahead of time”). Golden `.bin` files therefore store JSON serialization of the same envelope; receipt verification (payload-canonical based) is unaffected. `tests_support::load_golden` tries JSON then bincode. Fixing upstream bincode encoding is out of scope here and tracked as a gap.
2. CLI `--format json` reports use `result_digest` (bare hex), **not** envelope `blake3_digest` (`blake3:<hex>`). Parity harness reads the measured field.
3. Gate G9 MCP check uses `npm test` (actual Node suite in `apps/mcp-server`); spec §13 text says `cargo test`, which does not apply to that package.
4. `scripts/benchmarks/run-benchmarks.sh` currently no-ops (no `benches/` targets in workspace). Criterion is invoked when benches exist; none defined yet.

## Remaining to reach spec targets

1. Raise line coverage 63.65% → 95% (largest gaps: `apps/synevid-ui/src/server.rs` ~61%, `experimental/*` 0% — decide exclusion policy or write tests).
2. Branch-coverage-capable measurement path, then gate 90%.
3. Mutation baseline run → ≥80% gate.
4. Playwright/Electron jobs: remove `continue-on-error` once green on CI.
5. C/C++ adapters or spec scope amendment; alternate/shallow git fixtures; defined benches.

CI run for this change: recorded after push (see git history for this file).
