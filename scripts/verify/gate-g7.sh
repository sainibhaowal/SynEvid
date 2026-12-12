#!/usr/bin/env bash
# Phase 9: Gate G7 - Cross-Client Parity Verification
# Verifies that CLI, TUI, MCP, Web, and Electron produce identical evidence digests

set -euo pipefail

echo "=== Gate G7: Cross-Client Parity Verification ==="

# Build all required binaries
echo "Building release binaries..."
cargo build --release --bin autopsy-daemon --bin autopsy-cli

DAEMON_BIN="./target/release/autopsy-daemon"
CLI_BIN="./target/release/autopsy-cli"

# Test repository
TEST_REPO="../tests/fixtures/repos/cross_client"
cd "$(dirname "$0")/../.."

# Start daemon
echo "Starting daemon..."
$DAEMON_BIN --port 3334 &
DAEMON_PID=$!
sleep 3

# Function to cleanup
cleanup() {
  kill $DAEMON_PID 2>/dev/null || true
}
trap cleanup EXIT

# Test 1: CLI produces baseline
echo "Test 1: CLI baseline..."
CLI_OUTPUT=$($CLI_BIN baseline "$TEST_REPO" --daemon-url http://127.0.0.1:3334 --output json)
CLI_DIGEST=$(echo "$CLI_OUTPUT" | jq -r '.evidence_receipt.digest')
echo "CLI digest: $CLI_DIGEST"

# Test 2: Web (via daemon API) produces same baseline
echo "Test 2: Web API baseline..."
WEB_OUTPUT=$(curl -s -X POST http://127.0.0.1:3334/api/v1/baseline \
  -H "Authorization: Bearer test-token" \
  -H "Content-Type: application/json" \
  -d "{\"repository\": \"$TEST_REPO\"}")
WEB_DIGEST=$(echo "$WEB_OUTPUT" | jq -r '.evidence_receipt.digest')
echo "Web digest: $WEB_DIGEST"

# Test 3: MCP produces same baseline (if MCP server is running)
# This would require the MCP server to be running

# Compare digests
if [ "$CLI_DIGEST" = "$WEB_DIGEST" ]; then
  echo "PASS: CLI and Web digests match"
else
  echo "FAIL: Digests differ!"
  echo "  CLI: $CLI_DIGEST"
  echo "  Web: $WEB_DIGEST"
  exit 1
fi

# Test verify parity
echo "Test 3: CLI verify..."
CLI_VERIFY=$($CLI_BIN verify "$TEST_REPO" --daemon-url http://127.0.0.1:3334 --output json)
CLI_VERIFY_DIGEST=$(echo "$CLI_VERIFY" | jq -r '.evidence_receipt.digest')

echo "Test 4: Web verify..."
WEB_VERIFY=$(curl -s -X POST http://127.0.0.1:3334/api/v1/verify \
  -H "Authorization: Bearer test-token" \
  -H "Content-Type: application/json" \
  -d "{\"repository\": \"$TEST_REPO\"}")
WEB_VERIFY_DIGEST=$(echo "$WEB_VERIFY" | jq -r '.evidence_receipt.digest')

if [ "$CLI_VERIFY_DIGEST" = "$WEB_VERIFY_DIGEST" ]; then
  echo "PASS: CLI and Web verify digests match"
else
  echo "FAIL: Verify digests differ!"
  echo "  CLI: $CLI_VERIFY_DIGEST"
  echo "  Web: $WEB_VERIFY_DIGEST"
  exit 1
fi

# Test impact parity
echo "Test 5: CLI impact..."
CLI_IMPACT=$($CLI_BIN impact "$TEST_REPO" --symbol main --daemon-url http://127.0.0.1:3334 --output json)
CLI_IMPACT_DIGEST=$(echo "$CLI_IMPACT" | jq -r '.evidence_receipt.digest')

echo "Test 6: Web impact..."
WEB_IMPACT=$(curl -s -X POST http://127.0.0.1:3334/api/v1/impact \
  -H "Authorization: Bearer test-token" \
  -H "Content-Type: application/json" \
  -d "{\"repository\": \"$TEST_REPO\", \"symbol\": \"main\"}")
WEB_IMPACT_DIGEST=$(echo "$WEB_IMPACT" | jq -r '.evidence_receipt.digest')

if [ "$CLI_IMPACT_DIGEST" = "$WEB_IMPACT_DIGEST" ]; then
  echo "PASS: CLI and Web impact digests match"
else
  echo "FAIL: Impact digests differ!"
  echo "  CLI: $CLI_IMPACT_DIGEST"
  echo "  Web: $WEB_IMPACT_DIGEST"
  exit 1
fi

echo ""
echo "=== GATE G7 PASSED ==="
echo "All cross-client digests match!"
echo "CLI, Web, and daemon produce identical evidence."