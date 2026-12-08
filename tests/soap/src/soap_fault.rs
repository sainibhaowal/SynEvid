//! SOAP test: Fault handling, error codes

use autopsy_envelope::{
    Verdict,
    CoverageState,
    EnvelopeBuilder,
};
use serde_json::json;

#[tokio::test]
async fn test_soap_fault_envelope() {
    let envelope = EnvelopeBuilder::new("soap-fault-123".to_string(), "0.1.0".to_string())
        .verdict(autopsy_envelope::Verdict::Error)
        .coverage_state(autopsy_envelope::CoverageState::Verified)
        .payload(json!({
            "faultcode": "Server.InternalError",
            "faultstring": "Internal server error",
            "detail": { "code": "INTERNAL_ERROR" }
        }))
        .build()
        .unwrap();

    assert_eq!(envelope.verdict, autopsy_envelope::Verdict::Error);
}

#[tokio::test]
async fn test_client_fault_envelope() {
    let envelope = EnvelopeBuilder::new("soap-client-fault".to_string(), "0.1.0".to_string())
        .verdict(autopsy_envelope::Verdict::Unavailable)
        .coverage_state(autopsy_envelope::CoverageState::Unavailable)
        .payload(json!({
            "faultcode": "Client.InvalidRequest",
            "faultstring": "Invalid request parameters"
        }))
        .build()
        .unwrap();

    assert_eq!(envelope.verdict, autopsy_envelope::Verdict::Unavailable);
}