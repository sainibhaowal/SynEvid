# Contributing Guide

Contribution guidelines for SynEvid.

---

## Code Standards

### Rust
- Edition: 2024
- MSRV: 1.90
- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- No `unsafe` without justification
- No `unwrap()`/`expect()` in production paths

### TypeScript/Node
- `npm run typecheck` (strict)
- `npm run lint` (ESLint)
- `npm test` (headless)

### Python
- `ruff check . --fix`
- `ruff format --check .`
- `pytest`

---

## Pre-Commit

```bash
pre-commit install
pre-commit run --all-files
```

### Hooks
- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace --lib --all-targets -- --nocapture`
- `shellcheck` (scripts)
- `ruff` (Python)
- License headers
- Secret detection (`gitleaks`)

---

## Pull Request Process

### Before Submitting
- [ ] All tests pass locally
- [ ] `make check` passes
- [ ] `make ci` passes (or CI green)
- [ ] No `unwrap()`/`expect()` in new code
- [ ] No `println!`/`eprintln!` in library code
- [ ] New tests for new functionality
- [ ] Documentation updated

### PR Template
```markdown
## Summary
Brief description of changes.

## Motivation
Why this change is needed.

## Testing
- [ ] Unit tests added/updated
- [ ] Integration tests pass
- [ ] Chaos tests pass (if applicable)
- [ ] Manual verification steps

## Evidence
- [ ] Evidence bundle generated
- [ ] Digest verification passes

## Checklist
- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace --all-targets -- --nocapture`
- [ ] `cargo test --workspace --doc`
- [ ] `make check` passes
```

---

## Code Review

### Reviewer Checklist
- [ ] Architecture boundaries respected
- [ ] No LLM dependencies in core
- [ ] No network I/O in core crates
- [ ] Deterministic serialization (BTreeMap)
- [ ] Honest coverage (no UNKNOWN→PASS)
- [ ] Deterministic digests (BLAKE3)
- [ ] Tests are behavioral, not source-text
- [ ] Evidence produced for new features

### Required Approvals
- 1 core maintainer
- 1 domain expert (if domain-specific)

---

## Commit Messages

```
<type>(<scope>): <subject>

<body>

<footer>
```

| Type | Description |
|------|-------------|
| `feat` | New feature |
| `fix` | Bug fix |
| `refactor` | Code restructuring |
| `test` | Test changes |
| `docs` | Documentation |
| `chore` | Maintenance |

---

## Testing Requirements

### New Features
- Unit tests for all public functions
- Integration test with real fixture
- Chaos test for error paths
- Evidence verification test

### Bug Fixes
- Regression test
- Evidence of fix (digest comparison)

### Refactoring
- All existing tests pass
- No behavior change
- Performance regression test

---

## Architecture Boundaries

### Core Crates (`crates/*`)
- ❌ No LLM dependencies
- ❌ No network I/O
- ❌ No subprocess execution
- ❌ No GUI/presentation code
- ✅ Deterministic, offline, read-only

### Adapters (`crates/autopsy-adapter-*`)
- ✅ Tree-sitter parsers
- ✅ Language-specific logic
- ❌ No business logic

### Presentation (`apps/*`)
- ✅ MCP server, Web, Electron, VS Code
- ✅ Network, GUI, subprocess
- ❌ No core logic

---

## Documentation Updates

Required for:
- New CLI commands → `CLI_REFERENCE.md`
- New endpoints → `MCP_ENDPOINTS.md`
- New fixtures → `FIXTURE_REFERENCE.md`
- New adapters → `ADAPTER_GUIDE.md`
- Architecture changes → `ARCHITECTURE.md`

---

## Security

### Reporting
- Email: security@synevid.dev
- GPG: `keys/security@synevid.dev.pub`

### Vulnerability Response
1. Acknowledge within 24h
2. Assess severity (CVSS)
3. Patch within 7 days (critical)
4. Disclose after patch