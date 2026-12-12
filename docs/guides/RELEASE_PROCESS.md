# SynEvid Release Process

## Overview

SynEvid uses **two workflows** for releases:

| Workflow | Trigger | Purpose |
|----------|---------|---------|
| `release-please.yml` | Automatic on push to `main` (official Google Action) | Version number, changelog, tag, GitHub Release page |
| `release.yml` | Manual (`workflow_dispatch`) | Builds ~90 binaries/packages, signs them, attaches to the release |

`ci.yml` tests every pull request to `main` once; it does not run on merges or tags.

## The Full Release Cycle

### 1. Develop → PR → CI → Merge

```bash
git checkout -b feature/my-change
git commit -m "feat: add new feature"
git push origin feature/my-change
# Open PR on GitHub
```

**Automatic:** `ci.yml` runs all checks (fmt, clippy, audit, tests on 3 OS, node tests, arch/determinism). Merge when green.

### 2. Merge to Main → Release Please (Automatic)

When your PR merges to `main`, `release-please.yml` runs automatically and:

- Analyzes conventional commits since the last release
- Opens/updates a **`chore: release X.Y.Z` PR** containing:
  - `Cargo.toml` version bump
  - `CHANGELOG.md` updated with grouped release notes
  - `.release-please-manifest.json` updated
- CI is **skipped** on this PR (bot-authored)

**You:** review the release PR, then merge it.

### 3. Merge Release PR → Tag + Release (Automatic)

When the release PR merges, release-please automatically:

- Creates git tag `vX.Y.Z`
- Creates the **GitHub Release page** with generated notes as the body
- GitHub auto-attaches source code archives (zip/tar.gz)

### 4. Build & Publish Binaries (Manual)

```bash
# GitHub → Actions → Release → Run workflow → enter tag (e.g. v0.7.0)
```

`release.yml` then builds and attaches ~90 assets:

- Raw CLI binaries (Linux gnu/musl × x86/ARM, Windows x64/ARM, macOS x64/ARM + universal)
- Linux packages (.deb, .rpm, AppImage ×4)
- Windows portable zips, macOS .dmg/.pkg installers
- Package-manager manifests (Homebrew, Scoop, Winget) with real SHA-256 hashes
- SHA-256/SHA-512 checksums, cosign signatures + bundles, SBOMs, SLSA provenance

On failure, the `rollback` job deletes the release and tag automatically.

## Commit Convention

Release Please uses conventional commits for versioning:

| Prefix | Release Bump |
|--------|--------------|
| `feat:` | Minor (`0.7.0` → `0.8.0`) |
| `fix:` / `perf:` / `docs:` / `refactor:` / `test:` | Patch (`0.7.0` → `0.7.1`) |
| `BREAKING CHANGE:` or `!` | Major (per config; `bump-minor-pre-major` keeps `0.x`) |
| `chore:` / `ci:` / `build:` | No version bump |

Version format is permanently `v0.<milestone>.<patch>` — never `v1.0.0`.

## Configuration Files

| File | Purpose |
|------|---------|
| `.github/release-please-config.json` | Release Please config (cargo type, conventional commits) |
| `.release-please-manifest.json` | Version tracking (repo root, official schema) |
| `.github/workflows/release-please.yml` | Official release-please workflow |
| `.github/workflows/release.yml` | Binary/package build & publish workflow |
| `.github/workflows/ci.yml` | PR test suite |
| `CHANGELOG.md` | Auto-maintained by Release Please |

## Troubleshooting

| Issue | Solution |
|-------|----------|
| No release PR opened | Check `release-please.yml` run logs; ensure commits use conventional prefixes |
| Wrong version bump | Check commit messages — `feat:` = minor, `fix:` = patch |
| Release PR CI shows skipped | Expected — bot PRs skip CI by design |
| `release.yml` fails | Check the failing job logs; rollback auto-cleans the release/tag |
| Missing binaries on release | Re-run `release.yml` with the same tag — it re-attaches assets |

---

*Document Version: 3.0 — rewritten for release-please + release.yml architecture*
