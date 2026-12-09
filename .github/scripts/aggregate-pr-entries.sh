#!/usr/bin/env bash
# Aggregate PR entry into main CHANGELOG.md on PR merge
# Called when PR is merged to main

set -euo pipefail

PR_NUMBER="${PR_NUMBER:-${1:-}}"

if [[ -z "$PR_NUMBER" ]]; then
  echo "Error: PR_NUMBER not set"
  exit 1
fi

ENTRY_DIR="CHANGELOG/ENTRIES"
ENTRY_FILE="${ENTRY_DIR}/PR-${PR_NUMBER}.md"
CHANGELOG_FILE="CHANGELOG.md"
ARCHIVE_DIR="CHANGELOG/ARCHIVE"

if [[ ! -f "$ENTRY_FILE" ]]; then
  echo "Warning: PR entry file not found: $ENTRY_FILE"
  exit 0
fi

# Extract metadata from entry
PR_TYPE=$(grep '^pr_type:' "$ENTRY_FILE" | cut -d' ' -f2- | tr -d '"')
PR_TITLE=$(grep '^pr_title:' "$ENTRY_FILE" | cut -d' ' -f2- | tr -d '"')
PR_AUTHOR=$(grep '^pr_author:' "$ENTRY_FILE" | cut -d' ' -f2)
HAS_BREAKING=$(grep '^has_breaking:' "$ENTRY_FILE" | cut -d' ' -f2)

# Create summary line for main CHANGELOG.md
SUMMARY_LINE="- **PR #${PR_NUMBER}** (${PR_TYPE}): ${PR_TITLE} (@${PR_AUTHOR})"

# Read existing changelog
if [[ -f "$CHANGELOG_FILE" ]]; then
  EXISTING_CONTENT=$(cat "$CHANGELOG_FILE")
else
  EXISTING_CONTENT="# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
"
fi

# Insert after "## Unreleased" or at top after header
if echo "$EXISTING_CONTENT" | grep -q "^## Unreleased"; then
  NEW_CONTENT=$(echo "$EXISTING_CONTENT" | awk -v summary="$SUMMARY_LINE" '
    /^## Unreleased/ { print; print ""; print summary; next }
    { print }
  ')
else
  NEW_CONTENT=$(echo "$EXISTING_CONTENT" | awk -v summary="$SUMMARY_LINE" '
    NR==1 { print; print ""; print "## Unreleased"; print ""; print summary; next }
    { print }
  ')
fi

# Write updated changelog
echo "$NEW_CONTENT" > "$CHANGELOG_FILE"

# Archive the full PR entry
mkdir -p "$ARCHIVE_DIR"
ARCHIVE_FILE="${ARCHIVE_DIR}/$(date -u +"%Y-%m-%d")-merged-entries.md"
{
  echo ""
  echo "---"
  echo ""
  cat "$ENTRY_FILE"
} >> "$ARCHIVE_FILE"

# Remove the PR entry file
rm -f "$ENTRY_FILE"

# Commit the updated changelog
git config user.name "github-actions[bot]"
git config user.email "41898282+github-actions[bot]@users.noreply.github.com"
git add "$CHANGELOG_FILE" "$ARCHIVE_FILE"
git commit -m "chore: update changelog for PR #${PR_NUMBER} [skip ci]" || true
git push origin HEAD:main || true

echo "Aggregated PR #${PR_NUMBER} into main changelog"