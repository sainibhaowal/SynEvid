#!/usr/bin/env bash
# Generate CycloneDX SBOM for all release artifacts
# Usage: ./scripts/generate-sbom.sh <tag> <artifact_dir>

set -euo pipefail

TAG="${1:-}"
ARTIFACT_DIR="${2:-dist}"

if [[ -z "$TAG" ]]; then
  echo "Usage: $0 <tag> [artifact_dir]"
  exit 1
fi

echo "📦 Generating SBOM for tag: $TAG"

# Install cargo-cyclonedx if not present
if ! command -v cargo-cyclonedx &> /dev/null; then
  echo "Installing cargo-cyclonedx..."
  cargo install cargo-cyclonedx --locked
fi

# Generate SBOM for the workspace
cargo cyclonedx -o "${ARTIFACT_DIR}/sbom-${TAG}.json" --format json

# Also generate SPDX format
cargo cyclonedx -o "${ARTIFACT_DIR}/sbom-${TAG}.spdx.json" --format spdx

# Generate SBOM for each platform artifact
for artifact in "${ARTIFACT_DIR}"/*; do
  if [[ -f "$artifact" ]]; then
    base=$(basename "$artifact")
    echo "Generating SBOM for $base..."
    # Create a minimal SBOM for the binary
    cat > "${ARTIFACT_DIR}/${base}.sbom.json" <<EOF
{
  "bomFormat": "CycloneDX",
  "specVersion": "1.6",
  "serialNumber": "urn:uuid:$(uuidgen)",
  "version": 1,
  "metadata": {
    "timestamp": "$(date -u +"%Y-%m-%dT%H:%M:%SZ")",
    "tools": [
      {
        "vendor": "CycloneDX",
        "name": "cargo-cyclonedx",
        "version": "$(cargo cyclonedx --version | cut -d' ' -f2)"
      }
    ],
    "component": {
      "type": "application",
      "name": "synevid",
      "version": "${TAG#v}",
      "description": "SynEvid (Code Autopsy) - Offline deterministic software verification engine",
      "publisher": "SynEvid Team",
      "licenses": [{"license": {"id": "Apache-2.0"}}],
      "hashes": [
        {
          "alg": "SHA-256",
          "content": "$(sha256sum "$artifact" | cut -d' ' -f1)"
        }
      ]
    }
  }
}
EOF
  fi
done

echo "✅ SBOM generation complete"
ls -la "${ARTIFACT_DIR}"/*.json