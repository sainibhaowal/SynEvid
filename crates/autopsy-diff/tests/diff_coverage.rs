//! Coverage-gap tests for `autopsy-diff` (llvm-cov: crate 70.83% before
//! this batch): every delta kind, ambiguous rename rules, contract
//! breaking classification, edge coverage changes, frontier/changeset.

use autopsy_diff::{ContractDelta, DiffEngine, DiffInput, EdgeDelta, FileDelta, SymbolDelta};
use autopsy_domain::{
    Contract, CoverageState, Edge, EdgeKind, FileUnit, SnapshotId, SourceLocation, Symbol,
    SymbolId, Visibility,
};
use autopsy_graph::DependencyGraph;
use std::collections::BTreeMap;

fn sym(
    id: &str,
    name: &str,
    kind: &str,
    vis: Visibility,
    path: Option<&str>,
    line: u32,
    sig: Option<&str>,
) -> Symbol {
    Symbol {
        stable_id: SymbolId::new(id),
        language_id: "rust".to_string(),
        kind: kind.to_string(),
        qualified_name: name.to_string(),
        range: path.map(|p| SourceLocation {
            path: p.to_string(),
            start_line: line,
            end_line: line,
            start_col: None,
            end_col: None,
            symbol_id: None,
        }),
        normalized_signature: sig.map(str::to_string),
        visibility: vis,
    }
}

fn file(path: &str, hash: &str) -> (String, FileUnit) {
    (
        path.to_string(),
        FileUnit {
            path: path.to_string(),
            language: "rust".to_string(),
            content_hash: hash.to_string(),
            is_generated: false,
        },
    )
}

fn edge(src: &str, tgt: &str, kind: EdgeKind, cov: CoverageState) -> Edge {
    Edge {
        source: SymbolId::new(src),
        target: SymbolId::new(tgt),
        kind,
        coverage: cov,
        location: None,
        provenance: "prov".to_string(),
    }
}

fn graph(symbols: &[Symbol], edges: &[Edge]) -> DependencyGraph {
    let mut g = DependencyGraph::new();
    for s in symbols {
        g.add_node(s.clone());
    }
    for e in edges {
        g.add_edge(e.clone());
    }
    g
}

fn compute(
    before_files: &BTreeMap<String, FileUnit>,
    after_files: &BTreeMap<String, FileUnit>,
    before_g: &DependencyGraph,
    after_g: &DependencyGraph,
    before_c: &[Contract],
    after_c: &[Contract],
) -> autopsy_diff::SemanticDiff {
    DiffEngine::compute_diff(DiffInput {
        before_snapshot_id: SnapshotId::new("before"),
        after_snapshot_id: SnapshotId::new("after"),
        before_files,
        after_files,
        before_graph: before_g,
        after_graph: after_g,
        before_contracts: before_c,
        after_contracts: after_c,
    })
}

fn files(pairs: &[(&str, &str)]) -> BTreeMap<String, FileUnit> {
    pairs.iter().map(|(p, h)| file(p, h)).collect()
}

#[test]
fn file_deltas_modified_added_deleted_renamed_ambiguous() {
    let before = files(&[
        ("keep.rs", "h1"),
        ("mod.rs", "h2"),
        ("del.rs", "h3"),
        ("old.rs", "h4"),
        ("amb1.rs", "h5"),
        ("amb2.rs", "h5"),
    ]);
    let after = files(&[
        ("keep.rs", "h1"),
        ("mod.rs", "h2b"),
        ("new.rs", "h9"),
        ("new-name.rs", "h4"),
        ("amb-new1.rs", "h5"),
        ("amb-new2.rs", "h5"),
    ]);
    let empty = graph(&[], &[]);
    let diff = compute(&before, &after, &empty, &empty, &[], &[]);

    let paths: Vec<&str> = diff.file_deltas.iter().map(|d| d.path()).collect();
    assert!(paths.contains(&"mod.rs"), "modified: {paths:?}");
    assert!(
        paths.contains(&"new-name.rs"),
        "renamed target path: {paths:?}"
    );
    assert!(paths.contains(&"del.rs"), "deleted: {paths:?}");
    assert!(paths.contains(&"new.rs"), "added: {paths:?}");
    // Ambiguous same-hash files stay Added+Deleted, never guessed renames.
    for p in ["amb1.rs", "amb2.rs", "amb-new1.rs", "amb-new2.rs"] {
        assert!(paths.contains(&p), "ambiguous {p}: {paths:?}");
    }
    assert!(!paths.contains(&"keep.rs"), "unchanged file has no delta");

    assert!(
        diff.file_deltas
            .iter()
            .any(|d| matches!(d, FileDelta::Modified { path, .. } if path == "mod.rs"))
    );
    assert!(diff.file_deltas.iter().any(|d| matches!(d, FileDelta::Renamed { old_path, new_path, .. } if old_path == "old.rs" && new_path == "new-name.rs")));
    assert_eq!(diff.summary.files_modified, 1);
    assert_eq!(diff.summary.files_renamed, 1);
    assert_eq!(diff.summary.files_deleted, 3, "del + 2 ambiguous");
    assert_eq!(diff.summary.files_added, 3, "new + 2 ambiguous");
}

#[test]
fn symbol_deltas_all_kinds() {
    let s = |id: &str,
             name: &str,
             kind: &str,
             vis: Visibility,
             path: Option<&str>,
             line: u32,
             sig: Option<&str>| { sym(id, name, kind, vis, path, line, sig) };
    let before_syms = vec![
        s(
            "s-moved",
            "pkg::moved",
            "function",
            Visibility::Public,
            Some("a.rs"),
            1,
            Some("f()"),
        ),
        s(
            "s-kind",
            "pkg::kindy",
            "function",
            Visibility::Public,
            Some("a.rs"),
            2,
            Some("k()"),
        ),
        s(
            "s-vis",
            "pkg::visy",
            "function",
            Visibility::Public,
            Some("a.rs"),
            3,
            Some("v()"),
        ),
        s(
            "s-sig",
            "pkg::sigy",
            "function",
            Visibility::Public,
            Some("a.rs"),
            4,
            Some("s(x)"),
        ),
        s(
            "s-body",
            "pkg::body",
            "function",
            Visibility::Public,
            Some("a.rs"),
            5,
            Some("b()"),
        ),
        s(
            "s-gone",
            "pkg::gone",
            "function",
            Visibility::Public,
            Some("a.rs"),
            6,
            Some("g()"),
        ),
        s(
            "old-id",
            "pkg::oldname",
            "function",
            Visibility::Public,
            Some("src.rs"),
            1,
            Some("r()"),
        ),
        s(
            "amb1",
            "pkg::amb1",
            "function",
            Visibility::Public,
            Some("src.rs"),
            2,
            Some("h()"),
        ),
        s(
            "amb2",
            "pkg::amb2",
            "function",
            Visibility::Public,
            Some("src.rs"),
            3,
            Some("h()"),
        ),
        s(
            "s-same",
            "pkg::same",
            "function",
            Visibility::Public,
            Some("a.rs"),
            9,
            Some("same()"),
        ),
        s(
            "s-norange",
            "pkg::norange",
            "function",
            Visibility::Public,
            None,
            0,
            Some("n()"),
        ),
    ];
    let after_syms = vec![
        s(
            "s-moved",
            "pkg::moved",
            "function",
            Visibility::Public,
            Some("b.rs"),
            1,
            Some("f()"),
        ),
        s(
            "s-kind",
            "pkg::kindy",
            "method",
            Visibility::Public,
            Some("a.rs"),
            2,
            Some("k()"),
        ),
        s(
            "s-vis",
            "pkg::visy",
            "function",
            Visibility::Private,
            Some("a.rs"),
            3,
            Some("v()"),
        ),
        s(
            "s-sig",
            "pkg::sigy",
            "function",
            Visibility::Public,
            Some("a.rs"),
            4,
            Some("s(x, y)"),
        ),
        s(
            "s-body",
            "pkg::body",
            "function",
            Visibility::Public,
            Some("a.rs"),
            7,
            Some("b()"),
        ),
        s(
            "new-id",
            "pkg::newname",
            "function",
            Visibility::Public,
            Some("src.rs"),
            1,
            Some("r()"),
        ),
        s(
            "amb-new",
            "pkg::ambnew",
            "function",
            Visibility::Public,
            Some("src.rs"),
            2,
            Some("h()"),
        ),
        s(
            "s-same",
            "pkg::same",
            "function",
            Visibility::Public,
            Some("a.rs"),
            9,
            Some("same()"),
        ),
        s(
            "s-norange",
            "pkg::norange",
            "method",
            Visibility::Public,
            None,
            0,
            Some("n()"),
        ),
        s(
            "s-new",
            "pkg::new",
            "function",
            Visibility::Public,
            Some("a.rs"),
            10,
            Some("new()"),
        ),
    ];
    let before_g = graph(&before_syms, &[]);
    let after_g = graph(&after_syms, &[]);
    let no_files = BTreeMap::new();
    let diff = compute(&no_files, &no_files, &before_g, &after_g, &[], &[]);

    let has = |pred: &dyn Fn(&SymbolDelta) -> bool| diff.symbol_deltas.iter().any(pred);
    assert!(
        has(
            &|d| matches!(d, SymbolDelta::Moved { symbol_id, old_path, new_path } if symbol_id.as_str() == "s-moved" && old_path == "a.rs" && new_path == "b.rs")
        ),
        "{:?}",
        diff.symbol_deltas
    );
    assert!(has(
        &|d| matches!(d, SymbolDelta::KindModified { symbol_id, old_kind, new_kind, .. } if symbol_id.as_str() == "s-kind" && old_kind == "function" && new_kind == "method")
    ));
    assert!(
        has(
            &|d| matches!(d, SymbolDelta::KindModified { symbol_id, path, .. } if symbol_id.as_str() == "s-norange" && path.is_empty())
        ),
        "range-less kind change uses empty path"
    );
    assert!(has(
        &|d| matches!(d, SymbolDelta::VisibilityModified { symbol_id, new_visibility, .. } if symbol_id.as_str() == "s-vis" && *new_visibility == Visibility::Private)
    ));
    assert!(has(
        &|d| matches!(d, SymbolDelta::SignatureModified { symbol_id, new_signature, .. } if symbol_id.as_str() == "s-sig" && new_signature.as_deref() == Some("s(x, y)"))
    ));
    assert!(has(
        &|d| matches!(d, SymbolDelta::BodyModified { symbol_id, .. } if symbol_id.as_str() == "s-body")
    ));
    assert!(
        has(
            &|d| matches!(d, SymbolDelta::Renamed { old_id, new_id, .. } if old_id.as_str() == "old-id" && new_id.as_str() == "new-id")
        ),
        "unique rename matched"
    );
    // Ambiguous rename candidates stay Removed+Added.
    assert!(has(
        &|d| matches!(d, SymbolDelta::Removed { symbol } if symbol.stable_id.as_str() == "amb1")
    ));
    assert!(has(
        &|d| matches!(d, SymbolDelta::Removed { symbol } if symbol.stable_id.as_str() == "amb2")
    ));
    assert!(has(
        &|d| matches!(d, SymbolDelta::Added { symbol } if symbol.stable_id.as_str() == "amb-new")
    ));
    assert!(has(
        &|d| matches!(d, SymbolDelta::Added { symbol } if symbol.stable_id.as_str() == "s-new")
    ));
    assert!(has(
        &|d| matches!(d, SymbolDelta::Removed { symbol } if symbol.stable_id.as_str() == "s-gone")
    ));
    assert!(
        !diff
            .symbol_deltas
            .iter()
            .any(|d| d.symbol_id().as_str() == "s-same"),
        "unchanged symbol has no delta"
    );

    assert!(diff.summary.symbols_moved >= 1);
    assert!(diff.summary.symbols_renamed >= 1);
    assert!(
        diff.summary.symbols_modified >= 4,
        "kind+vis+sig+body(+norange): {:?}",
        diff.summary
    );
}

#[test]
fn symbol_rename_via_renamed_file_effective_path() {
    let before_files = files(&[("old.rs", "hx")]);
    let after_files = files(&[("new.rs", "hx")]);
    let before_g = graph(
        &[sym(
            "s1",
            "pkg::f",
            "function",
            Visibility::Public,
            Some("old.rs"),
            1,
            Some("f()"),
        )],
        &[],
    );
    let after_g = graph(
        &[sym(
            "s2",
            "pkg::f",
            "function",
            Visibility::Public,
            Some("new.rs"),
            1,
            Some("f()"),
        )],
        &[],
    );
    let diff = compute(&before_files, &after_files, &before_g, &after_g, &[], &[]);
    assert!(
        diff.symbol_deltas.iter().any(|d| matches!(d, SymbolDelta::Renamed { old_id, new_id, .. } if old_id.as_str() == "s1" && new_id.as_str() == "s2")),
        "file rename carries the symbol rename: {:?}",
        diff.symbol_deltas
    );
    assert!(
        diff.file_deltas
            .iter()
            .any(|d| matches!(d, FileDelta::Renamed { .. }))
    );
}

#[test]
fn contract_deltas_breaking_classification() {
    let contract = |owner: &str, vis: Visibility, inputs: &[&str], output: Option<&str>| Contract {
        owner: SymbolId::new(owner),
        visibility: vis,
        inputs: inputs.iter().map(|s| s.to_string()).collect(),
        output: output.map(str::to_string),
        effects: vec![],
    };
    let before = vec![
        contract("c-mod", Visibility::Public, &["a: number"], Some("number")),
        contract("c-del", Visibility::Public, &["x"], None),
        contract("c-same", Visibility::Public, &["y"], Some("bool")),
    ];
    let after = vec![
        contract(
            "c-mod",
            Visibility::Internal,
            &["a: string"],
            Some("string"),
        ),
        contract("c-same", Visibility::Public, &["y"], Some("bool")),
        contract("c-add", Visibility::Public, &["z"], None),
    ];
    let empty = graph(&[], &[]);
    let no_files = BTreeMap::new();
    let diff = compute(&no_files, &no_files, &empty, &empty, &before, &after);

    let modified = diff
        .contract_deltas
        .iter()
        .find_map(|d| match d {
            ContractDelta::Modified {
                owner,
                is_breaking,
                breaking_reasons,
                ..
            } if owner.as_str() == "c-mod" => Some((*is_breaking, breaking_reasons.clone())),
            _ => None,
        })
        .expect("c-mod modified");
    assert!(modified.0, "visibility+inputs+output changes are breaking");
    assert_eq!(modified.1.len(), 3, "{:?}", modified.1);
    assert!(diff.contract_deltas.iter().any(
        |d| matches!(d, ContractDelta::Removed { contract } if contract.owner.as_str() == "c-del")
    ));
    assert!(diff.contract_deltas.iter().any(
        |d| matches!(d, ContractDelta::Added { contract } if contract.owner.as_str() == "c-add")
    ));
    assert_eq!(
        diff.contract_deltas
            .iter()
            .filter(|d| d.owner().as_str() == "c-same")
            .count(),
        0
    );
    assert_eq!(diff.summary.contracts_modified, 1);
    assert_eq!(diff.summary.contracts_added, 1);
    assert_eq!(diff.summary.contracts_removed, 1);
    assert_eq!(diff.summary.breaking_contract_changes, 1);

    // owner() accessors on every variant.
    for d in &diff.contract_deltas {
        assert!(!d.owner().as_str().is_empty());
    }
}

#[test]
fn edge_deltas_added_removed_coverage() {
    let syms = vec![
        sym(
            "a",
            "pkg::a",
            "function",
            Visibility::Public,
            Some("a.rs"),
            1,
            Some("a()"),
        ),
        sym(
            "b",
            "pkg::b",
            "function",
            Visibility::Public,
            Some("a.rs"),
            2,
            Some("b()"),
        ),
        sym(
            "c",
            "pkg::c",
            "function",
            Visibility::Public,
            Some("a.rs"),
            3,
            Some("c()"),
        ),
        sym(
            "d",
            "pkg::d",
            "function",
            Visibility::Public,
            Some("a.rs"),
            4,
            Some("d()"),
        ),
    ];
    let before_edges = vec![
        edge("a", "b", EdgeKind::Calls, CoverageState::Verified),
        edge("a", "c", EdgeKind::Calls, CoverageState::Verified),
        edge("b", "c", EdgeKind::References, CoverageState::Partial),
    ];
    let after_edges = vec![
        edge("a", "b", EdgeKind::Calls, CoverageState::Partial),
        edge("a", "d", EdgeKind::Calls, CoverageState::Verified),
        edge("b", "c", EdgeKind::References, CoverageState::Partial),
    ];
    let before_g = graph(&syms, &before_edges);
    let after_g = graph(&syms, &after_edges);
    let no_files = BTreeMap::new();
    let diff = compute(&no_files, &no_files, &before_g, &after_g, &[], &[]);

    assert!(diff.edge_deltas.iter().any(|d| matches!(d, EdgeDelta::CoverageModified { source, target, old_coverage, new_coverage, .. } if source.as_str() == "a" && target.as_str() == "b" && *old_coverage == CoverageState::Verified && *new_coverage == CoverageState::Partial)), "{:?}", diff.edge_deltas);
    assert!(diff.edge_deltas.iter().any(|d| matches!(d, EdgeDelta::Removed { edge } if edge.target.as_str() == "c" && edge.source.as_str() == "a")));
    assert!(
        diff.edge_deltas
            .iter()
            .any(|d| matches!(d, EdgeDelta::Added { edge } if edge.target.as_str() == "d"))
    );
    assert_eq!(diff.summary.edges_added, 1);
    assert_eq!(diff.summary.edges_removed, 1);
    // Deterministic sort puts Added first.
    assert!(
        matches!(diff.edge_deltas.first(), Some(EdgeDelta::Added { .. })),
        "{:?}",
        diff.edge_deltas
    );
}

#[test]
fn frontier_changeset_digest_and_determinism() {
    let caller = sym(
        "caller",
        "pkg::caller",
        "function",
        Visibility::Public,
        Some("a.rs"),
        1,
        Some("caller()"),
    );
    let target_before = sym(
        "target",
        "pkg::target",
        "function",
        Visibility::Public,
        Some("a.rs"),
        2,
        Some("t()"),
    );
    let target_after = sym(
        "target",
        "pkg::target",
        "function",
        Visibility::Public,
        Some("a.rs"),
        9,
        Some("t()"),
    );
    let edges = vec![edge(
        "caller",
        "target",
        EdgeKind::Calls,
        CoverageState::Verified,
    )];
    let before_g = graph(&[caller.clone(), target_before], &edges);
    let after_g = graph(&[caller, target_after], &edges);
    let before_f = files(&[("a.rs", "h1")]);
    let after_f = files(&[("a.rs", "h2")]);

    let diff = compute(&before_f, &after_f, &before_g, &after_g, &[], &[]);
    assert!(
        diff.frontier
            .direct_symbols
            .contains(&SymbolId::new("target")),
        "{:?}",
        diff.frontier
    );
    assert!(
        diff.frontier
            .impacted_boundary
            .contains(&SymbolId::new("caller")),
        "1-hop predecessor on the boundary: {:?}",
        diff.frontier
    );
    assert!(diff.frontier.affected_files.contains("a.rs"));

    let changeset = diff.to_changeset();
    assert_eq!(changeset.before_snapshot_id, SnapshotId::new("before"));
    assert_eq!(changeset.after_snapshot_id, SnapshotId::new("after"));
    assert_eq!(changeset.file_deltas.len(), diff.file_deltas.len());
    assert_eq!(changeset.symbol_deltas.len(), diff.symbol_deltas.len());

    // Deterministic: identical inputs produce identical diffs + digest.
    let again = compute(&before_f, &after_f, &before_g, &after_g, &[], &[]);
    assert_eq!(diff, again);
    assert_eq!(diff.diff_digest.len(), 64);

    // Identical states: empty diff.
    let same = compute(&before_f, &before_f, &before_g, &before_g, &[], &[]);
    assert!(
        same.file_deltas.is_empty() && same.symbol_deltas.is_empty() && same.edge_deltas.is_empty()
    );
    assert_eq!(same.summary, autopsy_diff::DiffSummary::default());
    assert_ne!(same.diff_digest, diff.diff_digest);
}

#[test]
fn delta_accessors_all_variants() {
    assert_eq!(
        FileDelta::Added {
            path: "a.ts".into(),
            content_hash: "h".into(),
            language: "ts".into()
        }
        .path(),
        "a.ts"
    );
    assert_eq!(
        FileDelta::Deleted {
            path: "b.ts".into(),
            content_hash: "h".into(),
            language: "ts".into()
        }
        .path(),
        "b.ts"
    );
    assert_eq!(
        FileDelta::Modified {
            path: "c.ts".into(),
            before_hash: "1".into(),
            after_hash: "2".into()
        }
        .path(),
        "c.ts"
    );
    assert_eq!(
        FileDelta::Renamed {
            old_path: "d.ts".into(),
            new_path: "e.ts".into(),
            content_hash: "h".into()
        }
        .path(),
        "e.ts"
    );

    let s = sym(
        "x",
        "pkg::x",
        "function",
        Visibility::Public,
        Some("a.rs"),
        1,
        Some("x()"),
    );
    assert_eq!(
        SymbolDelta::Added { symbol: s.clone() }
            .symbol_id()
            .as_str(),
        "x"
    );
    assert_eq!(
        SymbolDelta::Removed { symbol: s.clone() }
            .symbol_id()
            .as_str(),
        "x"
    );
    assert_eq!(
        SymbolDelta::Moved {
            symbol_id: SymbolId::new("m"),
            old_path: "a".into(),
            new_path: "b".into()
        }
        .symbol_id()
        .as_str(),
        "m"
    );
    assert_eq!(
        SymbolDelta::Renamed {
            old_id: SymbolId::new("o"),
            new_id: SymbolId::new("n"),
            old_name: "o".into(),
            new_name: "n".into(),
            path: "a.rs".into()
        }
        .symbol_id()
        .as_str(),
        "n"
    );
    assert_eq!(
        SymbolDelta::BodyModified {
            symbol_id: SymbolId::new("b"),
            path: "a.rs".into(),
            old_range: None,
            new_range: None
        }
        .symbol_id()
        .as_str(),
        "b"
    );
    assert_eq!(
        SymbolDelta::SignatureModified {
            symbol_id: SymbolId::new("s"),
            path: "a.rs".into(),
            old_signature: None,
            new_signature: None
        }
        .symbol_id()
        .as_str(),
        "s"
    );
    assert_eq!(
        SymbolDelta::VisibilityModified {
            symbol_id: SymbolId::new("v"),
            path: "a.rs".into(),
            old_visibility: Visibility::Public,
            new_visibility: Visibility::Private
        }
        .symbol_id()
        .as_str(),
        "v"
    );
    assert_eq!(
        SymbolDelta::KindModified {
            symbol_id: SymbolId::new("k"),
            path: "a.rs".into(),
            old_kind: "function".into(),
            new_kind: "method".into()
        }
        .symbol_id()
        .as_str(),
        "k"
    );
}
