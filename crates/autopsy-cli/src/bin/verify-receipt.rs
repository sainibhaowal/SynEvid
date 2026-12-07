//! verify-receipt - Evidence Receipt Verification Tool
//! Verifies that evidence receipt digests match their envelopes

use std::env;
use std::fs;
use std::process;
use autopsy_envelope::EvidenceEnvelope;
use blake3;

fn main() {
    let args: Vec<String> = env::args().collect();
    
    if args.len() != 2 {
        eprintln!("Usage: verify-receipt <envelope.bin>");
        eprintln!("       verify-receipt <envelope.bin> <receipt.json>");
        process::exit(1);
    }
    
    let envelope_path = &args[1];
    
    // Load envelope
    let envelope_bytes = fs::read(envelope_path).unwrap_or_else(|e| {
        eprintln!("Failed to read envelope: {}", e);
        process::exit(1);
    });
    
    let envelope = EvidenceEnvelope::from_bytes(&envelope_bytes).unwrap_or_else(|e| {
        eprintln!("Failed to parse envelope: {}", e);
        process::exit(1);
    });
    
    // Compute digest
    let canonical_bytes = envelope.canonical_bytes().unwrap();
    let computed_digest = blake3::hash(&canonical_bytes);
    
    // Get receipt digest
    let receipt_digest = &envelope.evidence_receipt().digest;
    
    println!("Envelope: {}", envelope_path);
    println!("Computed digest: {}", computed_digest.to_hex());
    println!("Receipt digest:  {}", receipt_digest);
    
    if computed_digest.as_bytes() == receipt_digest.as_bytes() {
        println!("✅ VERIFIED: Digests match");
        process::exit(0);
    } else {
        println!("❌ FAILED: Digest mismatch!");
        process::exit(1);
    }
}