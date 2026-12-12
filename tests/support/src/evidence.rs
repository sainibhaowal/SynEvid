//! Evidence verification helpers (spec §9).
//!
//! Receipt digest format (see `autopsy-envelope` builder): the receipt
//! `digest` is the string `blake3:<hex>` over the canonical payload bytes
//! returned by `EvidenceEnvelope::canonical_bytes()` — payload-only JSON,
//! not hash-vs-hash byte comparison of raw digest bytes.

use std::fs;
use std::path::PathBuf;

use anyhow::Result;
use autopsy_envelope::EvidenceEnvelope;

pub fn verify_receipt(envelope: &EvidenceEnvelope) -> Result<()> {
    let expected = format!(
        "blake3:{}",
        blake3::hash(&envelope.canonical_bytes()?).to_hex()
    );
    anyhow::ensure!(
        expected == envelope.evidence_receipt().digest,
        "Receipt digest mismatch: computed {expected}, receipt {}",
        envelope.evidence_receipt().digest
    );
    anyhow::ensure!(
        expected == envelope.blake3_digest,
        "Envelope blake3_digest mismatch: computed {expected}, envelope {}",
        envelope.blake3_digest
    );
    Ok(())
}

pub fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("fixtures/golden/envelopes")
        .join(name)
}

pub fn load_golden(name: &str) -> Result<EvidenceEnvelope> {
    let path = golden_path(name);
    let bytes = fs::read(&path)
        .map_err(|e| anyhow::anyhow!("reading golden {} failed: {e}", path.display()))?;
    // Golden files are JSON-serialized envelopes (see tests_fixtures_gen:
    // bincode v1 cannot encode serde_json::Value payloads). Fall back to
    // bincode for any legacy binary goldens.
    if let Ok(env) = serde_json::from_slice::<EvidenceEnvelope>(&bytes) {
        return Ok(env);
    }
    Ok(EvidenceEnvelope::from_bytes(&bytes)?)
}

pub fn compare_envelopes(actual: &EvidenceEnvelope, expected_name: &str) {
    let expected = load_golden(expected_name).expect("golden envelope must load");
    assert_eq!(actual.verdict(), expected.verdict(), "Verdict mismatch");
    assert_eq!(
        actual.coverage_state(),
        expected.coverage_state(),
        "Coverage mismatch"
    );
    assert_eq!(
        actual.canonical_bytes().unwrap(),
        expected.canonical_bytes().unwrap(),
        "Canonical payload mismatch"
    );
    assert_eq!(
        actual.blake3_digest, expected.blake3_digest,
        "BLAKE3 digest mismatch"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golden_receipts_verify() {
        for name in [
            "baseline_minimal.bin",
            "impact_add_function.bin",
            "verify_pass.bin",
            "verify_fail.bin",
            "verify_partial.bin",
        ] {
            let env = load_golden(name).unwrap_or_else(|e| panic!("{name}: {e}"));
            verify_receipt(&env).unwrap_or_else(|e| panic!("{name} receipt must verify: {e}"));
        }
    }

    #[test]
    fn tampered_payload_fails_receipt() {
        let mut env = load_golden("baseline_minimal.bin").unwrap();
        env.payload = serde_json::json!({"tampered": true});
        assert!(verify_receipt(&env).is_err());
    }

    #[test]
    fn missing_golden_errors() {
        assert!(load_golden("nope.bin").is_err());
    }
}
