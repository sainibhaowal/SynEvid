//! Coverage-gap tests for `lcov.rs` zero-hit lines (llvm-cov 2026-12-13):
//! empty-path filtering in `executed_files` (57–58), matrix
//! `instrumented_files` union (109), blank-line tolerance (150),
//! DA checksum third field (179), `worse_of` Unsupported arm (266–267).

use std::collections::BTreeSet;

use autopsy_domain::CoverageState;
use autopsy_test_impact::{CoverageMatrix, LineHit, SuiteCoverage, merge_matrices, parse_lcov};

#[test]
fn executed_files_excludes_empty_paths_and_zero_hits() {
    let mut hits = BTreeSet::new();
    hits.insert(LineHit {
        path: String::new(),
        line: 1,
        hits: 5,
    });
    hits.insert(LineHit {
        path: "src/a.ts".to_string(),
        line: 1,
        hits: 1,
    });
    hits.insert(LineHit {
        path: "src/b.ts".to_string(),
        line: 1,
        hits: 0,
    });
    let suite = SuiteCoverage {
        hits,
        instrumented_files: BTreeSet::new(),
    };

    assert_eq!(suite.executed_files(), BTreeSet::from(["src/a.ts"]));
    assert!(suite.executed_in("src/a.ts"));
    assert!(
        !suite.executed_in("src/b.ts"),
        "zero-hit line is not executed"
    );
    // Direct query is truthful about the stored record; the filtered
    // executed_files() view above is what selection consumers use.
    assert!(
        suite.executed_in(""),
        "direct executed_in matches the stored empty-path record"
    );
}

#[test]
fn matrix_instrumented_files_unions_all_suites() {
    let matrix = merge_matrices(vec![
        parse_lcov(
            "s1",
            "SF:src/a.ts\nDA:1,1\nend_of_record\nSF:src/b.ts\nDA:1,0\nend_of_record\n",
        )
        .unwrap(),
        parse_lcov("s2", "SF:src/c.ts\nDA:1,1\nend_of_record\n").unwrap(),
    ]);
    assert_eq!(
        matrix.instrumented_files(),
        BTreeSet::from(["src/a.ts", "src/b.ts", "src/c.ts"])
    );
}

#[test]
fn parse_lcov_tolerates_blank_lines() {
    let m = parse_lcov("s", "\nSF:src/a.ts\n\nDA:1,2\n\nend_of_record\n\n").unwrap();
    assert!(m.suites["s"].executed_in("src/a.ts"));
}

#[test]
fn parse_lcov_da_record_with_checksum_field() {
    let m = parse_lcov("s", "SF:src/a.ts\nDA:3,7,abc123checksum\nend_of_record\n").unwrap();
    let hit = m.suites["s"]
        .hits
        .iter()
        .find(|h| h.line == 3)
        .expect("DA:3 must be recorded");
    assert_eq!(
        hit.hits, 7,
        "hits field must parse despite trailing checksum field"
    );
    assert!(m.suites["s"].executed_in("src/a.ts"));
}

#[test]
fn merge_with_unsupported_matrix_stays_unsupported() {
    let unsupported = CoverageMatrix {
        suites: Default::default(),
        coverage: CoverageState::Unsupported,
        notes: vec!["unsupported tracefile format".to_string()],
    };
    let verified = parse_lcov("s", "SF:src/a.ts\nDA:1,1\nend_of_record\n").unwrap();
    let merged = merge_matrices(vec![verified, unsupported]);
    assert_eq!(
        merged.coverage,
        CoverageState::Unsupported,
        "Unsupported must win over Verified (never upgrade honesty)"
    );
    assert!(
        merged
            .notes
            .contains(&"unsupported tracefile format".to_string())
    );
}
