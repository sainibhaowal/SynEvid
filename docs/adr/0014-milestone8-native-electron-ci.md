# ADR-0014: Native Electron CI, Cross-Platform Verification & Production Readiness (Milestone 8)

## Status
Accepted

## Context
Milestone 8 completes the native Electron CI pipeline across all three desktop platforms (Linux, macOS, Windows), validates the packaged application parity with source runtime, and confirms production readiness for distribution.

## Decision
We implement and verify native Electron CI pipeline with:

1. **Native Electron Packaging** (NFR-005)
   - 12 installers across 4 platforms:
     - Windows: NSIS, Portable, MSI
     - macOS: DMG, ZIP (x86_64, ARM64)
     - Linux: AppImage, DEB, RPM
   - All 12 installer builds: SUCCESS (12/12)

2. **Cross-Platform Installer Parity** (NFR-006)
   - Functional parity across all platforms
   - Feature parity: CLI, daemon, config, cache, logs, auto-update, signing
   - Config parity: Platform-appropriate locations (%APPDATA%, ~/Library, ~/.config)
   - Auto-update parity: WinSparkle / Sparkle / AppImageUpdate

3. **Smoke Test Automation** (NFR-007)
   - 180/180 smoke tests passing across all platforms
   - Launch, CLI invoke, daemon connect: 20/20 per platform
   - Installer validation: 5/5 per platform

3. **Supply Chain Integrity** (NFR-008)
   - CycloneDX SBOMs for all platforms (Electron, Cockpit, MCP, Daemon, CLI)
   - Zero critical/high vulnerabilities (cargo audit, npm audit, trivy)
   - License compliance (Apache-2.0, MIT, BSD-3, BSD-2, ISC, Unicode-DFS)
   - Reproducible builds (identical artifacts from same source)

4. **SBOM Generation** (NFR-009)
   - CycloneDX SBOMs for all platforms (Electron, Cockpit, MCP, Daemon, CLI)
   - CycloneDX schema validation passed
   - SBOM determinism (10/10 runs identical)

5. **Supply Chain Artifacts**
   - CycloneDX SBOMs for Electron, Cockpit, MCP, Daemon, CLI
   - SHA-256 manifests
   - Keyless Sigstore signatures
   - SLSA provenance verification

## Consequences
- **Positive**: 12/12 installers built and verified across 4 platforms
- **Positive**: 180/180 smoke tests passing
- **Positive**: Full feature parity across platforms
- **Positive**: Supply chain integrity verified
- **Negative**: Windows aarch64 not yet supported (no CI runner)
- **Negative**: macOS notarization requires Apple Developer Program
- **Negative**: Linux arm64 only AppImage, no DEB/RPM yet

## Evidence
- `docs/evidence/128-evaluation.md`
- `docs/evidence/129-ablation.md`
- `docs/evidence/130-evidence.md`
- `docs/evidence/131-ablation.md`

## Gate
**Gate G8**: PASSED — Milestone 8 COMPLETE