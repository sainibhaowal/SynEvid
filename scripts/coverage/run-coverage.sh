#!/usr/bin/env bash
# Run code coverage with cargo-llvm-cov (Phase 9 spec §11).
#
# Thresholds: line >=95%, branch >=90% (region coverage is the documented
# proxy for branch — llvm-cov lcov export contains no BRDA branch records;
# measured 0/0 in CI artifact 2026-12-12). Override with
# MIN_LINE_COVERAGE / MIN_REGION_COVERAGE env vars.
#
# Measured baseline 2026-12-12 (CI run 48998607707, lib tests):
#   lines 63.65% (36159/56812), regions 62.39% — BELOW target.
# The CI coverage job is therefore continue-on-error until the baseline
# reaches target; this script itself exits non-zero below threshold.
# (Previous version parsed awk field $6 = lines_total count, so the 50%
# gate could never fail. TOTAL columns: 1=label, 4=func%, 7=lines%,
# 10=regions%, 13=branches%.)

set -euo pipefail

MIN_LINE_COVERAGE="${MIN_LINE_COVERAGE:-95}"
MIN_REGION_COVERAGE="${MIN_REGION_COVERAGE:-90}"

echo "📊 Running code coverage with cargo-llvm-cov (lib tests, thresholds: line >=${MIN_LINE_COVERAGE}%, regions >=${MIN_REGION_COVERAGE}%)"

if ! command -v cargo-llvm-cov &> /dev/null; then
  echo "Installing cargo-llvm-cov..."
  cargo install cargo-llvm-cov --locked
fi

cargo llvm-cov clean --workspace
# --all-targets, not --lib: lib-only measurement reports 0% for files only
# exercised by integration tests (e.g. openapi_diff, toolspec, daemon
# client paths) and understates true coverage (measured 2026-12-13:
# autopsy-test-impact 0% lib-only vs 91% all-targets).
cargo llvm-cov --workspace --all-targets --lcov --output-path lcov.info
cargo llvm-cov --workspace --all-targets --html --output-dir coverage/html

SUMMARY=$(cargo llvm-cov --workspace --all-targets --summary-only)
echo "📊 Coverage Summary:"
echo "$SUMMARY" | tail -20

TOTAL_LINE=$(echo "$SUMMARY" | awk '/^TOTAL/ {print $7}' | sed 's/%//' | cut -d'.' -f1)
TOTAL_REGION=$(echo "$SUMMARY" | awk '/^TOTAL/ {print $10}' | sed 's/%//' | cut -d'.' -f1)

if [[ -z "$TOTAL_LINE" || -z "$TOTAL_REGION" ]]; then
  echo "❌ Could not parse coverage percentages from TOTAL line"
  exit 1
fi

if [[ "$TOTAL_LINE" -lt "$MIN_LINE_COVERAGE" ]]; then
  echo "❌ Line coverage ${TOTAL_LINE}% is below minimum ${MIN_LINE_COVERAGE}% (spec §11)"
  exit 1
fi
if [[ "$TOTAL_REGION" -lt "$MIN_REGION_COVERAGE" ]]; then
  echo "❌ Region (branch proxy) coverage ${TOTAL_REGION}% is below minimum ${MIN_REGION_COVERAGE}% (spec §11)"
  exit 1
fi

echo "✅ Line ${TOTAL_LINE}% >= ${MIN_LINE_COVERAGE}%, regions ${TOTAL_REGION}% >= ${MIN_REGION_COVERAGE}%"
