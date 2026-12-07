//! SOAP test: Request/response envelope validation

use autopsy_envelope::{EvidenceEnvelope, Verdict, CoverageState, EnvelopeBuilder};
use serde_json::json;

#[tokio::test]
async fn test_soap_envelope_creation() {
    let envelope = EnvelopeBuilder::new("soap-test-123".to_string(), "0.1.0".to_string())
        .verdict(Verdict::Pass)
        .coverage_state(CoverageState::Verified)
        .payload(json!({ "soap:action": "GetBaseline", "result": "ok" }))
        .build()
        .unwrap();
    
    assert_eq!(envelope.verdict, Verdict::Pass);
}

#[tokio::test]
async fn test_soap_envelope_json_serialization() {
    let envelope = EnvelopeBuilder::new("soap-serialization".to_string(), "0.1.0".to_string())
        .verdict(Verdict::Pass)
        .coverage_state(CoverageState::Verified)
        .payload(json!({ "envelope": "data" }))
        .build()
        .unwrap();
    
    // Test JSON serialization round-trip (bincode doesn't support serde_json::Value payload)
    let json = serde_json::to_string(&envelope).unwrap();
    let decoded: autopsy_envelope::EvidenceEnvelope = serde_json::from_str(&json).unwrap();
    
    assert_eq!(decoded.verdict, Verdict::Pass);
}