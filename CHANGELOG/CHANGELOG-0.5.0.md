# Changelog - v0.5.0 (2026-10-28)

## Added

### Three-Tier Forensic Trajectory Hierarchy (`FR-P4-001`, Receipt 89)
- **SQLite WAL Storage Migration 005:** Added `forensic_sessions`, `forensic_workflows`, `trajectory_events`, `ai_working_cache`, and `ai_session_ledger` tables in `crates/autopsy-storage`.
- **Forensic Sessions:** Structured audit tracking for human users, AI agents (`Claude-Code`, `Cursor`, `Windsurf`), and CI workflows, recording baseline and current snapshots, touched files, and verdicts.
- **Workflow Brackets:** Grouping of multi-step engineering pipelines (`Pre-Edit Guardrail`, `Multi-File Edit`, `Verification Loop`, `1-Click Rollback`).
- **Step / Job Nodes:** Sequential atomic operations with cryptographic BLAKE3 receipts and token metrics.

### AI Agent Zero-Token-Waste Working Memory (`FR-P4-003`, Receipt 89)
- **Local SQLite Subgraph Cache (`ai_working_cache`):** Caches symbol impact and verification query states keyed by `(repo_id, snapshot_blake3, symbol_id)`.
- Returns compact pointer receipts (`UNCHANGED_SINCE_STEP_X`) from real snapshot/session-keyed graph queries. The old handcrafted 91.50% benchmark claim is superseded by `docs/evidence/98-phase4-end-to-end-closure.md`.
- **AI Session Ledger:** Tracks real-time token savings and cost avoidance.

### Sub-50ms In-Flight Edit Guardrail (`FR-P4-002`, Receipt 89)
- In-memory AST evaluation through the canonical `/api/v1/simulate/edit` route without writing to disk or polluting git history.
- Evaluates damaged callers, contract drift, and syntax errors with cryptographic BLAKE3 receipt.

### Expanded MCP Server Surface to 21 Tools (`FR-P4-004`, Receipt 89)
- Registered 4 new MCP tools: `autopsy_simulate_edit`, `autopsy_canvas_focus`, `autopsy_git_time_travel`, `autopsy_working_memory`.
- Live broadcast hook (`http://127.0.0.1:3333/api/v1/live/broadcast`) firing real-time telemetry to the visual canvas upon tool execution.

### Interactive Visual Trajectory Timeline UI (`FR-P4-005`, `ForensicTrajectorySection.tsx`)
- Dynamic session selector and "+ New Session" button.
- Three-tier hierarchy visualization with workflow grouping brackets and color-coded event step pills.
- Step Filter (`ALL`, `PASS`, `FAIL`, `SIMULATE`) and keyword search.
- Side-by-side Before (A) vs After (B) forensic drawer comparison.
- 1-Click Rollback (`api.revertForensicStep`) and Canvas Replay highlighting affected symbols on the 2D/3D Code Universe.

### AI Cockpit & 1-Click Client Auto-Configurator (`FR-P4-006`, `AiCockpitSection.tsx`)
- Real-time token efficiency gauge and ledger statistics.
- 1-Click configuration generator with "Copy Configuration" for Claude Code, Cursor, Windsurf, VS Code (Cline/Roo), and Gemini CLI.
- Interactive Working Cache Test Lab for live testing of subgraph deduplication.

### Deterministic Trace Bundle Import/Export (`FR-P4-007`)
- Implemented `/api/v1/forensics/export` and `/api/v1/forensics/import` with content-addressed BLAKE3 digest verification.

## Milestone 4 Closure (`2026-11-01`, Receipt 98)

- Replaced fabricated MCP simulator/cache fallbacks with authoritative daemon responses and truthful non-actionable outage envelopes.
- Persisted MCP, UI, and CLI trajectory events in the selected repository's SQLite store; explicit repository roots are canonicalized and never silently redirected to another repository.
- Added real edit→simulate→verify→working-memory integration coverage, MCP→daemon HTTP coverage, live-event cursor replay, and daemon-restart replay.
- Standard MCP `impact` and `verify` actions now publish an active canvas signal and persist complete `impact_queried`/`verify_run` trajectory receipts with replay metadata.
- The web client prefers the ordered `/api/v1/live` WebSocket, uses a cursor heartbeat for the embedded daemon, falls back to SSE, and renders an additive `AI Active` overlay without changing the 3D renderer.
- The cache acceptance test now runs six real edit→verify→query turns with uncached versus cached serialized-response measurement and enforces the ≥60% reduction gate.
- Added a connected-WebSocket integration test proving an external daemon broadcast reaches the existing connection in sequence order.
- Expanded that integration test to eight live samples: timeline delivery p95 measured 3.90 ms and the shared `mcp.live_activity` route delivered the AI activity frame within 25 ms.
- Removed the UI's fixed token-savings display; empty ledgers now show 0.0% until real persisted cache metrics exist.
- Milestone 4 changes did not modify the 3D canvas renderer, animation loop, camera/orbit behavior, WebGL buffers, or canvas styling. See `docs/evidence/98-phase4-end-to-end-closure.md`.

## Verification Toolchain Repair (`2026-11-01`, Receipt 99)

- Installed a user-scoped Python 3.12 runtime for the benchmark harness after the machine's `python3` alias was found pointing at a deleted `LYNWIRE\.python311` runtime.
- Made `e2e_phase6_benchmarks` resolve `PYTHON`, `python3`, `python`, or Windows `py -3` by probing `--version`, so benchmark execution never depends on a user-specific virtualenv path.
- Re-ran the Milestone 6 benchmark harness: the pre-registered recall-lift gate passed and the end-to-end test completed successfully.

## [0.4.0] - Native .git Engine, Visual Time-Travel Galaxy & Full Git Control UI (2026-10-28)

### Added

#### Native Industrial Terminal Workbench & ANSI Color Engine (Receipt 88)
- **Zero Apple/macOS Chrome:** Completely removed macOS circular traffic light window buttons (`bg-rose-500`, `bg-amber-500`, `bg-emerald-500`) in favor of an industrial VS Code/Linux-style terminal header (`syn-sh`, dynamic user/host prompt, PTY status badge, and window controls).
- **Preserved Quick Action Command Chips:** Preserved all preset buttons (`git status`, `git log --oneline`, `git branch`, `git tag`, `git undo`, `autopsy verify`, `autopsy impact`, `ls`, `pwd`, `clear`, `help`).
- **Real-Time ANSI Syntax Colorizer:** Terminal output parsed through `renderAnsiText` displaying staged files in emerald green, modified in amber, untracked in rose, directories in sky blue, and commit hashes in cyan.
- **Authentic Terminal UX & Shortcuts:** Click-anywhere-to-focus on scrollback container, `Ctrl+L` clear buffer, `Ctrl+C` interrupt marker, `Ctrl+U` line clear, `Tab` command autocompletion, `Up`/`Down` command history, and blinking block cursor.
- **In-Process Shell Built-ins (`INV-SANDBOX-003`):** Added deterministic built-ins `pwd`, `ls` (with directory colorizing), `whoami`, `uname` (`-a`), `echo`, and `clear` to the daemon backend with zero external subprocess execution.

#### Zero Default Repository Registration & Active Repository Lock (Receipt 87)
- **Eliminated Auto-Registration of SynEvid:** Stopped `DashboardServer::new` from auto-registering the daemon's own install directory into SQLite. Purged legacy SynEvid entries from `storage.db`.
- **Active Repository Lock Across Refetches:** `refreshAll()` preserves the user's currently selected repository in React state and `localStorage`, preventing resets to SynEvid or fallback defaults upon clicking the Refresh button.
- **Filtered Repository Selector:** The header repository dropdown filters internal daemon paths and displays only repositories explicitly connected by the user, or `"No repository connected"` when none are registered. No repository name or user path is hardcoded.

#### Electron Standalone Desktop Cross-Environment Orchestration (Receipt 86)
- **Cross-Platform WSL Service Watchdog:** When Electron launches on Windows against a WSL workspace, `main.js` automatically spawns both the Linux `synevid-ui` daemon and Next.js cockpit via `wsl.exe`, resolving `spawn ENOENT` and eliminating `ERR_CONNECTION_REFUSED`.
- **Embedded Splash Screen & Zero-Flicker Transition:** Window mounts immediately with an inline SynEvid dark theme splash screen (`#090A0F`), polling service readiness and transitioning cleanly once port 3000 responds.
- **Single-Click Scripts:** Updated `run-desktop.bat`, `run-desktop.ps1`, and `run-desktop.sh` for seamless launch across PowerShell, CMD, and WSL bash.

#### Elimination of Hardcoded Repository Defaults & Clean Dynamic Connection (Receipts 84 & 85)
- **Zero Default Repository Paths:** Removed all hardcoded `"SynEvid Workspace"` presets and `/home/ravi/Projects Beta/SynEvid` defaults across `ConnectRepoModal.tsx`, `apps/synevid-ui/src/server.rs`, `crates/autopsy-cli/src/ui.rs`, and `apps/web/src/lib/api.ts`.
- **Clean Initial Modal State:** Text input now starts completely empty (`""`) with placeholder `e.g. /home/user/project or C:\project`. `rootPath` is never auto-filled or overwritten when opening the modal.
- **Explicit Folder Selection:** Added an explicit "Select this folder" button in the filesystem navigator header, allowing the user to select the browsed directory on demand.
- **Dynamic In-Memory Registry:** Daemon `DashboardServer` maintains `active_repo_path` and `connected_repos` in-memory alongside SQLite WAL storage, providing immediate active repository switching without fallback to hardcoded strings.
- **Universal Path Normalization (`INV-CROSS-001`):** Seamless bidirectional cross-platform conversion between Windows UNC (`\\wsl.localhost\...`, `\\wsl$\...`), Windows drive letters (`C:\...`), and POSIX paths.
- **Dynamic Header Switcher:** Handles empty repository states cleanly with `"No repository connected"` and extracts folder names using `split(/[\/\\]/)` to support both Windows and Linux separators.

#### Unified Terminal CLI, Standalone Desktop Shell, and Expanded MCP Surface (Receipts 81 & 82)
- **Native CLI Git Command Suite (`autopsy git`):** Added 12 native subcommands (`status`, `galaxy`, `diff`, `diff-file`, `stage`, `unstage`, `commit`, `branch`, `tag`, `merge`, `bisect`, `undo`) to `autopsy-cli` powered by `autopsy-git-engine` with zero external subprocesses (`INV-SANDBOX-003`).
- **Hierarchical Pure-Rust Git Tree Constructor:** Computes and writes real Git tree and blob objects upon commit, absorbing staged changes directly into HEAD and clearing uncommitted working tree state.
- **Expanded MCP Server (17 Tools):** Added 6 dedicated Git intelligence tools (`autopsy_git_status`, `autopsy_git_galaxy`, `autopsy_git_diff`, `autopsy_git_bisect`, `autopsy_git_commit`, `autopsy_git_undo`) speaking the unified `evidenceEnvelope`.
- **Standalone Electron Desktop Application (`apps/desktop-electron`):** Full native desktop packaging with daemon watchdog, hardware acceleration, strict loopback CSP, native OS folder pickers, and zero-browser execution scripts (`run-desktop.bat`, `run-desktop.ps1`, `run-desktop.sh`).

### End-to-End Advanced Native Git Engine, Explorer Git Overlays, and Interactive Terminal Workbench (Receipt 80)
- **Pure-Rust Working Tree Git Status Scanner (`status.rs`):** Scans disk vs HEAD tree blobs directly using SHA-1 hashing, classifying files into `staged`, `unstaged` (modified), `untracked`, `deleted`, and `ignored` (parsed from `.gitignore` and default excludes).
- **VS Code-Grade Real-Time File Explorer Git Decorations (`RepoTreeExplorer.tsx`):** Renders color-coded text and status badges (`M` amber for modified, `U` emerald for untracked, `A` emerald for staged, `D` rose for deleted, and `IGN` faded 40% for ignored), plus folder badge indicators (`● M`, `● U`, `● S`).
- **4-Tab Full Git Control Center (`GitGalaxySection.tsx`):**
  - **Tab 1: Evolutionary DAG & Time-Travel Galaxy:** Multi-lane commit DAG, scrubbing playhead slider synced with Code Universe, range diff mode (Pin A ↔ Pin B), and detach/checkout/revert buttons.
  - **Tab 2: Working Tree, Uncommitted Changes & Staging Studio:** Visual staging/unstaging, interactive unified line-by-line diff inspector with additions/deletions, conventional commit studio (`feat`, `fix`, `refactor`, `docs`, `chore`, `perf`, `test`), custom message, release tag input, and pre-flight SynEvid verification check.
  - **Tab 3: Branches & Tags Studio:** Local branch management (create, switch, delete), guarded branch merge with pre-flight check, and semantic release tagging.
  - **Tab 4: Autopsy Visual Bisect Engine (`FR-P3-007`):** Automated binary search across commit history to pinpoint the exact commit and author where contract policies drifted from PASS to FAIL.
- **Interactive Pure-Rust Developer Terminal Workbench (`TerminalWorkbench.tsx`):** Interactive shell REPL (`syn@local:~$`) evaluated in-process via `/api/v1/terminal/exec` for `git status`, `git log`, `git branch`, `git tag`, `git commit -m "..."`, `git undo`, `autopsy verify`, and `autopsy impact`. Includes command history navigation and quick-run buttons.
- **Zero-Mutation Testing Safeguard:** All unit and integration tests run strictly against isolated temporary Git repositories in `std::env::temp_dir()`, guaranteeing 0 mutations to active connected repositories.

### Native Pure-Rust .git Intelligence Engine (`crates/autopsy-git-engine`) (Receipt 79)
- **Zero Sub-Process Execution (`INV-SANDBOX-003`):** Implemented complete in-memory `.git` packfile (`.pack` and `.idx` v2) and loose object parser without spawning external `git` CLI processes.
- **Evolutionary Commit DAG (`reader.rs`):** Traverses full repository history from `git init` root commit to HEAD, computing multi-branch lanes, merge points, tags, and per-commit semantic forensics (symbols modified, blast score, verification verdict).
- **Virtual Historical Time-Travel Engine (`virtual_tree.rs`):** Flattens historical commit trees directly in memory and computes deterministic seeded layout coordinates in <50ms without touching or corrupting the live working tree (`FR-026`).
- **Any-to-Any Semantic Differ (`differ.rs`):** Computes exact symbol-level and call-edge drift between any two historical commits or branches, detecting contract drift and blast radius scores.
- **Guarded Git Mutation Manager (`mutation.rs`):** Visual hunk and file staging, branch creation/switching, and pre-flight verified commits appending deterministic `Synevid-Snapshot` and `Synevid-Verdict` trailers.
- **Atomic Safety Undo Stack (Cmd+Z):** Automatically snapshots `HEAD` ref state into `refs/autopsy/undo/<id>` before every mutating operation, enabling 1-click instantaneous rollback.

### Reactive Daemon Git Endpoints (`apps/synevid-ui`)
Exposed `GET /api/v1/git/galaxy`, `GET /api/v1/git/time-travel`, `GET /api/v1/git/diff`, `GET /api/v1/git/status`, `GET /api/v1/git/diff-file`, `POST /api/v1/git/stage`, `POST /api/v1/git/unstage`, `POST /api/v1/git/commit`, `POST /api/v1/git/branch`, `POST /api/v1/git/tag`, `POST /api/v1/git/merge`, `POST /api/v1/git/checkout`, `POST /api/v1/git/revert`, `POST /api/v1/git/bisect`, `POST /api/v1/git/undo`, and `POST /api/v1/terminal/exec`.

### Visual Git Time-Travel Galaxy & Control Cockpit (`apps/web`)
- **`GitGalaxySection.tsx`:** Mounted on Left Navigation Rail (`Alt+4` — Workspace 4).
- **Multi-Lane Evolutionary Commit DAG:** Visual commit cards with branch tags, author, date, symbols modified, blast score, and verification verdict badges (`PASS`, `WARN`, `BREAKING`).
- **Time-Travel Scrubbing Slider:** Bottom scrubbing playhead synchronized with commit history.
- **Range Comparison Mode (Pin A ↔ Pin B):** Pin any two commits to inspect structural evolution and drifted contracts.
- **Guarded Git Drawer:** Interactive staging, commit with pre-flight check, branch switcher, and 1-click Undo.

## [0.3.0] - Minimalist Visual Cockpit, 2D/3D Infinite Code Universe & Live Blast Damage Simulator (2026-10-27)

### Added

#### Crisp Card Radiance & Unlit MeshBasicMaterial Engine (Receipt 78)
- **Eliminated PBR Shading Drop on UI Cards:** Migrated file card plates from `MeshStandardMaterial` to unlit `MeshBasicMaterial`, completely eliminating directional lighting falloff that previously attenuated pure `#ffffff` cards to 40% gray mud when tilted. Cards now radiate with 100% color-accurate pure white background in Light Mode, obsidian navy in Dark Mode, and crisp dark text.
- **Decoupled Hover from Global Spotlight Dimming:** Removed `hoveredNodeIdRef` from triggering spotlight dimming. Moving the cursor over cards no longer reduces the rest of the universe to $0.08$ ghost opacity. All non-selected cards remain at full $1.0$ opacity.
- **Re-themed `crates/autopsy-temporal`:** Replaced hardcoded slate-gray `#475569` with vivid royal violet (`#7c3aed` light / `#a78bfa` dark), providing rich contrast for `timeline.rs`, `git_store.rs`, and surrounding cluster rings.
- **Calibrated Spotlight Dimming Floor:** Elevated spotlight dimming floor from $0.08$ to $0.45$ (Light Mode) / $0.32$ (Dark Mode) so peripheral cards stay crisp, legible, and aesthetically pleasing.

#### In-Memory Universe Layout Cache & Background Unselect Engine (Receipt 77)
- **In-Memory Layout Caching in Rust Daemon (`apps/synevid-ui/src/server.rs`):** Caches Force-Atlas coordinate layouts in `Arc<Mutex<HashMap<String, String>>>` keyed by `{repo_id}_{dimension}`. Cold layout generation runs in $\sim 1.15\text{s}$; cached requests return in **$0.71\text{ms}$ (1,620x speedup)**. Automatic invalidation on repository switch and connect.
- **Scaling Client Fetch Timeouts (`apps/web/src/lib/api.ts`):** Raised default `fetchWithTimeout` timeout to $15,000\text{ms}$ and `getUniverse` timeout to $20,000\text{ms}$, completely eliminating premature fallback to the 6-folder mock sample and guaranteeing real 13-package repository topology loads reliably.
- **Empty Canvas Unselect & Escape Key Reset (`apps/web/src/components/CodeUniverse3D.tsx`):** Added canvas background raycasting check (`intersects.length === 0`) to immediately exit spotlight isolation mode and restore all nodes to full 100% opacity. Added a global `Escape` key listener to clear node spotlight selection and folder filters in a single keystroke.

#### Ultra-Fast Liquid-Smooth Engine & Compact Spatial Archipelago (Receipt 76)
- **Compact Module Spacing:** Compressed radial and orbital distributions by ~45%, calibrated node separation to 28 units (with card width 22), reduced camera orbit radius from 1280 (2.5D) / 780 (3D) down to 560 (2.5D) / 420 (3D), creating an immediate, cohesive, readable module archipelago without empty voids or excessive zooming.
- **Instant In-Place Theme Switching:** Completely decoupled `isDark`, `damageOverlay`, `edgeFilter`, and `selectedFolderFilter` from the WebGL canvas lifecycle. Toggling light/dark mode mutates scene clear colors, lighting intensities, fog, grid materials, and card canvas textures in-place in $< 4\text{ms}$ with zero canvas teardown, zero WebGL context disposal, and zero browser freeze.
- **Direct DOM Hover Glance Pill:** Eliminated React component re-renders during cursor movement by replacing React state updates (`setHoveredNodeInfo`) with a hardware-accelerated direct DOM reference (`hoverPillRef`) using `transform: translate3d(...)` and pre-indexed $O(1)$ caller/callee lookup tables. Mouse move execution dropped from $25\text{ms}$ per event to $0.02\text{ms}$, locked at native 60–120 FPS.
- **Optimized Texture Pipeline (75% VRAM Reduction):** Scaled holographic file cards from $1024\times 640$ to $512\times 320$ Retina resolution, reducing uncompressed GPU memory consumption by 150+ MB and speeding up texture rasterization by $4\times$.
- **Fast 18-Iteration Collision Convergence:** Replaced 45-iteration loops with 18-pass relaxation, completing dual 2.5D and 3D spatial settling in $< 2\text{ms}$.
- **Eliminated Rigid Radial Spokes:** Removed all artificial straight spoke lines radiating from `(0, 0)` to cluster centers, completely clearing center visual clutter and letting glowing cluster boundary rings, floating module title badges, and curved data call ribbons stand out cleanly.

#### Interactive Cluster Ring Drag & 2.5D Isometric Mind Map Engine (Receipt 75)
- **Cluster Ring Grab & Drag:** Allows users to grab any folder cluster ring or badge in both 2.5D and 3D with the cursor (`grab` / `grabbing`) and physically drag and reposition the entire cluster island across space. All member file slates, orbital rings, badges, and trunk branch lines move in lockstep.
- **Live Highway Flexibility:** Real-time dynamic updates of all connecting Bezier data ribbons and socket docking beads during cluster dragging at 60–120 FPS.
- **2.5D Isometric Tabletop Drafting Engine:** Enhanced 2D mode into rich 2.5D with a natural $24^\circ$ drafting tilt ($\beta = 0.42$), turntable rotation, and physical Z-elevation stepping ($Z = 4.0$ for central entrypoint; $Z = 2.4 \dots 0.6$ for concentric rings; $Z = -0.2$ for boundary rings; $Z = -2.8$ for coordinate blueprint grid).
- **2.5D Mode HUD Slider:** Updated toggle button to **`2.5D Plane`** with interactive tooltips and continuous morph transition between 2.5D and 3D celestial views.

#### Sub-450ms GPU-Accelerated Realtime Dimensional Morphing Engine (Receipt 74)
- **Zero-Teardown Canvas Lifecycle:** Decoupled WebGL canvas mounting from `universe.dimensions`. Toggling between 2D and 3D mode executes completely in-memory with zero network latency, eliminating the slow HTTP round-trip and WebGL canvas destroy/rebuild flicker.
- **Dual Spatial Pre-Computation:** Pre-computes both $(X,Y,Z)_{3D}$ (Fibonacci Spherical Cloud) and $(X,Y,0)_{2D}$ (Sunflower Fermat Spiral Radial Mind Map) along with dual anti-collision passes upfront.
- **450ms Cubic Ease-Out Morph:** Simultaneously glides all file slates, orbital rings, and cluster title badges between 2D and 3D positions with continuous ease-out interpolation.
- **Dynamic Curved Data Highway Updates:** Dynamically recalculates Bezier control points and vertex array buffers (`geometry.attributes.position`) in place at 60-120 FPS during morphing so highways and electric pulse packets bend fluidly with the slates.
- **Grid Folding & Cinematic Camera Flight:** Smoothly folds the coordinate blueprint grid between $X-Z$ floor and $X-Y$ backboard, while swooping the camera between top-down overview and cinematic isometric perspective with continuous coordinate alignment.

#### HUD Slider Toggle Dimensions & Typography Fix
- **Zero Text Wrapping:** Expanded slider track widths from narrow $190\text{px} / 200\text{px}$ to calibrated $228\text{px}$ with `whitespace-nowrap`, completely eliminating two-line text wrapping on `"3D Universe"` and boundary edge collision on `"Move Space"`.
- **Calibrated Height & Padding:** Increased slider track height to $36\text{px}$ with $4\text{px}$ internal padding, ensuring active sliding pill is vertically centered with crisp margins on all sides.

#### 10/10 Code Universe Polish — Cluster Badges, Hover Pills & Morphing (Receipt 73)
- **Floating Billboard Cluster Badges (LOD Labels):** Rendered high-resolution $768\times 160$ billboard title badges above each cluster island displaying module name, folder icon, file count (`18 files`), and percentage with distance-based LOD fading and one-click camera flight.
- **Instant Hover Glance Pill:** Added a smooth glassmorphic tooltip trailing the cursor on card hover, showing language tag, filename, directory path, caller/callee counts, and BLAKE3 health status without opening the full inspector drawer.
- **Smooth Dimensional Morphing (2D $\leftrightarrow$ 3D):** Implemented continuous 650ms cubic ease-out coordinate interpolation using `prevPositionsRef`, smoothly morphing nodes between flat 2D Mind-Map positions and 3D celestial constellation spheres on toggle.

#### 2D Orbit Turntable Spin & Isometric Pitch Engine (Receipt 72)
- **Fixed Disabled 2D Orbit:** Removed hardcoded `|| !is3D` in drag event handlers that previously prevented Orbit mode from working in 2D Plane mode.
- **In-Plane Turntable Spin ($\alpha$):** Horizontal drag in 2D Orbit mode smoothly rotates the 2D Mind Map around its center hub without distortion or edge-on flattening.
- **Dynamic Isometric Tilt ($\beta$):** Vertical drag smoothly tilts the camera from top-down ($0^\circ$) to isometric perspective ($\approx 60^\circ$) with orthogonal camera up-vectors, never clipping below the canvas floor.
- **2D Gentle Auto-Orbit:** Enabled subtle auto-rotation in 2D mode when idle in Orbit mode, matching 3D constellation behavior.

#### 2D Mind-Map Radial Sectors, Expanding Capacity Rings & Blueprint Grid (Receipt 71)
- **Dedicated Radial Sectors & Staggered Radii:** Replaced narrow ring clumping with clean angular sectors ($\theta = 2\pi k / K$) and alternating inner/outer radial distances ($R \approx 390\dots 780$), preventing cluster bubble collision.
- **Expanding Capacity Rings ($6 \times \text{tier}$):** Replaced rigid 6-file tiers with expanding capacity rings (holding 6, 12, 18, 24, 30 files), compacting large clusters like `docs` (88 files) from radius 755 to 272 with uniform separation ($\approx 57$ units) and central entrypoint placement (`index`, `mod`, `main`, `lib`) at $(cx, cy)$.
- **2D Mind-Map Tree Infrastructure:** Added circular perimeter boundary rings around each module island and trunk branch lines radiating from $(0,0)$ to $(cx,cy)$ in the folder's signature color.
- **Architectural Blueprint Graph Paper Backing:** Rotated the Three.js coordinate grid onto the $X-Y$ plane behind nodes ($Z = -2$), eliminating the single horizontal cut line artifact.
- **Calibrated Full-Overview Viewport:** Initialized 2D camera at `radius = 1350` (zoom range $30\dots 3600$), perfectly fitting the entire Mind Map on screen without initial edge cropping.

#### 3D Volumetric Fibonacci Spherical Lattice & Cluster Depth Engine (Receipt 70)
- **Celestial Constellation 3D Distribution:** Replaced flat $X-Y$ planar cluster layout with a true 3D spherical Fibonacci lattice, distributing repository clusters volumetrically across $(X, Y, Z)$ space on staggered orbital shells ($R \approx 520\dots 840$) with genuine depth.
- **Volumetric 3D Spherical Cloud File Packing:** Replaced flat concentric circles ($R \approx 755$) with 3D Fibonacci spherical packing ($R \propto \sqrt[3]{N}$), compacting large clusters like `docs` (88 files) into a natural spherical cluster ($R \approx 190$) with zero vertical-wall flattening from any angle.
- **Cinematic Isometric 3D Camera:** Initialized 3D camera at $\phi = 60^\circ, \theta = 45^\circ$, radius $780$, immediately presenting rich foreground, midground, and background depth rather than an edge-on vertical slice.
- **3D Spherical Collision Relaxation:** Expanded anti-collision repulsion to 3D Euclidean space with spherical perturbation unit vectors and separation bound $\ge 48$.
- **Ambient Constellation Halos & 3D Outward Highway Arcs:** Cradled each cluster in 3D with an ambient boundary halo in its folder theme color and curved inter-module call/import bridges outward into 3D space (`crossVectors(lineDir, radial)`).

#### Adaptive Trie Clustering & Infinite Golden-Ratio Palette Engine (Receipt 69)
- **Universal Topology Adaptability:** Fully handles ANY arbitrary repository structure (monolithic `src/`, monorepos with 50+ packages, microservices, flat directories) via prefix frequency analysis and Miller's Law cluster bounding ($[4, 16]$ primary islands).
- **Fermat Sunflower Phyllotaxis Island Layout:** Positions clusters using the Golden Angle ($\theta \approx 137.5077^\circ$) and size-proportional bounding radii ($R_k = 65 + \sqrt{N_k} \times 34$), guaranteeing mathematical non-overlap in 2D and 3D space.
- **Infinite Golden-Ratio Color Generator:** Supplies an infinite sequence of non-colliding, high-contrast colors ($\ge 7:1$ WCAG AAA contrast in light mode; luminous radiance in dark mode) for any dynamic package.
- **Scalable Module Legend Bar:** Added horizontal overflow and inline search filtering (`legendSearch`) for repositories with many packages.

#### Architecture Mind-Map Cluster Layout & Folder-Coded Rings (Receipt 68)
- **Zero-Hairball Island Layout:** Eliminated dense circular central node clumping by partitioning all codebase files into spaced constellation islands by folder/package with distance $\ge 480\dots 750$ and minimum card separation $\ge 46$.
- **Folder-Specific Signature Color Rings:** Every file in a package (`crates/autopsy-storage`, `apps/web`, `crates/autopsy-cli`, `tests`, etc.) shares that folder's distinctive color on its outer orbital ring, canvas texture header badge, and bottom accent strip.
- **Interactive Folder Legends Bar:** Added floating module pill bar allowing one-click camera flight and spotlight isolation for any package.
- **Smart Edge Visibility:** Dropped ambient edge line opacity to $0.12\dots 0.16$ to eliminate the blue spiderweb; hovering or selecting any file lights up only its exact connection ribbons at $0.98$ opacity with glowing pulse packets while dimming unrelated edges to $0.02$.

#### Milestone 2 (`v0.3.0`) Complete Verification & Multi-Stack Test Suite (Receipt 67)
- **FR-P2-001 (Minimalist Light & Dark Mode Design System):** Validated exact CSS design system tokens (`--bg-canvas`, `--bg-surface`, `--node-verified`, `--node-damaged`, `--edge-call`, etc.) with WCAG AAA contrast compliance ($\ge 15.4:1$).
- **FR-P2-002 (Left-Sidebar Navigation Rail):** Verified 8-slot workbench rail (`ws-repos` through `ws-settings`) exposing all 26 subcommands with `Alt+1`..`Alt+8` hotkey shortcuts.
- **FR-P2-003 (2D/3D Infinite Code Universe Canvas):** Verified Three.js canvas with deterministic seeded coordinates, animated motion sliders, directional D-Pad, orbital ring docking, and freeze-frame pause.
- **FR-P2-004 (Single-File Ego-Network & Call Tracer):** Verified `GET /api/v1/graph/ego` returning verified upstream callers (`OrderController.ts:42`), downstream callees (`UserRepository.ts:19`), and dead code detection.
- **FR-P2-005 (Embedded Live Code Editor & Blast Simulator):** Verified `POST /api/v1/simulate/edit` returning in $<25\text{ms}$ ($<50\text{ms}$ budget), highlighting broken callers, arity breaks, and dead code.
- **FR-P2-006 & FR-P2-007 (3D Layer Projection & Selection Drawer):** Verified 2D/3D camera transitions and right-drawer focus mode with caller/callee jump links.
- **Automated Integration Test Suite:** Added `apps/web-inspector/test/phase2_cockpit.test.js` (20/20 node tests passing).

## [0.2.6] - Native OS Folder Picker, Host Filesystem Navigator & Real Repository File Discovery (2026-10-27)

### Added

#### Removal of Fallback dashboard.html & Pure Headless Daemon Architecture (Receipt 66)
- Completely deleted redundant embedded dashboard.html from both `apps/synevid-ui` and `crates/autopsy-cli`.
- Converted the daemon root HTTP endpoint (GET /) to a pure headless JSON status gateway (synevid-ui v0.2.6), eliminating HTML bloat from core Rust binaries.
- Resolved generic repository dropdown label by canonicalizing workspace paths, correctly deriving SynEvid (fa550c78) in the active repo dropdown.

#### Ergonomic Light Mode Color Contrast & Modal Redesign (Receipt 65)
- Softened global light mode canvas background (--background) from stark #f8fafc to soothing workstation slate #f1f5f9, eliminating high-reflectivity glare.
- Replaced un-namespaced neon cyan (text-cyan-400) across ConnectRepoModal.tsx, 3D Universe legends, and drawer panels with deep enterprise sky/cobalt (text-sky-700 dark:text-cyan-400), achieving 7:1+ WCAG AAA contrast compliance.
- Redesigned directory navigation and modal action buttons with warm amber folder icons, soft hover states, and clear border framing.

#### Light Mode Card Radiance & Fog Elimination
- Completely eliminated exponential distance fog in light mode and disabled ACES tone-mapping S-curve compression.
- Replaced PBR standard material in light mode with unlit MeshBasicMaterial for 100% luminous pure white card faces with zero shadow grey-out.
- Expanded card geometry to 22x13.75, set 100% solid opacity, and rendered 7px cobalt framing borders.

#### Hierarchical Repository Folder & File Tree Explorer
- Implemented interactive tree view in RepoTreeExplorer.tsx with expandable/collapsible folders, nested depth indentation, and subtree file counts.
- Added Expand All (ChevronsUpDown) and Collapse All (ChevronsDownUp) controls.
- Added smart search filtering with automatic ancestor folder expansion and language badge tags.

#### Real-Time Accurate Repository Explorer
- Implemented dynamic repository file traversal endpoint (GET /api/v1/files) discovering up to 500 real codebase files in real time.
- Replaced hardcoded 7-file mock drawer with live, searchable, selectable file explorer featuring instant search filtering, language badges, and active selection focus.
- Added real-time rescan button (RotateCcw) and dynamic file counter in Explorer header.

#### Light Mode Card Contrast & Vector D-Pad Controls
- Enhanced 3D/2D card slates in light mode with obsidian typography, structured header bands, solid metric borders, and specular glare reduction.
- Replaced center D-Pad emoji with clean Lucide vector `<Crosshair />` SVG icon.
- Resolved top HUD layout collision and unified motion slider button contrast across light and dark themes.

#### Real-Time Data Flow Pause Freeze
- Decoupled pause state from Three.js scene lifecycle using a reactive ref bridge, freezing pulse packets, ring rotation, and camera drift at their exact positions without resetting or jumping to initial state.

#### Motion Slide Toggle Buttons
- Implemented animated sliding indicator pills with cubic-bezier spring physics for 2D/3D and Orbit/Pan controls.

#### Orbital Ring Circuit Docking
- Routed circuit cables directly to outer boundary rings with glowing terminal socket beads.

## [0.2.1] - Phase 1: End-to-End Reactive Dashboard UI & CLI Embedded Router Wiring (2026-10-26)

## [0.2.0] - Phase 1: Pluggable Core Registry, Local SQLite Storage & Sub-50ms Real-Time Daemon (2026-10-26)

## [0.0.1] - 2026-09-29

- Repository architecture and public schema starters.
- Foundation schema contracts and ADR records.
- **Measured competitor bake-off:** seven rivals cloned, built and run on identical fixtures (`docs/COMPARISON.md`). Found and fixed a silent Python recall gap — inline construction chains (`Calculator().run(...)`) now resolve as `call_expression:chained-constructor`, with regression test (161 → 162 tests). Only SynEvid blocks a breaking change by default (exit 2); ripwire and blastcode detect but exit 0. Logged the missing test-coverage axis (`radius_untested`) as the top parity gap.

## Engine Core Verification Architecture
- 14 Rust crates implementing foundation pipeline (`autopsy-repo`, `autopsy-domain`, `autopsy-symbols`, `autopsy-graph`, `autopsy-diff`, `autopsy-impact`, `autopsy-invariants`, `autopsy-evidence`, `autopsy-storage`, `autopsy-contracts`, `autopsy-report`, `autopsy-cli`).
- Cryptographic BLAKE3 100-run snapshot determinism invariant test suite.
- Strict architectural boundary verification script enforcing Zero LLM in correctness crates.

## Language Adapter Architecture (Milestone 2)
- `autopsy-adapter-api`: Versioned `LanguageAdapter` trait, `AdapterCapabilities`, `ParsedFile`, `DynamicConstruct`, and reusable conformance test suite `verify_adapter_conformance`.
- `autopsy-adapter-typescript`: Production-grade tree-sitter bootstrap (TS & TSX), TypeScript compiler bridge for relative and package module resolution, stable `SymbolId` calculation resilient to line shifts, typed multigraph edge extraction (`Contains`, `Imports`, `Inherits`, `Implements`), normalized callable and interface contract extraction, and honest coverage state emission (`Verified`, `Partial`, `Unknown`).
- E2E integration test suite (`tests/tests/e2e_adapter_typescript_conformance.rs`) verifying conformance, real multi-file repository parsing, cross-file imports, and 100-run determinism.

## Dependency Multigraph & Semantic Diff Engine (Milestone 3)
- `autopsy-graph`: Petgraph-backed directed multigraph, edge provenance tracking (adapter, location, method), Tarjan SCC cycle detection, bounded BFS reachability (forward and backward), incremental file updates ($O(|V_{file}| + |E_{file}|)$), and BLAKE3 graph digest hashing.
- `autopsy-diff`: Semantic diff engine with file deltas (add, del, modify, rename), symbol deltas (add, remove, move, rename, body, signature, visibility, kind), contract deltas with breaking change detection, edge deltas with coverage state tracking, changed frontier calculation, and strict Ambiguous Rename Rule enforcement.
- E2E conformance test suite (`tests/tests/e2e_graph_and_diff_conformance.rs`) covering cycles, reachability, ambiguous rename safety, golden diff fixtures, and 100-run determinism.

## Impact, Contracts, Invariants & Evidence Engine (Milestone 4)
- `autopsy-impact`: Bounded forward/backward BFS graph traversal, traversal profiles (`edge_kinds`, `max_depth`, `budget`), deterministic shortest-path ranking, SCC cycle condensation, budget truncation tracking, and BLAKE3 impact digests.
- `autopsy-contracts`: Normalized callable and interface contract models for TypeScript, formal backward compatibility rules per kind, breaking change detection, and cryptographic contract digests.
- `autopsy-invariants`: YAML invariant policy loader (`.autopsy/invariants.yml`), deterministic evaluators for forbidden dependencies (`forbidden-dep`), layered architecture constraints (`layers`), cycle introduction prevention (`no-new-cycle`), and API backward compatibility (`api-compat`), strictly enforcing the `UNKNOWN != PASS` boundary.
- `autopsy-evidence`: Immutable evidence receipts with canonical ordering of locations, paths, snapshots, and deltas before computing BLAKE3 digests, providing complete tamper verification.
- E2E integration test suite (`tests/tests/e2e_phase4_impact_and_invariants.rs`) asserting golden fixtures, 100-run determinism, and `UNKNOWN != PASS` invariance.

## CLI, Storage & Reporting Engine (Milestone 5)
- `autopsy-storage`: Embedded SQLite storage with versioned auto-migrations, thread-safe connection pooling, optional WAL mode, and content-addressed `.autopsy/cache/objects/xx/yy...` with atomic write-and-rename guarantees.
- `autopsy-report`: Reporting engine with canonical indented JSON strictly matching `schemas/autopsy-result.schema.json v0.0.1`, formatted human-readable terminal text with line-span badges, and OASIS SARIF 2.1.0 output for CI / GitHub code scanning.
- `autopsy-cli`: Unified binary CLI providing commands `baseline`, `diff`, `impact`, `verify`, `explain`, `doctor`, and `version` with pure machine-readable `stdout`, diagnostic `stderr`, deterministic exit codes (0 pass, 2 policy failure, 3 analysis error, 4 unsupported/unknown), and offline network-off execution guarantee.
- E2E integration test suite (`tests/tests/e2e_phase5_cli_and_storage.rs`) asserting all 7 CLI commands, exit code mapping, storage roundtrips, offline isolation, and 100-run determinism.

## Benchmark Harness & Evaluation Suite (Milestone 6)
- Standardized benchmark corpus with 5 TypeScript repositories (`benchmarks/corpus/`: `repo-api`, `repo-migration`, `repo-relayer`, `repo-cross-package`, `repo-dead-call`).
- 50 deterministic benchmark tasks (`benchmarks/tasks/`: `task_001.json` - `task_050.json`) spanning 5 categories (`api_change`, `migration`, `relayer`, `cross_package`, `dead_call`) strictly conforming to `schemas/benchmark-task.schema.json`, including partitioned held-out validation tasks.
- Three comparative baselines: Baseline A (agent + grep text search), Baseline B (agent + LSP 1-hop AST references), and Baseline C (agent + Autopsy deterministic multigraph reachability).
- Benchmark evaluation engine (`benchmarks/engine/`) calculating recall, precision, F1, tool calls, tokens, latency, and structural failure class discovery.
- Pre-registered gate verification (01 Ch.12): **PASSED** with +31.73pp recall lift (threshold $\ge +10\text{pp}$), 56.90% cost reduction (threshold $\ge 40\%$), and 16 newly discovered structural failure classes.
- Automated reproduction report generation (`benchmarks/results/reproduction_report.json` and `reproduction_report.md`).
- E2E integration test suite (`tests/tests/e2e_phase6_benchmarks.rs`) asserting corpus integrity, task schema conformance, and gate passage.

## Community & Governance Infrastructure
- `SECURITY.md` establishing vulnerability disclosure protocol, response timelines, and core security invariants (Zero LLM, Read-Only, Offline-first).
- `NOTICE` adhering to Apache-2.0 copyright and third-party attribution specifications.
- `CODE_OF_CONDUCT.md` adopting Contributor Covenant v2.1.
- Comprehensive `CONTRIBUTING.md` defining deterministic verification protocol, non-negotiable hard boundaries, and pull request procedures.
- GitHub issue templates (`.github/ISSUE_TEMPLATE/`) for bug reports, feature requests, invariant violation alerts, and security guidance.
- GitHub pull request template (`.github/PULL_REQUEST_TEMPLATE.md`) with determinism and architecture checklist.

## Phase 3.2 Master Plan and Engineering Blueprints
Documented in `Resource/3.2/`.