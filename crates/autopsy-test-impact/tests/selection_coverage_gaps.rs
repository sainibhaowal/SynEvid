//! Coverage-gap tests for `selection.rs` paths not exercised by pillar2:
//! `EdgeMapReachability` (transitive/cyclic reverse reachability), the
//! observed-coverage (dynamic) selection branch, synthetic suite-level
//! cases for case-less suites, root-level sources in package fallback,
//! and predictive ranking for suites absent from the inventory.
//!
//! Written 2026-12-13 from llvm-cov zero-hit lines in selection.rs
//! (70–97, 293, 305–308, 360, 369, 506, 617–624, 637).

mod common;

use std::collections::BTreeSet;

use autopsy_domain::CoverageState;
use autopsy_test_impact::{
    ChangeSetSummary, CoverageMatrix, EdgeMapReachability, NoReachability, PredictiveRanking,
    Reachability, SelectionFallback, discover_inventory, merge_matrices, parse_lcov,
    select_affected_tests,
};
use common::*;

fn seeds(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[test]
fn edge_map_reverse_reachability_is_transitive_and_cycle_safe() {
    let mut g = EdgeMapReachability::new();
    g.add_edge("a", "b");
    g.add_edge("b", "c");
    g.add_edge("a", "c");
    g.add_edge("c", "a"); // cycle — traversal must terminate

    assert_eq!(
        g.reverse_reachable(&seeds(&["c"])),
        seeds(&["a", "b", "c"]),
        "all transitive callers of c (incl. via the cycle) must be reachable"
    );
    assert_eq!(g.reverse_reachable(&seeds(&["b"])), seeds(&["a", "b", "c"]));

    let empty = EdgeMapReachability::new();
    assert_eq!(empty.reverse_reachable(&seeds(&["x"])), seeds(&["x"]));
    assert_eq!(
        EdgeMapReachability::default().reverse_reachable(&seeds(&["x", "y"])),
        seeds(&["x", "y"])
    );
}

#[test]
fn edge_map_drives_selection_like_symbol_graph() {
    let inv = discover_inventory(&clean_repo());
    let cov = merge_matrices(vec![
        parse_lcov("src/main.test.ts", LCOV_MAIN_SUITE).unwrap(),
        parse_lcov("src/mid.test.ts", LCOV_MID_SUITE).unwrap(),
    ]);
    let mut graph = EdgeMapReachability::new();
    graph.add_edge("src/main.ts::run", "src/mid.ts::compute");
    graph.add_edge("src/mid.ts::compute", "src/util.ts::add");

    let plan = select_affected_tests(&change_add(), &inv, &cov, &graph).unwrap();
    assert!(
        plan.selected_suites.contains("src/main.test.ts"),
        "{plan:?}"
    );
    assert!(plan.selected_suites.contains("src/mid.test.ts"));
    assert!(!plan.selected_suites.contains("src/other.test.ts"));
    assert_eq!(plan.fallback, SelectionFallback::None);
    assert_eq!(plan.coverage, CoverageState::Verified);
}

fn ab_inventory() -> autopsy_test_impact::TestInventory {
    discover_inventory(&files(&[
        ("src/a.ts", "export function a(): number { return 1; }\n"),
        ("src/b.ts", "export function b(): number { return 2; }\n"),
        (
            "src/a.test.ts",
            "import { describe, it, expect } from 'vitest';\nimport { a } from './a';\ndescribe('a', () => { it('works', () => { expect(a()).toBe(1); }); });\n",
        ),
        (
            "src/b.test.ts",
            "import { describe, it, expect } from 'vitest';\nimport { b } from './b';\ndescribe('b', () => { it('works', () => { expect(b()).toBe(2); }); });\n",
        ),
    ]))
}

fn change_a() -> ChangeSetSummary {
    ChangeSetSummary::from_verified_files(vec!["src/a.ts".to_string()])
}

#[test]
fn observed_coverage_adds_suite_beyond_static_imports() {
    let inv = ab_inventory();
    // b.test never imports a.ts statically, but its tracefile executed a.ts.
    let cov = merge_matrices(vec![
        parse_lcov("src/a.test.ts", "SF:src/a.ts\nDA:1,1\nend_of_record\n").unwrap(),
        parse_lcov("src/b.test.ts", "SF:src/a.ts\nDA:1,1\nend_of_record\n").unwrap(),
    ]);

    let plan = select_affected_tests(&change_a(), &inv, &cov, &NoReachability).unwrap();
    assert!(plan.selected_suites.contains("src/a.test.ts"), "{plan:?}");
    assert!(
        plan.selected_suites.contains("src/b.test.ts"),
        "dynamically-observed suite must be selected: {:?}",
        plan.selected_suites
    );
    let codes: Vec<&str> = plan.reasons.iter().map(|r| r.code.as_str()).collect();
    assert!(codes.contains(&"observed_coverage"), "reasons: {codes:?}");
    assert!(
        codes.contains(&"static_import_mapping"),
        "reasons: {codes:?}"
    );
    assert_eq!(plan.fallback, SelectionFallback::None);
    assert_eq!(plan.coverage, CoverageState::Verified);

    // Ranking: both suites observed the only affected source -> 1.0 each,
    // ordered by probability desc then test_id asc.
    let ranking = PredictiveRanking::from_plan(&plan, &inv, &cov);
    assert!(ranking.advisory_only);
    assert_eq!(ranking.coverage, CoverageState::Partial);
    assert!(
        ranking.entries.iter().all(|e| e.failure_probability == 1.0),
        "entries: {:?}",
        ranking.entries
    );
    assert!(
        ranking.entries.iter().any(|e| e.test_id.contains("b.test")),
        "b.test cases must be ranked: {:?}",
        ranking.entries
    );
}

#[test]
fn coverage_only_suite_not_in_inventory_is_selected_but_not_ranked() {
    let inv = ab_inventory();
    let cov = merge_matrices(vec![
        parse_lcov("src/a.test.ts", "SF:src/a.ts\nDA:1,1\nend_of_record\n").unwrap(),
        parse_lcov("src/ghost.test.ts", "SF:src/a.ts\nDA:1,1\nend_of_record\n").unwrap(),
    ]);

    let plan = select_affected_tests(&change_a(), &inv, &cov, &NoReachability).unwrap();
    assert!(
        plan.selected_suites.contains("src/ghost.test.ts"),
        "{plan:?}"
    );

    let ranking = PredictiveRanking::from_plan(&plan, &inv, &cov);
    assert!(
        !ranking.entries.iter().any(|e| e.test_id.contains("ghost")),
        "ghost suite is not in inventory, must produce no ranked entries: {:?}",
        ranking.entries
    );
    assert!(
        !ranking.entries.is_empty(),
        "a.test entries must still rank"
    );
}

#[test]
fn case_less_suite_selected_dynamically_gets_synthetic_case_and_rank() {
    let inv = discover_inventory(&files(&[
        ("src/a.ts", "export function a(): number { return 1; }\n"),
        (
            "src/a.test.ts",
            "import { describe, it, expect } from 'vitest';\nimport { a } from './a';\ndescribe('a', () => { it('works', () => { expect(a()).toBe(1); }); });\n",
        ),
        ("src/empty.test.ts", "export {};\n"),
    ]));
    let cov = merge_matrices(vec![
        parse_lcov("src/a.test.ts", "SF:src/a.ts\nDA:1,1\nend_of_record\n").unwrap(),
        parse_lcov("src/empty.test.ts", "SF:src/a.ts\nDA:1,1\nend_of_record\n").unwrap(),
    ]);

    let plan = select_affected_tests(&change_a(), &inv, &cov, &NoReachability).unwrap();
    assert!(
        plan.selected_suites.contains("src/empty.test.ts"),
        "{plan:?}"
    );
    assert!(
        plan.selected_tests.contains("src/empty.test.ts::@suite"),
        "case-less selected suite must appear as synthetic @suite case: {:?}",
        plan.selected_tests
    );

    let ranking = PredictiveRanking::from_plan(&plan, &inv, &cov);
    let synthetic = ranking
        .entries
        .iter()
        .find(|e| e.test_id == "src/empty.test.ts::@suite")
        .expect("ranking must include the synthetic @suite entry");
    assert_eq!(synthetic.failure_probability, 1.0);
}

#[test]
fn root_level_source_falls_back_to_dot_package() {
    let inv = discover_inventory(&files(&[
        ("util.ts", "export function u(): number { return 1; }\n"),
        (
            "util.test.ts",
            "import { describe, it, expect } from 'vitest';\nimport { u } from './util';\ndescribe('u', () => { it('works', () => { expect(u()).toBe(1); }); });\n",
        ),
    ]));
    let change = ChangeSetSummary::from_verified_files(vec!["util.ts".to_string()]);
    let empty_cov = CoverageMatrix::default();

    let plan = select_affected_tests(&change, &inv, &empty_cov, &NoReachability).unwrap();
    match &plan.fallback {
        SelectionFallback::RunPackageTests { packages, .. } => {
            assert_eq!(
                packages,
                &vec![".".to_string()],
                "root-level source package must be \".\""
            );
        }
        other => panic!("expected RunPackageTests with dot package, got {other:?}; plan={plan:?}"),
    }
    assert!(plan.selected_suites.contains("util.test.ts"), "{plan:?}");
}
