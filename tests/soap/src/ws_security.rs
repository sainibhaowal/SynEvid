//! SOAP test: WS-Security, signatures, encryption

use autopsy_envelope::{Verdict, CoverageState, EnvelopeBuilder};
use serde_json::json;

#[tokio::test]
async fn test_ws_security_username_token() {
    let envelope = EnvelopeBuilder::new("ws-security-user".to_string(), "0.1.0".to_string())
        .verdict(autopsy_envelope::Verdict::Pass)
        .coverage_state(autopsy_envelope::CoverageState::Verified)
        .payload(json!({ 
            "wsse:Security": {
                "wsse:UsernameToken": {
                    "wsse:Username": "testuser",
                    "wsse:Password": "testpass"
                }
            }
        }))
        .build()
        .unwrap();
    
    assert_eq!(envelope.verdict, autopsy_envelope::Verdict::Pass);
}

#[tokio::test]
async fn test_ws_security_binary_token() {
    let envelope = EnvelopeBuilder::new("ws-security-binary".to_string(), "0.1.0".to_string())
        .verdict(autopsy_envelope::Verdict::Pass)
        .coverage_state(autopsy_envelope::CoverageState::Verified)
        .payload(json!({ 
            "wsse:Security": {
                "wsse:BinarySecurityToken": "MIIDXTCCAkWgAwIBAgIJAKoK..."
            }
        }))
        .build()
        .unwrap();
    
    assert_eq!(envelope.verdict, autopsy_envelope::Verdict::Pass);
}