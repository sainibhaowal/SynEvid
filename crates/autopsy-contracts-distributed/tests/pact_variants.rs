//! Degradation-arm coverage for `parse_pact` (llvm-cov all-targets:
//! pact.rs clusters are the non-string query/header values, missing
//! interactions, undeterminable interaction kinds, non-string paths,
//! and absent response statuses — each must degrade honestly).

use autopsy_contracts_distributed::{DocFormat, PactDocument, SpecDocument, parse_pact};
use autopsy_domain::CoverageState;
use serde_json::{Value, json};

fn doc(v: &Value) -> SpecDocument {
    SpecDocument::parse("pact.json", &v.to_string(), DocFormat::Json).expect("valid doc")
}

fn parse(v: &Value) -> PactDocument {
    parse_pact(&doc(v)).expect("parses as pact")
}

fn notes_contain(d: &PactDocument, needle: &str) -> bool {
    d.notes.iter().any(|n| n.contains(needle))
}

fn base_with_interaction(interaction: Value) -> Value {
    json!({
        "consumer": { "name": "Zoo" },
        "provider": { "name": "Svc" },
        "metadata": { "pactSpecification": { "version": "3.0.0" } },
        "interactions": [interaction]
    })
}

#[test]
fn missing_and_misshaped_interactions() {
    // No interactions key at all.
    let d = parse(&json!({
        "consumer": { "name": "Zoo" },
        "provider": { "name": "Svc" }
    }));
    assert_eq!(d.coverage, CoverageState::Unknown);
    assert!(
        notes_contain(&d, "declares no `interactions`"),
        "{:?}",
        d.notes
    );
    assert!(d.interactions.is_empty());

    // interactions of the wrong type is a hard shape error.
    let err = parse_pact(&doc(&json!({
        "consumer": { "name": "Zoo" },
        "provider": { "name": "Svc" },
        "interactions": {}
    })))
    .expect_err("object interactions rejected");
    assert!(err.to_string().contains("/interactions"), "{err}");
}

#[test]
fn non_string_query_and_header_values() {
    // Query object with non-string array items.
    let d = parse(&base_with_interaction(json!({
        "description": "q",
        "request": {
            "method": "GET",
            "path": "/alligators",
            "query": { "size": [3] }
        },
        "response": { "status": 200 }
    })));
    assert!(notes_contain(&d, "declares a"), "{:?}", d.notes);
    assert!(notes_contain(&d, "query value"), "{:?}", d.notes);

    // Header with a numeric value.
    let d = parse(&base_with_interaction(json!({
        "description": "h",
        "request": {
            "method": "GET",
            "path": "/alligators",
            "headers": { "X-Count": 42 }
        },
        "response": { "status": 200 }
    })));
    assert!(
        notes_contain(&d, "only string header values"),
        "{:?}",
        d.notes
    );
}

#[test]
fn undeterminable_kind_non_string_path_and_missing_status() {
    // Neither request/response nor contents, and no `type`.
    let d = parse(&base_with_interaction(json!({ "description": "mystery" })));
    assert!(
        notes_contain(&d, "neither a request/response pair nor `contents`"),
        "{:?}",
        d.notes
    );
    assert_eq!(d.coverage, CoverageState::Partial);

    // Non-string request path.
    let d = parse(&base_with_interaction(json!({
        "description": "p",
        "request": { "method": "GET", "path": 42 },
        "response": { "status": 200 }
    })));
    assert!(notes_contain(&d, "/path` is"), "{:?}", d.notes);

    // Response without an integer status.
    let d = parse(&base_with_interaction(json!({
        "description": "s",
        "request": { "method": "GET", "path": "/alligators" },
        "response": { "headers": { "Content-Type": "application/json" } }
    })));
    assert!(
        notes_contain(&d, "is absent or is not an integer"),
        "{:?}",
        d.notes
    );
}

#[test]
fn minimal_valid_pact_stays_verified() {
    let d = parse(&base_with_interaction(json!({
        "description": "ok",
        "request": { "method": "GET", "path": "/alligators" },
        "response": { "status": 200 }
    })));
    assert_eq!(d.coverage, CoverageState::Verified, "{:?}", d.notes);
    assert_eq!(d.interactions.len(), 1);
}
