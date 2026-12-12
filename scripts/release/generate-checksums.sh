#!/usr/bin/env bash
# Generate SHA256 checksums for all release artifacts
# Usage: ./scripts/generate-checksums.sh <artifact_dir>

set -euo pipefail

ARTIFACT_DIR="${1:-dist}"

echo "🔐 Generating SHA256 checksums in $ARTIFACT_DIR"

cd "$ARTIFACT_DIR"

# Generate SHA256SUMS
sha256sum * > SHA256SUMS.txt

# Also generate SHA512SUMS for extra security
sha512sum * > SHA512SUMS.txt

# Verify they were created
cat SHA256SUMS.txt

echo "✅ Checksums generated"