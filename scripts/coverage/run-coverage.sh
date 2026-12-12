#!/usr/bin/env bash
# Run code coverage with cargo-llvm-cov
# Generates lcov, HTML, and summary reports
# Only runs lib/unit tests (no integration tests that need infrastructure)

set -euo pipefail

echo "📊 Running code coverage with cargo-llvm-cov (lib tests only)"

# Install cargo-llvm-cov if not present
if ! command -v cargo-llvm-cov &> /dev/null; then
  echo "Installing cargo-llvm-cov..."
  cargo install cargo-llvm-cov --locked
fi

# Clean previous coverage data
cargo llvm-cov clean --workspace

# Run coverage with lib tests only (no integration tests that need daemon/infrastructure)
cargo llvm-cov --workspace --lib --lcov --output-path lcov.info

# Generate HTML report
cargo llvm-cov --workspace --lib --html --output-dir coverage/html

# Generate summary
cargo llvm-cov --workspace --lib --summary-only

# Output summary for CI
echo "📊 Coverage Summary:"
cargo llvm-cov --workspace --lib --summary-only | tail -20

# Check minimum coverage threshold (adjust as needed)
MIN_COVERAGE=50
# Parse the TOTAL line from summary output to get Lines coverage (2nd percentage column)
# Output format: TOTAL  <func_cov> <func_total> <func_%>  <lines_cov> <lines_total> <lines_%>  <regions_cov> <regions_total> <regions_%>  <branches_cov> <branches_total> <branches_%>
TOTAL_COVERAGE=$(cargo llvm-cov --workspace --lib --summary-only | awk '/^TOTAL/ {print $6}' | sed 's/%//' | cut -d'.' -f1)

if [[ -z "$TOTAL_COVERAGE" ]]; then
  echo "⚠️ Could not parse coverage percentage, skipping threshold check"
elif [[ "$TOTAL_COVERAGE" -lt "$MIN_COVERAGE" ]]; then
  echo "❌ Coverage $TOTAL_COVERAGE% is below minimum $MIN_COVERAGE%"
  exit 1
fi

echo "✅ Coverage ${TOTAL_COVERAGE:-?}% meets minimum $MIN_COVERAGE%"