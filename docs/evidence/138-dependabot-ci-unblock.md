# Evidence 138 — Unblock Dependabot PRs #55–#58 (pre-existing `main` CI failures)

**Date:** 2026-12-18
**Scope:** Fix the two pre-existing failures on `main` (base `1287668`) that made all
four Dependabot PRs (#55 typescript-eslint, #56 cargo group, #57 lucide-react,
#58 @playwright/test) red at 12/17 checks, then update and merge them.

---

## 1. Root causes (identical on all four PRs; not caused by the bumps)

CI on every Dependabot branch failed the same five jobs:

| Job | Failure |
|---|---|
| `Tests (ubuntu-latest)`, `Tests (macos-latest)`, `Code Coverage` | `scan_does_not_follow_symlinked_trees` panicked: `left: Unknown`, `right: Partial` (`crates/autopsy-catalog/tests/coverage_gaps.rs:164`) |
| `Node.js Tests`, `Playwright E2E (chromium)` | `npm ci` ERESOLVE in `apps/web`: `react@19.3.0` (root) vs peer `react@"^19.3.1"` required by `react-dom@19.3.1` |

Windows Rust tests passed only because the symlink test is `#[cfg(unix)]`.

## 2. Fixes on `main`

- **Catalog test** (`crates/autopsy-catalog/tests/coverage_gaps.rs`): the scan
  contained no local manifest, so `files.is_empty()` correctly yielded
  `CoverageState::Unknown` (step43 gate, `lib.rs:355-363`), overriding the
  symlink `Partial`. The test now plants a local `package.json` (`vue`)
  distinct from the symlinked one (`react`), keeping the `Partial`
  expectation and asserting only the local dependency is reported. No
  production semantics changed.
- **Web peer alignment** (`apps/web/package.json` + lock): `react`
  `19.3.0 → 19.3.1` to match the already-pinned `react-dom@19.3.1`
  (8-line lock diff, integrity-verified entry).
- **`Cargo.lock` version sync**: workspace crates were locked at `0.7.3`
  while the workspace is `0.7.8`; `cargo test` rewrote the 38 version lines.
  Content otherwise unchanged.
- **Web-inspector assertion** (`apps/web-inspector/test/phase2_cockpit.test.js`,
  surfaced only after the ERESOLVE fix let `Node.js Tests` reach it): the
  workspace rail handler is a multi-line block that also announces the change
  (`page.tsx:665-668`); the test asserted the old single-line string. Assertion
  relaxed to a regex over the same handler. No behavior change.

## 3. Verification telemetry (local, Windows)

| Gate | Command | Result |
|---|---|---|
| Catalog tests | `cargo test -p autopsy-catalog --test coverage_gaps` | 6 passed, 0 failed (unix-only symlink test excluded on Windows; exercised by ubuntu/macos CI) |
| Format | `cargo fmt --all -- --check` | exit 0 |
| Web resolve | `npm ci --dry-run --ignore-scripts --no-audit` in `apps/web` | success, no ERESOLVE |
| Web-inspector | `node --test --test-name-pattern FR-P2-002 test/phase2_cockpit.test.js` in `apps/web-inspector` | 1 passed |

Full ubuntu/macos coverage verification is the `main` CI run for this commit
and the per-PR CI runs below.

## 4. Dependabot PR handling

PRs were based on `1287668`; `main` has since moved (release 0.7.8). Each PR
branch is updated onto the fixed `main`, lockfiles regenerated where the
update conflicts, CI re-run green, then merged. Note #56: after the
`Cargo.lock` workspace-version sync on `main`, its only net content change
was `tree-sitter-c 0.23 → 0.24`; Dependabot closed #56 as superseded and
re-issued that bump as #60, which is merged instead.

No `CHANGELOG.md`/`TRACEABILITY.md` edits: changelog is release-please
generated, and no requirement (`FR-*`) semantics changed.
