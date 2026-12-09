# Changelog - v0.2.6 (2026-10-27)

## Added

### Removal of Fallback dashboard.html & Pure Headless Daemon Architecture (Receipt 66)
- Completely deleted redundant embedded dashboard.html from both `apps/synevid-ui` and `crates/autopsy-cli`.
- Converted the daemon root HTTP endpoint (GET /) to a pure headless JSON status gateway (synevid-ui v0.2.6), eliminating HTML bloat from core Rust binaries.
- Resolved generic repository dropdown label by canonicalizing workspace paths, correctly deriving SynEvid (fa550c78) in the active repo dropdown.

### Ergonomic Light Mode Color Contrast & Modal Redesign (Receipt 65)
- Softened global light mode canvas background (--background) from stark #f8fafc to soothing workstation slate #f1f5f9, eliminating high-reflectivity glare.
- Replaced un-namespaced neon cyan (text-cyan-400) across ConnectRepoModal.tsx, 3D Universe legends, and drawer panels with deep enterprise sky/cobalt (text-sky-700 dark:text-cyan-400), achieving 7:1+ WCAG AAA contrast compliance.
- Redesigned directory navigation and modal action buttons with warm amber folder icons, soft hover states, and clear border framing.

### Light Mode Card Radiance & Fog Elimination
- Completely eliminated exponential distance fog in light mode and disabled ACES tone-mapping S-curve compression.
- Replaced PBR standard material in light mode with unlit MeshBasicMaterial for 100% luminous pure white card faces with zero shadow grey-out.
- Expanded card geometry to 22x13.75, set 100% solid opacity, and rendered 7px cobalt framing borders.

### Hierarchical Repository Folder & File Tree Explorer
- Implemented interactive tree view in RepoTreeExplorer.tsx with expandable/collapsible folders, nested depth indentation, and subtree file counts.
- Added Expand All (ChevronsUpDown) and Collapse All (ChevronsDownUp) controls.
- Added smart search filtering with automatic ancestor folder expansion and language badge tags.

### Real-Time Accurate Repository Explorer
- Implemented dynamic repository file traversal endpoint (GET /api/v1/files) discovering up to 500 real codebase files in real time.
- Replaced hardcoded 7-file mock drawer with live, searchable, selectable file explorer featuring instant search filtering, language badges, and active selection focus.
- Added real-time rescan button (RotateCcw) and dynamic file counter in Explorer header.

### Light Mode Card Contrast & Vector D-Pad Controls
- Enhanced 3D/2D card slates in light mode with obsidian typography, structured header bands, solid metric borders, and specular glare reduction.
- Replaced center D-Pad emoji with clean Lucide vector `<Crosshair />` SVG icon.
- Resolved top HUD layout collision and unified motion slider button contrast across light and dark themes.

### Real-Time Data Flow Pause Freeze
- Decoupled pause state from Three.js scene lifecycle using a reactive ref bridge, freezing pulse packets, ring rotation, and camera drift at their exact positions without resetting or jumping to initial state.

### Motion Slide Toggle Buttons
- Implemented animated sliding indicator pills with cubic-bezier spring physics for 2D/3D and Orbit/Pan controls.

### Orbital Ring Circuit Docking
- Routed circuit cables directly to outer boundary rings with glowing terminal socket beads.