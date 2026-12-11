#!/usr/bin/env bash
# Generate SLSA provenance attestation for release artifacts
# Uses slsa-framework/slsa-github-generator or manual attestation

set -euo pipefail

TAG="${1:-}"
ARTIFACT_DIR="${2:-dist}"

if [[ -z "$TAG" ]]; then
  echo "Usage: $0 <tag> [artifact_dir]"
  exit 1
fi

echo "📋 Generating SLSA provenance for tag: $TAG"

cd "$ARTIFACT_DIR"

# Build provenance predicate manually (SLSA v1.0)
# This creates an in-toto attestation

cat > "provenance-${TAG}.json" <<EOF
{
  "_type": "https://in-toto.io/Statement/v1",
  "predicateType": "https://slsa.dev/provenance/v1",
  "subject": [
EOF

# Add all artifacts as subjects
first=true
for artifact in *; do
  if [[ -f "$artifact" && "$artifact" != *.sig && "$artifact" != *.txt && "$artifact" != *.json && "$artifact" != *.sbom* ]]; then
    if [[ "$first" == true ]]; then
      first=false
    else
      echo "," >> "provenance-${TAG}.json"
    fi
    sha256=$(sha256sum "$artifact" | cut -d' ' -f1)
    cat >> "provenance-${TAG}.json" <<EOF
    {
      "name": "$artifact",
      "digest": {
        "sha256": "$sha256"
      }
    }
EOF
  fi
done

cat >> "provenance-${TAG}.json" <<EOF
  ],
  "predicate": {
    "buildType": "https://github.com/sainibhaowal/SynEvid/.github/workflows/release.yml@${GITHUB_SHA:-local}",
    "builder": {
      "id": "github-actions://${GITHUB_REPOSITORY:-sainibhaowal/SynEvid}/${GITHUB_WORKFLOW:-release}/${GITHUB_RUN_ID:-local}/${GITHUB_RUN_NUMBER:-1}",
      "version": {}
    },
    "buildConfig": {
      "invocation": {
        "parameters": {
          "tag": "${TAG}",
          "workflow": "release.yml"
        },
        "environment": {}
      }
    },
    "metadata": {
      "buildInvocationId": "${GITHUB_RUN_ID:-local}",
      "buildStartedOn": "$(date -u +"%Y-%m-%dT%H:%M:%SZ")",
      "buildFinishedOn": "$(date -u +"%Y-%m-%dT%H:%M:%SZ")",
      "completeness": {
        "parameters": true,
        "environment": false,
        "materials": true
      },
      "reproducible": false
    },
    "materials": [
      {
        "uri": "git+https://github.com/sainibhaowal/SynEvid",
        "digest": {
          "sha1": "${GITHUB_SHA:-unknown}"
        }
      }
    ]
  }
}
EOF

echo "✅ Provenance generated: provenance-${TAG}.json"
cat "provenance-${TAG}.json"