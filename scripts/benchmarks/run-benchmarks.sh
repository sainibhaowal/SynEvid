#!/usr/bin/env bash
# Run performance benchmarks with cargo bench (Criterion).
# Bench targets live in crates/*/benches/*.rs and register via the
# criterion_group!/criterion_main! macros (harness = false), so detection
# looks for those — the previous guard only checked a repo-root benches/
# dir and #[bench] attributes, which never matched Criterion benches and
# made the CI benchmarks job a silent no-op.

set -euo pipefail

echo "Running performance benchmarks with cargo bench"

# Detect Criterion bench targets anywhere under crates/*/benches/*.rs.
bench_targets=()
for bench_file in crates/*/benches/*.rs; do
  [[ -e "$bench_file" ]] || continue
  crate_dir="$(dirname "$(dirname "$bench_file")")"
  pkg="$(grep -m1 '^name' "$crate_dir/Cargo.toml" | awk -F'"' '{print $2}')"
  bench_name="$(basename "$bench_file" .rs)"
  bench_targets+=("$pkg:$bench_name")
  echo "Found bench target: $pkg --bench $bench_name ($bench_file)"
done

if [[ ${#bench_targets[@]} -eq 0 ]]; then
  echo "No benchmarks found, skipping..."
  exit 0
fi

# Run each bench target explicitly: `cargo bench --workspace` (and even
# `-p <pkg>`) also runs libtest lib binaries, which reject Criterion flags
# (--save-baseline) with "Unrecognized option".
for target in "${bench_targets[@]}"; do
  pkg="${target%%:*}"
  bench_name="${target##*:}"
  cargo bench -p "$pkg" --bench "$bench_name" -- --save-baseline main
done

echo "Benchmarks completed (baseline 'main' saved)"
