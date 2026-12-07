# SynEvid Release Process

## Overview

SynEvid uses a fully automated changelog and release system via GitHub Actions. The process is designed to be zero-config after initial setup — just push, PR, merge, and optionally tag.

## Automated Workflow

### 1. Development → PR (No Tag)

```bash
# Normal development workflow
git commit -m "feat: add new feature"
git push origin feature-branch
# Open PR on GitHub
```

**Automatic:** CI creates `CHANGELOG/ENTRIES/PR-<num>.md` with categorized commits.

### 2. PR Merged to Main

```bash
# Click "Merge" on GitHub
```

**Automatic:**
- Appends one-line summary to `CHANGELOG.md` under `## Unreleased`
- Archives full entry to `CHANGELOG/ARCHIVE/YYYY-MM-DD-merged-entries.md`
- Removes `CHANGELOG/ENTRIES/PR-<num>.md`

### 3a. Manual Tag Push (Recommended for Major/Minor)

```bash
git tag v0.7.0
git push origin v0.7.0
```

**Automatic:**
- Generates `CHANGELOG/versions/v0.7.0.md` with full details
- Creates GitHub Release with that changelog as body
- Attaches source archives

### 3b. No Tag → Semantic Release (Auto)

```bash
# Just merge PRs to main, no tag
```

**Automatic:**
- `semantic-release` runs after merge
- Analyzes commits since last tag (conventionalcommits)
- Determines version bump: `feat`→minor, `fix`→patch, `!`→major
- Creates tag, release, and version changelog
- **Updates main `CHANGELOG.md` with version entry**
- Publishes to npm/GitHub if configured

### 4. Build Artifacts Embed Version

```bash
# Build scripts read version from tag
VERSION=$(git describe --tags --always --dirty)
```

| Artifact | Version Source |
|----------|----------------|
| Windows `.exe` | `git describe --tags` |
| Linux `.deb` / `.rpm` | `git describe --tags` |
| macOS `.dmg` / `.zip` | `git describe --tags` |
| Linux `AppImage` | `git describe --tags` |
| Docker image | `git describe --tags` |

## Release Checklist

### Pre-Release
- [ ] All CI passing on main
- [ ] No pending PR entries in `CHANGELOG/ENTRIES/`
- [ ] Version bump decision made (manual tag vs semantic-release)

### Release (Manual Tag)
- [ ] `git tag vX.Y.Z`
- [ ] `git push origin vX.Y.Z`
- [ ] Verify GitHub Release created with changelog
- [ ] Verify artifacts built on all platforms

### Post-Release
- [ ] Verify `CHANGELOG.md` updated with version entry
- [ ] Verify `CHANGELOG/versions/vX.Y.Z.md` exists
- [ ] Verify GitHub Release has correct changelog body
- [ ] Verify artifacts built and uploaded

## Commit Convention

Use conventional commits for automatic categorization:

| Prefix | Category | Release Bump |
|--------|----------|--------------|
| `feat:` | Features | Minor |
| `fix:` | Bug Fixes | Patch |
| `perf:` | Improvements | Patch |
| `refactor:` | Refactoring | Patch |
| `docs:` | Documentation | Patch |
| `test:` | Tests | Patch |
| `chore:` / `ci:` / `build:` | Chores | None |
| `BREAKING CHANGE:` or `!` | Breaking Changes | Major |

Examples:
```
feat: add new authentication system
fix: resolve memory leak in parser
docs: update API documentation
refactor: simplify error handling
test: add integration tests for CLI
chore: update dependencies
ci: add Windows test matrix
BREAKING CHANGE: remove deprecated config option
feat!: new API with breaking changes
```

## Troubleshooting

| Issue | Solution |
|-------|----------|
| PR entry not created | Check CI logs for `collect-changes` job |
| Changelog not updated on merge | Check `aggregate-on-merge` job ran; verify PR merged to `main` |
| Version changelog missing | Verify tag format `vX.Y.Z`; check `generate-version-changelog` job |
| Semantic release not triggering | Ensure no manual tag pushed; check `semantic-release` job condition |
| CHANGELOG.md not updated after semantic release | Check `semantic-release` job step "Update CHANGELOG.md after semantic release" |

## Manual Operations

```bash
# View pending entries
ls CHANGELOG/ENTRIES/

# View main changelog
cat CHANGELOG.md

# Manually trigger version changelog (after tag)
TAG_NAME=v0.7.0 bash .github/scripts/generate-version-changelog.sh

# Regenerate all version changelogs
for tag in $(git tag --sort=version:refname | grep '^v'); do
  TAG_NAME=$tag bash .github/scripts/generate-version-changelog.sh
done

# Update main changelog for a release
TAG_NAME=v0.7.0 bash .github/scripts/update-changelog-for-release.sh
```

## Configuration Files

| File | Purpose |
|------|---------|
| `.github/workflows/changelog-generator.yml` | Main workflow |
| `.releaserc.json` | Semantic-release config |
| `package.json` | npm deps |
| `.github/scripts/*.sh` | Generator scripts |
| `.github/workflows/ci.yml` | CI with validation |

---

*Document Version: 2.0*
*Last Updated: 2026-12-07*
*Next Review: 2025-06-07*