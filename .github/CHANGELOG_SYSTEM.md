# Changelog System - Release Please (Current)

## Overview

SynEvid uses **[Release Please](https://github.com/googleapis/release-please)** for automated changelog generation and releases. This replaced the previous custom semantic-release system.

## How It Works

### Trigger
- Release Please runs on every push to `main` branch
- Analyzes conventional commit messages since last release
- Creates/updates a release PR with generated changelog

### Configuration Files
- `.github/release-please-config.json` - Main configuration
- `.release-please-manifest.json` - Version tracking (repo root)

### Release Type
- **`cargo`** - Detects version from `Cargo.toml` (Rust/Cargo project)
- Uses conventional commits for version bumping:
  - `feat:` → minor version bump
  - `fix:` → patch version bump
  - `BREAKING CHANGE:` or `!` → major version bump

### Files Managed
| File | Purpose |
|------|---------|
| `Cargo.toml` | Version source of truth (workspace.version) |
| `CHANGELOG.md` | Updated by Release Please; also serves as release notes body |

### Workflow
1. Developer merges PR to `main` with conventional commit messages
2. Release Please detects new commits since last release
3. Creates/updates release PR with:
   - Version bump in `Cargo.toml`
   - Generated changelog in `CHANGELOG.md`
4. Maintainer merges release PR → triggers GitHub Release creation

### Version Format
- **`v0.<major_milestone>.<fix_patch>`** (e.g., `v0.7.0`)
- Permanent `v0.` prefix (never increments to `v1.0.0`)
- Middle milestone: `1..99`
- Patch/fix: `0..999` (increments with commits/bugfixes)

### Manual Release
```bash
# Trigger manually via GitHub Actions UI
gh workflow run release.yml -f tag=v0.7.0
```

---

## Legacy System (Deleted)

The previous custom changelog system (semantic-release + custom scripts) was **removed** as it was:
- Designed for Node.js, not Rust
- Complex with 4-job workflow + custom scripts
- Replaced by simpler Release Please automation

### Deleted Files
- `.releaserc.json`
- `package.json` (root)
- `.github/scripts/generate-pr-entry.sh`
- `.github/scripts/aggregate-pr-entries.sh`
- `.github/scripts/generate-version-changelog.sh`
- `.github/workflows/changelog-generator.yml`
- `scripts/pr-entry-generator.js` (if existed)

---

## Related Files

| File | Purpose |
|------|---------|
| `.github/release-please-config.json` | Main Release Please configuration |
| `.release-please-manifest.json` | Version tracking (repo root) |
| `CHANGELOG.md` | Main changelog (auto-updated) |
| `.github/workflows/release-please.yml` | Official release-please workflow (auto on push to main) |
| `.github/workflows/release.yml` | Manual binary/package build & publish workflow |