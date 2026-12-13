//! Coverage-gap tests round 2 for `autopsy-contracts-distributed`
//! (llvm-cov all-targets clusters, 2026-12-13): AsyncAPI enum /
//! additionalProperties schema transitions, verify_flows mismatch
//! branches, operation channel moves, OpenAPI request-schema
//! incomparable/property-removal branches, Pact non-array query values,
//! unresolved AsyncAPI refs, content-typed OpenAPI parameters.

use autopsy_contracts_distributed::{
    ChangeKind, DocFormat, SpecDocument, diff_asyncapi, diff_openapi, parse_asyncapi,
    parse_openapi, parse_pact, verify_flows,
};

fn doc(name: &str, json: &str) -> SpecDocument {
    SpecDocument::parse(name, json, DocFormat::Json).expect("document parses")
}

fn kinds(delta: &autopsy_contracts_distributed::ContractDelta) -> Vec<ChangeKind> {
    delta.changes.iter().map(|c| c.kind).collect()
}

fn async_doc(payload: &str) -> String {
    format!(
        "{{\"asyncapi\":\"3.1.0\",\"info\":{{\"title\":\"T\",\"version\":\"1\"}},\"channels\":{{\"events\":{{\"address\":\"user/events\",\"messages\":{{\"UserSignedUp\":{{\"name\":\"UserSignedUp\",\"payload\":{payload}}}}}}}}},\"operations\":{{\"sendUser\":{{\"action\":\"send\",\"channel\":{{\"$ref\":\"#/channels/events\"}},\"messages\":[{{\"$ref\":\"#/channels/events/messages/UserSignedUp\"}}]}}}}}}"
    )
}

#[test]
fn asyncapi_enum_and_additional_properties_transitions() {
    let v1 = async_doc(
        r##"{"type":"object","properties":{"state":{"type":"string","enum":["a","b"]}},"required":["state"]}"##,
    );
    let v2 = async_doc(
        r##"{"type":"object","properties":{"state":{"type":"string","enum":["b","c"]}},"required":["state"],"additionalProperties":false}"##,
    );
    let delta = diff_asyncapi(
        &parse_asyncapi(&doc("v1.json", &v1)).unwrap(),
        &parse_asyncapi(&doc("v2.json", &v2)).unwrap(),
    );
    let ks = kinds(&delta);
    assert!(ks.contains(&ChangeKind::PayloadEnumValueRemoved), "{ks:?}");
    assert!(ks.contains(&ChangeKind::PayloadEnumValueAdded), "{ks:?}");
    assert!(
        ks.contains(&ChangeKind::PayloadAdditionalPropertiesDisallowed),
        "{ks:?}"
    );
    let details: Vec<&str> = delta.changes.iter().map(|c| c.detail.as_str()).collect();
    assert!(
        details.iter().any(|d| d.contains("no longer permitted")),
        "{details:?}"
    );

    // Enum dropped entirely (constraint removed) + additionalProperties relaxed.
    let v3 = async_doc(
        r##"{"type":"object","properties":{"state":{"type":"string"}},"required":["state"]}"##,
    );
    let delta = diff_asyncapi(
        &parse_asyncapi(&doc("v2.json", &v2)).unwrap(),
        &parse_asyncapi(&doc("v3.json", &v3)).unwrap(),
    );
    let ks = kinds(&delta);
    assert!(
        ks.contains(&ChangeKind::PayloadEnumValueAdded),
        "dropped enum is an addition: {ks:?}"
    );
    assert!(
        ks.contains(&ChangeKind::PayloadAdditionalPropertiesAllowed),
        "{ks:?}"
    );

    // Enum introduced where none existed.
    let delta = diff_asyncapi(
        &parse_asyncapi(&doc("v3.json", &v3)).unwrap(),
        &parse_asyncapi(&doc("v1.json", &v1)).unwrap(),
    );
    let ks = kinds(&delta);
    assert!(
        ks.contains(&ChangeKind::PayloadEnumValueRemoved),
        "introduced enum is a removal: {ks:?}"
    );
}

const FLOW_DOC: &str = r##"{
  "asyncapi": "3.1.0",
  "info": {"title": "Flow", "version": "1"},
  "channels": {
    "events": {
      "address": "user/events",
      "messages": {
        "Out": {
          "name": "UserSignedUp",
          "payload": {
            "type": "object",
            "properties": {
              "state": {"type": "string", "enum": ["a", "b", "c"]},
              "email": {"type": "string"},
              "extra": {"type": "string"}
            },
            "required": ["state", "email"]
          }
        },
        "In": {
          "name": "UserSignedUp",
          "payload": {
            "type": "object",
            "properties": {
              "state": {"type": "string", "enum": ["a", "b"]},
              "email": {"type": "string"}
            },
            "required": ["state", "email"],
            "additionalProperties": false
          }
        }
      }
    }
  },
  "operations": {
    "sendUser": {"action": "send", "channel": {"$ref": "#/channels/events"}, "messages": [{"$ref": "#/channels/events/messages/Out"}]},
    "recvUser": {"action": "receive", "channel": {"$ref": "#/channels/events"}, "messages": [{"$ref": "#/channels/events/messages/In"}]}
  }
}"##;

#[test]
fn verify_flows_enum_and_additional_properties_mismatches() {
    let spec = parse_asyncapi(&doc("flow.json", FLOW_DOC)).expect("flow doc parses");
    let report = verify_flows(&spec);
    let findings: Vec<String> = report
        .findings()
        .iter()
        .map(|(_, f)| format!("{:?} {}", f.mismatch, f.detail))
        .collect();
    let joined = findings.join("\n");
    assert!(
        joined.contains("EnumValueNotAccepted"),
        "producer enum wider than consumer: {joined}"
    );
    assert!(
        joined.contains("AdditionalPropertiesRejected"),
        "closed consumer vs extra producer prop: {joined}"
    );
    assert!(!report.checked.is_empty(), "pair was compared: {report:?}");
}

#[test]
fn verify_flows_counterpart_missing_and_undeclared_side() {
    // Producer and consumer on one channel name no common message
    // (different message names): the flow is explicitly unchecked.
    let ghost = r##"{
      "asyncapi": "3.1.0", "info": {"title": "G", "version": "1"},
      "channels": {
        "events": {"address": "user/events", "messages": {
          "Out": {"name": "Real", "payload": {"type": "object", "properties": {"x": {"type": "string"}}}},
          "In": {"name": "OtherName", "payload": {"type": "object", "properties": {"x": {"type": "string"}}}}
        }}
      },
      "operations": {
        "sendIt": {"action": "send", "channel": {"$ref": "#/channels/events"}, "messages": [{"$ref": "#/channels/events/messages/Out"}]},
        "recvIt": {"action": "receive", "channel": {"$ref": "#/channels/events"}, "messages": [{"$ref": "#/channels/events/messages/In"}]}
      }
    }"##;
    let spec = parse_asyncapi(&doc("ghost.json", ghost)).expect("ghost doc parses");
    let report = verify_flows(&spec);
    assert!(
        report.checked.is_empty(),
        "unpaired messages are not checked: {report:?}"
    );
    assert!(
        report
            .unchecked
            .iter()
            .any(|u| u.reason.contains("no common message")),
        "unchecked reason recorded: {:?}",
        report.unchecked
    );

    // Producer declares no payload; consumer declares one (same message name).
    let undeclared = r##"{
      "asyncapi": "3.1.0", "info": {"title": "U", "version": "1"},
      "channels": {
        "events": {"address": "user/events", "messages": {
          "Out": {"name": "Ping"},
          "In": {"name": "Ping", "payload": {"type": "object", "properties": {"x": {"type": "string"}}}}
        }}
      },
      "operations": {
        "sendPing": {"action": "send", "channel": {"$ref": "#/channels/events"}, "messages": [{"$ref": "#/channels/events/messages/Out"}]},
        "recvPing": {"action": "receive", "channel": {"$ref": "#/channels/events"}, "messages": [{"$ref": "#/channels/events/messages/In"}]}
      }
    }"##;
    let spec = parse_asyncapi(&doc("undeclared.json", undeclared)).expect("undeclared doc parses");
    let report = verify_flows(&spec);
    let joined: Vec<String> = report
        .findings()
        .iter()
        .map(|(_, f)| format!("{:?} {}", f.mismatch, f.detail))
        .collect();
    assert!(
        joined.iter().any(|m| m.contains("Incomparable")),
        "consumer-declares/producer-none is incomparable: {joined:?}"
    );
}

#[test]
fn asyncapi_operation_channel_changed() {
    let v1 = async_doc(r##"{"type":"object","properties":{"state":{"type":"string"}}}"##);
    let v2 = v1.replacen("user/events", "user/moved-events", 1).replace(
        "\"channels\":{\"events\"",
        "\"channels\":{\"otherChan\":{\"address\":\"user/moved-events\",\"messages\":{\"UserSignedUp\":{\"name\":\"UserSignedUp\",\"payload\":{\"type\":\"object\",\"properties\":{\"state\":{\"type\":\"string\"}}}}}},\"events\"",
    );
    // Point the operation at the new channel as well.
    let v2 = v2
        .replace("#/channels/events\"", "#/channels/otherChan\"")
        .replace(
            "#/channels/events/messages/UserSignedUp",
            "#/channels/otherChan/messages/UserSignedUp",
        );
    let delta = diff_asyncapi(
        &parse_asyncapi(&doc("v1.json", &v1)).unwrap(),
        &parse_asyncapi(&doc("v2.json", &v2)).unwrap(),
    );
    let ks = kinds(&delta);
    assert!(
        ks.contains(&ChangeKind::OperationChannelChanged),
        "{ks:?}: {:?}",
        delta.changes
    );
}

fn openapi_with_request_schema(schema: &str) -> String {
    let template = r##"{"openapi":"3.1.0","info":{"title":"t","version":"1"},"paths":{"/items":{"post":{"requestBody":{"content":{"application/json":{"schema":__SCHEMA__}}},"responses":{"200":{"description":"ok"}}}}}}"##;
    template.replace("__SCHEMA__", schema)
}

#[test]
fn openapi_request_schema_incomparable_and_property_removed() {
    // Incomparable: unresolved $ref on one side, concrete schema on the other.
    let from = parse_openapi(&doc(
        "a.json",
        &openapi_with_request_schema(r##"{"$ref":"#/components/schemas/Missing"}"##),
    ))
    .unwrap();
    let to = parse_openapi(&doc(
        "b.json",
        &openapi_with_request_schema(
            r##"{"type":"object","properties":{"name":{"type":"string"}}}"##,
        ),
    ))
    .unwrap();
    let delta = diff_openapi(&from, &to);
    assert!(
        kinds(&delta).contains(&ChangeKind::IncomparableSubtree),
        "unresolved ref side is incomparable: {:?}",
        delta.changes
    );

    // Disjoint type sets: neither narrowing nor widening.
    let from = parse_openapi(&doc(
        "a.json",
        &openapi_with_request_schema(r##"{"type":["string","number"]}"##),
    ))
    .unwrap();
    let to = parse_openapi(&doc(
        "b.json",
        &openapi_with_request_schema(r##"{"type":"boolean"}"##),
    ))
    .unwrap();
    let delta = diff_openapi(&from, &to);
    let details: Vec<&str> = delta.changes.iter().map(|c| c.detail.as_str()).collect();
    assert!(
        details
            .iter()
            .any(|d| d.contains("neither a narrowing nor")),
        "disjoint types: {details:?}"
    );

    // Request property removed.
    let from = parse_openapi(&doc("a.json", &openapi_with_request_schema(
        r##"{"type":"object","properties":{"name":{"type":"string"},"legacy":{"type":"string"}}}"##,
    ))).unwrap();
    let to = parse_openapi(&doc(
        "b.json",
        &openapi_with_request_schema(
            r##"{"type":"object","properties":{"name":{"type":"string"}}}"##,
        ),
    ))
    .unwrap();
    let delta = diff_openapi(&from, &to);
    assert!(
        kinds(&delta).contains(&ChangeKind::RequestPropertyRemoved),
        "property removal classified: {:?}",
        delta.changes
    );
}

#[test]
fn pact_non_array_query_value_noted() {
    let pact = r##"{
      "consumer": {"name": "C"}, "provider": {"name": "P"},
      "interactions": [{
        "description": "q",
        "request": {"method": "get", "path": "/a", "query": {"size": 3, "colour": ["red"]}},
        "response": {"status": 200}
      }],
      "metadata": {"pactSpecification": {"version": "3.0.0"}}
    }"##;
    let parsed = parse_pact(&doc("pact.json", pact)).expect("pact parses");
    assert!(
        parsed
            .notes
            .iter()
            .any(|n| n.contains("rather than the array")),
        "non-array query value noted: {:?}",
        parsed.notes
    );
}

#[test]
fn asyncapi_unresolved_refs_degrade_not_fail() {
    // Operation channel ref does not resolve.
    let bad_op = r##"{
      "asyncapi": "3.1.0", "info": {"title": "T", "version": "1"},
      "channels": {"events": {"address": "user/events", "messages": {"M": {"name": "M", "payload": {"type": "object"}}}}},
      "operations": {"sendIt": {"action": "send", "channel": {"$ref": "#/channels/missing"}, "messages": [{"$ref": "#/channels/events/messages/M"}]}}
    }"##;
    let spec = parse_asyncapi(&doc("badop.json", bad_op)).expect("unresolved op still parses");
    assert!(
        spec.notes.iter().any(|n| n.contains("missing")),
        "notes: {:?}",
        spec.notes
    );

    // Message ref does not resolve: message coverage degrades to Unknown.
    let bad_msg = r##"{
      "asyncapi": "3.1.0", "info": {"title": "T", "version": "1"},
      "channels": {"events": {"address": "user/events", "messages": {"M": {"$ref": "#/components/messages/Ghost"}}}},
      "operations": {"sendIt": {"action": "send", "channel": {"$ref": "#/channels/events"}, "messages": [{"$ref": "#/channels/events/messages/M"}]}}
    }"##;
    let spec =
        parse_asyncapi(&doc("badmsg.json", bad_msg)).expect("unresolved message still parses");
    assert!(
        spec.messages
            .values()
            .any(|m| format!("{:?}", m.coverage).contains("Unknown")),
        "messages: {:?}",
        spec.messages.keys().collect::<Vec<_>>()
    );
}

#[test]
fn openapi_content_typed_parameter_is_partial() {
    let text = r##"{
      "openapi": "3.1.0", "info": {"title": "t", "version": "1"},
      "paths": {"/items": {"get": {
        "parameters": [{"name": "filter", "in": "query", "content": {"application/json": {"schema": {"type": "object"}}}}],
        "responses": {"200": {"description": "ok"}}
      }}}
    }"##;
    let spec = parse_openapi(&doc("content-param.json", text)).expect("content param parses");
    let debug = format!("{spec:?}");
    assert!(
        debug.contains("Partial"),
        "content-typed parameter schema is Partial: {debug}"
    );
    assert!(
        debug.contains("/content"),
        "parameter facts point at the content subtree: {debug}"
    );
}
