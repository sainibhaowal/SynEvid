#!/usr/bin/env bash
# Run code coverage with cargo-llvm-cov
# Generates lcov, HTML, and summary reports

set -euo pipefail

echo "📊 Running code coverage with cargo-llvm-cov"

# Install cargo-llvm-cov if not present
if ! command -v cargo-llvm-cov &> /dev/null; then
  echo "Installing cargo-llvm-cov..."
  cargo install cargo-llvm-cov --locked
fi

# Clean previous coverage data
cargo llvm-cov clean --workspace

# Run coverage with all targets
cargo llvm-cov --workspace --all-targets --lcov --output-path lcov.info

# Generate HTML report
cargo llvm-cov --workspace --all-targets --html --output-dir coverage/html

# Generate summary
cargo llvm-cov --workspace --all-targets --summary-only

# Output summary for CI
echo "📊 Coverage Summary:"
cargo llvm-cov --workspace --all-targets --summary-only | tail -20

# Check minimum coverage threshold (adjust as needed)
MIN_COVERAGE=80
TOTAL_COVERAGE=$(cargo llvm-cov --workspace --all-targets --summary-only | grep -E "lines.*:" | awk '{print $2}' | sed 's/%//' | cut -d'.' -f1)

if [[ -n "$TOTAL_COVERAGE" && "$TOTAL_COVERAGE" -lt "$MIN_COVERAGE" ]]; then
  echo "❌ Coverage $TOTAL_COVERAGE% is below minimum $MIN_COVERAGE%"
  exit 1
fi

echo "✅ Coverage $TOTAL_COVERAGE% meets minimum $MIN_COVERAGE%"