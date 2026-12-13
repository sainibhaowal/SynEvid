//! Round-2 gaps for `autopsy-telemetry`: OTLP value-shape errors
//! (bad nano ints, non-finite doubles, unmodelled AnyValue variants,
//! non-array array/kvlist values), dropped-attribute event notes,
//! `CorrelationBasis` vocabulary, and structural-text numbers.

use autopsy_domain::CoverageState;
use autopsy_telemetry::IngestOptions;
use autopsy_telemetry::otlp::AnyValue;
use autopsy_telemetry::otlp::parse_otlp_traces;
use autopsy_telemetry::redact::Redactor;
use autopsy_telemetry::span::sanitize_traces;
use autopsy_telemetry::topology::CorrelationBasis;

fn traces_json(spans_inner: &str) -> String {
    format!(
        r##"{{
        "resourceSpans": [{{
            "resource": {{}},
            "scopeSpans": [{{
                "scope": {{}},
                "spans": [{spans_inner}]
            }}]
        }}]
    }}"##
    )
}

fn span(extra: &str) -> String {
    format!(
        r##"{{
            "traceId": "0123456789abcdef0123456789abcdef",
            "spanId": "0123456789abcdef",
            "name": "op",
            "startTimeUnixNano": "1700000000000000000",
            "endTimeUnixNano": "1700000001000000000"{extra}
        }}"##
    )
}

#[test]
fn bad_nano_timestamp_is_bad_value() {
    let bad = span("").replace("1700000000000000000", "not-a-number");
    let err = parse_otlp_traces("t", &traces_json(&bad)).expect_err("bad nano rejected");
    assert!(
        err.to_string().contains("BadValue") || format!("{err:?}").contains("BadValue"),
        "{err:?}"
    );
}

#[test]
fn non_finite_double_attribute_is_rejected_at_parse() {
    // serde_json itself rejects out-of-range numbers at document parse
    // time, so a non-finite double can never reach the AnyValue reader
    // through the public JSON entry point (the reader arm is defensive).
    let with_attr = span(r##", "attributes": [{"key": "temp", "value": {"doubleValue": 1e999}}]"##);
    let err = parse_otlp_traces("t", &traces_json(&with_attr)).expect_err("non-finite rejected");
    assert!(format!("{err:?}").contains("NotJson"), "{err:?}");
}

#[test]
fn unmodelled_any_value_variant_is_recorded_not_fatal() {
    let with_attr = span(r##", "attributes": [{"key": "weird", "value": {"weirdValue": 1}}]"##);
    let request = parse_otlp_traces("t", &traces_json(&with_attr)).expect("parses");
    let traces =
        sanitize_traces(&request, &IngestOptions::with_salt([3u8; 32])).expect("sanitizes");
    let encoded = format!("{:?}", traces);
    assert!(
        encoded.contains("weirdValue") || encoded.contains("weird"),
        "unmodelled recorded: {:.300}",
        encoded
    );
}

#[test]
fn non_array_array_and_kvlist_values_error() {
    let bad_array =
        span(r##", "attributes": [{"key": "a", "value": {"arrayValue": {"values": 42}}}]"##);
    assert!(
        parse_otlp_traces("t", &traces_json(&bad_array)).is_err(),
        "arrayValue.values must be array"
    );

    let bad_kv =
        span(r##", "attributes": [{"key": "a", "value": {"kvlistValue": {"values": 42}}}]"##);
    assert!(
        parse_otlp_traces("t", &traces_json(&bad_kv)).is_err(),
        "kvlistValue.values must be array"
    );
}

#[test]
fn dropped_event_attributes_note_and_partial() {
    let with_event = span(r##", "events": [{"name": "boom", "droppedAttributesCount": 2}]"##);
    let request = parse_otlp_traces("t", &traces_json(&with_event)).expect("parses");
    let record =
        sanitize_traces(&request, &IngestOptions::with_salt([3u8; 32])).expect("sanitizes");
    let span = &record.spans[0];
    let encoded = format!("{:?}", span.notes);
    assert!(
        encoded.contains("dropped attribute"),
        "note recorded: {encoded}"
    );
    assert_eq!(span.coverage, CoverageState::Partial);
}

#[test]
fn correlation_basis_vocabulary() {
    assert_eq!(CorrelationBasis::RouteTemplate.as_str(), "route_template");
    assert_eq!(
        CorrelationBasis::ObservedPathSubsumption.as_str(),
        "observed_path_subsumption"
    );
    assert_eq!(CorrelationBasis::CodeFunction.as_str(), "code_function");
    assert_eq!(
        CorrelationBasis::AmbiguousSymbol.as_str(),
        "ambiguous_symbol"
    );
    assert_eq!(CorrelationBasis::Unmatched.as_str(), "unmatched");
    assert!(CorrelationBasis::ObservedPathSubsumption.is_inferred());
    assert!(!CorrelationBasis::CodeFunction.is_inferred());
}

#[test]
fn structural_text_numbers_and_redactions() {
    let mut redactor = Redactor::new();
    assert_eq!(
        redactor
            .structural_text("count", &AnyValue::Int(42))
            .as_deref(),
        Some("42")
    );
    assert_eq!(
        redactor
            .structural_text("name", &AnyValue::Str("svc".to_string()))
            .as_deref(),
        Some("svc")
    );
    // Booleans carry no structural text.
    assert_eq!(
        redactor.structural_text("flag", &AnyValue::Bool(true)),
        None
    );
}
