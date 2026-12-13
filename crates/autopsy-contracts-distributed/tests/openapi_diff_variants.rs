//! Change-kind arm coverage for `diff_openapi` (llvm-cov all-targets:
//! openapi_diff.rs clusters are the specific `ContractChange` arms the
//! step-37 fixtures never triggered: parameter removal/optional flips,
//! request-body lifecycle, media-type/status additions, and enum
//! widening/narrowing on parameter schemas).

use autopsy_contracts_distributed::{
    ChangeKind, ContractDelta, DocFormat, OpenApiSpec, SpecDocument, diff_openapi, parse_openapi,
};
use serde_json::{Value, json};

fn parse_value(v: &Value) -> OpenApiSpec {
    let doc = SpecDocument::parse("api.json", &v.to_string(), DocFormat::Json).expect("valid doc");
    parse_openapi(&doc).expect("parses as openapi")
}

fn base() -> Value {
    json!({
        "openapi": "3.1.0",
        "info": { "title": "Items", "version": "1.0.0" },
        "paths": {
            "/items/{id}": {
                "get": {
                    "operationId": "getItem",
                    "parameters": [
                        { "name": "id", "in": "path", "required": true, "schema": { "type": "string" } },
                        { "name": "limit", "in": "query", "required": true, "schema": { "type": "integer" } },
                        { "name": "gone", "in": "query", "required": false, "schema": { "type": "string" } },
                        { "name": "mode", "in": "query", "required": false, "schema": { "type": "string", "enum": ["a", "b"] } }
                    ],
                    "responses": { "200": { "description": "ok" } }
                }
            },
            "/submit": {
                "post": {
                    "operationId": "submit",
                    "requestBody": {
                        "required": true,
                        "content": { "application/json": { "schema": { "type": "object" } } }
                    },
                    "responses": { "200": { "description": "ok" } }
                }
            }
        }
    })
}

fn has(delta: &ContractDelta, kind: ChangeKind) -> bool {
    delta.changes.iter().any(|c| c.kind == kind)
}

fn param_mut(doc: &mut Value, name: &str, f: impl FnOnce(&mut Value)) {
    let params = doc["paths"]["/items/{id}"]["get"]["parameters"]
        .as_array_mut()
        .expect("parameters array");
    let param = params
        .iter_mut()
        .find(|p| p["name"] == name)
        .unwrap_or_else(|| panic!("param {name}"));
    f(param);
}

fn diff_with(mutate: impl FnOnce(&mut Value)) -> ContractDelta {
    let mut to = base();
    mutate(&mut to);
    diff_openapi(&parse_value(&base()), &parse_value(&to))
}

#[test]
fn parameter_lifecycle_kinds() {
    // Removed entirely.
    let delta = diff_with(|to| {
        let params = to["paths"]["/items/{id}"]["get"]["parameters"]
            .as_array_mut()
            .unwrap();
        params.retain(|p| p["name"] != "gone");
    });
    assert!(
        has(&delta, ChangeKind::ParameterRemoved),
        "{:?}",
        delta.changes
    );

    // Required -> optional.
    let delta = diff_with(|to| param_mut(to, "limit", |p| p["required"] = json!(false)));
    assert!(
        has(&delta, ChangeKind::ParameterBecameOptional),
        "{:?}",
        delta.changes
    );

    // Optional -> required.
    let delta = diff_with(|to| param_mut(to, "mode", |p| p["required"] = json!(true)));
    assert!(
        has(&delta, ChangeKind::ParameterBecameRequired),
        "{:?}",
        delta.changes
    );
}

#[test]
fn request_body_lifecycle_kinds() {
    // Removed.
    let delta = diff_with(|to| {
        to["paths"]["/submit"]["post"]
            .as_object_mut()
            .unwrap()
            .remove("requestBody");
    });
    assert!(
        has(&delta, ChangeKind::RequestBodyRemoved),
        "{:?}",
        delta.changes
    );

    // Required -> optional.
    let delta = diff_with(|to| {
        to["paths"]["/submit"]["post"]["requestBody"]["required"] = json!(false);
    });
    assert!(
        has(&delta, ChangeKind::RequestBodyBecameOptional),
        "{:?}",
        delta.changes
    );

    // Optional -> required (from an optional-body base).
    let mut from = base();
    from["paths"]["/submit"]["post"]["requestBody"]["required"] = json!(false);
    let to = base();
    let delta = diff_openapi(&parse_value(&from), &parse_value(&to));
    assert!(
        has(&delta, ChangeKind::RequestBodyBecameRequired),
        "{:?}",
        delta.changes
    );

    // Media type added to the body.
    let delta = diff_with(|to| {
        to["paths"]["/submit"]["post"]["requestBody"]["content"]["text/plain"] =
            json!({ "schema": { "type": "string" } });
    });
    assert!(
        has(&delta, ChangeKind::MediaTypeAdded),
        "{:?}",
        delta.changes
    );

    // Body added where none existed: optional and required flavours.
    let mut no_body = base();
    no_body["paths"]["/submit"]["post"]
        .as_object_mut()
        .unwrap()
        .remove("requestBody");
    let with_optional = {
        let mut v = base();
        v["paths"]["/submit"]["post"]["requestBody"]["required"] = json!(false);
        v
    };
    let delta = diff_openapi(&parse_value(&no_body), &parse_value(&with_optional));
    assert!(
        has(&delta, ChangeKind::OptionalRequestBodyAdded),
        "{:?}",
        delta.changes
    );
    let delta = diff_openapi(&parse_value(&no_body), &parse_value(&base()));
    assert!(
        has(&delta, ChangeKind::RequestBodyAdded),
        "{:?}",
        delta.changes
    );
}

#[test]
fn response_status_added_kind() {
    let delta = diff_with(|to| {
        to["paths"]["/items/{id}"]["get"]["responses"]["404"] =
            json!({ "description": "not found" });
    });
    assert!(
        has(&delta, ChangeKind::ResponseStatusAdded),
        "{:?}",
        delta.changes
    );
}

#[test]
fn parameter_enum_lifecycle_kinds() {
    // Enum value added.
    let delta = diff_with(|to| {
        param_mut(to, "mode", |p| {
            p["schema"]["enum"] = json!(["a", "b", "c"]);
        });
    });
    assert!(
        has(&delta, ChangeKind::ParameterEnumValueAdded),
        "{:?}",
        delta.changes
    );

    // Enum constraint removed entirely (widened).
    let delta = diff_with(|to| {
        param_mut(to, "mode", |p| {
            p["schema"].as_object_mut().unwrap().remove("enum");
        });
    });
    assert!(
        has(&delta, ChangeKind::ParameterTypeWidened),
        "{:?}",
        delta.changes
    );

    // Enum constraint introduced where none existed (narrowed).
    let delta = diff_with(|to| {
        param_mut(to, "limit", |p| {
            p["schema"]["enum"] = json!([1, 2, 3]);
        });
    });
    assert!(
        has(&delta, ChangeKind::ParameterTypeNarrowed),
        "{:?}",
        delta.changes
    );
}
