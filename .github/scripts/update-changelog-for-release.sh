#!/usr/bin/env bash
# Update main CHANGELOG.md with new version entry after release publish
# Called after semantic-release or manual tag publish

set -euo pipefail

TAG_NAME="${TAG_NAME:-${1:-}}"
if [[ -z "$TAG_NAME" ]]; then
  echo "Error: TAG_NAME not set"
  exit 1
fi

VERSION="${TAG_NAME#v}"
CHANGELOG_FILE="CHANGELOG.md"
VERSIONS_DIR="CHANGELOG/versions"
VERSION_FILE="${VERSIONS_DIR}/${TAG_NAME}.md"
PREVIOUS_TAG=$(git tag --sort=-version:refname | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' | grep -A1 "^${TAG_NAME}$" | tail -1 || echo "")

# Get commit count
if [[ -n "$PREVIOUS_TAG" ]]; then
  COMMIT_COUNT=$(git log --oneline --no-merges "${PREVIOUS_TAG}..${TAG_NAME}" 2>/dev/null | grep -c '^' || echo 0)
else
  COMMIT_COUNT=$(git log --oneline --no-merges "${TAG_NAME}" 2>/dev/null | grep -c '^' || echo 0)
fi

# Get release date
RELEASE_DATE=$(git log -1 --format="%ci" "${TAG_NAME}" 2>/dev/null | cut -d' ' -f1 || date -u +"%Y-%m-%d")

# Read feature/fix counts from version changelog
if [[ -f "$VERSION_FILE" ]]; then
  FEATURE_COUNT=$(grep -c '^### Features' "$VERSION_FILE" && grep -A 100 '^### Features' "$VERSION_FILE" | grep -c '^- ' || echo 0)
  FIX_COUNT=$(grep -c '^### Bug Fixes' "$VERSION_FILE" && grep -A 100 '^### Bug Fixes' "$VERSION_FILE" | grep -c '^- ' || echo 0)
  BREAKING_COUNT=$(grep -c '^### Breaking Changes' "$VERSION_FILE" && grep -A 100 '^### Breaking Changes' "$VERSION_FILE" | grep -c '^- ' || echo 0)
else
  FEATURE_COUNT=$(git log --oneline --no-merges "${PREVIOUS_TAG}..${TAG_NAME}" 2>/dev/null | grep -c '^feat' || echo 0)
  FIX_COUNT=$(git log --oneline --no-merges "${PREVIOUS_TAG}..${TAG_NAME}" 2>/dev/null | grep -c '^fix' || echo 0)
  BREAKING_COUNT=$(git log --oneline --no-merges "${PREVIOUS_TAG}..${TAG_NAME}" 2>/dev/null | grep -c 'BREAKING\|!' || echo 0)
fi

# Build summary line for main CHANGELOG.md
SUMMARY_PARTS=()
[[ "$FEATURE_COUNT" -gt 0 ]] && SUMMARY_PARTS+=("${FEATURE_COUNT} features")
[[ "$FIX_COUNT" -gt 0 ]] && SUMMARY_PARTS+=("${FIX_COUNT} fixes")
[[ "$BREAKING_COUNT" -gt 0 ]] && SUMMARY_PARTS+=("${BREAKING_COUNT} breaking")

SUMMARY_LINE="- **${TAG_NAME}** (${RELEASE_DATE}): $(IFS=', '; echo "${SUMMARY_PARTS[*]}") — ${COMMIT_COUNT} commits"

# Read existing changelog
if [[ -f "CHANGELOG.md" ]]; then
  EXISTING_CONTENT=$(cat CHANGELOG.md)
else
  EXISTING_CONTENT="# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
"
fi

# Check if version already exists in CHANGELOG.md
if echo "$EXISTING_CONTENT" | grep -q "^## ${TAG_NAME}"; then
  echo "Version ${TAG_NAME} already in CHANGELOG.md, skipping"
  exit 0
fi

# Insert after "## Unreleased" or at top after header
if echo "$EXISTING_CONTENT" | grep -q "^## Unreleased"; then
  NEW_CONTENT=$(echo "$EXISTING_CONTENT" | awk -v summary="$SUMMARY_LINE" -v tag="$TAG_NAME" -v date="$RELEASE_DATE" '
    /^## Unreleased/ { print; print ""; print summary; print ""; print "## " tag " (" date ")"; print ""; print "[Full changelog](CHANGELOG/versions/" tag ".md)"; print ""; next }
    { print }
  ')
else
  NEW_CONTENT=$(echo "$EXISTING_CONTENT" | awk -v summary="$SUMMARY_LINE" -v tag="$TAG_NAME" -v date="$RELEASE_DATE" '
    NR==1 { print; print ""; print "## Unreleased"; print ""; print summary; print ""; print "## " tag " (" date ")"; print ""; print "[Full changelog](CHANGELOG/versions/" tag ".md)"; print ""; next }
    { print }
  ')
fi

# Write updated changelog
echo "$NEW_CONTENT" > CHANGELOG.md

# Commit the updated changelog
git config user.name "github-actions[bot]"
git config user.email "41898282+github-actions[bot]@users.noreply.github.com"
git add CHANGELOG.md
git commit -m "chore: add ${TAG_NAME} to changelog [skip ci]" || true
git push origin HEAD:main || true

echo "Updated CHANGELOG.md with ${TAG_NAME}"