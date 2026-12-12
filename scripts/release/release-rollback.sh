#!/usr/bin/env bash
# Rollback a failed release
# Usage: ./scripts/release-rollback.sh <tag>

set -euo pipefail

TAG="${1:-}"

if [[ -z "$TAG" ]]; then
  echo "Usage: $0 <tag>"
  exit 1
fi

echo "🔄 Rolling back release: $TAG"

# Delete the GitHub release
echo "Deleting GitHub release..."
gh release delete "$TAG" --yes --cleanup-tag || true

# Delete the tag locally and remotely
echo "Deleting tag..."
git tag -d "$TAG" || true
git push origin --delete "$TAG" || true

# Delete local dist artifacts
rm -rf dist/ || true

# Restore CHANGELOG.md to previous state
echo "Restoring CHANGELOG.md..."
git checkout HEAD~1 -- CHANGELOG.md || true

echo "✅ Rollback complete for $TAG"
echo "Note: You may need to manually verify CHANGELOG.md state"