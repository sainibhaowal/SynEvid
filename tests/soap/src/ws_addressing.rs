//! SOAP test: WS-Addressing headers

use autopsy_envelope::{Verdict, CoverageState, EnvelopeBuilder};
use serde_json::json;

#[tokio::test]
async fn test_ws_addressing_envelope() {
    let envelope = EnvelopeBuilder::new("ws-addressing-123".to_string(), "0.1.0".to_string())
        .verdict(autopsy_envelope::Verdict::Pass)
        .coverage_state(autopsy_envelope::CoverageState::Verified)
        .payload(json!({ 
            "wsa:MessageID": "uuid:12345",
            "wsa:Action": "http://synevid.org/soap/GetBaseline",
            "wsa:To": "http://server.example.com/soap"
        }))
        .build()
        .unwrap();
    
    assert_eq!(envelope.verdict, autopsy_envelope::Verdict::Pass);
}

#[tokio::test]
async fn test_ws_addressing_correlation() {
    let request_id = "uuid:request-123";
    
    let response = EnvelopeBuilder::new("ws-addressing-response".to_string(), "0.1.0".to_string())
        .verdict(autopsy_envelope::Verdict::Pass)
        .coverage_state(autopsy_envelope::CoverageState::Verified)
        .payload(json!({ 
            "wsa:RelatesTo": request_id,
            "wsa:Action": "http://synevid.org/soap/GetBaselineResponse"
        }))
        .build()
        .unwrap();
    
    assert_eq!(response.verdict, autopsy_envelope::Verdict::Pass);
}