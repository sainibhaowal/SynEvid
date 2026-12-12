#!/usr/bin/env bash
# Sign release artifacts with cosign keyless (Sigstore/Fulcio via GitHub OIDC)
# Produces <artifact>.sig + <artifact>.sigstore bundle for each payload file.
# Usage: ./scripts/sign-artifacts.sh <artifact_dir>

set -euo pipefail

ARTIFACT_DIR="${1:-dist}"
COSIGN_VERSION="${COSIGN_VERSION:-v2.4.1}"

echo "Signing artifacts in $ARTIFACT_DIR with cosign (keyless)"

# Install cosign: prefer the prebuilt binary, fall back to go install
if ! command -v cosign >/dev/null 2>&1; then
  echo "Installing cosign ${COSIGN_VERSION}..."
  ARCH="$(uname -m)"
  case "$ARCH" in
    x86_64|amd64)  COSIGN_ARCH=amd64 ;;
    aarch64|arm64) COSIGN_ARCH=arm64 ;;
    *) echo "Unsupported arch for cosign: $ARCH"; exit 1 ;;
  esac
  if command -v curl >/dev/null 2>&1; then
    curl -sSfL "https://github.com/sigstore/cosign/releases/download/${COSIGN_VERSION}/cosign-linux-${COSIGN_ARCH}" -o /tmp/cosign
    if sudo -n true 2>/dev/null; then
      sudo install -m 0755 /tmp/cosign /usr/local/bin/cosign
    else
      mkdir -p "$HOME/.local/bin"
      install -m 0755 /tmp/cosign "$HOME/.local/bin/cosign"
      export PATH="$HOME/.local/bin:$PATH"
    fi
  else
    go install "github.com/sigstore/cosign/v2/cmd/cosign@${COSIGN_VERSION}"
    export PATH="$PATH:$(go env GOPATH)/bin"
  fi
fi
cosign version | head -3

cd "$ARTIFACT_DIR"

# Expected identity on the Fulcio certificate (GitHub Actions OIDC subject)
if [ -n "${GITHUB_REPOSITORY:-}" ]; then
  COSIGN_IDENTITY_REGEXP="^https://github.com/${GITHUB_REPOSITORY}/"
else
  COSIGN_IDENTITY_REGEXP=".*"
fi

is_payload() {
  local f="$1"
  [[ -f "$f" ]] || return 1
  case "$f" in
    *.sig|*.sigstore|*.txt|*.json) return 1 ;;
  esac
  return 0
}

# Sign each payload artifact (blob signing; .sig + .sigstore bundle)
for artifact in *; do
  is_payload "$artifact" || continue
  echo "Signing $artifact..."
  cosign sign-blob --yes \
    --output-signature "${artifact}.sig" \
    --bundle "${artifact}.sigstore" \
    "$artifact"
done

# Verify signatures against the Fulcio cert inside each bundle
echo "Verifying signatures..."
for bundle in *.sigstore; do
  [[ -f "$bundle" ]] || continue
  artifact="${bundle%.sigstore}"
  echo "Verifying $artifact..."
  cosign verify-blob --bundle "$bundle" \
    --certificate-identity-regexp "$COSIGN_IDENTITY_REGEXP" \
    --certificate-oidc-issuer "https://token.actions.githubusercontent.com" \
    "$artifact"
done

echo "All artifacts signed and verified"
ls -la *.sig *.sigstore
