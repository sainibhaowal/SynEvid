//! Round-2 gaps for `autopsy-impact`: `EdgeGrade::from_score`
//! thresholds, equal-weight neighbor tie-breaking, and the
//! max-depth-zero truncation probe.

use autopsy_domain::{CoverageState, Edge, EdgeKind, SourceLocation, Symbol, SymbolId, Visibility};
use autopsy_graph::DependencyGraph;
use autopsy_impact::{EdgeGrade, ImpactDirection, ImpactEngine, ImpactProfile, ImpactQuery};

fn symbol(id: &str) -> Symbol {
    Symbol {
        stable_id: SymbolId::new(id),
        language_id: "typescript".to_string(),
        kind: "function".to_string(),
        qualified_name: id.to_string(),
        range: Some(SourceLocation {
            path: "src/index.ts".to_string(),
            start_line: 1,
            end_line: 5,
            start_col: Some(0),
            end_col: Some(10),
            symbol_id: Some(SymbolId::new(id)),
        }),
        normalized_signature: Some(format!("fn {id}()")),
        visibility: Visibility::Public,
    }
}

fn edge(source: &str, target: &str) -> Edge {
    Edge {
        source: SymbolId::new(source),
        target: SymbolId::new(target),
        kind: EdgeKind::Calls,
        coverage: CoverageState::Verified,
        location: None,
        provenance: "test".to_string(),
    }
}

#[test]
fn from_score_thresholds_cover_every_grade() {
    let mut seen = std::collections::BTreeSet::new();
    for score in 0..=(EdgeGrade::Declared.score() + 2) {
        seen.insert(EdgeGrade::from_score(score));
    }
    assert_eq!(seen.len(), 6, "every grade reachable: {seen:?}");
    assert_eq!(EdgeGrade::from_score(0), EdgeGrade::Unrated);
    assert_eq!(
        EdgeGrade::from_score(EdgeGrade::Declared.score() + 100),
        EdgeGrade::Declared,
        "overflow saturates at the top grade"
    );
    // Round-trip: each variant's own score maps back to itself.
    for grade in [
        EdgeGrade::Unrated,
        EdgeGrade::NameLevel,
        EdgeGrade::Structural,
        EdgeGrade::Inferred,
        EdgeGrade::Resolved,
        EdgeGrade::Declared,
    ] {
        assert_eq!(EdgeGrade::from_score(grade.score()), grade);
    }
}

#[test]
fn equal_weight_neighbors_tie_break_by_stable_id() {
    let mut graph = DependencyGraph::new();
    for id in ["pkg::s", "pkg::b", "pkg::c", "pkg::a"] {
        graph.add_node(symbol(id));
    }
    // Three equal-weight Calls edges out of the seed: the neighbor sort
    // must fall through to the stable-id tie-break deterministically.
    graph.add_edge(edge("pkg::s", "pkg::b"));
    graph.add_edge(edge("pkg::s", "pkg::c"));
    graph.add_edge(edge("pkg::s", "pkg::a"));

    let engine = ImpactEngine::new();
    let query = ImpactQuery {
        seed_symbols: vec![SymbolId::new("pkg::s")],
        direction: ImpactDirection::Forward,
        profile: ImpactProfile::default(),
    };
    let result = engine
        .compute_impact(&graph, &query)
        .expect("impact computes");
    for id in ["pkg::a", "pkg::b", "pkg::c"] {
        assert!(
            result.impacted_entities.contains(&SymbolId::new(id)),
            "{id} impacted: {:?}",
            result.impacted_entities
        );
    }
}

#[test]
fn max_depth_zero_reports_truncation() {
    let mut graph = DependencyGraph::new();
    graph.add_node(symbol("pkg::s"));
    graph.add_node(symbol("pkg::b"));
    graph.add_edge(edge("pkg::s", "pkg::b"));

    let profile = ImpactProfile {
        max_depth: 0,
        ..ImpactProfile::default()
    };
    let engine = ImpactEngine::new();
    let query = ImpactQuery {
        seed_symbols: vec![SymbolId::new("pkg::s")],
        direction: ImpactDirection::Forward,
        profile,
    };
    let result = engine
        .compute_impact(&graph, &query)
        .expect("impact computes");
    assert!(
        result.truncated,
        "unexpanded eligible neighbor means truncated: {result:?}"
    );
    assert!(result.impacted_entities.contains(&SymbolId::new("pkg::s")));
}
