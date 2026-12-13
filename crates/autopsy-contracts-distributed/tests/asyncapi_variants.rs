//! Degradation-arm coverage for `parse_asyncapi` (llvm-cov all-targets:
//! asyncapi.rs clusters are the honest-error paths — wrong-shaped
//! versions/sections, unresolvable refs, bad operation actions, and
//! channel-reference misuse — each of which must degrade coverage/notes
//! instead of silently producing a confident empty model).

use autopsy_contracts_distributed::{
    AsyncApiError, AsyncApiSpec, DocFormat, SpecDocument, parse_asyncapi,
};
use autopsy_domain::CoverageState;

fn doc(text: &str) -> SpecDocument {
    SpecDocument::parse("asyncapi.json", text, DocFormat::Json).expect("parses as a document")
}

fn parse(text: &str) -> AsyncApiSpec {
    parse_asyncapi(&doc(text)).expect("parses as asyncapi")
}

fn notes_contain(spec: &AsyncApiSpec, needle: &str) -> bool {
    spec.notes.iter().any(|n| n.contains(needle))
}

#[test]
fn version_shape_errors() {
    // Non-string version: WrongShape, not a panic or a lenient parse.
    let err = parse_asyncapi(&doc(r#"{"asyncapi": 3}"#)).expect_err("numeric version");
    assert!(matches!(err, AsyncApiError::WrongShape { .. }), "{err:?}");

    // Missing version.
    let err = parse_asyncapi(&doc(r#"{}"#)).expect_err("missing version");
    assert!(
        matches!(err, AsyncApiError::MissingVersion { .. }),
        "{err:?}"
    );

    // 2.x refused outright.
    let err = parse_asyncapi(&doc(r#"{"asyncapi": "2.6.0"}"#)).expect_err("2.x refused");
    assert!(
        matches!(err, AsyncApiError::UnsupportedVersion { .. }),
        "{err:?}"
    );
}

#[test]
fn sections_with_wrong_types_degrade_to_unknown() {
    let spec = parse(r#"{"asyncapi": "3.1.0", "channels": []}"#);
    assert_eq!(spec.coverage, CoverageState::Unknown);
    assert!(notes_contain(&spec, "`/channels` is"), "{:?}", spec.notes);
    assert!(spec.channels.is_empty());

    let spec = parse(r#"{"asyncapi": "3.1.0", "operations": 42}"#);
    assert_eq!(spec.coverage, CoverageState::Unknown);
    assert!(notes_contain(&spec, "`/operations` is"), "{:?}", spec.notes);
    assert!(spec.operations.is_empty());
}

#[test]
fn channel_address_and_parameter_mismatches() {
    // parameters of the wrong type.
    let spec = parse(
        r##"{
        "asyncapi": "3.1.0",
        "channels": { "c": { "address": "a/{id}", "parameters": 42, "messages": {} } }
    }"##,
    );
    assert!(notes_contain(&spec, "`parameters` is"), "{:?}", spec.notes);
    assert_eq!(spec.channels["c"].coverage, CoverageState::Partial);

    // Address placeholder never declared.
    let spec = parse(
        r##"{
        "asyncapi": "3.1.0",
        "channels": { "c": { "address": "a/{id}", "messages": {} } }
    }"##,
    );
    assert!(notes_contain(&spec, "not declared"), "{:?}", spec.notes);

    // Declared parameter never used in the address.
    let spec = parse(
        r##"{
        "asyncapi": "3.1.0",
        "channels": { "c": { "address": "a/b", "parameters": { "id": {} }, "messages": {} } }
    }"##,
    );
    assert!(notes_contain(&spec, "do not appear"), "{:?}", spec.notes);

    // Address of the wrong type.
    let spec = parse(
        r##"{
        "asyncapi": "3.1.0",
        "channels": { "c": { "address": 42, "messages": {} } }
    }"##,
    );
    assert!(notes_contain(&spec, "`address` is"), "{:?}", spec.notes);
    assert_eq!(spec.channels["c"].address, None);

    // Null address is explicitly permitted by 3.0: no note, stays Verified.
    let spec = parse(
        r##"{
        "asyncapi": "3.1.0",
        "channels": { "c": { "address": null, "messages": {} } }
    }"##,
    );
    assert_eq!(
        spec.channels["c"].coverage,
        CoverageState::Verified,
        "{:?}",
        spec.notes
    );
    assert_eq!(spec.channels["c"].address, None);
}

#[test]
fn channel_messages_wrong_type_and_unresolvable_channel() {
    // messages of the wrong type.
    let spec = parse(
        r##"{
        "asyncapi": "3.1.0",
        "channels": { "c": { "address": "a", "messages": "nope" } }
    }"##,
    );
    assert!(notes_contain(&spec, "`messages` is"), "{:?}", spec.notes);
    assert_eq!(spec.channels["c"].coverage, CoverageState::Partial);

    // Channel that is an unresolvable $ref: present by id, Unknown coverage.
    let spec = parse(
        r##"{
        "asyncapi": "3.1.0",
        "channels": { "ghost": { "$ref": "#/components/channels/Ghost" } }
    }"##,
    );
    assert_eq!(spec.channels["ghost"].coverage, CoverageState::Unknown);
    assert!(spec.channels["ghost"].messages.is_empty());
    assert!(
        notes_contain(&spec, "could not be resolved"),
        "{:?}",
        spec.notes
    );
    assert_eq!(spec.coverage, CoverageState::Unknown);
}

fn with_operations(operations_json: &str) -> String {
    format!(
        r##"{{
        "asyncapi": "3.1.0",
        "channels": {{
            "orders": {{
                "address": "orders",
                "messages": {{ "Placed": {{ "payload": {{ "type": "object" }} }} }}
            }}
        }},
        "operations": {operations_json}
    }}"##
    )
}

#[test]
fn operation_action_and_channel_reference_misuse() {
    // Unresolvable operation $ref.
    let spec = parse(&with_operations(
        r##"{ "op": { "$ref": "#/missing/op" } }"##,
    ));
    assert!(
        notes_contain(&spec, "could not be resolved"),
        "{:?}",
        spec.notes
    );
    assert_eq!(spec.coverage, CoverageState::Unknown);
    assert!(spec.operations.is_empty());

    // 2.x-style action word: operation skipped, coverage Partial.
    let spec = parse(&with_operations(
        r##"{ "op": { "action": "publish", "channel": { "$ref": "#/channels/orders" } } }"##,
    ));
    assert!(
        notes_contain(&spec, "is not `send` or `receive`"),
        "{:?}",
        spec.notes
    );
    assert!(spec.operations.is_empty());
    assert_eq!(spec.coverage, CoverageState::Partial);

    // Missing action.
    let spec = parse(&with_operations(
        r##"{ "op": { "channel": { "$ref": "#/channels/orders" } } }"##,
    ));
    assert!(notes_contain(&spec, "has no `action`"), "{:?}", spec.notes);
    assert!(spec.operations.is_empty());

    // Channel reference that names a message, not a channel.
    let spec = parse(&with_operations(
        r##"{ "op": { "action": "send", "channel": { "$ref": "#/channels/orders/messages/Placed" } } }"##,
    ));
    assert!(
        notes_contain(&spec, "names a message rather than a channel"),
        "{:?}",
        spec.notes
    );
    assert!(
        !spec.operations.contains_key("op"),
        "unresolvable-channel ops are skipped: {:?}",
        spec.operations.keys().collect::<Vec<_>>()
    );

    // Channel reference outside /channels.
    let spec = parse(&with_operations(
        r##"{ "op": { "action": "send", "channel": { "$ref": "#/components/channels/X" } } }"##,
    ));
    assert!(
        notes_contain(&spec, "outside `/channels`"),
        "{:?}",
        spec.notes
    );

    // Inline (non-reference) channel object.
    let spec = parse(&with_operations(
        r##"{ "op": { "action": "send", "channel": { "address": "orders" } } }"##,
    ));
    assert!(
        notes_contain(&spec, "is not a reference"),
        "{:?}",
        spec.notes
    );

    // Operation without a channel at all.
    let spec = parse(&with_operations(r##"{ "op": { "action": "send" } }"##));
    assert!(notes_contain(&spec, "has no `channel`"), "{:?}", spec.notes);
    assert!(
        !spec.operations.contains_key("op"),
        "channel-less ops are skipped"
    );
}

#[test]
fn operation_message_reference_misuse() {
    let two_channels = |operations_json: &str| {
        format!(
            r##"{{
            "asyncapi": "3.1.0",
            "channels": {{
                "orders": {{
                    "address": "orders",
                    "messages": {{ "Placed": {{ "payload": {{ "type": "object" }} }} }}
                }},
                "billing": {{
                    "address": "billing",
                    "messages": {{ "Invoiced": {{ "payload": {{ "type": "object" }} }} }}
                }}
            }},
            "operations": {operations_json}
        }}"##
        )
    };

    // Message reference on the wrong channel: noted, key kept as declared.
    let spec = parse(&two_channels(
        r##"{ "op": { "action": "send", "channel": { "$ref": "#/channels/orders" }, "messages": [{ "$ref": "#/channels/billing/messages/Invoiced" }] } }"##,
    ));
    assert!(
        notes_contain(&spec, "is on channel `billing`, not `orders`"),
        "{:?}",
        spec.notes
    );
    assert!(
        spec.operations["op"].messages.contains("billing/Invoiced"),
        "{:?}",
        spec.operations["op"].messages
    );

    // Message reference that names the channel itself.
    let spec = parse(&two_channels(
        r##"{ "op": { "action": "send", "channel": { "$ref": "#/channels/orders" }, "messages": [{ "$ref": "#/channels/orders" }] } }"##,
    ));
    assert!(
        notes_contain(
            &spec,
            "names the channel `orders` rather than one of its messages"
        ),
        "{:?}",
        spec.notes
    );

    // Message reference outside the channel-message shape.
    let spec = parse(&two_channels(
        r##"{ "op": { "action": "send", "channel": { "$ref": "#/channels/orders" }, "messages": [{ "$ref": "#/components/messages/X" }] } }"##,
    ));
    assert!(
        notes_contain(&spec, "not a channel message reference"),
        "{:?}",
        spec.notes
    );

    // Inline message entry (not a reference).
    let spec = parse(&two_channels(
        r##"{ "op": { "action": "send", "channel": { "$ref": "#/channels/orders" }, "messages": [{ "payload": { "type": "object" } }] } }"##,
    ));
    assert!(
        notes_contain(&spec, "a message entry is not a reference"),
        "{:?}",
        spec.notes
    );

    // Messages field of the wrong type.
    let spec = parse(&two_channels(
        r##"{ "op": { "action": "send", "channel": { "$ref": "#/channels/orders" }, "messages": "nope" } }"##,
    ));
    assert!(notes_contain(&spec, "`messages` is"), "{:?}", spec.notes);

    // Explicitly empty message list applies to nothing.
    let spec = parse(&two_channels(
        r##"{ "op": { "action": "send", "channel": { "$ref": "#/channels/orders" }, "messages": [] } }"##,
    ));
    assert!(
        notes_contain(&spec, "declares an empty message list"),
        "{:?}",
        spec.notes
    );

    // Channel reference to an undeclared channel id.
    let spec = parse(&two_channels(
        r##"{ "op": { "action": "send", "channel": { "$ref": "#/channels/ghost" } } }"##,
    ));
    assert!(
        notes_contain(&spec, "not declared in `/channels`"),
        "{:?}",
        spec.notes
    );
    assert_eq!(spec.coverage, CoverageState::Unknown);

    // Unmodelled operation keywords (traits / reply) degrade to Partial.
    let spec = parse(&two_channels(
        r##"{ "op": { "action": "send", "channel": { "$ref": "#/channels/orders" }, "traits": [] } }"##,
    ));
    assert!(
        notes_contain(&spec, "`traits` is present and is not modelled"),
        "{:?}",
        spec.notes
    );
}

#[test]
fn message_traits_and_orphaned_messages_are_disclosed() {
    let spec = parse(
        r##"{
        "asyncapi": "3.1.0",
        "channels": {
            "orders": {
                "address": "orders",
                "messages": {
                    "Placed": { "payload": { "type": "object" }, "traits": [{ "headers": { "type": "object" } }] },
                    "Extra": { "payload": { "type": "object" } }
                }
            }
        },
        "operations": {
            "op": {
                "action": "send",
                "channel": { "$ref": "#/channels/orders" },
                "messages": [{ "$ref": "#/channels/orders/messages/Placed" }]
            }
        }
    }"##,
    );
    assert!(
        notes_contain(
            &spec,
            "`traits` is present and is not modelled; it may contribute"
        ),
        "{:?}",
        spec.notes
    );
    assert!(
        notes_contain(&spec, "no operation references them"),
        "{:?}",
        spec.notes
    );
    assert_eq!(spec.coverage, CoverageState::Partial);
}

#[test]
fn minimal_valid_document_stays_verified() {
    let spec = parse(&with_operations(
        r##"{ "op": { "action": "send", "channel": { "$ref": "#/channels/orders" } } }"##,
    ));
    assert_eq!(spec.coverage, CoverageState::Verified, "{:?}", spec.notes);
    assert_eq!(spec.operations["op"].channel, "orders");
    assert_eq!(spec.channels["orders"].messages.len(), 1);
}
