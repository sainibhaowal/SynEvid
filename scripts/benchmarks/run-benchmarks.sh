#!/usr/bin/env bash
# Run performance benchmarks with cargo bench
# Generates criterion reports

set -euo pipefail

echo "⚡ Running performance benchmarks with cargo bench"

# Check if benches exist
if [[ ! -d "benches" ]] && ! grep -r "#\[bench\]" --include="*.rs" . | grep -q .; then
  echo "No benchmarks found, skipping..."
  exit 0
fi

# Run benchmarks
cargo bench --workspace -- --save-baseline main

# If we have a previous baseline, compare
if cargo bench --workspace -- --baseline main 2>/dev/null; then
  echo "✅ Benchmarks completed with comparison"
else
  echo "✅ Benchmarks completed (first run, baseline saved)"
fi