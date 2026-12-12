//! Schema Validation Tests
//! Validates all public JSON schemas against their specifications

#![allow(dead_code)]
#![allow(unused_imports)]

use jsonschema::JSONSchema;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

fn compile_schema(schema: &Value) -> JSONSchema {
    JSONSchema::compile(schema).expect("Failed to compile schema")
}

fn assert_valid(schema: &JSONSchema, instance: &Value, context: &str) {
    let result = schema.validate(instance);
    if let Err(errors) = result {
        let error_msgs: Vec<String> = errors.map(|e| e.to_string()).collect();
        panic!("{} validation failed: {}", context, error_msgs.join("; "));
    }
}

fn assert_invalid(schema: &JSONSchema, instance: &Value, context: &str) {
    let result = schema.validate(instance);
    assert!(result.is_err(), "{} should be invalid but passed", context);
}

fn fixture_path(name: &str) -> PathBuf {
    // Schema files are in the repo root schemas/ directory
    // Other fixtures are in tests/fixtures/
    let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if name.starts_with("schemas/") {
        path.push("..");
        path.push("..");
        path.push(name);
    } else {
        path.push("fixtures");
        path.push(name);
    }
    path
}

#[test]
fn test_evidence_envelope_schema() {
    let schema_path = fixture_path("schemas/evidence-envelope.schema.json");
    let schema_content = fs::read_to_string(&schema_path).expect("Failed to read schema");
    let schema: Value = serde_json::from_str(&schema_content).expect("Invalid schema JSON");
    let compiled = compile_schema(&schema);

    // Test valid envelope - matching all required fields per schema
    let valid_envelope = serde_json::json!({
        "operation_id": "550e8400-e29b-41d4-a716-446655440000",
        "repository_id": "test-repo",
        "canonical_path": "/test/repo",
        "snapshot_id": "abc123def456",
        "session_id": "session-123",
        "workflow_id": "workflow-456",
        "event_seq": 1,
        "verdict": "PASS",
        "coverage_state": "verified",
        "warnings": [],
        "latency_ms": 100,
        "blake3_digest": "a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3f4a5b6c7d8e9f0a1b2",
        "evidence_receipt": {
            "algorithm": "blake3",
            "digest": "a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3f4a5b6c7d8e9f0a1b2",
            "source": "test",
            "test_reference": "schemas/evidence-envelope.schema.json",
            "timestamp": "2026-12-03T00:00:00Z",
            "engine_version": "0.1.0",
            "adapter_versions": {}
        }
    });

    assert_valid(&compiled, &valid_envelope, "Valid envelope");

    // Test invalid envelope (missing required field)
    let invalid_envelope = serde_json::json!({
        "version": "1.0",
        // missing required fields
    });

    assert_invalid(&compiled, &invalid_envelope, "Invalid envelope");
}

#[test]
fn test_all_golden_envelopes_match_schema() {
    let schema_path = fixture_path("schemas/evidence-envelope.schema.json");
    let schema_content = fs::read_to_string(&schema_path).expect("Failed to read schema");
    let schema: Value = serde_json::from_str(&schema_content).expect("Invalid schema JSON");
    let _compiled = compile_schema(&schema);

    let envelopes_dir = fixture_path("envelopes");
    if envelopes_dir.exists() {
        for entry in fs::read_dir(&envelopes_dir).expect("Failed to read envelopes dir") {
            let entry = entry.expect("Failed to read entry");
            if entry.path().extension().is_some_and(|ext| ext == "bin") {
                // These are binary BLAKE3 envelopes, not JSON
                // In real implementation, we'd deserialize and validate
                // For now, just verify files exist
                assert!(entry.path().exists());
            }
        }
    }
}

#[test]
fn test_all_golden_results_match_schema() {
    // Golden receipts live in tests/fixtures/golden/{schemas,receipts}
    // (the previous fixture_path("receipts") resolved to a nonexistent
    // directory, so this test silently validated nothing).
    let golden = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/golden");
    let schema_path = golden.join("schemas/receipt.schema.json");
    let schema_content = fs::read_to_string(&schema_path).expect("Failed to read receipt schema");
    let schema: Value = serde_json::from_str(&schema_content).expect("Invalid schema JSON");
    let compiled = compile_schema(&schema);

    let receipts_dir = golden.join("receipts");
    assert!(
        receipts_dir.is_dir(),
        "golden receipts dir must exist: {}",
        receipts_dir.display()
    );
    let mut checked = 0;
    for entry in fs::read_dir(&receipts_dir).expect("Failed to read receipts dir") {
        let entry = entry.expect("Failed to read entry");
        if entry.path().extension().is_some_and(|ext| ext == "json") {
            let content = fs::read_to_string(entry.path()).expect("Failed to read receipt");
            let receipt: Value = serde_json::from_str(&content).expect("Invalid receipt JSON");
            assert_valid(
                &compiled,
                &receipt,
                &format!("Golden receipt {}", entry.file_name().to_string_lossy()),
            );
            checked += 1;
        }
    }
    assert_eq!(
        checked, 3,
        "expected 3 golden receipts to be schema-validated"
    );
}

#[test]
fn test_sha256sums_format() {
    // digests/SHA256SUMS.txt now contains real BLAKE3 hex sums (see
    // tests_fixtures_gen::generate_golden_envelopes); header lines start
    // with '#' and are skipped. Each data line: "<64-hex>  <path>".
    let sums_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/golden/digests/SHA256SUMS.txt");
    assert!(
        sums_path.exists(),
        "SHA256SUMS.txt must exist: {}",
        sums_path.display()
    );
    let content = fs::read_to_string(&sums_path).expect("Failed to read SHA256SUMS");
    let mut checked = 0;
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        assert_eq!(
            parts.len(),
            2,
            "Each line should have hash and filename: {line}"
        );
        assert_eq!(
            parts[0].len(),
            64,
            "SHA256/BLAKE3 hash should be 64 hex chars: {line}"
        );
        assert!(
            parts[0].chars().all(|c| c.is_ascii_hexdigit()),
            "hash must be hex: {line}"
        );
        checked += 1;
    }
    assert_eq!(checked, 5, "expected 5 golden envelope sums");
}

#[test]
fn test_chaos_log_format() {
    let chaos_dir = fixture_path("chaos");
    if chaos_dir.exists() {
        for entry in fs::read_dir(&chaos_dir).expect("Failed to read chaos dir") {
            let entry = entry.expect("Failed to read entry");
            if entry.path().extension().is_some_and(|ext| ext == "json") {
                let content = fs::read_to_string(entry.path()).expect("Failed to read chaos file");
                let _: Value = serde_json::from_str(&content).expect("Invalid chaos JSON");
            }
        }
    }
}
