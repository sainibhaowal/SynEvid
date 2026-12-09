//! Unit tests for autopsy-envelope crate

use autopsy_envelope::{EvidenceEnvelope, Verdict, CoverageState, EnvelopeBuilder};
use serde_json::json;

#[test]
fn test_envelope_builder() {
    let envelope = EnvelopeBuilder::new("test-op".to_string(), "0.1.0".to_string())
        .verdict(Verdict::Pass)
        .coverage_state(CoverageState::Verified)
        .payload(json!({ "test": "data" }))
        .build()
        .unwrap();
    
    assert_eq!(envelope.verdict, Verdict::Pass);
    assert_eq!(envelope.coverage_state, CoverageState::Verified);
}

#[test]
fn test_envelope_hard_boundary() {
    let result = EnvelopeBuilder::new("test".to_string(), "0.1.0".to_string())
        .verdict(Verdict::Pass)
        .coverage_state(CoverageState::Partial)
        .build();
    
    assert!(result.is_err());
}

#[test]
fn test_envelope_json_serialization() {
    let envelope = EnvelopeBuilder::new("test".to_string(), "0.1.0".to_string())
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