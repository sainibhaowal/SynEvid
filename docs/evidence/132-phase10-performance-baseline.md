# Evidence 132 — Phase 10 Performance Baseline (Prep Audit)

> **Update 2026-12-13 (evidence 134):** this file is the historical prep-audit
> baseline record. For the subsequent close-out (ratified ceilings, budget
> envelope, CI performance-gate run, and UI honesty sweep), see
> `docs/evidence/134-phase10-closeout.md`.

**Date:** 2026-12-13
**Status:** BASELINE RECORDED (PARTIAL overall) — fresh measurements recorded for all
§4 gate fixtures on this host; loose Galaxy FAIL stands, and p50/p95/p99 sample-set
harness records remain Slice 1 work. An unrelated workspace restructure briefly blocked
SSE/simulation reruns (§4) and was resolved the same day by its own workstream.
**Spec:** `Resource/6.1 Fixing/11_PHASE_10_PERFORMANCE_RESOURCE_BUDGETS.md` (Gate G10/G9)
**Commit:** `c1fc26d` (workspace v0.7.1) plus unrelated uncommitted test-tree restructure (§4)

---

## 1. Host (as observed at run time)

| Field | Value |
|---|---|
| CPU | 12th Gen Intel Core i5-12450H |
| RAM | 42,601,705,472 bytes (~39.7 GiB) |
| OS | Windows NT 10.0.26300 |
| Compiler | `rustc 1.100.1`, `cargo 1.100.1` |
| Profile | `release`, `--test-threads=1`, isolated single-test runs |
| CPU governor / power mode | **not recorded** (gap; harness must record it — spec §7.1) |
| Cold/warm cache state | warm OS; fixture created fresh per test run inside the test itself |

## 2. Fresh measurements (executed 2026-12-13)

Commands (PowerShell; `cargo` prepended from `%USERPROFILE%\.cargo\bin`):

```powershell
cargo test -p autopsy-git-engine test_phase3_galaxy_5000_commit_acceptance_budget --release -- --ignored --nocapture --test-threads=1
$env:SYNEVID_PHASE3_LOOSE_HISTORY_GATE="1"; (same command); Remove-Item Env:SYNEVID_PHASE3_LOOSE_HISTORY_GATE
```

| Fixture | Run | Measured (test-internal elapsed around `read_galaxy(5_000)`) | Budget | Verdict |
|---|---|---|---|---|
| F-PACK5000 (packed, `git repack -ad`) | 1 | 122.95 ms | < 150 ms | PASS |
| F-PACK5000 | 2 (back-to-back after loose run) | FAILED (assertion at `tests.rs:518`); elapsed value lost — output was truncated to the failure tail | < 150 ms | FAIL (spike; counted, not hidden) |
| F-PACK5000 | 3 | 122.96 ms | < 150 ms | PASS |
| F-LOOSE5000 (loose preserved) | 1 | 573.59 ms (panic: "5,000-commit galaxy exceeded the Phase 3 budget: 573.5928ms" at `crates/autopsy-git-engine/src/tests.rs:518`) | < 150 ms | **FAIL** |
| F-SSE wake-up (`test_phase1_live_event_wakeup_p95_is_below_15ms`, `--ignored`, serial) | 30-sample internal set | p95 0.503 ms | < 15 ms | PASS |
| F-SIM2000 (`test_phase1_daemon_2000_file_simulation_p95`) | 30-sample internal set | handler p95 10.203 ms; analysis-reported p95 8 ms | ≤ 50 ms | PASS |
| F-SIM50 (`test_phase1_sub_50ms_simulate_edit`) | single | test passed (internal ≤50 ms assert; elapsed not printed by test) | ≤ 50 ms | PASS |
| F-FRAME (`test_phase3_real_index_..._frame`) | single | first historical frame 39.94 ms | < 100 ms | PASS |
| F-BROWSE1000 (`test_phase1_filesystem_browse_1000_directories_meets_profile_target`, `--ignored`) | 30-sample internal set | p95 7.879 ms | < 15 ms (release) | PASS |

Commands for rows 3–7: `cargo test -p synevid-ui <test> --release -- --nocapture --test-threads=1`
(SSE/browse additionally `--ignored`; they are `#[ignore]`d timing gates). Note the
SIM2000 test's total wall time was 63.44 s (2,000-file fixture setup dominates); the
**measured** quantity is the handler p95 above, per the test's own timing.

Fixture construction (both): 5,000 linear commits over one empty tree written as loose
objects (`tests.rs:459-481`); packed path then runs `git repack -ad` (`tests.rs:488-499`).
Test harness time includes fixture creation (~30–45 s wall per run); the **measured**
value is only the `read_galaxy` elapsed (`tests.rs:501-510`).

Interpretation, stated plainly:

- Packed passes with ~18% headroom on this host (122.95 ms vs 150 ms) but is **not
  variance-proof**: 2 PASS / 1 FAIL in three runs. Single-run gates are therefore
  insufficient — Phase 10 replaces them with p95-over-sample-sets (spec §7, W1/W19).
- Loose fails on this Windows host by ~3.8× while CI run 80 recorded a Windows PASS
  (112.76 ms). Environment variance dominates; no code conclusion is drawn from n=1.
  Loose is a tracked miss (spec §4.2), never silently dropped.

## 3. Prior recorded evidence (historical; fresh values now in §2)

| Fixture | Prior recorded result | Source |
|---|---|---|
| F-SSE wake-up p95 | 0.214–0.513 ms PASS (< 15 ms) | evidence 101/104/116 (`docs/evidence/release/104-...:71`, `116-...:110`) — fresh 0.503 ms in §2 consistent |
| F-SIM2000 p95 | 23.132–23.346 ms PASS (≤ 50 ms) | evidence 101 (`docs/evidence/release/104-...:73`) — fresh 10.203 ms in §2 |
| F-FRAME | 10.84–32.27 ms PASS (< 100 ms) | evidence 98/105; `tests.rs:339-342` assert — fresh 39.94 ms in §2 |
| F-BROWSE1000 p95 | 2.972 ms PASS (< 15 ms) | evidence 118 — fresh 7.879 ms in §2 |
| F-LOOSE5000 native CI | Ubuntu 46.56 / macOS 50.57 / Windows 112.76 ms PASS | Actions run 80; `docs/reports/02_PHASE_STATUS_MATRIX.md:20-29` — contradicts fresh Windows FAIL in §2; variance unresolved (§10 of spec) |

## 4. Blocker encountered (unrelated workstream, not modified by Phase 10 prep)

**Resolved later the same session** (the parallel workstream landed
`tests/parity/Cargo.toml` + `src/`); the reruns in §2 rows 3–7 then executed green.
Initial attempts at `test_phase1_live_event_wakeup_p95_is_below_15ms`,
`test_phase1_daemon_2000_file_simulation_p95`, and `test_phase1_sub_50ms_simulate_edit`
(`cargo test -p synevid-ui ... --release`) failed before compilation:

```
error: failed to load manifest for workspace member `tests/parity`
failed to read `tests/parity/Cargo.toml` (os error 2)
referenced by workspace at Cargo.toml:49
```

At the time: an unrelated restructure was in flight in the same tree — `Cargo.toml`
modified 2026-12-13 00:09 adding members `tests/support`, `tests/parity`,
`tests/fixtures_gen`; `tests/support/src/*` and `tests/fixtures_gen/src/*` untracked;
`tests/parity/` contained `harness.rs`/`mod.rs` but no `Cargo.toml`. Phase 10 prep did
**not** edit, stash, or revert any of it. The workstream landed its manifest later the
same day; §2 rows 3–7 are the fresh reruns. Remaining PARTIAL reason is only the loose
FAIL + missing sample-set harness (Slice 1), not the workspace state.

## 5. Audit findings recorded alongside the numbers

1. Superseded stale claims corrected in the Phase 10 spec (§5.3 there): "215.48 ms missed"
   and "SSE 163.386 ms p95 missed" are not current evidence.
2. `tests/stress/src/*` are exit-code smokes with no timing/memory assertions;
   `tests/gate_g9/src/lib.rs` hardcodes two checks to `Ok(false)`. Phase 9 scaffold ≠
   performance evidence (spec §2.1).
3. Hardcoded performance/benchmark claims remain reachable in the web UI:
   `apps/web/src/lib/manualData.ts:138,174,258,265,267,292,333,676,738`,
   `apps/web/src/components/DashboardOverview.tsx:214`, and withdrawn RQ recall claims in
   `apps/web/src/components/BenchmarkSection.tsx:13,16,30,71,81` (withdrawn per evidence 108).
   Removal scheduled in spec Slice 4 (W12–W14); **not** fixed by this evidence file.
4. No performance regression gate exists in `.github/workflows/ci.yml` today
   (no galaxy/loose/SSE timing job); Slice 5 adds it (W19).

## 6. Implementation results (2026-12-13, same session)

Code landed for spec Slices 1/3/4/5 (S2 partially). Verified by execution:

| Item | Result |
|---|---|
| Harness (`tests/stress/src/{percentile,sample_record,galaxy_perf}.rs`, `schemas/performance-budget.schema.json`) | `cargo test -p tests_stress --lib`: **14 passed**, 1 ignored (galaxy gate). Stress smokes rewritten to emit `PERF_SAMPLE` records; records validate against the schema's required fields in a conformance test |
| F-PACK5000 sample-set gate (release, n=30, warm, isolated) | **PASS**: p50 55.76 ms, **p95 75.30 ms**, min 46.20 ms, max 100.58 ms, budget 150 ms, `budget_exhausted: false`; fixture digest `blake3:b763af68…`, result digest `blake3:d793113e…` (full record in test log; wall 658.84 s dominated by 5,000× `git commit-tree` fixture spawns on Windows) |
| Daemon budget envelope (`?budget_ms=`, `budget_ms`/`budget_exhausted`, PASS→PARTIAL on exhaustion; structured log fields) | `cargo test -p synevid-ui budget --lib`: **3 passed** (exhaustion, within-limit, garbage-parse) |
| CLI forwarding (`AUTOPSY_BUDGET_MS` → `?budget_ms=`) + TUI latency/budget display | `cargo test -p autopsy-cli phase10_budget --lib`: **1 passed**; TUI tab-navigation test **passed** (struct-literal compile) |
| MCP (`resolveBudgetMs`, child env forward, envelope fields + PASS→PARTIAL) | `npm run typecheck` clean; 2 new tests **pass**. Suite total 53 pass / **1 pre-existing fail**: `runAutopsy temporal` exits 3 because `target/release/autopsy.exe` is stale (2026-12-03) against the 2026-12-13 tree — unrelated to Phase 10 edits |
| UI honesty sweep (`manualData.ts` ×9, `DashboardOverview.tsx:214`, `page.tsx` comment, `BenchmarkSection.tsx` withdrawn-claims rewrite, simulator budget chip + `api.ts` optional `budgetMs`) | `npx tsc --noEmit` **exit 0**. Fabricated-output scanner Phase-10 patterns (`Sub-50ms|<50ms`, `% Recall|RECALL GATE PASSED`): **zero hits in `apps/web/src`**; 27 pre-existing `placeholder` findings in untouched files remain. ESLint on touched files: 1 pre-existing error (`DashboardOverview.tsx:137` react-hooks/purity, untouched lines) |
| CI `performance-gate` job (`.github/workflows/ci.yml`) | YAML parsed valid (15 jobs incl. new one); job definition verified by parser only — **not yet executed on a runner** |
| Clippy/fmt on touched Rust packages | `cargo fmt --check` on `tests_stress`/`synevid-ui`/`autopsy-cli`: **my files clean** (only diffs are parallel's `crates/autopsy-cli/tests/coverage_gaps.rs`). Workspace clippy **blocked by parallel workstream**: `autopsy-git-engine/src/semantic.rs:235` too-many-arguments (their 03:30 edit) and `autopsy-temporal` compile errors from their 04:12 `git.rs` refactor (`load_object_dirs` etc. missing). Phase 10 tests above ran green before that break (`tests_stress` re-verified 14 passed after the `cfg(test)` gating fix; `serde`/`serde_json` moved to real `[dependencies]`) |

Still open (not claimed): §4.4 memory/CPU ceilings ratification; dedicated
cancellation + back-pressure tests (timeout path exists: MCP `resolveTimeoutMs`,
daemon `ERR-TIMEOUT-408`); F-LOOSE5000 loose-object miss on Windows; Playwright runs
(not executed — parallel web workstream active in the same tree); CI job first run.

## 7. Reproduction

Appendix B of the Phase 10 spec lists exact commands. Expected noise: packed Galaxy
elapsed varies run-to-run on shared Windows hosts (122.95/122.96 ms observed on clean
isolated runs; spike failures possible under load). Any single number from this file
must not be quoted without its host, profile, and isolation context (§1).
