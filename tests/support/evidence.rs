//! Evidence verification and golden fixture loading

use autopsy_envelope::EvidenceEnvelope;
use blake3;
use anyhow::{anyhow, Result};
use std::fs;
use std::path::PathBuf;

/// Verify that an evidence envelope's receipt digest matches
pub fn verify_receipt(envelope: &EvidenceEnvelope) -> Result<()> {
    let digest = blake3::hash(envelope.canonical_bytes()?);
    anyhow::ensure!(
        digest.as_bytes() == envelope.evidence_receipt().digest.as_bytes(),
        "Receipt digest mismatch"
    );
    Ok(())
}

/// Load a golden envelope from fixtures
pub fn load_golden(name: &str) -> EvidenceEnvelope {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/golden/envelopes")
        .join(name);
    let bytes = fs::read(&path).unwrap_or_else(|_| panic!("Failed to read golden fixture: {}", name));
    EvidenceEnvelope::from_bytes(&bytes).unwrap()
}

/// Compare an actual envelope against a golden fixture
pub fn compare_envelopes(actual: &EvidenceEnvelope, expected_name: &str) {
    let expected = load_golden(expected_name);
    assert_eq!(
        actual.verdict(),
        expected.verdict(),
        "Verdict mismatch: expected {:?}, got {:?}",
        expected.verdict(),
        actual.verdict()
    );
    assert_eq!(
        actual.coverage_state(),
        expected.coverage_state(),
        "Coverage mismatch: expected {:?}, got {:?}",
        expected.coverage_state(),
        actual.coverage_state()
    );
    // Deep comparison of all fields can be added here
}

/// Verify a receipt against an envelope
pub fn verify_receipt_against_envelope(envelope: &autopsy_envelope::EvidenceEnvelope) -> anyhow::Result<()> {
    let receipt = envelope.evidence_receipt();
    let digest = blake3::hash(envelope.canonical_bytes()?);
    anyhow::ensure!(
        digest.as_bytes() == receipt.digest.as_bytes(),
        "Receipt digest mismatch: expected {}, got {}",
        hex::encode(receipt.digest.as_bytes()),
        hex::encode(digest.as_bytes())
    );
    Ok(())
}

/// Compute BLAKE3 digest of envelope
pub fn compute_envelope_digest(envelope: &autopsy_envelope::EvidenceEnvelope) -> String {
    let digest = blake3::hash(envelope.canonical_bytes().unwrap());
    hex::encode(digest.as_bytes())
}

/// Load a golden receipt
pub fn load_golden_receipt(name: &str) -> autopsy_envelope::EvidenceReceipt {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/golden/receipts")
        .join(name);
    let bytes = fs::read(&path).unwrap_or_else(|_| panic!("Failed to read golden receipt: {}", name));
    serde_json::from_slice(&bytes).unwrap()
}

/// Load SHA256 sums from digests file
pub fn load_digests() -> std::collections::HashMap<String, String> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/golden/digests")
        .join("SHA256SUMS.txt");
    let content = fs::read_to_string(&path).unwrap_or_else(|_| panic!("Failed to read SHA256SUMS.txt"));
    let mut map = std::collections::HashMap::new();
    for line in content.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 2 {
            map.insert(parts[1].to_string(), parts[0].to_string());
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compute_digest() {
        // Test that we can compute digests
    }
}