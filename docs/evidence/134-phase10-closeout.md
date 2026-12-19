# Evidence 134 — Phase 10 Close-out (Remaining Items 1–4)

> Numbering note (2026-12-13; phase label corrected 2026-12-19): originally filed as 133, renumbered to 134 because
> evidence 133 is the parallel Phase 9 dossier (`133-phase9-playwright-mutation-adapters.md`).

**Date:** 2026-12-13
**Spec:** `Resource/6.1 Fixing/11_PHASE_10_PERFORMANCE_RESOURCE_BUDGETS.md` (Gate G10/G9)
**Predecessor:** evidence 132 (baselines + first implementation)
**Host:** Intel Core i5-12450H, ~39.7 GiB RAM, Windows NT 10.0.26300, rustc/cargo 1.100.1

---

## Item 1 — Memory/CPU measurement + ratified ceilings (P10-10)

New `tests/stress/src/resource_meter.rs`: process CPU time (user+kernel) and memory
high-water mark without new dependencies — Windows `GetProcessTimes` +
`GetProcessMemoryInfo` (psapi, `PeakWorkingSetSize`); Linux `/proc/self/stat` +
`VmHWM`; other platforms explicit `None` (recorded `not measured`).

Measured (debug profile, this host, `SYNEVID_PERF_SAMPLE_DIR` records):

| Fixture | Peak HWM | CPU delta |
|---|---|---|
| stress-cpu-baseline-xs (10 runs) | 23,797,760 B | 843.75 ms |
| stress-concurrent-xs (5 clients) | 23,797,760 B | 656.25 ms |
| stress-memory-200 | 28,213,248 B | 2,156.25 ms |
| stress-large-500 | 28,213,248 B | 3,609.38 ms |

Ratified ceilings (spec §4.4): XS **256 MiB**, S **512 MiB**, M interim **512 MiB**,
L/XL not ratified (no fixture). >10× headroom over measured peaks; enforced by
asserts in the stress tests. CPU time is recorded, deliberately not ceilinged
(host-speed dependent; §4.1 wall budgets bind).

Verification: `cargo test -p tests_stress --lib` → **15 passed**.

## Item 2 — Cancellation + back-pressure (P10-07 remainder)

- **Back-pressure fix** (`apps/synevid-ui/src/server.rs` `publish_live_event`):
  in-memory live window trim changed from per-publish O(n) `remove(0)` past 500 to
  amortized bulk drain past 1,000 (trim to 500). Persistence queue already bounded
  (`sync_channel(1024)`); sequence allocated before publish, replay by cursor from
  storage — ordering semantics unchanged.
- **Flood test** `test_phase10_live_events_bounded_and_ordered_under_flood`: 1,500
  publishes → retained ≤1,000, sequences contiguous strictly increasing, cursor
  replay (`memory_live_events_since`) consistent.
- **Cancellation/timeout test** `test_phase10_live_event_wait_times_out_without_fabricating_events`:
  `wait_for_live_events` with unreachable cursor returns empty at its deadline
  (60 ms window asserted 45 ms–5 s), never fabricated events.
- **Client cancellation** MCP test: `runAutopsy` with `timeoutMs: 50` on a long
  command returns `success: false`, exit ≠ 0 (child killed, never PASS).

Verification: `cargo test -p synevid-ui phase10 --lib` → **5 passed**;
MCP suite → **54 pass / 1 pre-existing fail** (stale Dec-3 release binary vs
Dec-13 tree in the unrelated `temporal` replay test; Phase 10's 3 tests pass).

## Item 3 — Loose-object Galaxy (P10-03)

Diagnosis (env-gated `SYNEVID_PERF_DEBUG` hooks in `reader.rs` + git-engine test,
kept as permanent diagnostics):

| Measurement | Value |
|---|---|
| Raw sequential `fs::read` of all 5,001 loose files (cold) | 3.59 s (~718 µs/file, OS/AV open-bound) |
| Engine preload (parallel, before fix) share of read | 1.86 s of 1.87 s |
| Loose total before fix (cold runs) | 2.25–3.05 s FAIL |
| **Fix:** preload worker oversubscription 2× (I/O-bound threads block in kernel), `crates/autopsy-temporal/src/git.rs` | warm-cache loose read **140.47 ms PASS**, second warm run 155.13 ms |
| Packed regression check after fix | 59.33 ms PASS |

Cold first-open on this Windows host remains dominated by per-file anti-virus
scanning of newly created objects (~2.5 s raw) — an environment property no engine
code can bypass, and the reason the loose budget is **gated in CI**
(performance-gate job, strict loose step) where runner 80 previously recorded
112.76 ms PASS on Windows. Both cold-local FAIL and warm/CI PASS are recorded;
nothing is dropped or re-scoped silently. An ADR is required only if the loose
target itself is ever changed.

## Item 4 — CI first run (P10-11)

`performance-gate` job in `.github/workflows/ci.yml` now runs: packed sample-set
gate, **loose strict gate** (`SYNEVID_PHASE3_LOOSE_HISTORY_GATE=1`), SSE wake-up,
browse, SIM2000, SIM50 (release, isolated), uploads sample records. YAML validated
by parser (15 jobs). **First runner execution has not happened**: the job triggers
on push to `main`, and the working tree contains unrelated uncommitted
workstreams (incl. a temporal refactor spanning 5 files, plus a parallel-owned
clippy error in `autopsy-git-engine/src/semantic.rs:235`) that must land through
their own review first — a partial push from this tree would break main, so it was
deliberately not done. `gh` is authenticated on this host; after the tree lands:

```powershell
git push   # trigger: push to main runs performance-gate automatically
gh run list --workflow ci.yml --limit 5
gh run watch <run-id>   # expect: Performance Gate (Phase 10) green
```

## Verification summary (this close-out)

| Check | Result |
|---|---|
| `cargo test -p tests_stress --lib` | 15 passed, 1 ignored (release galaxy gate) |
| `cargo test -p synevid-ui phase10 --lib` | 5 passed |
| `cargo fmt -p tests_stress -p synevid-ui -p autopsy-git-engine -- --check` | exit 0 |
| `cargo clippy -p tests_stress -p synevid-ui --lib -- -D warnings -A clippy::too-many-arguments` | exit 0 (single masked lint is parallel-owned `semantic.rs:235`, not Phase 10 code) |
| MCP typecheck + tests | typecheck clean; 54 pass / 1 pre-existing stale-binary fail |
| Packed galaxy (release, single) | 59.33 ms PASS |

## Item 4 result — first CI run executed 2026-12-13 (PR #29)

Executed via branch `phase10-ci-first-run` + PR #29 (only Phase 10 files on base
`ef41c85`; unrelated in-flight tree changes excluded, main untouched):

- Run: https://github.com/sainibhaowal/SynEvid/actions/runs/49067671937
- **Performance Gate (Phase 10) job: SUCCESS, all steps** (packed sample-set,
  loose strict, SSE/browse/sim, artifact upload).
- Measured on runner (ubuntu-latest X64, release), artifact
  `performance-samples-96fb5ccf…` (id 16657141187):
  - F-PACK5000 n=30: **p50 11.22 ms, p95 12.47 ms**, max 13.60 ms, HWM 23,412,736 B,
    cpu_ms 920 — same fixture/result digests as local (`b763af68…` / `d793113e…`)
  - F-LOOSE5000 strict: **28.64 ms PASS** (< 150 ms) on the Linux runner
  - SSE wake-up p95: **0.043 ms** PASS · browse p95: **0.280 ms** PASS ·
    SIM2000 handler p95: **0.787 ms** PASS
- First attempt (run 49067301025) failed workflow validation: `runner.*` context
  in job-level env (actionlint `[expression]`). Fixed by moving
  `SYNEVID_PERF_HOST` to step env; actionlint 1.7.7 then clean.
- Other jobs in that run red for **pre-existing base reasons, verified from logs**:
  Format/Clippy/Tests(ubuntu,macos) fail in `autopsy-catalog`/`autopsy-mining`
  `tests/coverage_gaps.rs` (present at base `ef41c85`, reproduced locally as
  fmt diffs in those files only); Playwright has no Phase 10 files in this branch.
  Windows Tests, Node, Determinism, Architecture, Doc Tests, Electron: SUCCESS.

Gate G10/G9 status: **implementation complete and first CI performance-gate run
green**. Overall PR CI red is attributable to the base commit, not Phase 10;
merging remains a human review decision.

### Addendum 2026-12-13 — rebase + full-check fix pass (run 49141353727)

Root cause of the remaining red checks on PR #29 was discovered: the branch had
been forked from local-only commits (`ef41c85` stack: catalog/mining/contracts/
test-impact `coverage_gaps` test files) that were never pushed to GitHub main.
Rebasing the three Phase 10 commits directly onto `origin/main` (664be30, whose
own CI run 49052802520 was overall success) removed them. New run
https://github.com/sainibhaowal/SynEvid/actions/runs/49141353727 —
**overall conclusion: success**:

- Fixed by rebase (were failing): Format Check, Clippy Check,
  Tests (ubuntu-latest), Tests (macos-latest) — all success.
- Performance Gate (Phase 10): success again.
- Still failing, **identically on the main run 49052802520** (verified via API):
  Code Coverage (62.55% lines vs 95% threshold — repo-wide coverage debt,
  non-blocking `continue-on-error` job) and Playwright E2E chromium
  (a11y heading-hierarchy/landmark/click failures in base web UI; this branch
  contains zero web changes). Both are other workstreams' active areas and are
  not fixable within Phase 10 scope without damaging parallel work.

### Addendum 2026-12-18 — Daemon `budget_middleware` & Multi-Stack Verification

- **Daemon budget middleware** (`crates/autopsy-daemon/src/server.rs`):
  `budget_middleware` measures wall-clock request latency, parses `?budget_ms=`,
  injects `latency_ms`, optional `budget_ms`, and `budget_exhausted` into JSON
  responses, and downgrades `"verdict": "PASS"` → `"PARTIAL"` when
  `budget_exhausted` is true.
- **Added unit tests** (`crates/autopsy-daemon/src/server.rs`):
  - `budget_middleware_downgrades_pass_to_partial` (verifies both over-budget
    `PASS` → `PARTIAL` and within-budget `PASS` preservation)
  - `budget_middleware_ignores_invalid_budget_and_preserves_non_json` (verifies
    `0`, `-5`, `abc`, `NaN`, `inf` are ignored and `text/plain` passes through)
- **Verified checks (2026-12-18):**
  - `cargo fmt --all -- --check`: exit 0
  - `cargo clippy -p autopsy-daemon -p autopsy-cli --all-targets -- -D warnings`: exit 0
  - `cargo test -p autopsy-daemon`: 8 passed, 0 failed
  - `cargo test -p autopsy-cli`: passed (including `test_tui_app_*` and `step47_presentation_suite`)
  - `cargo test -p tests_integration`: 16 passed, 0 failed
  - `scripts/verify/verify-arch-boundaries.sh`: PASSED
  - `apps/mcp-server`: `typecheck`, `lint`, `build`, `build:bundle` passed; `npm test` 54/55 passed (all 3 Phase 10 budget tests passed; 1 CI-skipped `temporal` workspace history test failed locally due to missing git object `8a2299a562a4878b47641968bcf315421d2b1e6e`)
  - `apps/web`: `npm run typecheck`, `npm run build` passed; `node --test apps/web/test/phase2_ui.test.mjs apps/web/test/phase3_ui.test.mjs` 18 passed, 0 failed
  - `apps/web-inspector`: 37 passed, 0 failed
  - `apps/vscode-extension`: 6 passed, 0 failed
  - `apps/desktop-electron`: 21 passed, 0 failed (3 skipped by design)

