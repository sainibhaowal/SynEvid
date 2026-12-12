# Claude Instructions for Synevid

Please read and follow the mandatory engineering rules and protocols defined in:
1. [`AGENTS.md`](AGENTS.md) — Hard boundaries, mandatory verification loop, self-evolution invariant.
2. [`.agents/rules/agent-engineering-rules.md`](.agents/rules/agent-engineering-rules.md) — The 5-step agent execution protocol and multi-stack quality commands.
3. [`.agents/skills/synevid-core-engineer/SKILL.md`](.agents/skills/synevid-core-engineer/SKILL.md) — Architecture invariants and the pre-commit verification chain.
4. [`docs/requirements/TRACEABILITY.md`](docs/requirements/TRACEABILITY.md) — FR/NFR/FR-ADV plus `AGENT-T1.*`–`AGENT-GATE-1` rows mapped to crates and tests.
5. [`docs/agents/TOOLS.md`](docs/agents/TOOLS.md) — The agent-facing contract: one envelope, exit codes, all 23 subcommands, 11 MCP tools, 7 resources, LSP and IDE plugin surfaces.
6. [`docs/evidence/`](docs/evidence/) — Production evidence records. Start with [`033-verification-procedures.md`](docs/evidence/verification/033-verification-procedures.md); the agent-experience records are [`035`](docs/evidence/agents/035-tier1-agent-experience.md), [`036`](docs/evidence/agents/036-tier2-agent-quality.md), [`037`](docs/evidence/agents/037-tier3-polish.md), [`038`](docs/evidence/agents/038-agent-gate-closure.md); the install-lifecycle and P0 release/plugin/forensic-trajectory records are [`039`](docs/evidence/release/039-install-update-lifecycle.md) and [`040`](docs/evidence/release/040-p0-release-plugin-and-forensic-trajectory.md).

Always run `make check` or `pre-commit run --all-files` before finalizing changes.
