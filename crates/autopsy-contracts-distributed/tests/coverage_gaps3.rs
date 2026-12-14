//! Round-6 coverage: malformed-but-parseable degradation arms in
//! schema/openapi/pact/asyncapi parsers and the diff/flow engines.
//! Every case drives a public parser/diff and asserts the honest
//! degradation (note, coverage, or dropped surface), never a fake pass.

use autopsy_contracts_distributed::document::canonical_json;
use autopsy_contracts_distributed::schema::{canonical_scalar, major_minor, unescape};
use autopsy_contracts_distributed::{
    Action, AsyncApiSpec, AsyncOperation, ChangeKind, Channel, CompatibilityVerdict, DocFormat,
    DocumentError, FlowMismatch, HttpMethod, InteractionKind, Message, ParamLocation,
    PayloadDirection, RequestBody, SchemaFacts, SchemaReader, Severity, SpecDocument,
    diff_asyncapi, diff_openapi, parameter_identities, parse_asyncapi, parse_openapi, parse_pact,
    severity_for, verify_flows, xref_pact_against_provider,
};
use autopsy_domain::CoverageState;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn doc(v: &Value) -> SpecDocument {
    SpecDocument::parse("spec.json", &v.to_string(), DocFormat::Json).expect("valid doc")
}
fn notes(v: &[String], needle: &str) -> bool {
    v.iter().any(|n| n.contains(needle))
}

// ---------- schema reader degradation arms ----------

#[test]
fn schema_reader_malformed_keywords_degrade_each_arm() {
    let d = doc(&json!({"s": {
        "type": 42,
        "enum": {"not": "array"},
        "required": ["ok", 7],
        "additionalProperties": {"type": "string"},
        "items": "nope",
        "properties": {
            "b": true,
            "arr": {"type": ["string", 7]},
            "en": {"enum": [{"x": 1}, "a", null]},
            "aptrue": {"additionalProperties": true},
            "apfalse": {"additionalProperties": false}
        }
    }}));
    let mut r = SchemaReader::new(&d);
    let f = r.read("/s");
    assert_eq!(
        r.coverage(),
        CoverageState::Unknown,
        "boolean-schema property degrades the whole read to Unknown: {:?}",
        f
    );
    assert!(f.unmodeled.contains("/s/type"), "{:?}", f.unmodeled);
    assert!(f.unmodeled.contains("/s/enum"), "{:?}", f.unmodeled);
    assert!(f.unmodeled.contains("/s/required"), "{:?}", f.unmodeled);
    assert!(
        f.unmodeled.contains("/s/additionalProperties"),
        "{:?}",
        f.unmodeled
    );
    assert!(f.unmodeled.contains("/s/items"), "{:?}", f.unmodeled);
    assert_eq!(f.required, BTreeSet::from(["ok".to_string()]));
    let arr = &f.properties["arr"];
    assert_eq!(arr.coverage, CoverageState::Partial);
    assert!(arr.types.contains("string") && arr.types.len() == 1);
    let en = &f.properties["en"];
    assert_eq!(en.coverage, CoverageState::Partial);
    assert_eq!(
        en.enum_values,
        Some(BTreeSet::from(["a".to_string()])),
        "non-scalar enum members are excluded, not coerced"
    );
    let b = &f.properties["b"];
    assert_eq!(
        b.coverage,
        CoverageState::Unknown,
        "boolean schema is unknown"
    );
    assert!(f.properties["aptrue"].fingerprint().contains("ap=1"));
    assert!(f.properties["apfalse"].fingerprint().contains("ap=0"));
    assert!(f.fingerprint().contains("ap=?"));
}

#[test]
fn schema_scalar_and_pointer_helpers_edges() {
    assert_eq!(canonical_scalar(&json!("x")), Some("x".into()));
    assert_eq!(canonical_scalar(&json!(true)), Some("true".into()));
    assert_eq!(canonical_scalar(&json!(3)), Some("3".into()));
    assert_eq!(canonical_scalar(&json!({"a": 1})), None);
    assert_eq!(canonical_scalar(&json!([1])), None);
    assert_eq!(canonical_scalar(&Value::Null), None);

    assert_eq!(major_minor("3.1.0").as_deref(), Some("3.1"));
    assert_eq!(major_minor(".1"), None, "empty major");
    assert_eq!(major_minor("3."), None, "empty minor");
    assert_eq!(
        major_minor("3.x"),
        None,
        "non-digit minor yields empty digit run"
    );
    assert_eq!(major_minor(""), None);

    assert_eq!(unescape("a~0b").as_deref(), Some("a~b"));
    assert_eq!(unescape("a~1b").as_deref(), Some("a/b"));
    assert_eq!(unescape("~01").as_deref(), Some("~1"), "left-to-right scan");
    assert_eq!(unescape("plain").as_deref(), Some("plain"));
    assert_eq!(unescape("bad~x"), None);
    assert_eq!(unescape("bad~"), None);
}

// ---------- document ----------

#[test]
fn document_inferred_yaml_error_and_canonical_scalars() {
    let err = SpecDocument::parse("spec.txt", "a: [1,\n", DocFormat::Inferred).unwrap_err();
    assert!(matches!(err, DocumentError::Yaml { .. }), "{err:?}");

    assert_eq!(canonical_json(&json!(true)), "true");
    assert_eq!(canonical_json(&json!(false)), "false");
    assert_eq!(canonical_json(&Value::Null), "null");
    assert_eq!(
        canonical_json(&json!({"a": [true, null, "s", 2]})),
        "{\"a\":[true,null,\"s\",2]}"
    );
    // digest() walks arrays + scalar leaves of every JSON kind
    let d = doc(&json!({"arr": [1, "x", true, null], "n": 2}));
    assert_eq!(d.digest().len(), 64);
    let d2 = doc(&json!({"arr": [1, "x", true, false], "n": 2}));
    assert_ne!(d.digest(), d2.digest());
}

#[test]
fn worse_of_unsupported_surfaces_through_request_body_and_openapi_diff() {
    let facts = SchemaFacts {
        coverage: CoverageState::Unsupported,
        ..Default::default()
    };
    let rb = RequestBody {
        required: false,
        content: BTreeMap::from([("application/json".to_string(), facts)]),
        pointer: "/x".to_string(),
    };
    assert_eq!(rb.coverage(), CoverageState::Unsupported);

    let mk = |cov: CoverageState| {
        let v = json!({"openapi":"3.2.0","paths":{"/a":{"get":{"responses":{"200":{}}}}}});
        let mut s = parse_openapi(&doc(&v)).unwrap();
        s.coverage = cov;
        s
    };
    let delta = diff_openapi(
        &mk(CoverageState::Unsupported),
        &mk(CoverageState::Verified),
    );
    assert_eq!(delta.coverage, CoverageState::Unsupported);
    assert_eq!(delta.verdict, CompatibilityVerdict::Unknown);
    assert!(
        delta.notes.iter().any(|n| n.contains("unsupported")),
        "{:?}",
        delta.notes
    );
}

// ---------- openapi malformed arms ----------

fn oa(v: Value) -> autopsy_contracts_distributed::OpenApiSpec {
    parse_openapi(&doc(&v)).expect("openapi parses")
}

#[test]
fn openapi_version_and_path_item_shape_arms() {
    for bad in [".0", "3.x", "x.1", "3"] {
        let err = parse_openapi(&doc(&json!({"openapi": bad, "paths": {}}))).unwrap_err();
        assert!(
            err.to_string().contains("unsupported OpenAPI version"),
            "{bad}: {err}"
        );
    }
    let spec = oa(
        json!({"openapi":"3.2.0","paths":{"/x":"nope","/y":42,"/z":{"get":{"responses":{"200":{}}}}}}),
    );
    assert_eq!(spec.paths.len(), 3);
    assert!(spec.paths["/x"].operations.is_empty());
    assert_eq!(spec.paths["/x"].coverage, CoverageState::Unknown);
    assert_eq!(spec.paths["/y"].coverage, CoverageState::Unknown);
    assert!(spec.paths["/z"].operations.contains_key(&HttpMethod::Get));
}

#[test]
fn openapi_dropped_parameters_and_header_cookie_locations() {
    let spec = oa(json!({"openapi":"3.2.0","paths":{"/items/{id}":{
        "parameters":[
            42,
            {"name":"q"},
            {"in":"query"},
            {"name":"z","in":"nowhere"},
            {"name":"missing","in":"path"}
        ],
        "get":{
            "parameters":[
                {"name":"X-Tok","in":"header","schema":{"type":"string"}},
                {"name":"sess","in":"cookie","required":true,"schema":{"type":"string"}},
                {"name":"q","in":"query","schema":{"type":"string"}}
            ],
            "responses":{"200":{}}
        }
    }}}));
    assert!(
        spec.notes.iter().any(|n| n.contains("was dropped")),
        "path-level drops noted: {:?}",
        spec.notes
    );
    let op = &spec.paths["/items/{id}"].operations[&HttpMethod::Get];
    let locs: Vec<&str> = op.parameters.keys().map(|k| k.location.as_str()).collect();
    assert!(
        locs.contains(&"header") && locs.contains(&"cookie") && locs.contains(&"query"),
        "{locs:?}"
    );
    assert_eq!(ParamLocation::Header.as_str(), "header");
    assert_eq!(ParamLocation::Cookie.as_str(), "cookie");
    assert_eq!(ParamLocation::Path.as_str(), "path");
    let ids = parameter_identities(op);
    assert_eq!(ids.len(), 3);
    // digest walks header/cookie locations without panicking
    assert_eq!(spec.digest().len(), 64);
    let described: Vec<String> = op.parameters.keys().map(|k| k.describe()).collect();
    assert!(described.iter().any(|s| s.starts_with("header")));
    assert!(described.iter().any(|s| s.starts_with("cookie")));
}

#[test]
fn openapi_request_response_shape_arms() {
    // requestBody not an object, and a broken $ref requestBody
    for rb in [
        json!("oops"),
        json!({"$ref": "#/components/requestBodies/Missing"}),
    ] {
        let spec = oa(json!({"openapi":"3.2.0","paths":{"/a":{"post":{
            "requestBody": rb, "responses":{"200":{}}}}}}));
        let op = &spec.paths["/a"].operations[&HttpMethod::Post];
        assert!(op.request_body.is_none(), "{op:?}");
        assert!(
            op.notes
                .iter()
                .any(|n| n.contains("requestBody not resolvable")),
            "{:?}",
            op.notes
        );
    }
    // requestBody non-object direct, responses: content-not-mapping,
    // responses not a mapping, and no responses at all
    let spec = oa(json!({"openapi":"3.2.0","paths":{
        "/a":{"post":{"responses":{"200":{"content":"junk"}}}},
        "/b":{"get":{"responses":["200"]}},
        "/c":{"get":{}}
    }}));
    let a = &spec.paths["/a"].operations[&HttpMethod::Post];
    assert!(
        a.notes
            .iter()
            .any(|n| n.contains("response 200 not resolvable")),
        "{:?}",
        a.notes
    );
    let b = &spec.paths["/b"].operations[&HttpMethod::Get];
    assert!(
        b.notes.iter().any(|n| n.contains("not a mapping")),
        "{:?}",
        b.notes
    );
    let c = &spec.paths["/c"].operations[&HttpMethod::Get];
    assert!(
        c.notes.iter().any(|n| n.contains("no `responses`")),
        "{:?}",
        c.notes
    );
    assert_eq!(c.coverage, CoverageState::Partial);
}

// ---------- pact malformed arms ----------

fn pact_with(interaction: Value) -> autopsy_contracts_distributed::PactDocument {
    let v = json!({
        "consumer": {"name": "Zoo"}, "provider": {"name": "Svc"},
        "metadata": {"pactSpecification": {"version": "3.0.0"}},
        "interactions": [interaction]
    });
    parse_pact(&doc(&v)).expect("pact parses")
}

#[test]
fn pact_query_and_header_degradation_arms() {
    // string query: pair without '=' is a valueless flag; duplicates dedup
    let d = pact_with(json!({"description":"q","request":{
        "method":"GET","path":"/a","query":"flag&size=3&size=3"},"response":{"status":200}}));
    let q = &d.interactions[0].request.as_ref().unwrap().query;
    assert_eq!(q["flag"], vec!["".to_string()]);
    assert_eq!(q["size"], vec!["3".to_string()]);

    // null query reads as no parameters
    let d = pact_with(json!({"description":"q","request":{
        "method":"GET","path":"/a","query":null},"response":{"status":200}}));
    assert!(d.interactions[0].request.as_ref().unwrap().query.is_empty());
    assert_eq!(d.coverage, CoverageState::Verified, "{:?}", d.notes);

    // numeric query cannot be read
    let d = pact_with(json!({"description":"q","request":{
        "method":"GET","path":"/a","query":42},"response":{"status":200}}));
    assert!(
        notes(&d.notes, "no query parameters could be read"),
        "{:?}",
        d.notes
    );

    // wrapped (matcher) query object degrades
    let d = pact_with(json!({"description":"q","request":{
        "method":"GET","path":"/a",
        "query":{"value":{"size":["3"]},"matchers":[{"match":"type"}]}},
        "response":{"status":200}}));
    let req = d.interactions[0].request.as_ref().unwrap();
    assert_eq!(req.query["size"], vec!["3".to_string()]);
    assert_eq!(d.interactions[0].coverage, CoverageState::Partial);
    assert!(
        d.unmodeled_pointers.iter().any(|p| p.contains("query")),
        "{:?}",
        d.unmodeled_pointers
    );

    // headers not an object (request side)
    let d = pact_with(json!({"description":"h","request":{
        "method":"GET","path":"/a","headers":"junk"},"response":{"status":200}}));
    assert!(notes(&d.notes, "no headers could be read"), "{:?}", d.notes);
}

#[test]
fn pact_version_description_and_provider_state_arms() {
    // non-numeric spec major
    let v = json!({"consumer":{"name":"Z"},"provider":{"name":"S"},
        "metadata":{"pactSpecification":{"version":"vX"}},
        "interactions":[{"description":"ok","request":{"method":"GET","path":"/a"},"response":{"status":200}}]});
    let d = parse_pact(&doc(&v)).unwrap();
    assert!(
        notes(&d.notes, "major version could not be read"),
        "{:?}",
        d.notes
    );
    assert_eq!(d.coverage, CoverageState::Partial);

    // missing description
    let d = pact_with(json!({"request":{"method":"GET","path":"/a"},"response":{"status":200}}));
    assert_eq!(d.interactions[0].description, "<interaction 0>");
    assert!(notes(&d.notes, "has no `description`"), "{:?}", d.notes);

    // providerStates: array with nameless entries, non-array, non-string singular
    let d = pact_with(
        json!({"description":"s","providerStates":[{"name":"seeded"},{"other":1},"str"],
        "request":{"method":"GET","path":"/a"},"response":{"status":200}}),
    );
    assert!(d.interactions[0].provider_states.contains("seeded"));
    assert!(notes(&d.notes, "has no `name`"), "{:?}", d.notes);

    let d = pact_with(json!({"description":"s","providerStates":"solo",
        "providerState":42,
        "request":{"method":"GET","path":"/a"},"response":{"status":200}}));
    assert!(notes(&d.notes, "providerStates` is"), "{:?}", d.notes);
    assert!(notes(&d.notes, "providerState` is"), "{:?}", d.notes);

    // interaction-level matchingRules recorded + degraded
    let d = pact_with(
        json!({"description":"m","matchingRules":{"path":{"matchers":[{"match":"regex"}]}},
        "request":{"method":"GET","path":"/a"},"response":{"status":200}}),
    );
    assert!(
        d.unmodeled_pointers
            .contains("/interactions/0/matchingRules"),
        "{:?}",
        d.unmodeled_pointers
    );
    assert_eq!(d.coverage, CoverageState::Partial);
}

#[test]
fn pact_kind_inference_and_absent_parts_arms() {
    // explicit HTTP type, request absent
    let d =
        pact_with(json!({"description":"nr","type":"Synchronous/HTTP","response":{"status":200}}));
    assert_eq!(d.interactions[0].kind, InteractionKind::Http);
    assert!(d.interactions[0].request.is_none());
    assert!(
        notes(&d.notes, "`/interactions/0/request` is absent"),
        "{:?}",
        d.notes
    );

    // explicit HTTP type, response absent
    let d = pact_with(json!({"description":"nr2","type":"Synchronous/HTTP",
        "request":{"method":"GET","path":"/a"}}));
    assert!(d.interactions[0].response.is_none());
    assert!(
        notes(&d.notes, "`/interactions/0/response` is absent"),
        "{:?}",
        d.notes
    );

    // contents-only infers a message interaction
    let d = pact_with(json!({"description":"msg","contents":{"event":"x"}}));
    assert_eq!(d.interactions[0].kind, InteractionKind::Message);
    assert!(d.interactions[0].contents_digest.is_some());

    // explicit message type with contents absent
    let d = pact_with(json!({"description":"msg2","type":"Asynchronous/Messages"}));
    assert_eq!(d.interactions[0].kind, InteractionKind::Message);
    assert!(d.interactions[0].contents_digest.is_none());
    assert!(notes(&d.notes, "/contents` is absent"), "{:?}", d.notes);

    // xref skips an HTTP interaction with no request instead of matching it
    let provider = oa(json!({"openapi":"3.2.0","paths":{"/a":{"get":{"responses":{"200":{}}}}}}));
    let d =
        pact_with(json!({"description":"nr","type":"Synchronous/HTTP","response":{"status":200}}));
    let delta = xref_pact_against_provider(&d, &provider);
    assert!(delta.changes.is_empty(), "{:?}", delta.changes);
}

// ---------- asyncapi parser arms ----------

fn aa(v: Value) -> AsyncApiSpec {
    parse_asyncapi(&doc(&v)).expect("asyncapi parses")
}

#[test]
fn asyncapi_version_and_shape_degradation_arms() {
    // version starting with 3 but with no readable minor
    for ver in ["3", "3.x"] {
        let s = aa(json!({"asyncapi": ver, "channels": {}}));
        assert!(
            notes(&s.notes, "minor version could not be read"),
            "{ver}: {:?}",
            s.notes
        );
        assert_eq!(s.coverage, CoverageState::Partial);
    }
    // channels / operations of the wrong type are disclosed, not fatal
    let s = aa(json!({"asyncapi":"3.1.0","channels":[],"operations":"nope"}));
    assert!(notes(&s.notes, "`/channels` is"), "{:?}", s.notes);
    assert!(notes(&s.notes, "`/operations` is"), "{:?}", s.notes);
    assert_eq!(s.coverage, CoverageState::Unknown);
}

#[test]
fn asyncapi_channel_shape_arms() {
    let s = aa(json!({"asyncapi":"3.1.0","channels":{"c":{
        "address":"orders/{id}","parameters":"nope","messages":"nope"}}}));
    let ch = &s.channels["c"];
    assert_eq!(ch.coverage, CoverageState::Partial);
    assert!(notes(&s.notes, "`parameters` is"), "{:?}", s.notes);
    assert!(notes(&s.notes, "`messages` is"), "{:?}", s.notes);

    let s = aa(json!({"asyncapi":"3.1.0","channels":{"c":{"address":42}}}));
    assert!(notes(&s.notes, "`address` is"), "{:?}", s.notes);
    assert_eq!(s.channels["c"].address, None);
    assert_eq!(s.channels["c"].coverage, CoverageState::Partial);
}

#[test]
fn asyncapi_empty_channel_operation_and_schemaformat_arm() {
    // operation names an empty channel: used stays empty, honestly noted
    let s = aa(json!({"asyncapi":"3.1.0",
        "channels":{"empty":{"address":"e"}},
        "operations":{"sendEmpty":{"action":"send","channel":{"$ref":"#/channels/empty"}}}}));
    assert!(notes(&s.notes, "has no messages"), "{:?}", s.notes);
    assert!(
        s.operations["sendEmpty"].messages.is_empty(),
        "operation kept, applying to nothing: {:?}",
        s.operations
    );

    // schemaFormat declared on payload but with no schema beside it
    let s = aa(
        json!({"asyncapi":"3.1.0","channels":{"c":{"address":"a","messages":{"M":{
        "payload":{"schemaFormat":"application/vnd.aai.asyncapi+json;version=3.0.0"}}}}},
        "operations":{"op":{"action":"send","channel":{"$ref":"#/channels/c"},
            "messages":[{"$ref":"#/channels/c/messages/M"}]}}}),
    );
    assert!(notes(&s.notes, "no `schema` beside it"), "{:?}", s.notes);
    let m = s.messages.values().next().unwrap();
    assert!(m.payload.is_some());
}

// ---------- asyncapi_diff / flow arms ----------

#[test]
fn severity_for_direction_matrix_including_both_default() {
    use ChangeKind as K;
    assert_eq!(
        severity_for(K::MessagePayloadAdded, PayloadDirection::Accepted),
        Severity::Breaking
    );
    assert_eq!(
        severity_for(K::MessagePayloadAdded, PayloadDirection::Emitted),
        Severity::Unknown
    );
    assert_eq!(
        severity_for(K::PayloadEnumValueRemoved, PayloadDirection::Accepted),
        Severity::Breaking
    );
    assert_eq!(
        severity_for(K::PayloadEnumValueAdded, PayloadDirection::Emitted),
        Severity::Breaking
    );
    // Both = worst of the two one-direction readings (documented algebra)
    assert_eq!(
        severity_for(K::PayloadTypeNarrowed, PayloadDirection::Both),
        Severity::Breaking
    );
    assert_eq!(
        severity_for(K::PayloadPropertyAdded, PayloadDirection::Both),
        Severity::Unknown
    );
    assert_eq!(
        severity_for(K::ChannelAdded, PayloadDirection::Emitted),
        Severity::Unknown
    );
    assert_eq!(
        severity_for(K::MessagePayloadRemoved, PayloadDirection::Accepted),
        Severity::NonBreaking
    );
}

fn flow_spec(prod_payload: Value, cons_payload: Value) -> AsyncApiSpec {
    aa(
        json!({"asyncapi":"3.1.0","channels":{"orders":{"address":"orders","messages":{
            "Prod":{"name":"Order","payload": prod_payload},
            "Cons":{"name":"Order","payload": cons_payload}
        }}},"operations":{
            "pub":{"action":"send","channel":{"$ref":"#/channels/orders"},
                   "messages":[{"$ref":"#/channels/orders/messages/Prod"}]},
            "sub":{"action":"receive","channel":{"$ref":"#/channels/orders"},
                   "messages":[{"$ref":"#/channels/orders/messages/Cons"}]}
        }}),
    )
}

#[test]
fn verify_flows_producer_consumer_mismatch_arms() {
    let spec = flow_spec(
        json!({"type":"string","enum":["a","b","c"],"properties":{"x":{"type":"string"},"extra":{"type":"string"}}}),
        json!({"type":"integer","enum":["a"],"additionalProperties":false,
               "required":["y"],"properties":{"x":{"type":"string"}}}),
    );
    let report = verify_flows(&spec);
    let kinds: Vec<FlowMismatch> = report.findings().iter().map(|(_, f)| f.mismatch).collect();
    assert!(
        kinds.contains(&FlowMismatch::RequiredPropertyNotProduced),
        "{kinds:?}"
    );
    assert!(kinds.contains(&FlowMismatch::TypeNotAccepted), "{kinds:?}");
    assert!(
        kinds.contains(&FlowMismatch::EnumValueNotAccepted),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&FlowMismatch::AdditionalPropertiesRejected),
        "{kinds:?}"
    );
    assert_eq!(report.checked.len(), 1);

    // consumer constrains enum, producer declares none at all
    let spec = flow_spec(
        json!({"type":"string"}),
        json!({"type":"string","enum":["only"]}),
    );
    let report = verify_flows(&spec);
    assert!(
        report
            .findings()
            .iter()
            .any(|(_, f)| f.mismatch == FlowMismatch::EnumValueNotAccepted
                && f.detail.contains("declares no")),
        "{:?}",
        report.findings()
    );

    // closed consumer, producer declares only shared props but permits extras
    let spec = flow_spec(
        json!({"type":"object","properties":{"x":{"type":"string"}}}),
        json!({"type":"object","additionalProperties":false,"properties":{"x":{"type":"string"}}}),
    );
    let report = verify_flows(&spec);
    assert!(
        report.findings().iter().any(|(_, f)| f.mismatch
            == FlowMismatch::AdditionalPropertiesRejected
            && f.detail.contains("permits them")),
        "{:?}",
        report.findings()
    );
}

#[test]
fn verify_flows_dangling_operation_messages_are_unchecked_not_panics() {
    // Public structs, hand-built like coverage_gaps does for FlowReport:
    // operations naming catalogue keys that do not exist must be reported
    // unchecked (paired_keys skips them), never matched by invention.
    let mut messages = BTreeMap::new();
    messages.insert(
        "c/Prod".to_string(),
        Message {
            key: "c/Prod".into(),
            pointer: "/channels/c/messages/Prod".into(),
            name: Some("Order".into()),
            content_type: None,
            payload: None,
            headers: None,
            coverage: CoverageState::Verified,
        },
    );
    let mkop = |id: &str, action: Action, msgs: &[&str]| AsyncOperation {
        id: id.into(),
        action,
        channel: "c".into(),
        pointer: format!("/operations/{id}"),
        messages: msgs.iter().map(|s| s.to_string()).collect(),
        coverage: CoverageState::Verified,
    };
    let spec = AsyncApiSpec {
        path: "x.json".into(),
        declared_version: "3.1.0".into(),
        info_title: None,
        info_version: None,
        default_content_type: None,
        channels: BTreeMap::from([(
            "c".to_string(),
            Channel {
                id: "c".into(),
                address: None,
                messages: BTreeSet::from(["c/Prod".to_string()]),
                coverage: CoverageState::Verified,
            },
        )]),
        operations: BTreeMap::from([
            ("pub".into(), mkop("pub", Action::Send, &["c/Gone"])),
            ("sub".into(), mkop("sub", Action::Receive, &["c/AlsoGone"])),
        ]),
        messages,
        coverage: CoverageState::Verified,
        unmodeled_pointers: BTreeSet::new(),
        unresolved_refs: BTreeSet::new(),
        notes: vec![],
    };
    let report = verify_flows(&spec);
    assert!(report.checked.is_empty(), "{:?}", report.checked);
    assert!(
        !report.unchecked.is_empty(),
        "dangling keys must be disclosed"
    );
    assert!(report.coverage == CoverageState::Partial || !report.checked.is_empty());

    // producer key exists, consumer key dangling: still unchecked, no pair
    let mut spec2 = spec.clone();
    spec2.operations.get_mut("pub").unwrap().messages = BTreeSet::from(["c/Prod".to_string()]);
    let report2 = verify_flows(&spec2);
    assert!(report2.checked.is_empty(), "{:?}", report2.checked);
    assert!(!report2.unchecked.is_empty());
}

const AA_BASE: &str = r###"{"asyncapi":"3.1.0","channels":{"c":{"address":"a","messages":{"M":{
    "name":"M","payload":{"type":"object","properties":{"e":{"type":"string","enum":["a","b"]}}}}} }},
    "operations":{"op":{"action":"send","channel":{"$ref":"#/channels/c"},
    "messages":[{"$ref":"#/channels/c/messages/M"}]}}}"###;

fn aa_str(s: &str) -> AsyncApiSpec {
    parse_asyncapi(&SpecDocument::parse("a.json", s, DocFormat::Json).unwrap()).unwrap()
}

#[test]
fn asyncapi_diff_enum_and_version_and_payload_absence_arms() {
    // enum value removed (direction Emitted)
    let to = AA_BASE.replace("\"enum\":[\"a\",\"b\"]", "\"enum\":[\"a\"]");
    assert_ne!(to, AA_BASE);
    let d = diff_asyncapi(&aa_str(AA_BASE), &aa_str(&to));
    assert!(
        d.changes
            .iter()
            .any(|c| c.kind == ChangeKind::PayloadEnumValueRemoved),
        "{:?}",
        d.changes
    );

    // enum value added
    let to = AA_BASE.replace("\"enum\":[\"a\",\"b\"]", "\"enum\":[\"a\",\"b\",\"c\"]");
    let d = diff_asyncapi(&aa_str(AA_BASE), &aa_str(&to));
    assert!(
        d.changes
            .iter()
            .any(|c| c.kind == ChangeKind::PayloadEnumValueAdded),
        "{:?}",
        d.changes
    );

    // version change 3.1.0 -> 3.0.0 is recorded in the delta (and its digest)
    let to = AA_BASE.replace("\"asyncapi\":\"3.1.0\"", "\"asyncapi\":\"3.0.0\"");
    assert_ne!(to, AA_BASE);
    let d = diff_asyncapi(&aa_str(AA_BASE), &aa_str(&to));
    let vc = d.version_change.expect("version change recorded");
    assert_eq!(vc.from, "3.1.0");
    assert_eq!(vc.to, "3.0.0");
    assert_eq!(d.digest.len(), 64);

    // orphan message (no direction) with payload in both: Both direction
    let from = r#"{"asyncapi":"3.1.0","channels":{"c":{"address":"a","messages":{"M":{"payload":{"type":"string"}}}}}}"#;
    let to = r#"{"asyncapi":"3.1.0","channels":{"c":{"address":"a","messages":{"M":{"payload":{"type":"integer"}}}}}}"#;
    let d = diff_asyncapi(&aa_str(from), &aa_str(to));
    assert!(
        d.changes
            .iter()
            .any(|c| c.kind == ChangeKind::PayloadTypeNarrowed && c.severity == Severity::Breaking),
        "no-direction message is Both = worst(Emitted, Accepted): {:?}",
        d.changes
    );

    // orphan message with NO payload on either side: (None,None) arm,
    // still diffed on contentType
    let from = r#"{"asyncapi":"3.1.0","channels":{"c":{"address":"a","messages":{"M":{"contentType":"application/json"}}}}}"#;
    let to = r#"{"asyncapi":"3.1.0","channels":{"c":{"address":"a","messages":{"M":{"contentType":"application/xml"}}}}}"#;
    let d = diff_asyncapi(&aa_str(from), &aa_str(to));
    assert!(
        d.changes
            .iter()
            .any(|c| c.kind == ChangeKind::MessageContentTypeChanged),
        "{:?}",
        d.changes
    );
    assert!(
        d.changes
            .iter()
            .all(|c| c.kind != ChangeKind::MessagePayloadAdded)
    );
}

#[test]
fn asyncapi_diff_preexisting_flow_finding_is_not_re_reported() {
    let mk = |addr: &str| {
        serde_json::json!({"asyncapi":"3.1.0","channels":{"orders":{"address":addr,"messages":{
            "Prod":{"name":"Order","payload":{"type":"string"}},
            "Cons":{"name":"Order","payload":{"type":"integer"}}}}},
            "operations":{
                "pub":{"action":"send","channel":{"$ref":"#/channels/orders"},
                       "messages":[{"$ref":"#/channels/orders/messages/Prod"}]},
                "sub":{"action":"receive","channel":{"$ref":"#/channels/orders"},
                       "messages":[{"$ref":"#/channels/orders/messages/Cons"}]}}})
    };
    let from = aa(mk("orders"));
    let to = aa(mk("orders.v2")); // unrelated surface change, same flow mismatch
    // the mismatch is real in both revisions
    assert!(!verify_flows(&to).findings().is_empty());
    let d = diff_asyncapi(&from, &to);
    assert!(
        !d.changes
            .iter()
            .any(|c| c.kind == ChangeKind::ProducerConsumerIncompatible),
        "pre-existing finding must not be re-reported as a regression: {:?}",
        d.changes
    );
    assert!(
        d.changes
            .iter()
            .any(|c| c.kind == ChangeKind::ChannelAddressChanged),
        "{:?}",
        d.changes
    );
}

// ---------- openapi_diff arms ----------

#[test]
fn openapi_diff_endpoint_added_optional_property_and_version() {
    let from_s = r###"{"openapi":"3.2.0","paths":{"/a":{"post":{"requestBody":{"content":{"application/json":{"schema":{"type":"object","properties":{"x":{"type":"string"}}}}}},"responses":{"200":{}}}}}}"###;
    let to_s = r###"{"openapi":"3.2.1","paths":{"/a":{"post":{"requestBody":{"content":{"application/json":{"schema":{"type":"object","properties":{"x":{"type":"string"},"y":{"type":"string"}}}}}},"responses":{"200":{}}}},"/new":{"get":{"responses":{"200":{}}}}}}"###;
    let from =
        parse_openapi(&SpecDocument::parse("a.json", from_s, DocFormat::Json).unwrap()).unwrap();
    let to = parse_openapi(&SpecDocument::parse("b.json", to_s, DocFormat::Json).unwrap()).unwrap();
    let d = diff_openapi(&from, &to);
    assert!(
        d.changes
            .iter()
            .any(|c| c.kind == ChangeKind::EndpointAdded && c.subject == "/new"),
        "{:?}",
        d.changes
    );
    assert!(
        d.changes
            .iter()
            .any(|c| c.kind == ChangeKind::OptionalPropertyAdded),
        "{:?}",
        d.changes
    );
    let vc = d.version_change.expect("3.2.0 -> 3.2.1 recorded");
    assert_eq!((vc.from.as_str(), vc.to.as_str()), ("3.2.0", "3.2.1"));
}

#[test]
fn openapi_diff_enum_removals_sort_by_detail_for_same_subject() {
    // two ParameterEnumValueRemoved changes share kind+subject, differ in
    // detail -> the canonical sort must consult the detail tiebreak
    let mk = |vals: Value| {
        oa(json!({"openapi":"3.2.0","paths":{"/a":{"get":{
            "parameters":[{"name":"q","in":"query","schema":{"type":"string","enum":vals}}],
            "responses":{"200":{}}}}}}))
    };
    let d = diff_openapi(&mk(json!(["a", "b", "c"])), &mk(json!(["c"])));
    let removed: Vec<_> = d
        .changes
        .iter()
        .filter(|c| c.kind == ChangeKind::ParameterEnumValueRemoved)
        .collect();
    assert_eq!(removed.len(), 2, "{:?}", d.changes);
    assert!(removed[0].detail.contains("`a`"), "{:?}", removed);
}
