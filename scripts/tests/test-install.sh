#!/usr/bin/env bash
# Phase 9: Offline Installer Self-Test
# Tests the one-line installer in a fake release environment with temp HOME

set -euo pipefail

echo "=== SynEvid Offline Installer Self-Test ==="

# Create temporary directories
TEST_HOME=$(mktemp -d)
TEST_INSTALL_DIR=$(mktemp -d)
export HOME="$TEST_HOME"
export SYNEVID_INSTALL_DIR="$TEST_INSTALL_DIR"

echo "Test HOME: $TEST_HOME"
echo "Test install dir: $TEST_INSTALL_DIR"

# Build release binaries
echo "Building release binaries..."
cargo build --release --bin autopsy-daemon --bin autopsy-cli

# Copy binaries to test install dir (simulating release artifacts)
mkdir -p "$TEST_INSTALL_DIR/bin"
cp target/release/autopsy-daemon "$TEST_INSTALL_DIR/bin/"
cp target/release/autopsy-cli "$TEST_INSTALL_DIR/bin/"

# Create fake release manifest
cat > "$TEST_INSTALL_DIR/release-manifest.json" <<EOF
{
  "version": "0.1.0-test",
  "binaries": {
    "autopsy-daemon": "bin/autopsy-daemon",
    "autopsy-cli": "bin/autopsy-cli"
  },
  "checksums": {}
}
EOF

# Generate checksums
cd "$TEST_INSTALL_DIR"
sha256sum bin/autopsy-daemon bin/autopsy-cli > release-manifest.json.sha256

# Test installer script
echo "Running installer..."
cd "$TEST_INSTALL_DIR"
bash ../install.sh --prefix "$TEST_INSTALL_DIR" --no-daemon --no-shell

# Verify installation
echo "Verifying installation..."
assert_command_exists() {
  if ! command -v "$1" >/dev/null 2>&1; then
    echo "FAIL: $1 not found in PATH"
    return 1
  fi
  echo "PASS: $1 found"
}

# Check binaries are in PATH
export PATH="$TEST_INSTALL_DIR/bin:$PATH"
assert_command_exists autopsy-daemon
assert_command_exists autopsy-cli

# Test basic CLI functionality
echo "Testing CLI..."
autopsy-cli --help >/dev/null
autopsy-daemon --help >/dev/null

# Test with a real repository
TEST_REPO=$(mktemp -d)
cd "$TEST_REPO"
git init -q
git config user.name "Test User"
git config user.email "test@test.com"
echo 'fn main() { println!("hello"); }' > main.rs
git add .
git commit -m "Initial commit" -q

echo "Testing scan..."
autopsy-cli scan "$TEST_REPO" --output json >/dev/null

echo "Testing baseline..."
autopsy-cli baseline "$TEST_REPO" --output json >/dev/null

echo "Testing verify..."
autopsy-cli verify "$TEST_REPO" --output json >/dev/null

echo "Testing impact..."
autopsy-cli impact "$TEST_REPO" --symbol main --output json >/dev/null

# Cleanup
rm -rf "$TEST_HOME" "$TEST_INSTALL_DIR" "$TEST_REPO"

echo ""
echo "=== INSTALLER TEST PASSED ==="
echo "All installation and basic functionality tests passed."