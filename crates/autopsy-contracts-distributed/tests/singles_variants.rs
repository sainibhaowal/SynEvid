//! Remaining single-arm coverage for `autopsy-contracts-distributed`:
//! asyncapi payload-diff kinds (requiredness lost, property removed,
//! operation added, headers gained), the schema nesting bound, media
//! types without schemas, canonical-JSON array rendering via pact
//! headers, and pact xref unknown-method notes.

use autopsy_contracts_distributed::{
    ChangeKind, DocFormat, HttpMethod, SpecDocument, diff_asyncapi, parse_asyncapi, parse_openapi,
    parse_pact, xref_pact_against_provider,
};
use autopsy_domain::CoverageState;
use serde_json::{Value, json};

fn doc(text: &str) -> SpecDocument {
    SpecDocument::parse("spec.json", text, DocFormat::Json).expect("valid doc")
}

fn asyncapi_doc(extra_properties: &str, required: &str, headers: &str, extra_op: &str) -> String {
    format!(
        r##"{{
        "asyncapi": "3.1.0",
        "channels": {{
            "orders": {{
                "address": "orders",
                "messages": {{
                    "Placed": {{
                        "payload": {{
                            "type": "object",
                            "properties": {{ {extra_properties} }},
                            "required": {required}
                        }}{headers}
                    }}
                }}
            }}
        }},
        "operations": {{
            "sendPlaced": {{ "action": "send", "channel": {{ "$ref": "#/channels/orders" }} }}{extra_op}
        }}
    }}"##
    )
}

fn has_kind(changes: &[autopsy_contracts_distributed::ContractChange], kind: ChangeKind) -> bool {
    changes.iter().any(|c| c.kind == kind)
}

#[test]
fn asyncapi_payload_and_operation_kinds() {
    let from = parse_asyncapi(&doc(&asyncapi_doc(
        r##""id": { "type": "string" }, "total": { "type": "number" }"##,
        r#"["id", "total"]"#,
        "",
        "",
    )))
    .expect("from parses");
    let to = parse_asyncapi(&doc(&asyncapi_doc(
        r##""id": { "type": "string" }"##,
        r#"["id"]"#,
        "",
        "",
    )))
    .expect("to parses");
    let delta = diff_asyncapi(&from, &to);
    assert!(
        has_kind(&delta.changes, ChangeKind::PayloadRequirednessLost),
        "{:?}",
        delta.changes
    );
    assert!(
        has_kind(&delta.changes, ChangeKind::PayloadPropertyRemoved),
        "{:?}",
        delta.changes
    );

    // Operation added in `to`.
    let to_extra = parse_asyncapi(&doc(&asyncapi_doc(
        r##""id": { "type": "string" }, "total": { "type": "number" }"##,
        r#"["id", "total"]"#,
        "",
        r##", "recvPlaced": { "action": "receive", "channel": { "$ref": "#/channels/orders" } }"##,
    )))
    .expect("to parses");
    let delta = diff_asyncapi(&from, &to_extra);
    assert!(
        has_kind(&delta.changes, ChangeKind::OperationAdded),
        "{:?}",
        delta.changes
    );

    // Headers gained on the message.
    let to_headers = parse_asyncapi(&doc(&asyncapi_doc(
        r##""id": { "type": "string" }, "total": { "type": "number" }"##,
        r#"["id", "total"]"#,
        r##", "headers": { "type": "object", "properties": { "traceId": { "type": "string" } } }"##,
        "",
    )))
    .expect("to parses");
    let delta = diff_asyncapi(&from, &to_headers);
    assert!(
        has_kind(&delta.changes, ChangeKind::MessagePayloadAdded),
        "{:?}",
        delta.changes
    );
}

#[test]
fn schema_nesting_bound_degrades_coverage() {
    // 80 levels of nested arrays exceed the reader bound (64) while
    // staying under serde_json's own recursion limit (128), which counts
    // one level per nesting here (unlike `properties`, which costs two).
    let mut schema = json!({ "type": "string" });
    for _ in 0..80 {
        schema = json!({
            "type": "array",
            "items": schema
        });
    }
    let doc_value = json!({
        "openapi": "3.1.0",
        "info": { "title": "Deep", "version": "1" },
        "paths": {
            "/deep": {
                "post": {
                    "requestBody": {
                        "content": { "application/json": { "schema": schema } }
                    },
                    "responses": { "200": { "description": "ok" } }
                }
            }
        }
    });
    let spec = parse_openapi(&doc(&doc_value.to_string())).expect("deep doc parses");
    assert_ne!(
        spec.coverage,
        CoverageState::Verified,
        "deep schema must degrade coverage"
    );
    assert!(
        spec.notes.iter().any(|n| n.contains("nesting bound")),
        "{:?}",
        spec.notes
    );
}

#[test]
fn media_type_without_schema_is_partial_facts() {
    let text = r##"{
        "openapi": "3.1.0",
        "info": { "title": "T", "version": "1" },
        "paths": {
            "/x": {
                "get": {
                    "responses": {
                        "200": {
                            "description": "ok",
                            "content": { "application/json": {} }
                        }
                    }
                }
            }
        }
    }"##;
    let spec = parse_openapi(&doc(text)).expect("parses");
    let op = spec.operation("/x", HttpMethod::Get).expect("operation");
    let response = op.responses.get("200").expect("200 response");
    let facts = response
        .content
        .get("application/json")
        .expect("media facts");
    assert_eq!(facts.coverage, CoverageState::Partial);
}

#[test]
fn pact_header_array_value_canonicalizes() {
    let pact = json!({
        "consumer": { "name": "Zoo" },
        "provider": { "name": "Svc" },
        "metadata": { "pactSpecification": { "version": "3.0.0" } },
        "interactions": [{
            "description": "h",
            "request": {
                "method": "GET",
                "path": "/alligators",
                "headers": { "X-List": [1, 2] }
            },
            "response": { "status": 200 }
        }]
    });
    let parsed = parse_pact(&doc(&pact.to_string())).expect("parses");
    assert!(
        parsed
            .notes
            .iter()
            .any(|n| n.contains("only string header values")),
        "{:?}",
        parsed.notes
    );
    let request = parsed.interactions[0].request.as_ref().expect("request");
    assert_eq!(
        request.headers.get("x-list").map(|s| s.as_str()),
        Some("[1,2]")
    );
}

#[test]
fn pact_xref_unknown_method_note() {
    let provider = parse_openapi(&doc(r##"{
        "openapi": "3.1.0",
        "info": { "title": "Svc", "version": "1" },
        "paths": { "/alligators": { "get": { "responses": { "200": { "description": "ok" } } } } }
    }"##))
    .expect("provider parses");
    let pact = parse_pact(&doc(&json!({
        "consumer": { "name": "Zoo" },
        "provider": { "name": "Svc" },
        "metadata": { "pactSpecification": { "version": "3.0.0" } },
        "interactions": [{
            "description": "odd method",
            "request": { "method": "FETCH", "path": "/alligators" },
            "response": { "status": 200 }
        }]
    })
    .to_string()))
    .expect("pact parses");
    let delta = xref_pact_against_provider(&pact, &provider);
    assert!(
        delta.notes.iter().any(|n| n.contains("not an HTTP method")),
        "{:?}",
        delta.notes
    );
}
