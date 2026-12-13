//! Coverage-gap tests for `autopsy-storage` row APIs (llvm-cov
//! all-targets: rows.rs ~81% before this batch): pillar row
//! roundtrips + validation, runtime observation windows, report
//! history, OTLP ingestion log, repositories/daemon state/live
//! events, graph rows + ego network, forensic sessions/workflows/
//! trajectory, AI working cache + ledger.

use autopsy_storage::{
    AiSessionLedgerRecord, AiWorkingCacheEntry, CoChangeEdgeRow, ContractRow,
    ForensicSessionRecord, ForensicWorkflowRecord, GraphEdgeRow, GraphNodeRow, LiveEventRecord,
    OtlpIngestionLogRecord, RepoRecord, ReportHistoryRecord, RuntimeObservationWindowRecord,
    StaticFindingRecord, StorageEngine, TemporalFactRow, TestMappingRow, TrajectoryEventRecord,
};

fn engine() -> StorageEngine {
    StorageEngine::in_memory().expect("in-memory storage opens")
}

/// Row tables carry FKs to repositories/snapshots: seed parents first.
fn seed_repo_snapshot(st: &StorageEngine, repo_id: &str, snapshot_id: &str) {
    st.register_repository(&RepoRecord {
        repo_id: repo_id.to_string(),
        root_path: "/tmp/proj".to_string(),
        display_name: repo_id.to_string(),
        active_branch: None,
        head_commit_oid: None,
        latest_snap_id: Some(snapshot_id.to_string()),
        languages_json: "[]".to_string(),
        monorepo_json: "{}".to_string(),
        last_indexed_seq: 0,
    })
    .expect("seed repo");
    st.save_snapshot(&autopsy_domain::RepoSnapshot {
        snapshot_id: autopsy_domain::SnapshotId::new(snapshot_id),
        revision: "HEAD".to_string(),
        config_hash: "cfg".to_string(),
        file_set_digest: "digest".to_string(),
        files: std::collections::BTreeMap::new(),
        skipped_oversize_files: Vec::new(),
        traversal_limit_reached: false,
    })
    .expect("seed snapshot");
}

fn fact(id: &str) -> TemporalFactRow {
    TemporalFactRow {
        fact_id: id.to_string(),
        subject: "file:a.ts".to_string(),
        predicate: "present_at".to_string(),
        object: "rev-1".to_string(),
        valid_from: "rev-1".to_string(),
        valid_to: None,
        evidence_digest: "dig".to_string(),
        coverage: "verified".to_string(),
    }
}

#[test]
fn pillar_rows_roundtrip_and_validation() {
    let st = engine();

    // Temporal facts: sorted load, duplicate-id and bad-coverage refusals.
    st.save_temporal_facts(&[fact("f2"), fact("f1")])
        .expect("facts save");
    let loaded = st.load_temporal_facts().expect("facts load");
    assert_eq!(
        loaded
            .iter()
            .map(|f| f.fact_id.as_str())
            .collect::<Vec<_>>(),
        ["f1", "f2"]
    );
    let dup = st
        .save_temporal_facts(&[fact("dup"), fact("dup")])
        .expect_err("duplicate fact id");
    assert!(dup.to_string().contains("duplicate"), "{dup}");
    let mut bad = fact("bad-cov");
    bad.coverage = "everything".to_string();
    assert!(
        st.save_temporal_facts(&[bad]).is_err(),
        "coverage vocabulary enforced"
    );
    let mut blank = fact("blank-subject");
    blank.subject = "  ".to_string();
    assert!(
        st.save_temporal_facts(&[blank]).is_err(),
        "empty subject refused"
    );

    // Test mappings: sorted natural-key load + empty-field refusal.
    let mapping = |suite: &str, target: &str| TestMappingRow {
        test_suite_id: suite.to_string(),
        target_symbol_id: target.to_string(),
        mapping_source: "static".to_string(),
        evidence_digest: "d".to_string(),
    };
    st.save_test_mappings(&[mapping("s2", "t1"), mapping("s1", "t2")])
        .expect("mappings save");
    let loaded = st.load_test_mappings().expect("mappings load");
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0].test_suite_id, "s1", "ordered by suite id");
    let mut bad = mapping("s", "t");
    bad.evidence_digest = String::new();
    assert!(st.save_test_mappings(&[bad]).is_err());

    // Co-change edges: window scoping, ordering, duplicate and vocabulary guards.
    let edge = |a: &str, b: &str, window: &str| CoChangeEdgeRow {
        entity_a: a.to_string(),
        entity_b: b.to_string(),
        window_id: window.to_string(),
        commits_together: 3,
        support_ppm: 500_000,
        confidence_a_to_b_ppm: 750_000,
        lift_ppm: 1_500_000,
        claim: "temporal_co_occurrence_only".to_string(),
        coverage: "partial".to_string(),
    };
    st.save_co_change_edges(&[edge("a.ts", "b.ts", "w1"), edge("a.ts", "c.ts", "w2")])
        .expect("edges save");
    assert_eq!(st.load_co_change_edges(None).unwrap().len(), 2);
    assert_eq!(st.load_co_change_edges(Some("w1")).unwrap().len(), 1);
    assert!(
        st.save_co_change_edges(&[edge("b.ts", "a.ts", "w1")])
            .is_err(),
        "entity order enforced"
    );
    assert!(
        st.save_co_change_edges(&[edge("a.ts", "b.ts", "w9"), edge("a.ts", "b.ts", "w9")])
            .is_err(),
        "duplicate edge in one call refused"
    );
    let mut neg = edge("a.ts", "z.ts", "w1");
    neg.lift_ppm = -1;
    assert!(
        st.save_co_change_edges(&[neg]).is_err(),
        "negative ppm refused"
    );

    // Contract rows: JSON validity gate + sorted load.
    let contract = |id: &str| ContractRow {
        contract_id: id.to_string(),
        protocol: "openapi".to_string(),
        service_id: "svc".to_string(),
        endpoint_or_channel: "GET /a".to_string(),
        spec_digest: "digest".to_string(),
        parsed_json: "{\"openapi\":\"3.1.0\"}".to_string(),
    };
    st.save_contract_rows(&[contract("c2"), contract("c1")])
        .expect("contracts save");
    let loaded = st.load_contract_rows().expect("contracts load");
    assert_eq!(
        loaded
            .iter()
            .map(|c| c.contract_id.as_str())
            .collect::<Vec<_>>(),
        ["c1", "c2"]
    );
    let mut bad = contract("bad");
    bad.parsed_json = "not json".to_string();
    let err = st
        .save_contract_rows(&[bad])
        .expect_err("invalid parsed_json");
    assert!(err.to_string().contains("not valid JSON"), "{err}");

    // Deterministic projection contains all four sections.
    let projection = st.pillar_rows_projection().expect("projection renders");
    for section in ["facts=", "mappings=", "edges=", "contracts="] {
        assert!(
            projection.contains(section),
            "projection section {section}: {projection}"
        );
    }

    // validate_coverage public helper.
    assert!(autopsy_storage::validate_coverage("verified").is_ok());
    assert!(autopsy_storage::validate_coverage("everything").is_err());
}

#[test]
fn static_findings_replacement_scopes() {
    let st = engine();
    seed_repo_snapshot(&st, "repo-1", "snap-1");
    let finding = |stable: &str| StaticFindingRecord {
        finding_id: format!("find-{stable}"),
        snapshot_id: "snap-1".to_string(),
        stable_id: stable.to_string(),
        evidence_version: 1,
        finding_state: "candidate".to_string(),
        evidence_basis: "static".to_string(),
        coverage_state: "partial".to_string(),
        reason: "unreferenced".to_string(),
        evidence_digest: "d".to_string(),
    };
    st.replace_static_findings("snap-1", 1, &[finding("s2"), finding("s1")])
        .expect("findings replace");
    let loaded = st
        .static_findings_for_snapshot("snap-1", 1)
        .expect("findings load");
    assert_eq!(
        loaded
            .iter()
            .map(|f| f.stable_id.as_str())
            .collect::<Vec<_>>(),
        ["s1", "s2"]
    );

    // Replacement is scoped: v2 does not disturb v1 rows.
    let mut v2 = finding("s3");
    v2.evidence_version = 2;
    st.replace_static_findings("snap-1", 2, &[v2])
        .expect("v2 replace");
    assert_eq!(
        st.static_findings_for_snapshot("snap-1", 1).unwrap().len(),
        2
    );
    assert_eq!(
        st.static_findings_for_snapshot("snap-1", 2).unwrap().len(),
        1
    );

    // Empty replacement explicitly clears the scope.
    st.replace_static_findings("snap-1", 1, &[])
        .expect("empty replace clears");
    assert!(
        st.static_findings_for_snapshot("snap-1", 1)
            .unwrap()
            .is_empty()
    );

    // Guards: zero version, mismatched scope, bad state, duplicate stable id.
    assert!(
        st.replace_static_findings("snap-1", 0, &[]).is_err(),
        "zero version refused"
    );
    let mut wrong_scope = finding("sx");
    wrong_scope.snapshot_id = "other".to_string();
    assert!(
        st.replace_static_findings("snap-1", 1, &[wrong_scope])
            .is_err(),
        "scope mismatch refused"
    );
    let mut bad_state = finding("sy");
    bad_state.finding_state = "verified".to_string();
    assert!(
        st.replace_static_findings("snap-1", 1, &[bad_state])
            .is_err(),
        "legacy states refused"
    );
    assert!(
        st.replace_static_findings("snap-1", 1, &[finding("dup"), finding("dup")])
            .is_err(),
        "duplicate stable_id refused"
    );
}

#[test]
fn runtime_observation_window_digest_contract() {
    let st = engine();
    seed_repo_snapshot(&st, "r1", "s1");
    let report = serde_json::json!({
        "observation": {"windows_observed": 2, "required_windows": 3, "complete_observation": false}
    });
    let canonical = serde_json::to_vec(&report).unwrap();
    let digest = format!("blake3:{}", blake3::hash(&canonical).to_hex());
    let row = RuntimeObservationWindowRecord {
        window_id: "w1".to_string(),
        repository_id: "r1".to_string(),
        snapshot_id: "s1".to_string(),
        required_windows: 3,
        observed_windows: 2,
        complete_observation: false,
        coverage_state: "partial".to_string(),
        evidence_digest: digest.clone(),
        report_json: serde_json::to_string(&report).unwrap(),
    };
    st.save_runtime_observation_window(&row)
        .expect("window saves");
    let loaded = st
        .runtime_observation_windows("r1", "s1")
        .expect("windows load");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].observed_windows, 2);
    assert!(!loaded[0].complete_observation);
    assert!(
        st.runtime_observation_windows("r1", "other")
            .unwrap()
            .is_empty()
    );

    // Guards: complete with too few windows, digest mismatch, metadata drift.
    let mut complete_short = row.clone();
    complete_short.window_id = "w2".into();
    complete_short.complete_observation = true;
    assert!(
        st.save_runtime_observation_window(&complete_short).is_err(),
        "complete<required refused"
    );
    let mut bad_digest = row.clone();
    bad_digest.window_id = "w3".into();
    bad_digest.evidence_digest = "blake3:00".to_string();
    assert!(
        st.save_runtime_observation_window(&bad_digest).is_err(),
        "digest mismatch refused"
    );
    let mut drift = row.clone();
    drift.window_id = "w4".into();
    drift.observed_windows = 3;
    let err = st
        .save_runtime_observation_window(&drift)
        .expect_err("metadata drift refused");
    assert!(
        err.to_string().contains("differs from report payload"),
        "{err}"
    );
    let mut bad_counts = row.clone();
    bad_counts.required_windows = 0;
    assert!(
        st.save_runtime_observation_window(&bad_counts).is_err(),
        "zero required refused"
    );
}

fn report_record(id: &str, snapshot: &str, created_at: i64) -> ReportHistoryRecord {
    ReportHistoryRecord {
        report_id: id.to_string(),
        repository_id: "r1".to_string(),
        snapshot_id: snapshot.to_string(),
        format: "json".to_string(),
        report_json: "{}".to_string(),
        evidence_digest: "d".to_string(),
        created_at,
        schema_version: "1".to_string(),
    }
}

#[test]
fn report_history_and_otlp_logs() {
    let st = engine();
    seed_repo_snapshot(&st, "r1", "s1");
    seed_repo_snapshot(&st, "r1", "s2");
    st.save_report_history(&report_record("rep-1", "s1", 100))
        .unwrap();
    st.save_report_history(&report_record("rep-2", "s1", 200))
        .unwrap();
    st.save_report_history(&report_record("rep-3", "s2", 300))
        .unwrap();

    let history = st.report_history("r1", "s1", 10).unwrap();
    assert_eq!(
        history
            .iter()
            .map(|r| r.report_id.as_str())
            .collect::<Vec<_>>(),
        ["rep-2", "rep-1"],
        "newest first"
    );
    assert_eq!(
        st.report_history("r1", "s1", 1).unwrap().len(),
        1,
        "limit respected"
    );
    assert!(
        st.report_history("r1", "s1", 0).unwrap().is_empty(),
        "zero limit is empty"
    );
    assert_eq!(st.report_history_for_repository("r1", 10).unwrap().len(), 3);
    assert_eq!(
        st.get_report_history("rep-2").unwrap().unwrap().created_at,
        200
    );
    assert!(st.get_report_history("missing").unwrap().is_none());
    assert!(st.get_report_history("").is_err(), "empty id refused");
    assert!(
        st.report_history("", "s1", 5).is_err(),
        "empty repo refused"
    );

    let mut bad = report_record("bad", "s1", 0);
    assert!(
        st.save_report_history(&bad).is_err(),
        "non-positive created_at refused"
    );
    bad.created_at = 5;
    bad.evidence_digest = String::new();
    assert!(
        st.save_report_history(&bad).is_err(),
        "empty digest refused"
    );

    // OTLP ingestion log: upsert updates status only.
    let log = |status: &str, received_at: i64, spans: i64| OtlpIngestionLogRecord {
        ingestion_id: "ing-1".to_string(),
        repository_id: "r1".to_string(),
        snapshot_id: "s1".to_string(),
        window_id: "w1".to_string(),
        received_at,
        otlp_digest: "d1".to_string(),
        spans_ingested: spans,
        status: status.to_string(),
    };
    st.log_otlp_ingestion(&log("accepted", 100, 5)).unwrap();
    st.log_otlp_ingestion(&log("replayed", 200, 99)).unwrap();
    let logs = st.otlp_ingestion_logs("r1", "s1", 10).unwrap();
    assert_eq!(logs.len(), 1, "upsert by ingestion_id");
    assert_eq!(logs[0].status, "replayed", "status updated on conflict");
    assert_eq!(logs[0].spans_ingested, 5, "other fields keep first write");
    assert!(st.otlp_ingestion_logs("r1", "s1", 0).unwrap().is_empty());
    let mut bad_log = log("x", 0, 1);
    assert!(
        st.log_otlp_ingestion(&bad_log).is_err(),
        "non-positive received_at refused"
    );
    bad_log.received_at = 1;
    bad_log.otlp_digest = String::new();
    assert!(
        st.log_otlp_ingestion(&bad_log).is_err(),
        "empty digest refused"
    );
}

#[test]
fn repositories_daemon_state_and_live_events() {
    let st = engine();
    let repo = RepoRecord {
        repo_id: "repo-1".to_string(),
        root_path: "/tmp/proj".to_string(),
        display_name: "proj".to_string(),
        active_branch: Some("main".to_string()),
        head_commit_oid: Some("abc".to_string()),
        latest_snap_id: Some("snap-1".to_string()),
        languages_json: "[]".to_string(),
        monorepo_json: "{}".to_string(),
        last_indexed_seq: 7,
    };
    st.register_repository(&repo).unwrap();
    let mut updated = repo.clone();
    updated.display_name = "renamed".to_string();
    st.register_repository(&updated).unwrap();
    assert_eq!(
        st.list_repositories().unwrap().len(),
        1,
        "register upserts by id"
    );
    assert_eq!(
        st.get_repository("repo-1").unwrap().unwrap().display_name,
        "renamed"
    );
    assert_eq!(
        st.get_repository("/tmp/proj").unwrap().unwrap().repo_id,
        "repo-1",
        "lookup by path works"
    );
    assert!(st.get_repository("missing").unwrap().is_none());
    assert!(st.remove_repository("repo-1").unwrap());
    assert!(
        !st.remove_repository("repo-1").unwrap(),
        "second remove reports false"
    );

    st.set_daemon_state("k", "v1").unwrap();
    st.set_daemon_state("k", "v2").unwrap();
    assert_eq!(
        st.get_daemon_state("k").unwrap().as_deref(),
        Some("v2"),
        "state upserts"
    );
    assert!(st.get_daemon_state("missing").unwrap().is_none());

    assert_eq!(
        st.latest_live_event_seq().unwrap(),
        0,
        "empty log latest is 0"
    );
    let seq1 = st.record_live_event("boot", "{}").unwrap();
    let seq2 = st
        .record_live_event_with_seq(500, "custom", "{\"x\":1}")
        .unwrap();
    let dup_seq = st
        .record_live_event_with_seq(500, "custom", "{\"x\":2}")
        .unwrap();
    assert_eq!(dup_seq, 500, "explicit seq is idempotent-insert");
    assert!(seq1 >= 1 && seq2 == 500);
    assert_eq!(st.latest_live_event_seq().unwrap(), 500);
    let since = st.live_events_since(0, 100).unwrap();
    assert!(since.iter().any(|e| e.event_type == "boot"), "{since:?}");
    let custom = since
        .iter()
        .find(|e| e.seq_id == 500)
        .expect("explicit seq stored");
    assert_eq!(
        custom.data_json, "{\"x\":1}",
        "IGNORE keeps the first write"
    );
    assert!(st.live_events_since(500, 100).unwrap().is_empty());
    assert_eq!(
        st.live_events_since(0, 1).unwrap().len(),
        1,
        "limit honored"
    );
    assert_eq!(
        st.live_events_since(0, 100)
            .unwrap()
            .iter()
            .map(|e| e.seq_id)
            .collect::<Vec<_>>(),
        vec![seq1, 500],
        "ordered by seq"
    );
    let _record_type_check: Option<LiveEventRecord> = None;
}

fn node(id: &str, name: &str, file: &str) -> GraphNodeRow {
    GraphNodeRow {
        snapshot_id: "snap-1".to_string(),
        stable_id: id.to_string(),
        node_kind: "function".to_string(),
        qualified_name: name.to_string(),
        file_path: file.to_string(),
        start_line: 1,
        end_line: 3,
        signature_hash: "sig".to_string(),
        visibility: "public".to_string(),
        is_exported: true,
        coverage_state: "verified".to_string(),
    }
}

fn graph_edge(id: &str, src: &str, tgt: &str, kind: &str) -> GraphEdgeRow {
    GraphEdgeRow {
        snapshot_id: "snap-1".to_string(),
        edge_id: id.to_string(),
        source_stable_id: src.to_string(),
        target_stable_id: tgt.to_string(),
        edge_kind: kind.to_string(),
        source_file: "src/a.ts".to_string(),
        source_line: 1,
        source_col: 1,
        target_file: "src/b.ts".to_string(),
        target_line: 2,
        confidence: "resolved".to_string(),
    }
}

#[test]
fn graph_rows_universe_and_ego() {
    let st = engine();
    seed_repo_snapshot(&st, "repo-1", "snap-1");
    let nodes = vec![
        node("a", "pkg::a", "src/a.ts"),
        node("b", "pkg::b", "src/b.ts"),
        node("c", "pkg::c", "src/b.ts"),
    ];
    let edges = vec![
        graph_edge("e1", "a", "b", "calls"),
        graph_edge("e2", "c", "b", "references"),
        graph_edge("e3", "b", "a", "imports"),
        graph_edge("e4", "a", "c", "contains"),
    ];
    st.save_graph_nodes_and_edges(&nodes, &edges)
        .expect("graph saves");
    // Upsert path: re-saving updates node name + edge confidence.
    let mut renamed = nodes.clone();
    renamed[0].qualified_name = "pkg::a2".to_string();
    st.save_graph_nodes_and_edges(&renamed, &[])
        .expect("upsert saves");

    let (loaded_nodes, loaded_edges) = st.graph_rows_for_snapshot("snap-1").unwrap();
    assert_eq!(loaded_nodes.len(), 3);
    assert_eq!(loaded_edges.len(), 4);
    assert!(
        loaded_nodes.iter().any(|n| n.qualified_name == "pkg::a2"),
        "upsert applied"
    );
    assert!(st.graph_rows_for_snapshot("other").unwrap().0.is_empty());

    let universe = st
        .graph_universe_rows_for_snapshot("snap-1", 100, 100)
        .unwrap();
    assert_eq!(universe.total_node_count, 3);
    assert_eq!(universe.total_edge_count, 4);
    assert!(!universe.is_truncated);
    assert_eq!(
        universe.inbound_counts.get("b"),
        Some(&2),
        "b has two inbound edges: {:?}",
        universe.inbound_counts
    );
    let truncated = st.graph_universe_rows_for_snapshot("snap-1", 1, 1).unwrap();
    assert!(truncated.is_truncated, "limits truncate the projection");

    let ego = st.query_ego_network("snap-1", "b").unwrap();
    assert_eq!(ego.target_node.as_ref().unwrap().qualified_name, "pkg::b");
    assert_eq!(
        ego.incoming_callers.len(),
        2,
        "calls+references inbound, contains excluded"
    );
    assert_eq!(ego.outgoing_callees.len(), 1, "b imports a (outgoing)");
    let ego_a = st.query_ego_network("snap-1", "a").unwrap();
    assert_eq!(
        ego_a.incoming_callers.len(),
        1,
        "imports edge counts as caller"
    );
    assert_eq!(
        ego_a.outgoing_callees.len(),
        1,
        "calls edge is outgoing (contains excluded)"
    );
    let ego_missing = st.query_ego_network("snap-1", "ghost").unwrap();
    assert!(ego_missing.target_node.is_none() && ego_missing.incoming_callers.is_empty());
}

#[test]
fn forensic_sessions_workflows_and_trajectory() {
    let st = engine();
    let session = ForensicSessionRecord {
        session_id: "sess-1".to_string(),
        repo_id: "repo-1".to_string(),
        actor_kind: "CLI".to_string(),
        actor_name: "autopsy".to_string(),
        baseline_snap_id: "base".to_string(),
        current_snap_id: "base".to_string(),
        status: "ACTIVE".to_string(),
    };
    st.create_forensic_session(&session).unwrap();
    // Upsert updates current snap + status only.
    let mut again = session.clone();
    again.current_snap_id = "next".to_string();
    again.status = "CLOSED".to_string();
    st.create_forensic_session(&again).unwrap();
    let got = st
        .get_forensic_session("sess-1")
        .unwrap()
        .expect("session loads");
    assert_eq!(got.current_snap_id, "next");
    assert_eq!(got.status, "CLOSED");
    assert!(st.get_forensic_session("missing").unwrap().is_none());
    assert_eq!(st.list_forensic_sessions("repo-1").unwrap().len(), 1);
    assert_eq!(
        st.list_forensic_sessions("").unwrap().len(),
        1,
        "empty repo filter lists all"
    );
    assert!(st.list_forensic_sessions("other").unwrap().is_empty());

    st.update_forensic_session_status("sess-1", "ARCHIVED", "snap-9")
        .unwrap();
    let got = st.get_forensic_session("sess-1").unwrap().unwrap();
    assert_eq!(
        (got.status.as_str(), got.current_snap_id.as_str()),
        ("ARCHIVED", "snap-9")
    );

    let workflow = ForensicWorkflowRecord {
        workflow_id: "wf-1".to_string(),
        session_id: "sess-1".to_string(),
        name: "cli".to_string(),
        status: "ACTIVE".to_string(),
        start_seq: 0,
        end_seq: None,
        duration_ms: 0,
    };
    st.create_forensic_workflow(&workflow).unwrap();
    let mut closed = workflow.clone();
    closed.status = "CLOSED".to_string();
    closed.end_seq = Some(9);
    closed.duration_ms = 123;
    st.create_forensic_workflow(&closed).unwrap();
    let workflows = st.list_forensic_workflows("sess-1").unwrap();
    assert_eq!(workflows.len(), 1, "workflow upserts by id");
    assert_eq!(workflows[0].status, "CLOSED");
    assert_eq!(workflows[0].end_seq, Some(9));

    let event = |seq: i64, summary: &str| TrajectoryEventRecord {
        event_seq: seq,
        session_id: "sess-1".to_string(),
        job_id: Some("job".to_string()),
        workflow_id: Some("wf-1".to_string()),
        event_type: "step".to_string(),
        target_symbol: None,
        target_file: Some("src/a.ts".to_string()),
        before_snap_id: None,
        after_snap_id: Some("snap-1".to_string()),
        verdict: "PASS".to_string(),
        summary: summary.to_string(),
        evidence_json: "{}".to_string(),
        blake3_receipt: "blake3:x".to_string(),
        tokens_spent: 10,
        tokens_saved: 20,
    };
    st.record_trajectory_event(&event(2, "second")).unwrap();
    st.record_trajectory_event(&event(1, "first")).unwrap();
    st.record_trajectory_event(&event(3, "third")).unwrap();
    let events = st.list_trajectory_events("sess-1").unwrap();
    assert_eq!(
        events.iter().map(|e| e.event_seq).collect::<Vec<_>>(),
        [1, 2, 3],
        "ordered by seq"
    );
    let ranged = st.list_trajectory_events_range("sess-1", 2, 3).unwrap();
    assert_eq!(
        ranged.iter().map(|e| e.event_seq).collect::<Vec<_>>(),
        [2, 3]
    );
    assert!(
        st.get_trajectory_event(2).unwrap().is_some(),
        "event by seq loads"
    );
    assert!(st.get_trajectory_event(99).unwrap().is_none());
    assert!(
        st.list_trajectory_events("other-session")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn ai_working_cache_and_ledger() {
    let st = engine();
    seed_repo_snapshot(&st, "repo-1", "snap-1");
    let entry = AiWorkingCacheEntry {
        cache_key: "k1".to_string(),
        repo_id: "repo-1".to_string(),
        snapshot_id: "snap-1".to_string(),
        query_kind: "callers".to_string(),
        target_id: "sym-1".to_string(),
        compact_payload: "{}".to_string(),
        token_estimate: 42,
        hit_count: 1,
        last_receipt_token: Some("blake3:x".to_string()),
    };
    st.set_ai_working_cache(&entry).unwrap();
    let got = st
        .get_ai_working_cache("k1")
        .unwrap()
        .expect("cache entry loads");
    assert_eq!(got.token_estimate, 42);
    assert!(st.get_ai_working_cache("missing").unwrap().is_none());
    assert!(
        st.delete_ai_working_cache("k1").unwrap(),
        "delete reports true"
    );
    assert!(
        !st.delete_ai_working_cache("k1").unwrap(),
        "second delete reports false"
    );

    // The ledger FKs to forensic_sessions: seed the parent session.
    st.create_forensic_session(&ForensicSessionRecord {
        session_id: "sess-1".to_string(),
        repo_id: "repo-1".to_string(),
        actor_kind: "CLI".to_string(),
        actor_name: "autopsy".to_string(),
        baseline_snap_id: "snap-1".to_string(),
        current_snap_id: "snap-1".to_string(),
        status: "ACTIVE".to_string(),
    })
    .unwrap();
    let created = st.get_or_create_ai_ledger("sess-1").unwrap();
    assert_eq!(created.total_queries, 0, "fresh ledger starts at zero");
    st.record_ai_query("sess-1", true, 100, 50).unwrap();
    st.record_ai_query("sess-1", false, 10, 0).unwrap();
    let ledger: AiSessionLedgerRecord = st.get_or_create_ai_ledger("sess-1").unwrap();
    assert_eq!(ledger.total_queries, 2);
    assert_eq!(ledger.cache_hits, 1);
    assert_eq!(ledger.tokens_spent, 110);
    assert_eq!(ledger.tokens_saved, 50);
    assert_eq!(
        ledger.cost_saved_microcents, 150,
        "3 microcents per saved token"
    );
    assert_eq!(st.list_ai_ledgers().unwrap().len(), 1);
}
