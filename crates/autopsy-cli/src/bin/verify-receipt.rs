//! verify-receipt - Evidence Receipt Verification Tool
//! Verifies that evidence receipt digests match their envelopes

use autopsy_envelope::EvidenceEnvelope;
use std::env;
use std::fs;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();

    if args.len() != 2 {
        eprintln!("Usage: verify-receipt <envelope.bin>");
        eprintln!("       verify-receipt <envelope.bin> <receipt.json>");
        return ExitCode::FAILURE;
    }

    let envelope_path = &args[1];

    // Load envelope
    let envelope_bytes = match fs::read(envelope_path) {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("Failed to read envelope: {}", e);
            return ExitCode::FAILURE;
        }
    };

    // Envelopes travel as JSON (daemon responses, golden files): bincode v1
    // cannot encode the serde_json::Value payload, so to_bytes/from_bytes
    // round-trips fail upstream. Accept the JSON form as a fallback so the
    // tool works on the envelopes the system actually emits.
    let envelope = match EvidenceEnvelope::from_bytes(&envelope_bytes) {
        Ok(envelope) => envelope,
        Err(binary_error) => match serde_json::from_slice::<EvidenceEnvelope>(&envelope_bytes) {
            Ok(envelope) => envelope,
            Err(_) => {
                eprintln!("Failed to parse envelope: {}", binary_error);
                return ExitCode::FAILURE;
            }
        },
    };

    // Compute digest
    let canonical_bytes = envelope.canonical_bytes().unwrap();
    let computed_digest = blake3::hash(&canonical_bytes);

    // Get receipt digest
    let receipt_digest = &envelope.evidence_receipt().digest;

    println!("Envelope: {}", envelope_path);
    println!("Computed digest: {}", computed_digest.to_hex());
    println!("Receipt digest:  {}", receipt_digest);

    // Receipt digests are stored as "blake3:<hex>" strings (EnvelopeBuilder);
    // comparing raw hash bytes to that string could never match, making the
    // VERIFIED branch unreachable — compare hex forms instead (found by
    // coverage-gap tests, 2026-12-13).
    let expected_hex = receipt_digest
        .strip_prefix("blake3:")
        .unwrap_or(receipt_digest);
    if computed_digest.to_hex().as_str() == expected_hex {
        println!("✅ VERIFIED: Digests match");
        ExitCode::SUCCESS
    } else {
        println!("❌ FAILED: Digest mismatch!");
        ExitCode::FAILURE
    }
}
