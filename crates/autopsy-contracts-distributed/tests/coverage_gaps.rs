//! Coverage-gap tests for `autopsy-contracts-distributed` zero-hit lines
//! (llvm-cov all-targets, 2026-12-13): `document.rs` DocFormat/load/digest/
//! is_empty_object/type_name arms/pointer escapes, `asyncapi_diff`
//! FlowReport::findings + findings_by_channel (404–409, 1253–1261),
//! `openapi` Operation::pointer + OpenApiError::path (52–59, 228–230),
//! `schema` SchemaReader::record_unmodeled (197–200).

use autopsy_contracts_distributed::document::canonical_json;
use autopsy_contracts_distributed::openapi::OpenApiError;
use autopsy_contracts_distributed::{
    CompatibilityVerdict, DocFormat, DocumentError, FlowCheck, FlowFinding, FlowMismatch,
    FlowReport, HttpMethod, OpenApiSpec, RefError, SchemaReader, SpecDocument, findings_by_channel,
    parse_openapi,
};
use autopsy_domain::CoverageState;
use serde_json::json;

fn doc(path: &str, content: &str, format: DocFormat) -> SpecDocument {
    SpecDocument::parse(path, content, format).expect("fixture doc must parse")
}

// ---------------------------------------------------------------------------
// document.rs — DocFormat
// ---------------------------------------------------------------------------

#[test]
fn doc_format_from_path_and_as_str() {
    assert_eq!(DocFormat::from_path("api.json"), DocFormat::Json);
    assert_eq!(DocFormat::from_path("dir/API.JSON"), DocFormat::Json);
    assert_eq!(DocFormat::from_path("api.yaml"), DocFormat::Yaml);
    assert_eq!(DocFormat::from_path("api.yml"), DocFormat::Yaml);
    assert_eq!(DocFormat::from_path("api.YAML"), DocFormat::Yaml);
    assert_eq!(DocFormat::from_path("api.txt"), DocFormat::Inferred);
    assert_eq!(DocFormat::from_path("api"), DocFormat::Inferred);
    assert_eq!(DocFormat::from_path("api.json.backup"), DocFormat::Inferred);

    assert_eq!(DocFormat::Json.as_str(), "json");
    assert_eq!(DocFormat::Yaml.as_str(), "yaml");
    assert_eq!(DocFormat::Inferred.as_str(), "inferred");
}

// ---------------------------------------------------------------------------
// document.rs — SpecDocument::parse / load / digest / is_empty_object
// ---------------------------------------------------------------------------

#[test]
fn parse_inferred_json_and_yaml_carry_visible_notes() {
    let as_json = SpecDocument::load("spec.txt", "{\"a\": 1}").unwrap();
    assert_eq!(as_json.format, DocFormat::Inferred);
    assert!(
        as_json.notes.iter().any(|n| n.contains("parsed as JSON")),
        "notes: {:?}",
        as_json.notes
    );

    let as_yaml = SpecDocument::load("spec.txt", "a: 1\n").unwrap();
    assert_eq!(as_yaml.format, DocFormat::Inferred);
    assert!(
        as_yaml.notes.iter().any(|n| n.contains("parsed as YAML")),
        "notes: {:?}",
        as_yaml.notes
    );
    assert_eq!(as_yaml.root["a"], json!(1));
}

#[test]
fn parse_errors_distinguish_json_yaml_and_root_type() {
    let json_err = SpecDocument::parse("a.json", "{not json", DocFormat::Json).unwrap_err();
    assert!(
        matches!(json_err, DocumentError::Json { .. }),
        "{json_err:?}"
    );

    let yaml_err = SpecDocument::parse("a.yaml", "a: [1,\n", DocFormat::Yaml).unwrap_err();
    assert!(
        matches!(yaml_err, DocumentError::Yaml { .. }),
        "{yaml_err:?}"
    );

    for (content, found) in [
        ("[1, 2]", "array"),
        ("\"hi\"", "string"),
        ("42", "number"),
        ("true", "boolean"),
        ("null", "null"),
    ] {
        let err = SpecDocument::parse("a.json", content, DocFormat::Json).unwrap_err();
        assert_eq!(
            err,
            DocumentError::NonObjectRoot {
                path: "a.json".to_string(),
                found: found.to_string()
            },
            "content {content} must report found={found}"
        );
    }
}

#[test]
fn parse_rejects_yaml_merge_keys_with_line_number() {
    let err =
        SpecDocument::parse("a.yaml", "base: &b\n  x: 1\n<<: *b\n", DocFormat::Yaml).unwrap_err();
    assert_eq!(
        err,
        DocumentError::YamlMergeKey {
            path: "a.yaml".to_string(),
            line: 3
        }
    );
}

#[test]
fn external_refs_are_collected_and_noted() {
    let d = doc(
        "api.json",
        "{\"components\":{\"schemas\":{\"Pet\":{\"$ref\":\"other.yaml#/Pet\"},\"Local\":{\"$ref\":\"#/components/schemas/Pet\"}}}}",
        DocFormat::Json,
    );
    assert!(
        d.external_refs.contains("other.yaml#/Pet"),
        "{:?}",
        d.external_refs
    );
    assert!(!d.external_refs.contains("#/components/schemas/Pet"));
    assert!(
        d.notes.iter().any(|n| n.contains("external reference(s)")),
        "notes: {:?}",
        d.notes
    );
}

#[test]
fn digest_is_formatting_insensitive_and_content_sensitive() {
    let a = doc("a.json", "{\"b\":2,\"a\":1}", DocFormat::Json);
    let b = doc("a.json", "{\n  \"a\": 1,\n  \"b\": 2\n}", DocFormat::Json);
    assert_eq!(
        a.digest(),
        b.digest(),
        "key order/whitespace must not change digest"
    );
    assert_eq!(a.digest().len(), 64);

    let c = doc("a.json", "{\"a\":1,\"b\":3}", DocFormat::Json);
    assert_ne!(a.digest(), c.digest(), "value change must change digest");
}

#[test]
fn is_empty_object_true_only_for_empty_mapping() {
    assert!(doc("a.json", "{}", DocFormat::Json).is_empty_object());
    assert!(!doc("a.json", "{\"a\":1}", DocFormat::Json).is_empty_object());
}

#[test]
fn canonical_json_sorts_keys_recursively() {
    let v = json!({"b": {"d": 4, "c": 3}, "a": [2, 1]});
    assert_eq!(canonical_json(&v), "{\"a\":[2,1],\"b\":{\"c\":3,\"d\":4}}");
}

// ---------------------------------------------------------------------------
// document.rs — pointer / resolve / ref_at
// ---------------------------------------------------------------------------

fn pointer_doc() -> SpecDocument {
    doc(
        "a.json",
        "{\"a\":[{\"b\":1}],\"x/y\":{\"~key\":2},\"c\":{\"$ref\":\"#/a\"},\"plain\":5}",
        DocFormat::Json,
    )
}

#[test]
fn pointer_walks_arrays_objects_and_escapes() {
    let d = pointer_doc();
    assert_eq!(d.pointer("/a/0/b"), Some(&json!(1)));
    assert_eq!(d.pointer("/a/0"), Some(&json!({"b": 1})));
    assert_eq!(
        d.pointer("/x~1y/~0key"),
        Some(&json!(2)),
        "~1 -> /, ~0 -> ~ (order matters)"
    );
    assert_eq!(d.pointer(""), Some(&d.root));
    assert_eq!(
        d.pointer("/"),
        Some(&d.root),
        "'/' resolves to the document root"
    );
}

#[test]
fn pointer_refuses_leading_zero_and_dash_indices() {
    let d = pointer_doc();
    assert_eq!(
        d.pointer("/a/01"),
        None,
        "leading-zero index must be refused"
    );
    assert_eq!(d.pointer("/a/-"), None, "'-' append token must be refused");
    assert_eq!(d.pointer("/a/x"), None, "non-numeric index under array");
    assert_eq!(d.pointer("/missing/deep"), None);
    assert_eq!(d.pointer("/plain/deeper"), None, "descending into a scalar");
}

#[test]
fn resolve_and_ref_at_cover_ref_error_kinds() {
    let d = pointer_doc();
    assert_eq!(d.resolve("#/a/0/b").unwrap(), &json!(1));

    assert_eq!(
        d.resolve("#"),
        Err(RefError::NotLocal {
            reference: "#".to_string()
        }),
        "bare # (document root) must be refused"
    );
    assert_eq!(
        d.resolve("other.yaml#/a"),
        Err(RefError::External {
            reference: "other.yaml#/a".to_string()
        })
    );
    assert_eq!(
        d.resolve("#missing"),
        Err(RefError::NotLocal {
            reference: "#missing".to_string()
        })
    );
    assert_eq!(
        d.resolve("#/missing"),
        Err(RefError::NotFound {
            reference: "#/missing".to_string(),
            pointer: "/missing".to_string()
        })
    );

    assert_eq!(d.ref_at("/c"), Some("#/a"));
    assert_eq!(d.ref_at("/plain"), None);
    assert_eq!(d.ref_at("/missing"), None);
}

// ---------------------------------------------------------------------------
// asyncapi_diff.rs — FlowReport::findings + findings_by_channel
// ---------------------------------------------------------------------------

fn finding(subject: &str) -> FlowFinding {
    FlowFinding {
        mismatch: FlowMismatch::TypeNotAccepted,
        subject: subject.to_string(),
        detail: "detail".to_string(),
    }
}

fn flow_report() -> FlowReport {
    FlowReport {
        checked: vec![
            FlowCheck {
                channel: "orders".to_string(),
                producer: "p1".to_string(),
                consumer: "c1".to_string(),
                message: "m1".to_string(),
                coverage: CoverageState::Verified,
                findings: vec![finding("s1"), finding("s2")],
            },
            FlowCheck {
                channel: "billing".to_string(),
                producer: "p2".to_string(),
                consumer: "c2".to_string(),
                message: "m2".to_string(),
                coverage: CoverageState::Verified,
                findings: vec![finding("s3")],
            },
            FlowCheck {
                channel: "orders".to_string(),
                producer: "p3".to_string(),
                consumer: "c3".to_string(),
                message: "m3".to_string(),
                coverage: CoverageState::Verified,
                findings: vec![],
            },
        ],
        unchecked: vec![],
        verdict: CompatibilityVerdict::Compatible,
        coverage: CoverageState::Verified,
        notes: vec![],
    }
}

#[test]
fn flow_report_findings_flattens_checks_with_backrefs() {
    let report = flow_report();
    let found = report.findings();
    assert_eq!(found.len(), 3);
    assert_eq!(
        found
            .iter()
            .map(|(_, f)| f.subject.as_str())
            .collect::<Vec<_>>(),
        vec!["s1", "s2", "s3"]
    );
    assert!(
        found
            .iter()
            .all(|(check, _)| std::ptr::eq(*check, &report.checked[0])
                || std::ptr::eq(*check, &report.checked[1])),
        "findings must reference the owning check"
    );
}

#[test]
fn findings_by_channel_groups_in_order() {
    let report = flow_report();
    let grouped = findings_by_channel(&report);
    assert_eq!(grouped["orders"].len(), 2);
    assert_eq!(grouped["billing"].len(), 1);
    assert_eq!(grouped["orders"][0].subject, "s1");
    assert_eq!(grouped["billing"][0].subject, "s3");
    assert!(!grouped.contains_key("payments"));
}

// ---------------------------------------------------------------------------
// openapi.rs — Operation::pointer + OpenApiError::path
// ---------------------------------------------------------------------------

fn parse_err(json_text: &str) -> OpenApiError {
    let d = SpecDocument::parse("api.json", json_text, DocFormat::Json).unwrap();
    parse_openapi(&d).expect_err("fixture must fail openapi parse")
}

#[test]
fn operation_pointer_escapes_path_and_uses_method() {
    let d = SpecDocument::parse(
        "api.json",
        "{\"openapi\":\"3.1.0\",\"info\":{\"title\":\"t\",\"version\":\"1\"},\"paths\":{\"/pets/{petId}\":{\"get\":{\"responses\":{\"200\":{\"description\":\"ok\"}}}},\"deleted\":{\"delete\":{\"responses\":{\"204\":{\"description\":\"gone\"}}}}}}",
        DocFormat::Json,
    )
    .unwrap();
    let spec: OpenApiSpec = parse_openapi(&d).unwrap();
    let get = &spec.paths["/pets/{petId}"].operations[&HttpMethod::Get];
    assert_eq!(get.pointer(), "/paths/~1pets~1{petId}/get");
    let delete = &spec.paths["deleted"].operations[&HttpMethod::Delete];
    assert_eq!(delete.pointer(), "/paths/deleted/delete");
}

#[test]
fn openapi_error_path_reports_document_path_for_every_variant() {
    assert_eq!(parse_err("{}").path(), "api.json", "MissingVersion");
    assert_eq!(
        parse_err("{\"openapi\":\"2.0\",\"paths\":{}}").path(),
        "api.json",
        "UnsupportedVersion"
    );
    assert_eq!(
        parse_err("{\"openapi\":\"3.1.0\",\"paths\":[]}").path(),
        "api.json",
        "BadPaths"
    );
    // BadRef constructed directly: every variant must report its path.
    assert_eq!(
        OpenApiError::BadRef {
            path: "specs/x.json".to_string(),
            reference: "other.yaml#/Pet".to_string(),
            reason: "external".to_string(),
        }
        .path(),
        "specs/x.json"
    );
    assert_eq!(
        OpenApiError::MissingVersion {
            path: "a.json".to_string()
        }
        .path(),
        "a.json"
    );
    assert_eq!(
        OpenApiError::UnsupportedVersion {
            path: "b.json".to_string(),
            found: "2.0".to_string()
        }
        .path(),
        "b.json"
    );
    assert_eq!(
        OpenApiError::BadPaths {
            path: "c.json".to_string(),
            found: "array"
        }
        .path(),
        "c.json"
    );
}

// ---------------------------------------------------------------------------
// schema.rs — SchemaReader::record_unmodeled
// ---------------------------------------------------------------------------

#[test]
fn record_unmodeled_downgrades_coverage_and_is_idempotent() {
    let d = doc("a.json", "{\"a\":1}", DocFormat::Json);
    let mut reader = SchemaReader::new(&d);
    assert_eq!(reader.coverage(), CoverageState::Verified);
    assert!(reader.unmodeled().is_empty());

    reader.record_unmodeled("/components/schemas/Pet");
    assert_eq!(
        reader.coverage(),
        CoverageState::Partial,
        "unmodeled pointer must downgrade Verified -> Partial"
    );
    assert!(reader.unmodeled().contains("/components/schemas/Pet"));

    reader.record_unmodeled("/components/schemas/Pet");
    assert_eq!(
        reader.unmodeled().len(),
        1,
        "recording twice must stay a set of one"
    );

    reader.record_unmodeled("/components/schemas/Store");
    assert_eq!(reader.unmodeled().len(), 2);
    assert_eq!(
        reader.coverage(),
        CoverageState::Partial,
        "Partial must never upgrade back"
    );
}
