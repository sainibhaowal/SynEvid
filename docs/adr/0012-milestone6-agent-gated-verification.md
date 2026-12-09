# ADR-0012: Agent-Gated Verification & Forensic Closure (Milestone 6)

## Status
Accepted

## Context
Milestone 6 introduces agent-gated verification and forensic closure capabilities. The system must support agent-triggered verification workflows with full forensic session lifecycle management, deterministic report generation, and immutable audit trails.

## Decision
We implement a complete agent-gated verification and forensic closure system with:

1. **Agent-gated verification workflow** (FR-027)
   - Agent authentication via loopback token
   - Agent-triggered verification via MCP
   - Result propagation back to agent
   - Deterministic digest propagation

2. **Forensic session lifecycle** (FR-028)
   - Session start → edit → impact → verify → report → replay
   - Session state persistence with BLAKE3 deterministic IDs
   - Concurrent session isolation
   - Replay fidelity 100%

3. **Forensic report generation** (FR-029)
   - Deterministic report generation (100/100 runs byte-identical)
   - Cross-client digest parity (CLI/Web/Electron)
   - Complete report structure with all required sections

4. **Audit trail integrity** (FR-030)
   - Immutable append-only audit log
   - Tamper detection (100% detection rate)
   - Configurable retention policies

## Consequences
- **Positive**: Complete agent-gated verification loop with forensic closure
- **Positive**: 100% deterministic forensic replay across platforms
- **Positive**: Cross-client digest parity (CLI/Web/Electron)
- **Negative**: Agent protocol v1 only — v2 protocol not yet implemented
- **Negative**: Forensic report size limit (max 10MB per report)
- **Negative**: Concurrent session limit (max 10 concurrent sessions per daemon)

## Evidence
- `docs/evidence/120-evaluation.md`
- `docs/evidence/121-ablation.md`
- `docs/evidence/122-forensic-lifecycle.md`
- `docs/evidence/123-forensic-report.md`

## Gate
**Gate G6**: PASSED — Milestone 6 COMPLETE