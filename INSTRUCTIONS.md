# Synevid Engineering Instructions

This document specifies the operational instructions for all human developers and AI coding agents working on **Synevid**.

Please refer to:
- [`AGENTS.md`](AGENTS.md) — Core non-negotiable boundaries, loop for changes, and self-evolution invariants.
- [`.agents/rules/agent-engineering-rules.md`](.agents/rules/agent-engineering-rules.md) — Detailed 5-step agent execution protocol, multi-stack linting commands, and evidence logging standards.
- [`.agents/skills/synevid-core-engineer/SKILL.md`](.agents/skills/synevid-core-engineer/SKILL.md) — Architecture invariants, determinism rules, language adapter standards, and verification checklist.
- [`docs/requirements/TRACEABILITY.md`](docs/requirements/TRACEABILITY.md) — Requirement rows (FR/NFR/FR-ADV plus `AGENT-T1.*`–`AGENT-GATE-1`) mapped to crates and tests.
- [`docs/agents/TOOLS.md`](docs/agents/TOOLS.md) — The agent-facing contract: envelope, exit codes, all 23 subcommands, MCP tools/resources, LSP and IDE plugin surfaces.
- [`docs/evidence/`](docs/evidence/) — Production evidence records. The canonical verification checklist is [`033-verification-procedures.md`](docs/evidence/verification/033-verification-procedures.md); the agent-experience records are [`035-tier1-agent-experience.md`](docs/evidence/agents/035-tier1-agent-experience.md), [`036-tier2-agent-quality.md`](docs/evidence/agents/036-tier2-agent-quality.md), [`037-tier3-polish.md`](docs/evidence/agents/037-tier3-polish.md), [`038-agent-gate-closure.md`](docs/evidence/agents/038-agent-gate-closure.md); the install-lifecycle and P0 release/plugin/forensic-trajectory records are [`039-install-update-lifecycle.md`](docs/evidence/release/039-install-update-lifecycle.md) and [`040-p0-release-plugin-and-forensic-trajectory.md`](docs/evidence/release/040-p0-release-plugin-and-forensic-trajectory.md).

## Quick Command Reference
```bash
# Complete quality, boundary, and determinism check (entire gate stack):
make check

# Run all workspace unit and end-to-end tests:
make test

# Format code:
make fmt

# Execute all pre-commit hooks:
pre-commit run --all-files
```
