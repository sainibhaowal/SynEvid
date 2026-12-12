## [0.8.14](https://github.com/sainibhaowal/SynEvid/compare/v0.8.13...v0.8.14) (2026-12-11)


### Bug Fixes

* remove fake 0.8.x entries from CHANGELOG, keep v0.7.0 and v0.6.0 ([c60d613](https://github.com/sainibhaowal/SynEvid/commit/c60d613f72a6a3bdf1e120f3f7e9b53a97021a37))

## [0.7.0] - 2026-12-11

### Phase 7: Consolidate to Single Authoritative Daemon

- Consolidated daemon architecture into single authoritative `autopsy-daemon` binary
- Removed local analysis engine from TUI - TUI now daemon-native
- Offline mode contract and parity test harness
- Gate G7 scripts for complete verification
- Forensic lifecycle and benchmark closure

## [0.6.0] - 2026-11-03

SynEvid v0.6.0 is the cumulative desktop milestone from the v0.1.0 core foundation through the Phase 1-5 delivery line. It brings deterministic repository analysis, native Git forensics, the live trajectory/MCP workflow, and a production Electron shell into one offline developer experience.

### Highlights

- **Offline, deterministic verification:** BLAKE3-addressed snapshots, canonical outputs, SQLite WAL persistence, corruption recovery, ordered event replay, and explicit `PASS`, `FAIL`, `PARTIAL`, and `UNKNOWN` coverage states.
- **Real repository-to-canvas flow:** Connect a repository, scan it, inspect persisted symbols and semantic edges, open source ranges, simulate unsaved edits, and inspect the resulting impact without writing source files.
- **Native Git forensics:** Read loose and packed Git objects, delta chains, branches, tags, merge parents, dirty worktrees, historical snapshots, semantic diffs, blame, bisect, staging, and guarded Git controls without invoking the external Git process.
- **Forensic trajectory timeline:** Persist sessions, workflows, steps, jobs, receipts, edit simulations, verification results, rollback actions, and replayable live events in the selected repository's SQLite store.
- **Live MCP and AI workflow:** MCP actions use the real daemon APIs, persist trajectory receipts, publish ordered activity events, and expose real working-memory/cache metrics without fabricated PASS or token-savings fallbacks.
- **Native Electron desktop delivery:** Live source development plus Windows NSIS/portable/MSI, macOS DMG/ZIP, and Linux AppImage/DEB/RPM release targets, with a Rust sidecar, bundled Next.js cockpit, MCP bridge, watchdog, preload isolation, loopback authentication, and packaged smoke coverage.
- **Analytics and export:** Deterministic structural-health, dead-code, Git-risk, and AI-session reports in JSON, Markdown, HTML, and SARIF, with canonical BLAKE3 report digests.

### Phase milestones

- **v0.1.0 to v0.2.0 - Core and daemon:** Added the pluggable analyzer registry, SQLite persistence and migrations, real incremental simulation, workspace detection, safe path traversal, deterministic snapshots, live event transport, recovery receipts, and the WASM plugin policy loader.
- **v0.3.0 - Infinite Code Universe and simulator:** Connected scan, graph, editor, simulator, and canvas data paths; bounded large-graph projection; added deterministic layouts, semantic source-line edges, real editor overlays, worker-backed graph preparation, and honest unsupported-coverage handling.
- **v0.4.0 - Native Git and time travel:** Added pure-Rust `.git` reading, packed-object and delta support, commit DAGs, virtual historical trees, semantic diffs, Git Galaxy controls, staging/commit/branch/checkout/revert/undo flows, blame, bisect, terminal workbench, and recovery receipts.
- **v0.5.0 - Timeline, cache, and MCP:** Added persisted forensic sessions and trajectories, real edit-to-verify integration, MCP tool wiring, WebSocket/SSE replay, restart recovery, AI Active activity signals, six-turn cache acceptance coverage, deterministic trace bundles, and client configuration generation.
- **v0.6.0 - Electron and release engineering:** Added the standalone desktop runtime, live `npm run dev` source workflow, cross-platform packaging definitions, daemon watchdog and security controls, analytics center, workspace presets, report export, artifact verification, native-runner CI, and packaged launch/health tests.

### Fixes and hardening

- Removed hard-coded repository defaults and fixed the selected-directory path being appended twice. User-selected paths are canonicalized once and remain the active repository internally.
- Removed misleading `User Home`, `Root Filesystem`, and repository shortcuts from runtime selection and manual data. The picker now represents temporary navigation state, not a fixed repository.
- Fixed Electron source startup to use the live Next.js and Rust source runtimes, clear inherited `ELECTRON_RUN_AS_NODE`, use the intended loopback port, and keep the branded splash until the cockpit is healthy.
- Kept development-only React `unsafe-eval` scoped to the local source runtime; packaged production retains the restrictive CSP.
- Replaced fabricated graph, simulator, MCP, cache, and TUI output with authoritative daemon data or explicit non-actionable error envelopes.
- Added truthful invalid-root, storage-corruption, daemon-watchdog, path-containment, and unsupported-coverage diagnostics.
- Preserved the existing 2D/3D canvas renderer, animation loop, camera/orbit behavior, WebGL buffers, and canvas styling while wiring real historical, trajectory, and AI activity data around it.

### Verification and release contents

- Rust workspace, Rust documentation, MCP, web, Electron, analytics, determinism, architecture, and packaged smoke checks are covered by focused local and CI gates.
- Native release jobs verify Windows NSIS/portable/MSI, macOS DMG/ZIP, and Linux AppImage/DEB/RPM targets on their respective runners.
- Free release provenance is supported through SHA-256 checksums, SBOM output, and Sigstore-compatible attestations. Paid OS signing and notarization are not required for building or testing artifacts.

### Known limitations

- A strict sub-150 ms history-loading claim is not made for every cold loose-object repository; packed warm-path measurements and native CI coverage are tracked separately.
- OS signing/notarization credentials are intentionally not bundled. Windows, macOS, and Linux artifacts can be distributed unsigned with the normal platform trust warnings.
- The existing `[Unreleased]` section contains post-v0.6.0 maintenance and release-gate follow-ups; the paste-ready GitHub body is maintained at [`docs/releases/v0.6.0.md`](docs/releases/v0.6.0.md).

## [Unreleased] - Native Live Electron Runtime & Accurate Repository Selection (2026-11-01)

### Phase 0/1 truth and daemon closure (2026-11-05)

- Replaced embedded terminal blast-radius demo output with real indexed-graph impact analysis and explicit error/unknown envelopes.
- Removed static AI metrics, terminal transcripts, demo repository buffers, and legacy dashboard latency/verdict placeholders from production presentation paths.
- Changed Git tree decode failures to `UNKNOWN`, added authenticated CLI `attach`/`status`, and propagated loopback tokens through MCP.
- Moved live-event SQLite persistence off the producer wake-up path with a bounded back-pressure queue while preserving monotonic sequence IDs and replay.
- Added evidence receipt 101 and traceability rows for the Phase 0/1 truth and daemon contracts. No 2D/3D canvas renderer, animation, camera, WebGL, or styling implementation was changed.
- Added executable requirement/evidence validators, real Electron daemon-restart replay coverage, and aggregate CI failure propagation for Electron and Phase 3 required jobs.

### Phase 1 literal PRD closure

- Release-gate follow-up: upgraded the workspace TUI dependency to `ratatui 0.30.2`, removing the unmaintained `paste` advisory rejected by Cargo Deny. POSIX Electron sidecar packaging now restores executable mode (`0755`) so Linux and macOS packaged smoke tests can start the Rust daemon.
- CI reliability follow-up: cross-platform workspace tests now use the optimized production profile for stable latency measurements, and only the Linux disposable packaged-smoke child uses headless-safe Electron flags. The application launcher, canvas renderer, animation, camera, and styling are unchanged.
- Added deterministic, no-host-capability WASM policy loading from `.autopsy/plugins/` with fixed fuel/memory limits and explicit ABI validation.
- Added `ERR-STORAGE-102` recovery notices with preserved backup paths, HTTP-level randomized edit/revert determinism coverage, and the `/api/v1/graph/ego/:id` route while retaining `?id=` compatibility.
- Added a real WebSocket upgrade on `/api/v1/live` with ordered sequence IDs and bidirectional event commands; SSE, replay polling, and same-path POST compatibility remain available.
- No canvas animation, renderer design, or UI visual treatment was changed by this closure.

### Phase 3 end-to-end correction

- Replaced the Phase 3 file-level Git staging/diff path with real .git/index staging, selected hunk staging, semantic historical frames, symbol/edge/contract diffs, guarded checkout/revert, semantic bisect, line blame, and trajectory receipts. Added bounded parallel prefetching for large loose and packed object stores; the indexed packed 5,000-commit path now measures about 140–161 ms in optimized Windows runs, and first packed historical frames measure 12–18 ms. The history budget is not yet stable below 150 ms and the loose-object cold-start path remains above it, so traceability and evidence 97 remain explicitly PARTIAL.
- Added real packed-repository acceptance coverage for packed refs/tags, merge parents, delta chains, dirty Windows CRLF worktrees, mtime-preserving snapshots, and the complete explicit mutation/recovery flow. Native status and staging now use the Git-clean LF representation for recognized text files, preventing false dirty-worktree refusals under `core.autocrlf=true`.
- Accepted ADR-0010 formalizing read-only analysis versus the named POST Git mutation surface, and added a source-Electron browser behavior test for Git Galaxy range comparison and timeline scrubbing.
- Wired historical frames into the existing canvas graph data without changing the canvas renderer, animation, camera, or UI design.
- Added focused Rust, daemon, integration, web, and TypeScript verification. The older Phase 3 completion receipts are superseded by evidence 97; packed-history and historical-frame budgets are now measured, while the loose-object cold-start limit remains open.
- Follow-up packed-reader optimization orders prefetch by physical pack offset. Isolated release measurements reached 136.89-147.40 ms, but one normal-scheduling run reached 172.27 ms; the literal `<150 ms` history claim remains explicitly partial. No canvas renderer, animation, camera, WebGL, or styling code was changed.
- The packed warm-up now uses each indexed object's known physical offset directly, removing a repeated OID lookup/pack scan. The strict `<150 ms` acceptance test passed at 63.42 ms, 78.39 ms, and 88.94 ms; the loose-object cold-start limitation remains documented separately.
- Packaged Electron smoke mode now avoids a teardown-time splash/cockpit navigation race; refreshed Windows NSIS, portable, MSI, and unpacked artifacts report both daemon and cockpit healthy without the prior navigation warning.
- Extended packaged Electron smoke discovery to macOS `.app` and Linux unpacked executables, and made the native release workflow run the health gate on every OS runner.
- Added a platform-aware Electron artifact verifier requiring NSIS/portable/MSI on Windows, DMG/ZIP on macOS, and AppImage/DEB/RPM on Linux before packaged smoke tests.
- Rebuilt the Windows release after the verifier change; artifact verification and packaged daemon/cockpit smoke both pass on the refreshed bundle.
- Added Linux package metadata and native CI installation of `fpm`, fixing the DEB/RPM release prerequisites; AppImage remains intentionally native-Linux because its `mksquashfs` helper cannot run on Windows.
- Added native Electron packaged-smoke gates to pull-request CI for Windows, macOS, and Linux; Linux uses `xvfb-run` for headless health checks, artifact verification rejects zero-byte outputs, and free SHA-256/Sigstore/SBOM provenance remains available without paid OS signing.
- Added a required native Ubuntu GitHub Actions Phase 3 gate that preserves the 5,000-object loose Git fixture and verifies the literal `<150 ms` history budget; the Windows packed gate remains a separate local diagnostic.

### Added

- **Photorealistic Sci-Fi 3D Code Universe Engine (`apps/web`):**
  - **Volumetric Deep-Space Cosmos:** Embedded a 2,400-node procedural starfield particle engine (`denseUniverseRenderer.ts`) scattering stellar white, electric cyan, and cosmic violet stars across a 4,000-unit spherical radius with additive blending.
  - **Smoked Obsidian Hologram Cards:** Replaced flat, cartoon/pastel opaque blocks with high-end sci-fi frosted obsidian plates featuring $45^\circ$ chamfered angular borders, glowing neon laser edges, precision corner HUD reticle brackets, micro-circuit scan lines, and monospace telemetry typography (`FILE // SYS-LOCK`).
  - **Spatial Anti-Stacking & Honeycomb De-Clustering:** Expanded layout bounds from $720 \times 520 \times 560$ to $1,100 \times 850 \times 900$ and introduced alternating honeycomb stagger offsets (`(row % 2) * 115px`, `(column % 2) * 35px`) to eliminate line-of-sight occlusion in large monorepos (5,000+ nodes).
  - **Glowing Additive Laser Call Highways:** Upgraded semantic call and import edge clouds with high-opacity additive neon lines (cyan for calls, violet for imports, red/magenta for simulation breaks).
- **Interactive Rich Visual Workspace Operational Manuals (`apps/web`):**
  - Built an end-to-end, rich visual technical manual system embedded in the application covering all 8 workspaces (`ws-repos`, `ws-canvas`, `ws-simulator`, `ws-git`, `ws-trajectory`, `ws-gates`, `ws-ai`, and `ws-settings`).
  - Added structured process flow diagrams (`diagramSteps`), mathematical equations (`mathFormulas`), technical comparison tables (`comparisonTable`), visual infographic feature boxes (`infoCards`), and keyboard shortcuts/controls reference tables.
  - Two-pane reader component (`WorkspaceManualModal.tsx`) with left-rail table of contents and chapter counters.
  - Linked to global header bar (`Manual` button with `BookOpen` icon) and left workspace rail with automatic selection of the active workspace.
  - Bundled 100% offline with zero outbound HTTP calls, zero telemetry, and zero LLM calls.

### Fixed

- **Native live development runtime:** Added `apps/desktop-electron/scripts/dev.js` with Node/npm checks, cleared `ELECTRON_RUN_AS_NODE`, source Electron startup, and forced Next.js development mode. `scripts/run-desktop.ps1` and `.bat` now resolve the repository from their own location instead of a user-specific launcher path.
- **Dedicated live dev cockpit:** `npm run dev` uses `http://127.0.0.1:3001` for the source Next.js runtime by default, so an already-running production service on port 3000 cannot silently replace the live Electron development session; the dev CSP permits only the local loopback origins.
- **Repository path integrity:** Native Windows paths remain native until the daemon normalizes them; canonical paths strip Windows extended prefixes, directory selection no longer appends the selected folder twice, repeated connections activate an existing registration, and stale saved registrations can be removed without deleting source files.
- **Invalid-root diagnostics:** autopsy doctor now validates the repository root before initializing SQLite/cache state, returning the analysis-error code without creating misleading .autopsy directories for mistyped paths.
- **Live source sidecar:** Electron development now starts synevid-ui through Cargo instead of reusing a stale release binary, while packaged startup retains release/debug executable selection.
- **Filesystem shortcuts:** Removed fixed `User Home`/`Root Filesystem` quick presets and user-specific path examples from the runtime/manual data.
- **Electron Production Startup:** Keep the branded splash visible and retry until the cockpit responds instead of navigating to Chromium's load-error page after a fixed timeout. Start the production Next.js build when available, clear inherited `ELECTRON_RUN_AS_NODE`, and remove duplicate WSL service prestarts from desktop launchers.
- **Cockpit Quick Actions:** Wire the repository drawer action to open Gates & Policy and refresh current findings; rename it to avoid implying that the current stub endpoint executes verification. Wire Export Report to download a JSON snapshot of the current repository telemetry and findings.
- **Renderer Security:** Preserve the Electron sandbox and restrictive production content security policy without `unsafe-eval`.
- **Live Renderer Security:** Allow React's `unsafe-eval` callstack helper only in the source development runtime; packaged/production Electron keeps the restrictive CSP and no longer raises the development console error.
- **Next.js freshness:** Upgrade the web cockpit from Next.js 16.4.2 to the current stable 16.4.3 patch so the development overlay no longer reports the framework as stale.
- **Shell Developer Tools:** Enable docked Electron DevTools with F12 or Ctrl/Cmd+Shift+I; either shortcut toggles the pane.
- **Forensic Timeline Rendering:** Unwrap the daemon's `{ sessions: [...] }` response at the API boundary; guard malformed payloads instead of crashing the whole cockpit on `.find()`.
- **App-Wide Icon Tooltips:** Replace inconsistent native hover labels with a shared rounded, pointer-notched tooltip across titled controls; add accessible labels to previously unlabeled icon actions.
- **Phase 5 end-to-end closure (`v0.6.0`):**
  - Built the standalone Electron runtime from source: the packaged application now contains the Next.js standalone cockpit, the optimized Rust `synevid-ui` sidecar, the bundled MCP bridge, and its standalone Node dependency tree.
  - Added Windows NSIS, portable, and MSI targets plus macOS DMG/ZIP and Linux AppImage/DEB/RPM target definitions. `npm run dev` remains the live source runtime; packaging is isolated behind `npm run dist:*`.
  - Verified Windows release outputs: `SynEvid-0.6.0-win-x64-setup.exe`, `SynEvid-0.6.0-win-x64-portable.exe`, and `SynEvid-0.6.0-win-x64.msi`.
  - Added an ephemeral loopback bearer token, hardened preload bridge, daemon watchdog restart with `ERR-DAEMON-301`, application menu/tray lifecycle, and production smoke launch coverage.
  - Added a daemon-backed Analytics & Reports center with deterministic structural-health, dead-code, Git-risk, and AI-session reports in JSON, Markdown, HTML, and SARIF formats. Report digests are BLAKE3-derived from canonical persisted data and contain no timestamps.
  - Added persistent Architect, Live Coding, Git Forensics, and AI Supervisor workspace presets. These affect navigation state only; the existing 2D/3D canvas renderer, animation, camera, WebGL, and styling were not changed.
  - Raised the release metadata to `v0.6.0` across the workspace and added focused package/runtime, analytics determinism, browser E2E, and MCP integration tests. The browser E2E test now isolates its Next/Turbopack cache so it remains reliable alongside the live Electron runtime. The final serial Rust workspace gate, Rust doc-tests, Python benchmark suite, and available Git-for-Windows Bash determinism/architecture gates pass; the installer self-test skips Linux/macOS-only checks on Windows. Phase 3 first-frame timing is verified, while the repeated 5,000-commit history budget remains explicitly open in evidence 97.
  - Added a native-runner Electron release matrix to the post-merge workflow for Windows NSIS/portable/MSI, macOS DMG/ZIP, and Linux AppImage/DEB/RPM artifacts, with the packaged Windows smoke test attached to the Windows job.

### Phase 2 Live Canvas Validation

- Replace the dense canvas's `0.7x` resolution shortcut and disabled MSAA with DPR-aware rendering up to `2x`, always-on WebGL antialiasing, sRGB output, 512px mipmapped card textures, anisotropic filtering, 68px screen-stable cards, and high-contrast module tinting.
- Reframe dense graphs around their actual 3D volume: arrange modules across deterministic depth shelves, increase file spacing, fit the initial camera to the dense graph, and soften light-theme module colors for readable cards and edges.
- Decouple the heavy graph lifecycle from the cockpit: stream and parse the graph in a cancellable Web Worker, normalize nodes/edges off the UI thread, lazy-load the Three.js canvas bundle, and defer GPU mounting to an idle/transition stage. The explorer, workspace rail, simulator, header, and repository controls remain interactive behind a dedicated animated canvas progress state.
- Add a native Electron presentation-event meter for the visible canvas. The restarted 5,000-node shell now reports approximately 26–35 presented FPS, below the required 60 FPS target; the browser render-call counter remains a clearly labeled fallback.
- Re-benchmark the active 67,087-node/347,021-edge repository endpoint: 5,000 nodes, 12,000 edges, 6,016,166-byte response; 20 warm sequential requests measured p50 149.09 ms / p95 185.73 ms, 64 requests at concurrency 16 measured p50 1,615.90 ms / p95 2,917.13 ms, and the first request after a controlled restart took 30.190656 s.
- Rebuild production CSS and restart Electron. The former startup-screenshot/accessibility-tree mismatch is resolved; all eight workspaces and all 18 canvas controls/states passed a live sweep (26 total). The active graph exposes 27 dynamic folder filters; five visible pills passed native activation/reset and the common handler is regression-tested, while off-screen native automation remains explicitly unclaimed.
- Register theme presentation marks synchronously before DOM mutation, eliminating the IPC race, and expose a separate application-mutation metric. Live mutation samples were 0.1–1.0 ms; native presentation included a 12.3 ms sample and later cadence-bound 27.1–38.0 ms samples.
- Remove synthetic Git Galaxy history fallback and return an explicit empty history for repositories with no `.git`; add Rust/UI regression tests. Settings dependency exploration uses persisted edges instead of the old payment example.
- Correct canvas mouse navigation so 3D/2.5D orbit and dense pointer-pan follow the cursor instead of feeling inverted; add source regression checks for all drag modes.
- Make dense overview file-first: remove symbol particles, connect semantic edges between colored document cards, normalize module legends, and make synthetic file-card clicks open the real profile with local camera focus.
- Normalize persisted `file::<path>` rows during file-card profile lookup and include edge file provenance so callers and callees remain visible when symbol rows omit explicit file metadata.
- Enlarge the dense rounded file-card surface and folded-file icon for overview readability, and keep WSL daemon/Next child processes attached and hidden so cold Electron starts do not open a terminal over the cockpit.
- Add a single world-space focused-file billboard with real path, status, line range, and relationship counts; clicking a file now flies to a readable front-facing card while preserving the existing side profile. Stagger dense module islands across deterministic depth shelves to avoid the former flat card wall without replacing the bounded GPU overview.
- Color each focused-file billboard from its actual module/legend assignment instead of applying the same cyan preview palette to every file.

### Phase 1 Analysis Integration

- Connect and refresh repositories through registered analyzers, persist actual snapshots and semantic graph edges, and restore missing local state after SQLite recovery.
- Remove the sample ego-network fallback; report actual call-site lines and return `unknown` for absent graph data.
