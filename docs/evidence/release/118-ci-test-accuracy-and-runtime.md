# CI/Test Accuracy and Runtime Audit (Windows)

**Date:** 2026-11-26  
**Workspace base commit:** `2f7b13ff54b937c90f4dbcc6113d4e698afed5f4`  
**Source identity:** dirty, uncommitted working tree. This is local evidence, not an exact-SHA GitHub Actions run.

## Scope

Audit CI duplication, test truthfulness, runtime, and Windows evidence for the current workspace. Existing dirty and untracked user work was preserved; nothing was committed or pushed. This report does not certify Linux/macOS or a release artifact.

## Changes made

- Kept the distinct PR forensic report, scheduled/manual benchmark, post-merge release/provenance, and Docker workflows. Removed the redundant Linux-only Phase 6 browser job because the cross-platform Electron job already runs the same full web browser suite against a daemon built from that job's source revision.
- Updated the MCP CI job to build both current CLI and `synevid-ui` daemon binaries and use `npm ci` without a fallback to mutable `npm install`.
- Added a real MCP-to-current-daemon test using an ephemeral loopback port and bearer token. The test checks the authenticated daemon health and a real impact response, then shuts down both processes.
- Corrected MCP `offline:true` propagation for `autopsy_find` and `autopsy_session`; offline operation is explicit and does not silently replace daemon mode.
- Fixed the Web Inspector Phase 4 assertion to check the current shared `UNAVAILABLE` evidence envelope rather than a removed `daemon_unavailable` string. The contract remains non-success on daemon failure.
- Removed duplicate compilation of the same UI server test module from the binary target; the shared library owns those tests.
- Switched the workspace Release test command to Rust's CPU-aware default parallelism, removed `--nocapture` from the broad suite to avoid flooding logs, and isolated the packed-history and timing-sensitive gates. Added the previously unrun 1,000-directory browse gate to the cross-platform CI matrix.
- Kept the strict loose-object 5,000-commit threshold unchanged. Corrected its assertion message so it no longer calls the loose fixture “packed.” The long-history 100-run determinism case remains in the explicit determinism script; the ordinary CLI test uses a bounded history fixture.

## Local verification

| Check | Result |
| --- | --- |
| `cargo test --workspace --all-targets --release -- --nocapture` using default parallel test workers | Passed on Windows; exit 0. Includes real daemon/API, repository, Git, storage, telemetry, phase 3 packed fixture, and phase 4 WebSocket tests. |
| `cargo fmt --all -- --check` | Passed. |
| `cargo clippy --workspace --all-targets -- -D warnings` | Passed. |
| `cargo test --workspace --doc` | Passed. |
| Changed GitHub Actions YAML (`ci.yml`, `post-merge.yml`, `autopsy-pr-gate.yml`) | Parsed successfully with the installed `js-yaml` parser. |
| 100-run snapshot golden and snapshot E2E determinism tests | Passed, 1/1 each. |
| Full-history report determinism test | Passed at 100 runs. |
| MCP typecheck, lint, and tests | Passed, 52/52 tests, including authenticated live daemon impact. |
| Web Inspector | Passed, 38/38. |
| VS Code extension | Passed, 6/6. |
| Web browser suite | Passed, 21/21; includes real Electron/daemon repository, analytics receipt, replay, restart, and browser behavior. |
| Next.js production build | Passed. |
| Electron desktop unit suite | 21 passed, 1 skipped. The installed-artifact E2E requires `SYNEVID_PACKAGED_APP`; no fresh installer was supplied to this local test. |
| Isolated Release SSE wake-up p95 | Passed: 0.284 ms (target <15 ms). |
| Isolated Release 1,000-directory browse p95 | Passed: 2.972 ms (target <15 ms). |
| Isolated Release 1,000-file incremental simulation p95 | Passed: 12.910 ms (target <=50 ms). |
| Isolated Release packed 5,000-commit history | Passed: 65.23 ms (target <150 ms). Parallel workspace run also measured 70.09 ms. |
| Release historical-frame generation | Passed: 18.52 ms (target <100 ms). |
| Release Phase 4 live WebSocket delivery p95 | Passed: 4.31 ms (target <=20 ms). |
| Release daemon 2,000-file simulation p95 | Passed: 4.183 ms (target <=50 ms). |
| Python Draft 2020-12 schema/instance validator | Not run: neither `python` nor the Windows `py` launcher is installed on this machine. Rust/TypeScript schema-contract tests are not represented as a substitute for this validator. |

## Failures and remaining gates

1. **Loose Git history performance fails locally.** With `SYNEVID_PHASE3_LOOSE_HISTORY_GATE=1`, the 5,000-loose-commit cold read measured **3.7256 s**, against `<150 ms`. The threshold was not weakened. G3 must remain partial for this current Windows evidence until the reader is optimized and the exact CI source revision passes.
2. **Web lint diagnostic is not a CI gate and is not in the project's prescribed lint set.** An exploratory `apps/web npm run lint` invocation returned 107 errors and 152 warnings across the broader web/e2e tree. No mass auto-fix was applied; this needs its own scoped triage before enabling that script as a required gate.
3. **Installed Electron smoke was not run locally.** The desktop suite reports one explicit skip because `SYNEVID_PACKAGED_APP` is unset. Existing exact-SHA GitHub Actions evidence is historical and does not prove this dirty worktree.
4. **No Actions run exists for this dirty worktree.** Linux/macOS, MSRV, schema Python gate, native installers, and release provenance have not been re-run for these uncommitted changes.

## CI design assessment

The broad Release suite now uses default parallel test workers, based on a successful Windows parallel Release run. Timing-sensitive acceptance checks remain isolated in dedicated processes. Functional language/editor/browser clients are distinct coverage, not duplicates. PR reporting, post-merge release attestation, and scheduled benchmarks have different triggers and responsibilities, so they remain separate workflows.

**Conclusion:** the test suite is more accurate and the verified Windows gates listed above pass, but CI is **not fully green** and production readiness is **not 100% proven** because the loose-object performance gate fails, Python schema validation is unavailable locally, the packaged-app test is skipped, and there is no Actions run for this exact dirty source state.
