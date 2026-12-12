//! Cross-process digest parity (spec §3.5, CLI scope — see crate docs for
//! MCP parity coverage in the Node suite).

use tests_parity::{extract_digest, ParityHarness};

#[test]
fn baseline_digest_reproducible_across_processes() {
    let harness = ParityHarness::setup().unwrap();
    let first = harness.baseline().unwrap();
    let second = harness.baseline().unwrap();
    harness
        .verify_digest_parity(&first, &second)
        .expect("two independent CLI processes must produce identical baseline digests");
}

#[test]
fn impact_digest_reproducible_across_processes() {
    let harness = ParityHarness::setup().unwrap();
    harness.baseline().unwrap();
    let first = harness.impact("calculate").unwrap();
    let second = harness.impact("calculate").unwrap();
    harness
        .verify_digest_parity(&first, &second)
        .expect("impact digests must match across processes");
    // Sanity: digest is a bare-hex result digest, not an empty marker.
    let digest = extract_digest(&first).unwrap();
    assert_eq!(digest.len(), 64, "expected 64-char hex digest: {digest}");
    assert!(
        digest.chars().all(|c| c.is_ascii_hexdigit()),
        "digest must be hex: {digest}"
    );
}

#[test]
fn verify_runs_after_baseline() {
    let harness = ParityHarness::setup().unwrap();
    harness.baseline().unwrap();
    let verified = harness.verify().unwrap();
    assert!(
        verified.get("result_digest").is_some(),
        "verify report must carry result_digest: {verified}"
    );
}
