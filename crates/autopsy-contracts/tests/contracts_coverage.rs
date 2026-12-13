//! Coverage-gap tests for `autopsy-contracts` (llvm-cov: crate 70.26%
//! before this batch): every compatibility rule branch, kind mismatches,
//! visibility ranking, digest and domain-contract conversion.

use autopsy_contracts::{
    CallableContract, ContractCompatibilityChecker, ContractError, InterfaceContract,
    NormalizedContract, ParameterModel, PropertyModel,
};
use autopsy_domain::{SymbolId, Visibility};
use std::collections::BTreeMap;

fn param(name: &str) -> ParameterModel {
    ParameterModel::new(name).with_type("number")
}

fn callable(params: Vec<ParameterModel>) -> NormalizedContract {
    NormalizedContract::Callable(CallableContract {
        owner: SymbolId::new("calc::add"),
        name: "add".to_string(),
        visibility: Visibility::Public,
        parameters: params,
        return_type: Some("number".to_string()),
        type_parameters: Vec::new(),
        is_async: false,
    })
}

fn iface(
    props: Vec<PropertyModel>,
    methods: BTreeMap<String, CallableContract>,
) -> NormalizedContract {
    NormalizedContract::Interface(InterfaceContract {
        owner: SymbolId::new("models::User"),
        name: "User".to_string(),
        visibility: Visibility::Public,
        properties: props.into_iter().map(|p| (p.name.clone(), p)).collect(),
        methods,
    })
}

fn check(
    before: &NormalizedContract,
    after: &NormalizedContract,
) -> autopsy_contracts::ContractCompatibilityResult {
    ContractCompatibilityChecker::new()
        .check(before, after)
        .expect("same-kind check")
}

#[test]
fn model_builders_and_accessors() {
    let p = ParameterModel::new("x")
        .with_type("string")
        .optional()
        .with_default();
    assert_eq!(p.name, "x");
    assert_eq!(p.type_annotation.as_deref(), Some("string"));
    assert!(p.is_optional && p.has_default);
    let plain = ParameterModel::new("y");
    assert!(plain.type_annotation.is_none() && !plain.is_optional && !plain.has_default);

    let prop = PropertyModel::new("id")
        .with_type("string")
        .optional()
        .readonly();
    assert_eq!(prop.type_annotation.as_deref(), Some("string"));
    assert!(prop.is_optional && prop.is_readonly);
    let plain_prop = PropertyModel::new("z");
    assert!(!plain_prop.is_optional && !plain_prop.is_readonly);

    let callable_c = callable(vec![param("a")]);
    assert_eq!(callable_c.owner(), &SymbolId::new("calc::add"));
    assert_eq!(callable_c.visibility(), Visibility::Public);

    let iface_c = iface(vec![PropertyModel::new("id")], BTreeMap::new());
    assert_eq!(iface_c.owner(), &SymbolId::new("models::User"));
    assert_eq!(iface_c.visibility(), Visibility::Public);

    // The checker is a unit struct (also constructible via Default).
    let _checker = ContractCompatibilityChecker;
}

#[test]
fn callable_breaking_rules() {
    // Visibility reduction is breaking; widening is not.
    let mut before = callable(vec![param("a")]);
    if let NormalizedContract::Callable(c) = &mut before {
        c.visibility = Visibility::Public;
    }
    let mut after = before.clone();
    if let NormalizedContract::Callable(c) = &mut after {
        c.visibility = Visibility::Internal;
    }
    let res = check(&before, &after);
    assert!(res.is_breaking && !res.is_compatible);
    assert!(
        res.reasons.iter().any(|r| r.contains("Visibility reduced")),
        "{:?}",
        res.reasons
    );
    let widened = check(&after, &before);
    assert!(
        widened.is_compatible,
        "widening visibility is compatible: {:?}",
        widened.reasons
    );

    // Return type change.
    let mut after = before.clone();
    if let NormalizedContract::Callable(c) = &mut after {
        c.return_type = Some("string".to_string());
    }
    let res = check(&before, &after);
    assert!(
        res.reasons
            .iter()
            .any(|r| r.contains("Return type modified")),
        "{:?}",
        res.reasons
    );

    // Removed parameter.
    let b = callable(vec![param("a"), param("b")]);
    let a = callable(vec![param("a")]);
    let res = check(&b, &a);
    assert_eq!(res.reasons, vec!["Parameter 'b' removed".to_string()]);

    // Added parameter with a default is compatible.
    let b = callable(vec![param("a")]);
    let a = callable(vec![
        param("a"),
        ParameterModel::new("b").with_type("number").with_default(),
    ]);
    assert!(check(&b, &a).is_compatible);

    // Parameter type change.
    let b = callable(vec![ParameterModel::new("a").with_type("number")]);
    let a = callable(vec![ParameterModel::new("a").with_type("string")]);
    let res = check(&b, &a);
    assert_eq!(res.reasons.len(), 1);
    assert!(res.reasons[0].contains("type changed"), "{:?}", res.reasons);

    // Identical contracts are compatible.
    assert!(check(&b, &b).is_compatible);
}

#[test]
fn interface_breaking_rules() {
    let method = |name: &str| CallableContract {
        owner: SymbolId::new(format!("models::User::{name}")),
        name: name.to_string(),
        visibility: Visibility::Public,
        parameters: vec![],
        return_type: Some("void".to_string()),
        type_parameters: vec![],
        is_async: false,
    };
    let mut methods = BTreeMap::new();
    methods.insert("save".to_string(), method("save"));
    methods.insert("load".to_string(), method("load"));

    let before = iface(
        vec![
            PropertyModel::new("id").with_type("string"),
            PropertyModel::new("name").with_type("string"),
        ],
        methods.clone(),
    );

    // Required property added + property type changed + became readonly +
    // method removed + method signature changed (prefixed sub-reason).
    let mut after_methods = methods.clone();
    if let Some(m) = after_methods.get_mut("save") {
        m.return_type = Some("bool".to_string());
    }
    after_methods.remove("load");
    let after = iface(
        vec![
            PropertyModel::new("id").with_type("number").readonly(),
            PropertyModel::new("email").with_type("string"),
            PropertyModel::new("nickname")
                .with_type("string")
                .optional(),
        ],
        after_methods,
    );
    let res = check(&before, &after);
    assert!(res.is_breaking);
    let joined = res.reasons.join("\n");
    for needle in [
        "Property 'name' removed from interface",
        "Required property 'email' added to interface",
        "Property 'id' type changed",
        "Property 'id' became readonly",
        "Method 'load' removed from interface",
        "Method 'save': Return type modified",
    ] {
        assert!(joined.contains(needle), "missing {needle:?}: {joined}");
    }
    assert!(
        !joined.contains("nickname"),
        "optional property addition is compatible: {joined}"
    );

    // Visibility reduction on the interface itself.
    let mut reduced = before.clone();
    if let NormalizedContract::Interface(i) = &mut reduced {
        i.visibility = Visibility::Private;
    }
    let res = check(&before, &reduced);
    assert!(
        res.reasons.iter().any(|r| r.contains("Visibility reduced")),
        "{:?}",
        res.reasons
    );
}

#[test]
fn kind_mismatch_both_directions() {
    let checker = ContractCompatibilityChecker::new();
    let c = callable(vec![]);
    let i = iface(vec![], BTreeMap::new());
    let err = checker.check(&c, &i).expect_err("callable->interface");
    assert!(
        matches!(
            err,
            ContractError::KindMismatch {
                before_kind: "callable",
                after_kind: "interface"
            }
        ),
        "{err}"
    );
    let err = checker.check(&i, &c).expect_err("interface->callable");
    assert!(
        matches!(
            err,
            ContractError::KindMismatch {
                before_kind: "interface",
                after_kind: "callable"
            }
        ),
        "{err}"
    );
}

#[test]
fn digest_and_domain_conversion() {
    let c = callable(vec![
        ParameterModel::new("req").with_type("string"),
        ParameterModel::new("opt").optional(),
    ]);
    let d1 = c.digest().expect("digest");
    let d2 = c.digest().expect("digest again");
    assert_eq!(d1, d2, "digest is deterministic");
    assert_eq!(d1.len(), 64);

    let domain = c.to_domain_contract();
    assert_eq!(domain.owner, SymbolId::new("calc::add"));
    assert_eq!(domain.visibility, Visibility::Public);
    assert_eq!(
        domain.inputs,
        vec!["req: string".to_string(), "opt?: any".to_string()]
    );
    assert_eq!(domain.output.as_deref(), Some("number"));
    assert!(domain.effects.is_empty());

    let iface_c = iface(
        vec![
            PropertyModel::new("id").with_type("string"),
            PropertyModel::new("nick").optional(),
        ],
        BTreeMap::new(),
    );
    let domain = iface_c.to_domain_contract();
    assert_eq!(
        domain.inputs,
        vec!["id: string".to_string(), "nick?: any".to_string()]
    );
    assert_eq!(domain.output, None);
    assert_ne!(
        iface_c.digest().unwrap(),
        d1,
        "different contracts digest differently"
    );

    // Serde error variant exists and formats.
    let err: ContractError = serde_json::from_str::<NormalizedContract>("not json")
        .unwrap_err()
        .into();
    assert!(err.to_string().contains("Serialization"), "{err}");
}
