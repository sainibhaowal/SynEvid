#!/usr/bin/env bash
# Phase 12 (P12-07) — Safe rollback guidance and fenced maintainer release destruction.
#
# Default mode is READ-ONLY and prints user rollback instructions (back up .autopsy,
# pin previous release tag). Deleting a published GitHub Release and git tag is a
# destructive maintainer operation and now requires explicit confirmation flags:
#
#   ./scripts/release/release-rollback.sh <tag>                                     # safe guidance only
#   ./scripts/release/release-rollback.sh <tag> --destroy-release --confirm-tag <tag>

set -euo pipefail

TAG="${1:-}"
MODE="${2:-}"
CONFIRM_FLAG="${3:-}"
CONFIRM_TAG="${4:-}"

if [[ -z "$TAG" ]]; then
  echo "Usage: $0 <tag> [--destroy-release --confirm-tag <tag>]"
  exit 1
fi

if [[ "$MODE" != "--destroy-release" ]]; then
  echo "=== SynEvid Safe User Rollback Guide ($TAG) ==="
  echo "1. Back up repository state first:  cp -r .autopsy .autopsy.backup"
  echo "2. Reinstall a previous release tag (replace <prev-tag>, e.g. v0.8.0):"
  echo "     curl -fsSL https://raw.githubusercontent.com/sainibhaowal/SynEvid/<prev-tag>/scripts/install/install.sh | bash"
  echo "   Or download the previous archive from:"
  echo "     https://github.com/sainibhaowal/SynEvid/releases"
  echo "3. Note: downgrading onto a newer DB schema is safely refused with ERR-STORAGE-DOWNGRADE."
  echo "   Your repositories and .autopsy data are NEVER deleted by uninstall or rollback."
  echo ""
  echo "Maintainer-only destructive deletion of a published tag/release requires:"
  echo "  $0 $TAG --destroy-release --confirm-tag $TAG"
  exit 0
fi

if [[ "$CONFIRM_FLAG" != "--confirm-tag" || "$CONFIRM_TAG" != "$TAG" ]]; then
  echo "ERROR: Refusing destructive release deletion without exact --confirm-tag $TAG"
  exit 2
fi

echo "DESTROYING published release and tag: $TAG"
echo "Deleting GitHub release..."
gh release delete "$TAG" --yes --cleanup-tag || true

echo "Deleting tag locally and remotely..."
git tag -d "$TAG" || true
git push origin --delete "$TAG" || true

echo "Removing local dist/ artifacts..."
rm -rf dist/ || true

echo "Done destroying $TAG. Note: CHANGELOG.md is left untouched for manual review."
