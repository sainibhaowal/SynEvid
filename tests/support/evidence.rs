use autopsy_envelope::EvidenceEnvelope;
use blake3;
use anyhow::Result;
use std::path::PathBuf;

pub fn verify_receipt(envelope: &EvidenceEnvelope) -> Result<()> {
    let digest = blake3::hash(envelope.canonical_bytes()?);
    anyhow::ensure!(
        digest.as_bytes() == envelope.evidence_receipt().digest.as_bytes(),
        "Receipt digest mismatch"
    );
    Ok(())
}

pub fn load_golden(name: &str) -> EvidenceEnvelope {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/golden/envelopes")
        .join(name);
    let bytes = fs::read(path)?;
    EvidenceEnvelope::from_bytes(&bytes).unwrap()
}

pub fn compare_envelopes(actual: &EvidenceEnvelope, expected_name: &str) {
    let expected = load_golden(expected_name);
    assert_eq!(
        actual.verdict(),
        expected.verdict(),
        "Verdict mismatch"
    );
    assert_eq!(
        actual.coverage_state(),
        expected.coverage_state(),
        "Coverage mismatch"
    );
    // Deep comparison of all fields...
}