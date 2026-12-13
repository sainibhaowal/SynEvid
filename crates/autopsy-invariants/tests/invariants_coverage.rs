//! Coverage-gap tests for `autopsy-invariants` (llvm-cov all-targets:
//! lib.rs 87.11% before this batch): every evaluator's Pass/Unknown/Fail
//! arms, api-compat honesty gate, kind-mismatch path, severity parsing,
//! pattern/layer matching fallbacks.

use autopsy_contracts::{CallableContract, InterfaceContract, NormalizedContract};
use autopsy_domain::{
    CoverageState, Edge, EdgeKind, FindingStatus, SnapshotId, SourceLocation, Symbol, SymbolId,
    Visibility,
};
use autopsy_graph::DependencyGraph;
use autopsy_invariants::{
    EvaluationContext, InvariantEvaluator, InvariantRule, InvariantScope, InvariantsConfig,
    RuleParameters,
};
use std::collections::BTreeMap;

fn sym(id: &str, path: &str) -> Symbol {
    Symbol {
        stable_id: SymbolId::new(id),
        language_id: "rust".to_string(),
        kind: "function".to_string(),
        qualified_name: format!("pkg::{id}"),
        range: Some(SourceLocation {
            path: path.to_string(),
            start_line: 1,
            end_line: 1,
            start_col: None,
            end_col: None,
            symbol_id: None,
        }),
        normalized_signature: Some("f()".to_string()),
        visibility: Visibility::Public,
    }
}

fn edge(src: &str, tgt: &str) -> Edge {
    Edge {
        source: SymbolId::new(src),
        target: SymbolId::new(tgt),
        kind: EdgeKind::Calls,
        coverage: CoverageState::Verified,
        location: Some(SourceLocation {
            path: "src/a.rs".to_string(),
            start_line: 1,
            end_line: 1,
            start_col: None,
            end_col: None,
            symbol_id: None,
        }),
        provenance: "test".to_string(),
    }
}

fn graph_with_edges(symbols: &[Symbol], edges: &[Edge]) -> DependencyGraph {
    DependencyGraph::from_symbols_and_edges(symbols.to_vec(), edges.to_vec())
}

fn rule(id: &str, kind: &str) -> InvariantRule {
    InvariantRule {
        id: id.to_string(),
        description: "test rule".to_string(),
        kind: kind.to_string(),
        severity: "error".to_string(),
        scope: None,
        rule: None,
    }
}

fn evaluate(
    rule: InvariantRule,
    graph: &DependencyGraph,
    baseline: Option<&DependencyGraph>,
    before: &BTreeMap<SymbolId, NormalizedContract>,
    after: &BTreeMap<SymbolId, NormalizedContract>,
    coverage: CoverageState,
) -> (FindingStatus, String) {
    let config = InvariantsConfig {
        version: "0.0.1".to_string(),
        invariants: vec![rule],
    };
    let ctx = EvaluationContext {
        snapshot_id: SnapshotId::new("snap-1"),
        analyzer_version: "0.0.1",
        graph,
        baseline_graph: baseline,
        diff: None,
        contracts_before: before,
        contracts_after: after,
        coverage_state: coverage,
    };
    let pairs = InvariantEvaluator::new()
        .evaluate(&config, &ctx)
        .expect("evaluates");
    assert_eq!(pairs.len(), 1);
    (pairs[0].0.status, pairs[0].0.message.clone())
}

fn cyclic_graph() -> DependencyGraph {
    graph_with_edges(
        &[sym("a", "src/a.rs"), sym("b", "src/b.rs")],
        &[edge("a", "b"), edge("b", "a")],
    )
}

#[test]
fn forbidden_dependency_status_matrix() {
    let empty = BTreeMap::new();
    let cyclic = cyclic_graph();

    let mut r = rule("no-deps", "forbidden_dependency");
    r.scope = Some(InvariantScope {
        source: Some("*".into()),
        target: Some("*".into()),
    });
    let (status, msg) = evaluate(
        r.clone(),
        &cyclic,
        None,
        &empty,
        &empty,
        CoverageState::Verified,
    );
    assert_eq!(status, FindingStatus::Fail);
    assert!(msg.contains("Forbidden dependency"), "{msg}");

    // No violations: Verified coverage passes, Partial/Unknown degrade honestly.
    let plain = graph_with_edges(&[sym("a", "src/a.rs")], &[]);
    let (status, _) = evaluate(
        r.clone(),
        &plain,
        None,
        &empty,
        &empty,
        CoverageState::Verified,
    );
    assert_eq!(status, FindingStatus::Pass);
    for coverage in [CoverageState::Partial, CoverageState::Unknown] {
        let (status, _) = evaluate(r.clone(), &plain, None, &empty, &empty, coverage);
        assert_eq!(status, FindingStatus::Unknown, "{coverage:?} must not pass");
    }

    // Non-matching scope patterns: no violation even on a cyclic graph.
    r.scope = Some(InvariantScope {
        source: Some("nowhere/**".into()),
        target: Some("*".into()),
    });
    let (status, _) = evaluate(r, &cyclic, None, &empty, &empty, CoverageState::Verified);
    assert_eq!(status, FindingStatus::Pass);

    // Invalid glob pattern falls back to substring matching.
    let mut r = rule("no-deps", "forbidden_dependency");
    r.scope = Some(InvariantScope {
        source: Some("[".into()),
        target: Some("*".into()),
    });
    let bracketed = graph_with_edges(
        &[sym("a", "src/[draft].rs"), sym("b", "src/b.rs")],
        &[edge("a", "b")],
    );
    let (status, _) = evaluate(r, &bracketed, None, &empty, &empty, CoverageState::Verified);
    assert_eq!(
        status,
        FindingStatus::Fail,
        "invalid glob falls back to substring contains"
    );
}

#[test]
fn layers_rule_violation_pass_and_unknown() {
    let empty = BTreeMap::new();
    let mut r = rule("layers-rule", "layers");
    r.rule = Some(RuleParameters {
        layers: vec![
            "presentation".to_string(),
            "application".to_string(),
            "domain".to_string(),
        ],
        allowed_cycles: vec![],
    });

    // domain (idx 2) depending on presentation (idx 0) is an upward violation.
    let bad = graph_with_edges(
        &[
            sym("dom", "src/domain/model.ts"),
            sym("pres", "src/presentation/ui.ts"),
        ],
        &[edge("dom", "pres")],
    );
    let (status, msg) = evaluate(
        r.clone(),
        &bad,
        None,
        &empty,
        &empty,
        CoverageState::Verified,
    );
    assert_eq!(status, FindingStatus::Fail);
    assert!(msg.contains("Layer architecture"), "{msg}");

    // presentation -> domain is the allowed direction.
    let good = graph_with_edges(
        &[
            sym("pres", "src/presentation/ui.ts"),
            sym("dom", "src/domain/model.ts"),
        ],
        &[edge("pres", "dom")],
    );
    let (status, _) = evaluate(
        r.clone(),
        &good,
        None,
        &empty,
        &empty,
        CoverageState::Verified,
    );
    assert_eq!(status, FindingStatus::Pass);

    // Edges touching no layer are ignored; Partial coverage degrades to Unknown.
    let unlayered = graph_with_edges(&[sym("x", "src/misc/x.ts")], &[]);
    let (status, _) = evaluate(
        r.clone(),
        &unlayered,
        None,
        &empty,
        &empty,
        CoverageState::Verified,
    );
    assert_eq!(status, FindingStatus::Pass);
    let (status, _) = evaluate(r, &unlayered, None, &empty, &empty, CoverageState::Partial);
    assert_eq!(status, FindingStatus::Unknown);
}

#[test]
fn no_new_cycles_vs_baseline() {
    let empty = BTreeMap::new();
    let cyclic = cyclic_graph();
    let r = rule("no-cycles", "no_new_cycle");

    // No baseline: the cycle is new.
    let (status, msg) = evaluate(
        r.clone(),
        &cyclic,
        None,
        &empty,
        &empty,
        CoverageState::Verified,
    );
    assert_eq!(status, FindingStatus::Fail);
    assert!(msg.contains("new cyclic"), "{msg}");

    // Same cycle in baseline: not new.
    let (status, _) = evaluate(
        r.clone(),
        &cyclic,
        Some(&cyclic),
        &empty,
        &empty,
        CoverageState::Verified,
    );
    assert_eq!(status, FindingStatus::Pass);

    // Acyclic current graph passes even though baseline had a cycle.
    let acyclic = graph_with_edges(
        &[sym("a", "src/a.rs"), sym("b", "src/b.rs")],
        &[edge("a", "b")],
    );
    let (status, _) = evaluate(
        r,
        &acyclic,
        Some(&cyclic),
        &empty,
        &empty,
        CoverageState::Verified,
    );
    assert_eq!(status, FindingStatus::Pass);
}

fn callable(owner: &str, visibility: Visibility, ret: &str) -> NormalizedContract {
    NormalizedContract::Callable(CallableContract {
        owner: SymbolId::new(owner),
        name: owner.rsplit("::").next().unwrap_or(owner).to_string(),
        visibility,
        parameters: vec![],
        return_type: Some(ret.to_string()),
        type_parameters: vec![],
        is_async: false,
    })
}

#[test]
fn api_compat_gate_breaking_kinds_and_coverage() {
    let r = rule("api-compat", "api_compatibility");
    let g = graph_with_edges(&[sym("api", "src/api.rs")], &[]);
    let empty = BTreeMap::new();

    // Honesty gate: no baseline contracts -> Unknown, never vacuous Pass.
    let (status, msg) = evaluate(r.clone(), &g, None, &empty, &empty, CoverageState::Verified);
    assert_eq!(status, FindingStatus::Unknown);
    assert!(msg.contains("No baseline contracts"), "{msg}");

    let before: BTreeMap<SymbolId, NormalizedContract> = [(
        SymbolId::new("api"),
        callable("api", Visibility::Public, "number"),
    )]
    .into_iter()
    .collect();

    // Breaking return-type change on a public contract.
    let after: BTreeMap<SymbolId, NormalizedContract> = [(
        SymbolId::new("api"),
        callable("api", Visibility::Public, "string"),
    )]
    .into_iter()
    .collect();
    let (status, msg) = evaluate(
        r.clone(),
        &g,
        None,
        &before,
        &after,
        CoverageState::Verified,
    );
    assert_eq!(status, FindingStatus::Fail);
    assert!(msg.contains("breaking"), "{msg}");

    // Kind mismatch (callable -> interface) is recorded as breaking.
    let mismatched: BTreeMap<SymbolId, NormalizedContract> = [(
        SymbolId::new("api"),
        NormalizedContract::Interface(InterfaceContract {
            owner: SymbolId::new("api"),
            name: "api".to_string(),
            visibility: Visibility::Public,
            properties: BTreeMap::new(),
            methods: BTreeMap::new(),
        }),
    )]
    .into_iter()
    .collect();
    let (status, _) = evaluate(
        r.clone(),
        &g,
        None,
        &before,
        &mismatched,
        CoverageState::Verified,
    );
    assert_eq!(
        status,
        FindingStatus::Fail,
        "kind mismatch counts as breaking"
    );

    // Non-public contracts are unconstrained.
    let internal_before: BTreeMap<SymbolId, NormalizedContract> = [(
        SymbolId::new("api"),
        callable("api", Visibility::Internal, "number"),
    )]
    .into_iter()
    .collect();
    let (status, _) = evaluate(
        r.clone(),
        &g,
        None,
        &internal_before,
        &after,
        CoverageState::Verified,
    );
    assert_eq!(
        status,
        FindingStatus::Pass,
        "internal contract changes are not api-breaking"
    );

    // Unchanged public contract passes under Verified, degrades under Partial.
    let (status, _) = evaluate(
        r.clone(),
        &g,
        None,
        &before,
        &before,
        CoverageState::Verified,
    );
    assert_eq!(status, FindingStatus::Pass);
    let (status, _) = evaluate(
        r.clone(),
        &g,
        None,
        &before,
        &before,
        CoverageState::Partial,
    );
    assert_eq!(status, FindingStatus::Unknown);

    // Symbol present before but gone after: skipped, still Pass.
    let (status, _) = evaluate(r, &g, None, &before, &empty, CoverageState::Verified);
    assert_eq!(status, FindingStatus::Pass);
}

#[test]
fn severity_parsing_and_unknown_kind_error() {
    let empty = BTreeMap::new();
    let g = graph_with_edges(&[sym("a", "src/a.rs")], &[]);
    for (severity, expected) in [
        ("error", "Error"),
        ("ERROR", "Error"),
        ("warning", "Warning"),
        ("info", "Info"),
        ("bogus", "Info"),
    ] {
        let mut r = rule("sev", "no_new_cycle");
        r.severity = severity.to_string();
        let config = InvariantsConfig {
            version: "0.0.1".to_string(),
            invariants: vec![r],
        };
        let ctx = EvaluationContext {
            snapshot_id: SnapshotId::new("s"),
            analyzer_version: "0.0.1",
            graph: &g,
            baseline_graph: None,
            diff: None,
            contracts_before: &empty,
            contracts_after: &empty,
            coverage_state: CoverageState::Verified,
        };
        let pairs = InvariantEvaluator::new()
            .evaluate(&config, &ctx)
            .expect("evaluates");
        assert_eq!(
            format!("{:?}", pairs[0].0.severity),
            expected,
            "severity {severity}"
        );
    }

    // Unknown rule kind is an Evaluation error (never silently passed).
    let config = InvariantsConfig {
        version: "0.0.1".to_string(),
        invariants: vec![rule("x", "bogus_kind")],
    };
    let ctx = EvaluationContext {
        snapshot_id: SnapshotId::new("s"),
        analyzer_version: "0.0.1",
        graph: &g,
        baseline_graph: None,
        diff: None,
        contracts_before: &empty,
        contracts_after: &empty,
        coverage_state: CoverageState::Verified,
    };
    let err = InvariantEvaluator::new()
        .evaluate(&config, &ctx)
        .expect_err("unknown kind");
    assert!(err.to_string().contains("Unknown invariant kind"), "{err}");

    // Empty rule set evaluates to no findings.
    let config = InvariantsConfig {
        version: "0.0.1".to_string(),
        invariants: vec![],
    };
    assert!(
        InvariantEvaluator::new()
            .evaluate(&config, &ctx)
            .unwrap()
            .is_empty()
    );
}
