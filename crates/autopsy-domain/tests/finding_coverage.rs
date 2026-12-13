//! Coverage-gap tests for `autopsy-domain::finding` (llvm-cov:
//! finding.rs 0% before this batch — the enum vocabulary helpers were
//! never called): FindingState/FindingCoverageState predicates and
//! serde names, plus a full Finding/analytics serde roundtrip.

use autopsy_domain::finding::{
    CoverageState, FalsePositiveCategory, FalsePositiveControl, Finding, FindingCoverageState,
    FindingEvidence, FindingState, SemanticImpact, Severity, SourceLocation,
};
use std::path::PathBuf;

#[test]
fn finding_state_vocabulary() {
    for (state, text, success, finding) in [
        (FindingState::Verified, "verified", false, false),
        (FindingState::Pass, "pass", true, false),
        (FindingState::Fail, "fail", false, true),
        (FindingState::Warn, "warn", false, true),
        (FindingState::Partial, "partial", false, true),
        (FindingState::Unknown, "unknown", false, true),
        (FindingState::Error, "error", false, false),
        (FindingState::Unavailable, "unavailable", false, false),
    ] {
        assert_eq!(state.as_str(), text);
        assert_eq!(state.is_success(), success, "{text}");
        assert_eq!(state.is_non_success(), !success, "{text}");
        assert_eq!(state.is_finding(), finding, "{text}");
        assert_eq!(
            serde_json::to_string(&state).unwrap(),
            format!("\"{text}\"")
        );
        let back: FindingState = serde_json::from_str(&format!("\"{text}\"")).unwrap();
        assert_eq!(back, state);
    }
}

#[test]
fn finding_coverage_state_predicates() {
    assert!(FindingCoverageState::Verified.allows_pass());
    for state in [
        FindingCoverageState::Partial,
        FindingCoverageState::Unknown,
        FindingCoverageState::Error,
    ] {
        assert!(!state.allows_pass(), "{state:?}");
        assert!(state.is_insufficient(), "{state:?}");
    }
    assert!(!FindingCoverageState::Verified.is_insufficient());
    for (state, text) in [
        (FindingCoverageState::Verified, "verified"),
        (FindingCoverageState::Partial, "partial"),
        (FindingCoverageState::Unknown, "unknown"),
        (FindingCoverageState::Error, "error"),
    ] {
        assert_eq!(
            serde_json::to_string(&state).unwrap(),
            format!("\"{text}\"")
        );
    }
}

#[test]
fn finding_model_serde_roundtrip() {
    let finding = Finding {
        finding_id: "f-1".to_string(),
        rule_id: "unused".to_string(),
        state: FindingState::Warn,
        severity: Severity::Warning,
        message: "possibly unused".to_string(),
        entities: vec!["sym-1".to_string()],
        locations: vec![SourceLocation {
            file_path: PathBuf::from("src/a.ts"),
            start_line: 3,
            start_column: 1,
            end_line: Some(5),
            end_column: None,
        }],
        evidence: FindingEvidence {
            evidence_basis: "static".to_string(),
            coverage_state: FindingCoverageState::Partial,
            reason: "dynamic dispatch may reach it".to_string(),
            residual_unknowns: vec!["reflective call sites".to_string()],
            source_locations: vec![],
            related_symbols: vec!["sym-2".to_string()],
            analysis_method: "graph".to_string(),
            confidence: Some(0.42),
        },
        false_positive_controls: vec![FalsePositiveControl {
            category: FalsePositiveCategory::Entrypoint,
            description: "exported entrypoint".to_string(),
            applies_to: vec!["sym-1".to_string()],
        }],
        related_findings: vec!["f-0".to_string()],
        created_at: 1_700_000_000,
    };
    let text = serde_json::to_string(&finding).expect("serializes");
    let back: Finding = serde_json::from_str(&text).expect("deserializes");
    assert_eq!(back.finding_id, "f-1");
    assert_eq!(back.state, FindingState::Warn);
    assert_eq!(back.severity, Severity::Warning);
    assert_eq!(back.evidence.residual_unknowns.len(), 1);
    assert_eq!(
        back.false_positive_controls[0].category,
        FalsePositiveCategory::Entrypoint
    );
    assert_eq!(back.locations[0].file_path, PathBuf::from("src/a.ts"));
}

#[test]
fn analytics_report_model_serde_roundtrip() {
    use autopsy_domain::finding::{
        AnalyticsReport, AnalyticsScope, ChangeConcentration, GitEvolutionResult, GitRiskFinding,
        GitVelocity, HotFile, RuntimeUnobservedCandidate, RuntimeUnobservedResult, SemanticGitRisk,
        StaticUnreferencedCandidate, StaticUnreferencedResult, StructuralHealth,
    };
    let evidence = || FindingEvidence {
        evidence_basis: "static".to_string(),
        coverage_state: FindingCoverageState::Verified,
        reason: "no references".to_string(),
        residual_unknowns: vec![],
        source_locations: vec![],
        related_symbols: vec![],
        analysis_method: "graph".to_string(),
        confidence: None,
    };
    let report = AnalyticsReport {
        report_id: "rep-1".to_string(),
        scope: AnalyticsScope {
            repository_id: "r1".to_string(),
            snapshot_id: "s1".to_string(),
            generated_at: 42,
        },
        structural_health: StructuralHealth {
            total_files: 3,
            total_symbols: 9,
            total_edges: 7,
            coverage_state: "verified".to_string(),
            languages: vec!["typescript".to_string()],
            cyclic_dependency_count: 0,
        },
        static_unreferenced: vec![StaticUnreferencedCandidate {
            stable_id: "id-1".to_string(),
            qualified_name: "pkg::unused".to_string(),
            file_path: "src/a.ts".to_string(),
            line: 9,
            finding_state: FindingState::Verified,
            evidence: evidence(),
            false_positive_controls: vec![],
        }],
        runtime_unobserved: vec![RuntimeUnobservedCandidate {
            stable_id: "id-2".to_string(),
            qualified_name: "pkg::cold".to_string(),
            file_path: "src/b.ts".to_string(),
            line: 2,
            finding_state: FindingState::Unknown,
            evidence: evidence(),
            windows_analyzed: 1,
            windows_required: 3,
        }],
        git_evolution: GitEvolutionResult {
            semantic_git_risk: SemanticGitRisk {
                status: "low".to_string(),
                risk_score: 0.25,
                verified_findings: vec![GitRiskFinding {
                    commit_oid: "abc".to_string(),
                    commit_short: "abc1234".to_string(),
                    file_path: "src/a.ts".to_string(),
                    finding_state: FindingState::Fail,
                    evidence: evidence(),
                    risk_score: 0.9,
                    semantic_impact: Some(SemanticImpact {
                        direct_symbols_affected: 2,
                        transitive_symbols_affected: 5,
                        contracts_broken: 1,
                        api_surface_changed: true,
                        blast_radius_score: 0.75,
                    }),
                }],
                unknown_commits: 1,
                heuristic_findings: vec![],
            },
            velocity: GitVelocity {
                commits_analyzed: 10,
                top_author_concentration_pct: 40.0,
                commits_per_author: [("a@x".to_string(), 4usize)].into_iter().collect(),
            },
            change_concentration: ChangeConcentration {
                hot_files: vec![HotFile {
                    file_path: "src/a.ts".to_string(),
                    change_count: 8,
                    last_modified: 99,
                    risk_score: 0.5,
                }],
                commit_frequency: [("src/a.ts".to_string(), 8usize)].into_iter().collect(),
            },
        },
        performance_resources: None,
        errors_recovery: None,
        coverage_state: CoverageState::Partial,
        generated_at: 43,
    };
    let text = serde_json::to_string(&report).expect("serializes");
    let back: AnalyticsReport = serde_json::from_str(&text).expect("deserializes");
    assert_eq!(back.report_id, "rep-1");
    assert_eq!(back.static_unreferenced.len(), 1);
    assert_eq!(back.runtime_unobserved[0].windows_required, 3);
    assert_eq!(
        back.git_evolution.semantic_git_risk.verified_findings[0].risk_score,
        0.9
    );
    assert_eq!(back.git_evolution.velocity.commits_analyzed, 10);
    assert_eq!(
        back.git_evolution.change_concentration.hot_files[0].change_count,
        8
    );
    assert_eq!(back.coverage_state, CoverageState::Partial);

    // Sub-result containers roundtrip stand-alone too.
    let static_result = StaticUnreferencedResult {
        verified_candidates: report.static_unreferenced.clone(),
        unknown_candidates: vec![],
        excluded_count: 2,
    };
    let back: StaticUnreferencedResult =
        serde_json::from_str(&serde_json::to_string(&static_result).unwrap()).unwrap();
    assert_eq!(back.excluded_count, 2);
    let runtime_result = RuntimeUnobservedResult {
        status: "partial".to_string(),
        windows_analyzed: 3,
        unobserved_candidates: report.runtime_unobserved.clone(),
    };
    let back: RuntimeUnobservedResult =
        serde_json::from_str(&serde_json::to_string(&runtime_result).unwrap()).unwrap();
    assert_eq!(back.status, "partial");
}
