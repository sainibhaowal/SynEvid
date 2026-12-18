//! Coverage-gap tests for `autopsy-telemetry` zero-hit lines (llvm-cov
//! all-targets, 2026-12-13): SpanKind/StatusCode mappings (otlp.rs
//! 103–152), TraceRequest accessors (241–265), AnyValue variant decoding
//! and shape errors (398–628), span kind/status validation, events/links
//! (658–816), top-level request shapes (820–932).

use autopsy_domain::CoverageState;
use autopsy_telemetry::{AnyValue, OtlpError, SpanKind, StatusCode, parse_otlp_traces};
use std::collections::BTreeSet;

fn doc_with_span(span: &str) -> String {
    format!(
        "{{\"resourceSpans\":[{{\"resource\":{{\"attributes\":[{{\"key\":\"service.name\",\"value\":{{\"stringValue\":\"svc\"}}}}]}},\"scopeSpans\":[{{\"scope\":{{\"name\":\"s\",\"version\":\"1\"}},\"spans\":[{span}]}}]}}]}}"
    )
}

fn base_span(extra: &str) -> String {
    format!(
        "{{\"traceId\":\"AA\",\"spanId\":\"BB\",\"name\":\"op\",\"kind\":2,\"startTimeUnixNano\":\"100\",\"endTimeUnixNano\":\"200\"{extra}}}"
    )
}

fn parse_span(span: &str) -> autopsy_telemetry::TraceRequest {
    parse_otlp_traces("d.json", &doc_with_span(span)).expect("fixture must parse")
}

// ---------------------------------------------------------------------------
// Enum mappings
// ---------------------------------------------------------------------------

#[test]
fn span_kind_and_status_code_mappings_are_total_in_range() {
    for (raw, kind, text) in [
        (0, SpanKind::Unspecified, "unspecified"),
        (1, SpanKind::Internal, "internal"),
        (2, SpanKind::Server, "server"),
        (3, SpanKind::Client, "client"),
        (4, SpanKind::Producer, "producer"),
        (5, SpanKind::Consumer, "consumer"),
    ] {
        assert_eq!(SpanKind::from_otlp(raw), Some(kind));
        assert_eq!(kind.as_str(), text);
    }
    assert_eq!(SpanKind::from_otlp(6), None);
    assert_eq!(SpanKind::from_otlp(-1), None);

    assert_eq!(StatusCode::from_otlp(0), Some(StatusCode::Unset));
    assert_eq!(StatusCode::from_otlp(1), Some(StatusCode::Ok));
    assert_eq!(StatusCode::from_otlp(2), Some(StatusCode::Error));
    assert_eq!(StatusCode::from_otlp(3), None);
    assert_eq!(StatusCode::from_otlp(-1), None);
    assert_eq!(StatusCode::Unset.as_str(), "unset");
    assert_eq!(StatusCode::Ok.as_str(), "ok");
    assert_eq!(StatusCode::Error.as_str(), "error");
}

// ---------------------------------------------------------------------------
// TraceRequest accessors
// ---------------------------------------------------------------------------

#[test]
fn trace_request_spans_and_service_names_skip_unusable_resources() {
    let text = r#"{"resourceSpans":[
      {"resource":{"attributes":[{"key":"service.name","value":{"stringValue":"checkout"}}]},
       "scopeSpans":[{"spans":[{"traceId":"AA","spanId":"1","name":"first"}]}]},
      {"resource":{"attributes":[{"key":"service.name","value":{"intValue":"42"}}]},
       "scopeSpans":[{"spans":[{"traceId":"AA","spanId":"2","name":"second"}]}]},
      {"scopeSpans":[{"spans":[{"traceId":"AA","spanId":"3","name":"third"}]}]}
    ]}"#;
    let req = parse_otlp_traces("d.json", text).unwrap();
    let names: Vec<&str> = req.spans().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["first", "second", "third"],
        "document order preserved"
    );
    assert_eq!(
        req.service_names(),
        BTreeSet::from(["checkout".to_string()]),
        "non-string service.name and missing resource must be skipped"
    );
}

// ---------------------------------------------------------------------------
// AnyValue decoding
// ---------------------------------------------------------------------------

fn span_with_attrs(attrs: serde_json::Value) -> String {
    serde_json::json!({
        "traceId": "AA", "spanId": "BB", "name": "op", "kind": 2,
        "startTimeUnixNano": "100", "endTimeUnixNano": "200",
        "attributes": attrs,
    })
    .to_string()
}

#[test]
fn anyvalue_all_scalar_and_composite_kinds_decode() {
    let span = span_with_attrs(serde_json::json!([
        {"key": "b", "value": {"boolValue": true}},
        {"key": "d", "value": {"doubleValue": 1.5}},
        {"key": "raw", "value": {"bytesValue": "aGk="}},
        {"key": "arr", "value": {"arrayValue": {"values": [{"stringValue": "x"}, {"intValue": "3"}]}}},
        {"key": "kv", "value": {"kvlistValue": {"values": [{"key": "inner", "value": {"boolValue": false}}]}}},
    ]));
    let req = parse_span(&span);
    let attrs = &req.spans()[0].attributes;
    let get = |k: &str| attrs.iter().find(|a| a.key == k).expect(k).value.clone();
    assert_eq!(get("b"), AnyValue::Bool(true));
    assert_eq!(get("d"), AnyValue::Double("1.5".to_string()));
    assert_eq!(get("raw"), AnyValue::Bytes("aGk=".to_string()));
    assert_eq!(
        get("arr"),
        AnyValue::Array(vec![AnyValue::Str("x".to_string()), AnyValue::Int(3)])
    );
    assert_eq!(
        get("kv"),
        AnyValue::KvList(vec![autopsy_telemetry::KeyValue {
            key: "inner".to_string(),
            value: AnyValue::Bool(false),
        }])
    );
}

#[test]
fn anyvalue_zero_and_multi_variant_become_named_unmodelled() {
    let span = span_with_attrs(serde_json::json!([
        {"key": "none", "value": {}},
        {"key": "both", "value": {"stringValue": "a", "intValue": "1"}},
    ]));
    let req = parse_span(&span);
    let attrs = &req.spans()[0].attributes;
    let get = |k: &str| attrs.iter().find(|a| a.key == k).expect(k).value.clone();

    assert_eq!(get("none"), AnyValue::Unmodelled(BTreeSet::new()));
    assert_eq!(
        get("both"),
        AnyValue::Unmodelled(BTreeSet::from([
            "intValue".to_string(),
            "stringValue".to_string()
        ]))
    );
    assert!(
        !req.unmodelled_pointers.is_empty(),
        "pointers recorded: {:?}",
        req.unmodelled_pointers
    );
    assert!(
        req.notes
            .iter()
            .any(|n| n.contains("exactly one is required")),
        "notes: {:?}",
        req.notes
    );
    assert_eq!(req.coverage, CoverageState::Partial);
}

#[test]
fn anyvalue_wrong_inner_shapes_are_wrong_shape_errors() {
    for (attr_value, expected) in [
        ("{\"boolValue\":\"yes\"}", "a boolean"),
        ("{\"doubleValue\":\"x\"}", "a number"),
        ("{\"arrayValue\":[]}", "an ArrayValue object"),
        ("{\"kvlistValue\":5}", "a KeyValueList object"),
        ("{\"stringValue\":7}", "a string"),
        ("\"plain\"", "an AnyValue object"),
    ] {
        let span = base_span(&format!(
            ",\"attributes\":[{{\"key\":\"k\",\"value\":{attr_value}}}]"
        ));
        let err = parse_otlp_traces("d.json", &doc_with_span(&span)).unwrap_err();
        match &err {
            OtlpError::WrongShape { expected: e, .. } => {
                assert_eq!(*e, expected, "attr {attr_value}: {err}")
            }
            other => panic!("attr {attr_value}: expected WrongShape, got {other:?}"),
        }
    }
}

#[test]
fn kvlist_missing_value_is_unmodelled_and_missing_key_errors() {
    let span = base_span(
        ",\"attributes\":[{\"key\":\"kv\",\"value\":{\"kvlistValue\":{\"values\":[{\"key\":\"novalue\"}]}}}]",
    );
    let req = parse_span(&span);
    let kv = &req.spans()[0].attributes[0].value;
    assert_eq!(
        *kv,
        AnyValue::KvList(vec![autopsy_telemetry::KeyValue {
            key: "novalue".to_string(),
            value: AnyValue::Unmodelled(BTreeSet::new()),
        }])
    );
    assert!(
        req.notes.iter().any(|n| n.contains("with no `value`")),
        "notes: {:?}",
        req.notes
    );

    let span = base_span(
        ",\"attributes\":[{\"key\":\"kv\",\"value\":{\"kvlistValue\":{\"values\":[{\"value\":{\"stringValue\":\"x\"}}]}}}]",
    );
    let err = parse_otlp_traces("d.json", &doc_with_span(&span)).unwrap_err();
    assert!(
        matches!(
            err,
            OtlpError::WrongShape {
                found: "absent",
                ..
            }
        ),
        "{err}"
    );
}

// ---------------------------------------------------------------------------
// Span validation
// ---------------------------------------------------------------------------

#[test]
fn span_kind_and_status_code_out_of_range_are_bad_values() {
    let span = base_span("").replace("\"kind\":2", "\"kind\":9");
    let err = parse_otlp_traces("d.json", &doc_with_span(&span)).unwrap_err();
    assert!(
        matches!(
            err,
            OtlpError::BadValue {
                expected: "span kind 0 to 5",
                ..
            }
        ),
        "{err}"
    );

    let span = base_span(",\"status\":{\"code\":7}");
    let err = parse_otlp_traces("d.json", &doc_with_span(&span)).unwrap_err();
    assert!(
        matches!(
            err,
            OtlpError::BadValue {
                expected: "status code 0 to 2",
                ..
            }
        ),
        "{err}"
    );

    // Absent kind defaults to Unspecified; absent status code defaults to Unset;
    // a non-string status message is a shape error.
    let req = parse_span("{\"traceId\":\"AA\",\"spanId\":\"1\",\"name\":\"op\",\"status\":{}}");
    assert_eq!(req.spans()[0].kind, SpanKind::Unspecified);
    assert_eq!(
        req.spans()[0].status.as_ref().unwrap().code,
        StatusCode::Unset
    );

    let span = base_span(",\"status\":{\"code\":2,\"message\":5}");
    let err = parse_otlp_traces("d.json", &doc_with_span(&span)).unwrap_err();
    assert!(
        matches!(
            err,
            OtlpError::WrongShape {
                expected: "a string",
                ..
            }
        ),
        "{err}"
    );
}

#[test]
fn span_required_ids_times_and_parent_handling() {
    // Missing traceId.
    let err = parse_otlp_traces(
        "d.json",
        &doc_with_span("{\"spanId\":\"1\",\"name\":\"op\"}"),
    )
    .unwrap_err();
    assert!(
        matches!(
            err,
            OtlpError::WrongShape {
                found: "absent",
                ..
            }
        ),
        "{err}"
    );

    // Bad timestamp string.
    let span = base_span("").replace("\"100\"", "\"abc\"");
    let err = parse_otlp_traces("d.json", &doc_with_span(&span)).unwrap_err();
    assert!(
        matches!(
            err,
            OtlpError::BadValue {
                expected: "a 64-bit unsigned integer",
                ..
            }
        ),
        "{err}"
    );

    // Numeric (non-string) timestamps accepted; absent timestamps are 0.
    let span = "{\"traceId\":\"AA\",\"spanId\":\"1\",\"name\":\"op\",\"startTimeUnixNano\":123}";
    let req = parse_span(span);
    assert_eq!(req.spans()[0].start_unix_nano, 123);
    assert_eq!(req.spans()[0].end_unix_nano, 0);

    // Empty parentSpanId is filtered to None; a real one survives.
    let span = base_span(",\"parentSpanId\":\"\"");
    assert_eq!(parse_span(&span).spans()[0].parent_span_id, None);
    let span = base_span(",\"parentSpanId\":\"PP\"");
    assert_eq!(
        parse_span(&span).spans()[0].parent_span_id.as_deref(),
        Some("PP")
    );

    // End before start is noted, not fatal.
    let span = "{\"traceId\":\"AA\",\"spanId\":\"1\",\"name\":\"op\",\"startTimeUnixNano\":\"200\",\"endTimeUnixNano\":\"100\"}";
    let req = parse_span(span);
    assert!(
        req.notes
            .iter()
            .any(|n| n.contains("ends before it starts")),
        "notes: {:?}",
        req.notes
    );
}

#[test]
fn span_events_and_links_parse_and_default() {
    let span = base_span(
        ",\"events\":[{\"name\":\"boom\",\"timeUnixNano\":\"150\",\"attributes\":[{\"key\":\"k\",\"value\":{\"intValue\":\"1\"}}],\"droppedAttributesCount\":\"2\"},{}],\
         \"links\":[{\"traceId\":\"TT\",\"spanId\":\"SS\",\"droppedAttributesCount\":3},{}]",
    );
    let req = parse_span(&span);
    let s = req.spans()[0];
    assert_eq!(s.events.len(), 2);
    assert_eq!(s.events[0].name, "boom");
    assert_eq!(s.events[0].time_unix_nano, 150);
    assert_eq!(s.events[0].dropped_attributes_count, 2);
    assert_eq!(s.events[1].name, "", "missing event name defaults to empty");
    assert_eq!(s.links.len(), 2);
    assert_eq!(s.links[0].trace_id, "TT");
    assert_eq!(s.links[0].span_id, "SS");
    assert_eq!(s.links[0].dropped_attributes_count, 3);
    assert_eq!(
        s.links[1].trace_id, "",
        "missing link traceId defaults to empty"
    );

    for (extra, expected) in [
        (",\"events\":{}", "an array of events"),
        (",\"links\":\"x\"", "an array of links"),
    ] {
        let span = base_span(extra);
        let err = parse_otlp_traces("d.json", &doc_with_span(&span)).unwrap_err();
        assert!(
            matches!(err, OtlpError::WrongShape { expected: e, .. } if e == expected),
            "{extra}: {err}"
        );
    }
}

// ---------------------------------------------------------------------------
// Top-level shapes
// ---------------------------------------------------------------------------

#[test]
fn top_level_shapes_and_empty_export() {
    assert!(matches!(
        parse_otlp_traces("d.json", "not json").unwrap_err(),
        OtlpError::NotJson { .. }
    ));

    let empty = parse_otlp_traces("d.json", "{}").unwrap();
    assert!(empty.spans().is_empty());
    assert!(
        empty
            .notes
            .iter()
            .any(|n| n.contains("declares no `resourceSpans`")),
        "notes: {:?}",
        empty.notes
    );
    assert_eq!(
        empty.coverage,
        CoverageState::Partial,
        "notes present -> not Verified"
    );

    for (text, pointer) in [
        ("{\"resourceSpans\":{}}", "/resourceSpans"),
        (
            "{\"resourceSpans\":[{\"scopeSpans\":{}}]}",
            "/resourceSpans/0/scopeSpans",
        ),
        (
            "{\"resourceSpans\":[{\"scopeSpans\":[{\"spans\":{}}]}]}",
            "/resourceSpans/0/scopeSpans/0/spans",
        ),
    ] {
        let err = parse_otlp_traces("d.json", text).unwrap_err();
        assert!(
            matches!(err, OtlpError::WrongShape { pointer: ref p, .. } if p == pointer),
            "{text}: {err}"
        );
    }
}
