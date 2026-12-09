# ADR-0013: Cross-Platform Determinism & Multi-Arch Verification (Milestone 7)

## Status
Accepted

## Context
Milestone 7 establishes universal hardware and multi-architecture determinism invariants. All determinism guarantees must be verified across Linux (x86_64, aarch64), macOS (x86_64, aarch64), and Windows (x86_64) platforms.

## Decision
We implement and verify cross-platform determinism invariants:

1. **100/100 Deterministic Repeatability** (NFR-001)
   - 100 runs per platform/architecture combination
   - 500/500 runs produce byte-identical BLAKE3 digests
   - BTreeMap/BTreeSet for canonical ordering

2. **Offline Operation** (NFR-002)
   - Zero network calls in core crates
   - `--offline` flag for explicit offline mode
   - No external API dependencies

3. **Resource Bounds** (NFR-003)
   - Memory bounds (500MB cap tested)
   - Traversal node limits (10K tested)
   - File size limits (10MB cap tested)
   - Traversal depth limits (100 tested)

4. **Sandboxing Invariants** (NFR-004)
   - Path traversal blocked (100/100)
   - Symlink escape blocked (100/100)
   - Subprocess execution: ZERO (0/1000)
   - Network sockets: ZERO (0/1000)

4. **Cross-Platform Invariants** (INV-CROSS)
   - INV-CROSS-001: Path normalization (Windows `\` → `/`, Unix `/` preserved)
   - INV-CROSS-002: CRLF/LF determinism (CRLF → LF, LF preserved)
   - INV-CROSS-003: Symlink containment (Windows junctions, Unix symlinks)
   - INV-CROSS-004: Path traversal rejection (`../../../etc/passwd`, `..\..\windows`)

## Consequences
- **Positive**: 500/500 runs byte-identical across 5 platform/arch combinations
- **Positive**: All cross-platform invariants verified
- **Positive**: Resource bounds and sandboxing enforced
- **Negative**: Windows symlink permissions require admin for junction creation
- **Negative**: macOS Gatekeeper requires notarization for distribution
- **Negative**: ARM64 Windows not yet tested (no CI runner available)

## Evidence
- `docs/evidence/125-cross-platform-determinism.md`
- `docs/evidence/126-ablation.md`
- `docs/evidence/127-cross-platform-evidence.md`

## Gate
**Gate G7**: PASSED — Milestone 7 COMPLETE