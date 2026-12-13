//! Coverage-gap tests for `autopsy-graph` (llvm-cov all-targets:
//! lib.rs 79.85% before this batch): provenance builders, node update,
//! placeholder creation, sorted traversals with tie-breaks, removal,
//! file replacement, SCC/cycles, bounded reachability, induced
//! subgraphs, digest, and serde roundtrip.

use autopsy_domain::{CoverageState, Edge, EdgeKind, SourceLocation, Symbol, SymbolId, Visibility};
use autopsy_graph::{DependencyGraph, EdgeProvenance, GraphError};
use std::collections::{BTreeMap, BTreeSet};

fn sym(id: &str, name: &str, kind: &str, path: Option<&str>, sig: Option<&str>) -> Symbol {
    Symbol {
        stable_id: SymbolId::new(id),
        language_id: "rust".to_string(),
        kind: kind.to_string(),
        qualified_name: name.to_string(),
        range: path.map(|p| SourceLocation {
            path: p.to_string(),
            start_line: 1,
            end_line: 2,
            start_col: None,
            end_col: None,
            symbol_id: None,
        }),
        normalized_signature: sig.map(str::to_string),
        visibility: Visibility::Public,
    }
}

fn edge(src: &str, tgt: &str, kind: EdgeKind, prov: &str) -> Edge {
    Edge {
        source: SymbolId::new(src),
        target: SymbolId::new(tgt),
        kind,
        coverage: CoverageState::Verified,
        location: None,
        provenance: prov.to_string(),
    }
}

fn graph() -> DependencyGraph {
    let mut g = DependencyGraph::new();
    g.add_node(sym(
        "a",
        "pkg::a",
        "function",
        Some("src/a.rs"),
        Some("a()"),
    ));
    g.add_node(sym(
        "b",
        "pkg::b",
        "function",
        Some("src/b.rs"),
        Some("b()"),
    ));
    g.add_node(sym(
        "c",
        "pkg::c",
        "function",
        Some("src/b.rs"),
        Some("c()"),
    ));
    g.add_edge(edge("a", "b", EdgeKind::Calls, "p2"));
    g.add_edge(edge("a", "b", EdgeKind::Calls, "p1"));
    g.add_edge(edge("a", "b", EdgeKind::References, "p0"));
    g.add_edge(edge("c", "b", EdgeKind::Calls, "p1"));
    g
}

#[test]
fn provenance_builders_and_defaults() {
    let bare = EdgeProvenance::new("typescript", "static");
    assert_eq!(bare.adapter, "typescript");
    assert_eq!(bare.method, "static");
    assert!(bare.location.is_none());
    let loc = SourceLocation {
        path: "src/a.ts".to_string(),
        start_line: 3,
        end_line: 3,
        start_col: None,
        end_col: None,
        symbol_id: None,
    };
    let with_loc = bare.with_location(loc.clone());
    assert_eq!(with_loc.location, Some(loc));

    let empty = DependencyGraph::default();
    assert_eq!(empty.node_count(), 0);
    assert_eq!(empty.edge_count(), 0);
    assert!(empty.all_symbols_sorted().is_empty());
    assert!(empty.all_edges_sorted().is_empty());
    assert!(empty.strongly_connected_components().is_empty());
    assert!(empty.find_cycles().is_empty());
}

#[test]
fn placeholders_updates_and_lookup() {
    let mut g = DependencyGraph::new();
    // Edge between unknown nodes creates external placeholders.
    g.add_edge(edge("ghost-src", "ghost-dst", EdgeKind::Imports, "p"));
    assert_eq!(g.node_count(), 2);
    assert_eq!(
        g.get_node(&SymbolId::new("ghost-src")).unwrap().kind,
        "external"
    );
    assert!(g.contains_node(&SymbolId::new("ghost-dst")));
    assert!(g.get_node_index(&SymbolId::new("ghost-dst")).is_some());
    assert!(g.get_node_index(&SymbolId::new("nope")).is_none());
    assert_eq!(g.raw_graph().node_count(), 2);

    // Re-adding a symbol updates in place and indexes its file.
    let mut g = graph();
    let before = g.node_count();
    g.add_node(sym(
        "a",
        "pkg::a_renamed",
        "function",
        Some("src/a.rs"),
        Some("a2()"),
    ));
    assert_eq!(g.node_count(), before, "update does not duplicate");
    assert_eq!(
        g.get_node(&SymbolId::new("a")).unwrap().qualified_name,
        "pkg::a_renamed"
    );
    g.add_node(sym("d", "pkg::d", "function", Some("src/d.rs"), None));
    assert!(
        g.symbols_in_file("src/d.rs")
            .iter()
            .any(|s| s.stable_id.as_str() == "d")
    );
    assert!(g.symbols_in_file("src/missing.rs").is_empty());
}

#[test]
fn traversals_sort_with_tie_breaks() {
    let g = graph();
    // Successors of a: three edges to b sorted by kind then provenance.
    let succ = g.successors(&SymbolId::new("a"));
    assert_eq!(succ.len(), 3);
    assert!(succ.iter().all(|(s, _)| s.stable_id.as_str() == "b"));
    let provs: Vec<&str> = succ.iter().map(|(_, e)| e.provenance.as_str()).collect();
    // EdgeKind declaration order puts References before Calls; within a
    // kind, provenance breaks the tie ascending.
    assert_eq!(
        provs,
        ["p0", "p1", "p2"],
        "kind then provenance sort: {provs:?}"
    );
    assert!(g.successors(&SymbolId::new("ghost")).is_empty());

    let pred = g.predecessors(&SymbolId::new("b"));
    assert_eq!(pred.len(), 4);
    assert!(g.predecessors(&SymbolId::new("ghost")).is_empty());

    let out = g.outgoing_edges(&SymbolId::new("a"));
    assert_eq!(out.len(), 3);
    let incoming = g.incoming_edges(&SymbolId::new("b"));
    assert_eq!(incoming.len(), 4);
    assert!(g.outgoing_edges(&SymbolId::new("ghost")).is_empty());
    assert!(g.incoming_edges(&SymbolId::new("ghost")).is_empty());

    let between = g.edges_between(&SymbolId::new("a"), &SymbolId::new("b"));
    assert_eq!(between.len(), 3);
    let kinds: Vec<String> = between.iter().map(|e| e.kind.to_string()).collect();
    assert_eq!(
        kinds,
        ["references", "calls", "calls"],
        "sorted by kind: {kinds:?}"
    );
    assert!(
        g.edges_between(&SymbolId::new("b"), &SymbolId::new("a"))
            .is_empty()
    );

    let sorted = g.all_symbols_sorted();
    let ids: Vec<&str> = sorted.iter().map(|s| s.stable_id.as_str()).collect();
    assert_eq!(ids, ["a", "b", "c"]);
    assert_eq!(g.all_edges_sorted().len(), 4);
}

#[test]
fn removal_and_file_replacement() {
    let mut g = graph();
    let removed = g.remove_symbol(&SymbolId::new("b")).expect("b removed");
    assert_eq!(removed.stable_id.as_str(), "b");
    assert!(!g.contains_node(&SymbolId::new("b")));
    assert!(
        g.symbols_in_file("src/b.rs")
            .iter()
            .all(|s| s.stable_id.as_str() != "b")
    );
    assert!(
        g.remove_symbol(&SymbolId::new("b")).is_none(),
        "second removal is None"
    );
    assert_eq!(g.node_count(), 2, "indices rebuilt after swap-remove");

    // remove_file drops every symbol of the file.
    let mut g = graph();
    let removed = g.remove_file("src/b.rs");
    assert_eq!(removed.len(), 2, "b and c lived in src/b.rs");
    assert!(g.symbols_in_file("src/b.rs").is_empty());
    assert!(g.remove_file("src/missing.rs").is_empty());

    // update_file replaces symbols + edges of one file.
    let mut g = graph();
    g.update_file(
        "src/b.rs",
        vec![sym(
            "z",
            "pkg::z",
            "function",
            Some("src/b.rs"),
            Some("z()"),
        )],
        vec![edge("a", "z", EdgeKind::Calls, "new")],
    );
    assert!(g.contains_node(&SymbolId::new("z")));
    assert!(
        !g.contains_node(&SymbolId::new("c")),
        "old file symbols replaced"
    );
    assert!(
        g.edges_between(&SymbolId::new("a"), &SymbolId::new("z"))
            .len()
            == 1
    );

    // replace_file_edges swaps only edges sourced/located in the file.
    let mut g = graph();
    let sources: BTreeSet<SymbolId> = [SymbolId::new("c")].into_iter().collect();
    g.replace_file_edges(
        "src/b.rs",
        &sources,
        vec![edge("c", "a", EdgeKind::Calls, "fresh")],
    );
    assert_eq!(
        g.edges_between(&SymbolId::new("c"), &SymbolId::new("b"))
            .len(),
        0,
        "old c edge removed"
    );
    assert_eq!(
        g.edges_between(&SymbolId::new("c"), &SymbolId::new("a"))
            .len(),
        1,
        "replacement added"
    );
    assert_eq!(
        g.edges_between(&SymbolId::new("a"), &SymbolId::new("b"))
            .len(),
        3,
        "other edges untouched"
    );
}

#[test]
fn cycles_scc_bounded_reachability_and_subgraph() {
    let mut g = DependencyGraph::new();
    for (id, name) in [
        ("a", "pkg::a"),
        ("b", "pkg::b"),
        ("c", "pkg::c"),
        ("d", "pkg::d"),
    ] {
        g.add_node(sym(id, name, "function", Some("src/x.rs"), None));
    }
    g.add_edge(edge("a", "b", EdgeKind::Calls, "p"));
    g.add_edge(edge("b", "a", EdgeKind::Calls, "p"));
    g.add_edge(edge("b", "c", EdgeKind::Calls, "p"));
    g.add_edge(edge("c", "c", EdgeKind::Calls, "self"));

    let sccs = g.strongly_connected_components();
    assert!(
        sccs.iter().any(|s| s.len() == 2 && s[0].as_str() == "a"),
        "{sccs:?}"
    );
    let cycles = g.find_cycles();
    assert_eq!(cycles.len(), 2, "ab cycle + c self-loop: {cycles:?}");
    assert!(cycles.iter().all(|c| c.len() > 1 || c[0].as_str() == "c"));

    let fwd = g.bounded_forward_reachability(&SymbolId::new("a"), 10);
    assert_eq!(fwd.get(&SymbolId::new("a")), Some(&0));
    assert_eq!(fwd.get(&SymbolId::new("b")), Some(&1));
    assert_eq!(fwd.get(&SymbolId::new("c")), Some(&2));
    assert!(!fwd.contains_key(&SymbolId::new("d")));
    let shallow = g.bounded_forward_reachability(&SymbolId::new("a"), 1);
    assert_eq!(shallow.len(), 2, "depth bound respected");
    assert!(
        g.bounded_forward_reachability(&SymbolId::new("ghost"), 3)
            .is_empty()
    );

    let back = g.bounded_backward_reachability(&SymbolId::new("c"), 10);
    assert_eq!(back.get(&SymbolId::new("b")), Some(&1));
    assert_eq!(back.get(&SymbolId::new("a")), Some(&2));
    assert!(
        g.bounded_backward_reachability(&SymbolId::new("ghost"), 3)
            .is_empty()
    );
    assert_eq!(
        g.bounded_backward_reachability(&SymbolId::new("c"), 0)
            .len(),
        1,
        "zero depth is just the start"
    );

    // Induced subgraph keeps only internal edges.
    let keep: BTreeSet<SymbolId> = [
        SymbolId::new("a"),
        SymbolId::new("b"),
        SymbolId::new("ghost"),
    ]
    .into_iter()
    .collect();
    let sub = g.subgraph_for_symbols(&keep);
    assert_eq!(sub.node_count(), 2, "missing id ignored");
    assert_eq!(sub.edge_count(), 2, "a<->b kept, b->c excluded");
}

#[test]
fn digest_determinism_and_serde_roundtrip() {
    let g1 = graph();
    let g2 = graph();
    assert_eq!(
        g1.compute_digest(),
        g2.compute_digest(),
        "identical graphs digest identically"
    );
    assert_eq!(g1.compute_digest().len(), 64);

    let mut g3 = graph();
    g3.add_node(sym(
        "a",
        "pkg::a",
        "function",
        Some("src/a.rs"),
        Some("CHANGED()"),
    ));
    assert_ne!(
        g1.compute_digest(),
        g3.compute_digest(),
        "signature change alters digest"
    );

    let empty_a = DependencyGraph::new();
    let empty_b = DependencyGraph::new();
    assert_eq!(empty_a.compute_digest(), empty_b.compute_digest());

    // Canonical serde roundtrip preserves nodes, edges, and digest.
    let text = serde_json::to_string(&g1).expect("serializes");
    let back: DependencyGraph = serde_json::from_str(&text).expect("deserializes");
    assert_eq!(back.node_count(), g1.node_count());
    assert_eq!(back.edge_count(), g1.edge_count());
    assert_eq!(back.compute_digest(), g1.compute_digest());
    assert_eq!(
        back.get_node(&SymbolId::new("b")).unwrap().qualified_name,
        "pkg::b"
    );

    // from_symbols_and_edges constructor.
    let built = DependencyGraph::from_symbols_and_edges(
        vec![sym("x", "pkg::x", "function", None, None)],
        vec![edge("x", "y", EdgeKind::Calls, "p")],
    );
    assert_eq!(built.node_count(), 2, "target placeholder created");
    assert_eq!(built.edge_count(), 1);

    // GraphError display + serde conversion.
    let err = GraphError::SymbolNotFound(SymbolId::new("nope"));
    assert!(err.to_string().contains("nope"), "{err}");
    let ser_err: GraphError = serde_json::from_str::<BTreeMap<String, String>>("{")
        .unwrap_err()
        .into();
    assert!(
        matches!(ser_err, GraphError::SerializationError(_)),
        "{ser_err}"
    );
}
