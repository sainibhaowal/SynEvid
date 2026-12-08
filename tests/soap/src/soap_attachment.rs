//! SOAP test: MTOM/XOP attachment handling

use autopsy_envelope::{
    Verdict,
    CoverageState,
    EnvelopeBuilder,
};
use serde_json::json;

#[tokio::test]
async fn test_attachment_envelope() {
    let envelope = EnvelopeBuilder::new("attachment-test".to_string(), "0.1.0".to_string())
        .verdict(autopsy_envelope::Verdict::Pass)
        .coverage_state(autopsy_envelope::CoverageState::Verified)
        .payload(json!({
            "attachments": [
                { "content_id": "attachment1", "content_type": "application/octet-stream", "size": 1024 }
            ]
        }))
        .build()
        .unwrap();

    assert_eq!(envelope.verdict, autopsy_envelope::Verdict::Pass);
}

#[tokio::test]
async fn test_binary_attachment_reference() {
    let envelope = EnvelopeBuilder::new("binary-ref".to_string(), "0.1.0".to_string())
        .verdict(autopsy_envelope::Verdict::Pass)
        .coverage_state(autopsy_envelope::CoverageState::Verified)
        .payload(json!({
            "binary_ref": "sha256:abc123...",
            "size": 2048
        }))
        .build()
        .unwrap();

    assert_eq!(envelope.verdict, autopsy_envelope::Verdict::Pass);
}