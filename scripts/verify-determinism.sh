#!/usr/bin/env bash
set -euo pipefail

export TMPDIR="${TMPDIR:-/tmp}"
mkdir -p "${TMPDIR}"

echo "Executing 100-run snapshot determinism invariant verification..."
cargo test -p autopsy-repo -- test_compute_snapshot_id_golden_100_runs -- --nocapture
cargo test -p autopsy-test-impact -- test_e2e_snapshot_id_100_runs_determinism -- --nocapture
SYNEVID_FULL_HISTORY_DETERMINISM=1 cargo test -p autopsy-cli --test step44_cli_extensions gate_a_history_report_is_byte_identical_across_one_hundred_runs -- --exact --nocapture

echo "Determinism verification PASSED: 100/100 runs produced byte-identical digests."