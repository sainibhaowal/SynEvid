# GitHub Actions Changelog System - Technical Reference

## Workflow Overview

The changelog system consists of 4 coordinated jobs in `.github/workflows/changelog-generator.yml`:

```
┌─────────────────────────────────────────────────────────────────────┐
│                         changelog-generator.yml                     │
├─────────────────────────────────────────────────────────────────────┤
│  collect-changes          │  Runs on: PR opened/sync, push (non-main)│
│  ─────────────────────────┼──────────────────────────────────────── │
│  • Creates PR entry file  │  Outputs: pr_number, is_tag, tag_name   │
│  ─────────────────────────┼──────────────────────────────────────── │
│  aggregate-on-merge       │  Runs on: PR merged to main             │
│  (needs: collect-changes) │  Input: PR_NUMBER from needs            │
│  • Updates CHANGELOG.md   │                                          │
│  • Archives full entry    │                                          │
│  ─────────────────────────┼──────────────────────────────────────── │
│  generate-version-changelog│ Runs on: tag push (v*)                 │
│  (needs: collect-changes) │  Input: TAG_NAME from needs             │
│  • Creates version file   │  Outputs: version changelog file        │
│  • Creates GitHub Release │                                          │
│  ─────────────────────────┼──────────────────────────────────────── │
│  semantic-release         │ Runs on: merge to main, NO tag          │
│  (needs: collect-changes) │  Auto-tags + releases                   │
└─────────────────────────────────────────────────────────────────────┘
```

## Job Details

### collect-changes
**Triggers:** `pull_request` (opened, synchronize, reopened), `push` (branches except main)

**Steps:**
1. Checkout with `fetch-depth: 0` (needed for commit range)
2. Detect if push is a tag (`refs/tags/v*`)
3. Get PR number (if PR event)
4. Run `generate-pr-entry.sh` with PR metadata as env vars

**Outputs:**
- `pr_number` - PR number (or empty)
- `is_tag` - "true"/"false"
- `tag_name` - Tag name if tag push

### aggregate-on-merge
**Triggers:** `pull_request` closed with `merged == true` and `base.ref == main`
**Needs:** `collect-changes`

**Steps:**
1. Checkout with `fetch-depth: 0`
2. Run `aggregate-pr-entries.sh` with `PR_NUMBER`
3. Script:
   - Reads `CHANGELOG/ENTRIES/PR-<num>.md`
   - Appends one-line summary to `CHANGELOG.md` under `## Unreleased`
   - Archives full entry to `CHANGELOG/ARCHIVE/YYYY-MM-DD-merged-entries.md`
   - Deletes `CHANGELOG/ENTRIES/PR-<num>.md`
   - Commits and pushes updated `CHANGELOG.md`

### generate-version-changelog
**Triggers:** Push tag matching `v*`
**Needs:** `collect-changes` (for `tag_name` output)

**Steps:**
1. Checkout with `fetch-depth: 0`
2. Run `generate-version-changelog.sh` with `TAG_NAME`
3. Script:
   - Finds previous tag (`git tag --sort=-version:refname`)
   - Gets commit range `PREVIOUS_TAG..TAG_NAME`
   - Categorizes all commits
   - Reads archived PR entries for metadata
   - Creates `CHANGELOG/versions/vX.Y.Z.md`
3. Creates GitHub Release via `softprops/action-gh-release@v2` with `body_path` pointing to version file

### semantic-release
**Triggers:** PR merged to main, NOT a tag push
**Needs:** `collect-changes` (for `is_tag` output)

**Steps:**
1. Checkout with `fetch-depth: 0`
2. Install Node.js 22 + npm deps
3. Run `npx semantic-release` with `.releaserc.json` config

## Script Details

### generate-pr-entry.sh
**Inputs (env vars):**
- `PR_NUMBER`, `PR_TITLE`, `PR_BODY`, `PR_AUTHOR`
- `BASE_SHA`, `HEAD_SHA`

**Logic:**
1. Gets commits: `git log --oneline --no-merges BASE_SHA..HEAD_SHA`
2. Categorizes each commit by prefix:
   - `feat*` → Features
   - `fix*` → Bug Fixes
   - `docs*` → Documentation
   - `refactor*` → Refactoring
   - `test*` → Tests
   - `chore*|build*|ci*` → Chores
   - `BREAKING*|!*` → Breaking Changes
3. Determines PR type from title/commits
4. Writes `CHANGELOG/ENTRIES/PR-<num>.md` with YAML frontmatter + markdown

### aggregate-pr-entries.sh
**Inputs (env var):** `PR_NUMBER`

**Logic:**
1. Reads `CHANGELOG/ENTRIES/PR-<num>.md`
2. Extracts: `pr_type`, `pr_title`, `pr_author`, `has_breaking`
3. Creates summary: `- **PR #N** (Type): Title (@author)`
4. Inserts after `## Unreleased` in `CHANGELOG.md`
5. Appends full entry to `CHANGELOG/ARCHIVE/YYYY-MM-DD-merged-entries.md`
6. Deletes `CHANGELOG/ENTRIES/PR-<num>.md`
7. Commits and pushes

### generate-version-changelog.sh
**Inputs (env var):** `TAG_NAME` (e.g., `v0.7.0`)

**Logic:**
1. Extracts version: `VERSION=${TAG_NAME#v}`
2. Finds previous tag: `git tag --sort=-version:refname | grep -A1 "^TAG_NAME$" | tail -1`
3. Gets commit range: `PREVIOUS_TAG..TAG_NAME`
3. Categorizes all commits in range (same logic as PR entry)
4. Reads all `CHANGELOG/ARCHIVE/*.md` for PR metadata
5. Builds `CHANGELOG/versions/vX.Y.Z.md` with:
   - Highlights (counts per category)
   - Detailed sections per category
   - PR metadata table
   - Full commit list
   - Release metadata

## Configuration Files

### .releaserc.json
Controls `semantic-release` behavior:
- `commitAnalyzer`: conventionalcommits preset with custom release rules
- `releaseNotesGenerator`: grouped by type, sorted
- `changelog`: updates `CHANGELOG.md` (but we use our own version files)
- `github`: creates release with `CHANGELOG/versions/vX.Y.Z.md` as body
- `git`: commit message format for release commits

### package.json
```json
{
  "devDependencies": {
    "@semantic-release/changelog": "^6.0.3",
    "@semantic-release/commit-analyzer": "^12.0.0",
    "@semantic-release/github": "^10.0.3",
    "@semantic-release/git": "^10.0.1",
    "@semantic-release/release-notes-generator": "^13.0.0",
    "semantic-release": "^24.0.0"
  },
  "release": { "branches": ["main"] }
}
```

## Permissions Required

```yaml
permissions:
  contents: write      # Push commits, create tags, create releases
  pull-requests: write # Read/update PR metadata
  issues: write        # For semantic-release issue comments
```

## File Paths Summary

| Path | Purpose | Lifecycle |
|------|---------|-----------|
| `CHANGELOG/ENTRIES/PR-<num>.md` | Temp PR entry | Created on PR, deleted on merge |
| `CHANGELOG/ARCHIVE/YYYY-MM-DD-merged-entries.md` | Permanent archive | Append-only |
| `CHANGELOG.md` | Main aggregated changelog | Updated on each merge |
| `CHANGELOG/versions/vX.Y.Z.md` | Version-specific changelog | Created on tag, never modified |
| `.github/scripts/*.sh` | Generator scripts | Static, versioned |

## Customization Points

### Change Commit Categorization
Edit categorization logic in:
- `.github/scripts/generate-pr-entry.sh` (lines 40-65)
- `.github/scripts/generate-version-changelog.sh` (lines 45-75)

### Add New Changelog Sections
1. Add array in script
2. Add `write_section` call in output section
3. Update frontmatter parsing if needed

### Change Release Rules
Edit `.releaserc.json`:
```json
"commitAnalyzer": {
  "releaseRules": [
    {"type": "feat", "release": "minor"},
    {"type": "fix", "release": "patch"},
    {"breaking": true, "release": "major"}
  ]
}
```

### Change Changelog Format
Edit `generate-version-changelog.sh` output template (lines 100-180)

## Debugging

### View Workflow Logs
```bash
# In GitHub Actions UI, click workflow run
# Expand job → expand step → view log
```

### Test Scripts Locally
```bash
# PR entry
PR_NUMBER=123 PR_TITLE="feat: test" PR_AUTHOR="user" BASE_SHA=abc HEAD_SHA=def \
  bash .github/scripts/generate-pr-entry.sh

# Version changelog
TAG_NAME=v0.7.0 bash .github/scripts/generate-version-changelog.sh
```

### Force Re-run
```bash
# Re-run specific job from GitHub Actions UI
# Or push empty commit: git commit --allow-empty -m "ci: retrigger" && git push
```