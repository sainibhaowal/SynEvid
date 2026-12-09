# SynEvid Changelog System

This directory contains the automated changelog generation system for SynEvid. The system is fully automated via GitHub Actions and follows a precise workflow from commit → PR → merge → tag → release.

## Directory Structure

```
CHANGELOG/
├── CHANGELOG.md              # Main aggregated changelog (auto-updated on merge)
├── README.md                 # This file
├── ENTRIES/                  # Temporary PR entries (auto-cleaned on merge)
│   └── PR-<number>.md        # One file per open PR
├── ARCHIVE/                  # Permanent archive of merged PR entries
│   └── YYYY-MM-DD-merged-entries.md
└── versions/                 # Version-specific changelogs (created on tag)
    └── vX.Y.Z.md
```

## How It Works

### 1. Development → PR (No Tag)

```bash
# You work normally
git commit -m "feat: add new feature"
git push origin feature-branch
# Open PR on GitHub
```

**What happens automatically:**
- CI runs `generate-pr-entry.sh`
- Creates `CHANGELOG/ENTRIES/PR-<number>.md` with:
  - Frontmatter metadata (PR number, type, author, SHAs)
  - Categorized commits: Features, Fixes, Breaking, Docs, Refactor, Tests, Chores
  - Full commit list
  - Links to PR metadata

### 2. PR Merged to Main

```bash
# Click "Merge" on GitHub (or merge via CLI)
```

**What happens automatically:**
- `aggregate-on-merge` job runs
- Reads `PR-<number>.md`
- Appends one-line summary to `CHANGELOG.md` under `## Unreleased`
- Archives full entry to `CHANGELOG/ARCHIVE/YYYY-MM-DD-merged-entries.md`
- Deletes `CHANGELOG/ENTRIES/PR-<number>.md`
- Commits updated `CHANGELOG.md` back to main

### 3. Tag Push (Manual Release)

```bash
git tag v0.7.0
git push origin v0.7.0
```

**What happens automatically:**
- `generate-version-changelog` job runs
- Creates `CHANGELOG/versions/v0.7.0.md` with:
  - Highlights summary (feature count, fix count, breaking changes)
  - Detailed sections: Breaking, Security, Features, Fixes, Improvements, Refactoring, Docs, Tests, Chores
  - All PR metadata (number, type, title, author, merge date)
  - Full commit list with SHAs
  - Release metadata (SHA, date, commit count, previous tag)
- GitHub Release created with `CHANGELOG/versions/v0.7.0.md` as body
- Artifacts built with embedded version

### 4. No Tag Push (Semantic Release)

```bash
# Just merge PRs to main, no tag
```

**What happens automatically:**
- `semantic-release` job runs after merge
- Analyzes commits since last release (conventionalcommits)
- Determines version bump: `feat`→minor, `fix`→patch, `BREAKING`→major
- Creates tag, release, and version changelog automatically
- Publishes to npm/GitHub if configured

## File Formats

### PR Entry (`CHANGELOG/ENTRIES/PR-<num>.md`)

```markdown
---
pr_number: 123
pr_title: "feat: add new feature"
pr_type: "Added"
pr_author: "username"
merged_at: "2026-12-07T10:30:00Z"
base_sha: "abc1234"
head_sha: "def5678"
has_breaking: false
---

# PR #123: feat: add new feature

**Author:** @username
**Type:** Added
**Merged:** 2026-12-07
**Commits:** 3

PR description here...

## Changes

### Features
- feat: add new feature (abc1234)

### Bug Fixes
- fix: resolve issue (def5678)

## Commits
- abc1234 feat: add new feature
- def5678 fix: resolve issue
- ghi9012 docs: update readme
```

### Version Changelog (`CHANGELOG/versions/vX.Y.Z.md`)

```markdown
# Changelog - v0.7.0 (2026-12-07)

SynEvid v0.7.0 — Release description

## Highlights
- 5 new features added
- 3 bug fixes resolved
- 1 breaking changes (see below)

## Breaking Changes
- BREAKING: removed deprecated API (abc1234)

## Features
- feat: add new feature (abc1234)

## Bug Fixes
- fix: resolve issue (def5678)

## Pull Requests
- **PR #123** (Added): feat: add new feature (@user) — 2026-12-07T10:30:00Z

## All Commits (15)
- abc1234 feat: add new feature
...

---
Release Metadata:
- Version: 0.7.0
- Tag: v0.7.0
- Date: 2026-12-07
- Commit Count: 15
- Previous Tag: v0.6.0
```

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

## Manual Operations

### View Current Unreleased Changes

```bash
# View pending entries
ls CHANGELOG/ENTRIES/

# View main changelog
cat CHANGELOG.md
```

### Manually Trigger Version Changelog

```bash
# Run locally
TAG_NAME=v0.7.0 bash .github/scripts/generate-version-changelog.sh

# Output: CHANGELOG/versions/v0.7.0.md
```

### Regenerate All Version Changelogs

```bash
# From oldest to newest tag
for tag in $(git tag --sort=version:refname | grep '^v'); do
  TAG_NAME=$tag bash .github/scripts/generate-version-changelog.sh
done
```

## Integration with Build System

The version is embedded into built artifacts:

| Artifact | Version Source |
|----------|----------------|
| Windows `.exe` | `git describe --tags` |
| Linux `.deb` / `.rpm` | `git describe --tags` |
| macOS `.dmg` / `.zip` | `git describe --tags` |
| Linux `AppImage` | `git describe --tags` |
| Docker image | `git describe --tags` |

Build scripts read `git describe --tags --always --dirty` at build time.

## Troubleshooting

### PR Entry Not Created
- Check CI logs for `collect-changes` job
- Verify PR is against `main` branch
- Check workflow permissions: `contents: write`, `pull-requests: write`

### Changelog Not Updated on Merge
- Check `aggregate-on-merge` job ran
- Verify PR was merged to `main` (not rebased)
- Check git push permissions for workflow

### Version Changelog Missing
- Verify tag format: `vX.Y.Z` (semver)
- Check `generate-version-changelog` job ran
- Check `CHANGELOG/versions/` directory permissions

### Semantic Release Not Triggering
- Ensure no tag was manually pushed for that PR
- Check `semantic-release` job condition
- Verify `@semantic-release/github` has `GITHUB_TOKEN`

## Security Notes

- All scripts run with `GITHUB_TOKEN` (scoped to repo)
- No external secrets required for basic operation
- `NPM_TOKEN` only needed for npm publishing
- GPG signing optional for tag verification

## Customization

Edit `.releaserc.json` to modify:
- Release rules (which commit types trigger what version bump)
- Changelog formatting
- GitHub release settings
- Git commit/tag message templates

Edit `.github/scripts/*.sh` to modify:
- PR entry categorization logic
- Version changelog sections
- Output formatting