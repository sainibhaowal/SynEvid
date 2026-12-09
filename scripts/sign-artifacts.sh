#!/usr/bin/env bash
# Sign release artifacts with cosign (keyless signing via OIDC)
# Usage: ./scripts/sign-artifacts.sh <artifact_dir>

set -euo pipefail

ARTIFACT_DIR="${1:-dist}"

echo "🔏 Signing artifacts in $ARTIFACT_DIR with cosign"

cd "$ARTIFACT_DIR"

# Install cosign if not present
if ! command -v cosign &> /dev/null; then
  echo "Installing cosign..."
  # Install via Go
  go install github.com/sigstore/cosign/v2/cmd/cosign@latest
  export PATH=$PATH:$(go env GOPATH)/bin
fi

# Sign each artifact (blob signing for binaries/archives)
for artifact in *; do
  if [[ -f "$artifact" && "$artifact" != *.sig && "$artifact" != *.txt && "$artifact" != *.json ]]; then
    echo "Signing $artifact..."
    cosign sign-blob --yes --output-signature "${artifact}.sig" "$artifact"
  fi
done

# Verify signatures
echo "Verifying signatures..."
for sig in *.sig; do
  if [[ -f "$sig" ]]; then
    artifact="${sig%.sig}"
    echo "Verifying $artifact..."
    cosign verify-blob --signature "$sig" "$artifact"
  fi
done

echo "✅ All artifacts signed and verified"
ls -la *.sig