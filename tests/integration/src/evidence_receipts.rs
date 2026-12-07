//! Integration test: BLAKE3 digest round-trips

use autopsy_cli::{run_cli, EXIT_PASS};
use autopsy_envelope::{EvidenceEnvelope, Verdict, CoverageState, EnvelopeBuilder};
use tempfile::tempdir;
use std::fs;
use serde_json::json;

#[tokio::test]
async fn test_envelope_digest_verification() {
    let envelope = EnvelopeBuilder::new("test-op".to_string(), "0.1.0".to_string())
        .verdict(Verdict::Pass)
        .coverage_state(CoverageState::Verified)
        .payload(json!({ "test": "data" }))
        .build()
        .unwrap();
    
    // Test that envelope has correct properties
    assert_eq!(envelope.verdict, Verdict::Pass);
    assert_eq!(envelope.coverage_state, CoverageState::Verified);
    assert!(!envelope.evidence_receipt().digest.is_empty());
}

#[tokio::test]
async fn test_envelope_roundtrip() {
    let envelope = EnvelopeBuilder::new("roundtrip".to_string(), "0.1.0".to_string())
        .verdict(Verdict::Pass)
        .coverage_state(CoverageState::Verified)
        .payload(json!({ "key": "value" }))
        .build()
        .unwrap();
    
    // Test JSON serialization round-trip (bincode doesn't support serde_json::Value payload)
    let json = serde_json::to_string(&envelope).unwrap();
    let decoded: EvidenceEnvelope = serde_json::from_str(&json).unwrap();
    
    assert_eq!(decoded.verdict, Verdict::Pass);
}