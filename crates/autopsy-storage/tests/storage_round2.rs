//! Round-2 gaps for `autopsy-storage`: corrupt-database recovery with
//! pre-existing backups/sidecars, legacy-schema column migrations,
//! content-hash validation, cache-object edges, schema-version errors,
//! and save/load round-trips for the row lists whose collect arms were
//! never executed.

use autopsy_storage::rows::{
    CoChangeEdgeRow, ContractRow, StaticFindingRecord, TemporalFactRow, TestMappingRow,
};
use autopsy_storage::{StorageEngine, StorageOptions};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-storage-r2-{}-{id}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch");
    dir
}

fn open_engine(dir: &Path) -> StorageEngine {
    StorageEngine::open(
        dir.join("storage.db"),
        StorageOptions {
            use_wal: false,
            cache_dir: Some(dir.join("cache")),
        },
    )
    .expect("engine opens")
}

#[test]
fn corrupt_recovery_preserves_with_existing_backup_and_sidecars() {
    let dir = scratch("recover");
    let db_path = dir.join("storage.db");
    let garbage = b"this is not a sqlite database at all, honestly".to_vec();
    fs::write(&db_path, &garbage).unwrap();
    // Pre-existing backup forces the digest-suffixed name; a -wal sidecar
    // must be moved alongside the preserved database.
    fs::write(dir.join("storage.db.bak"), b"previous backup").unwrap();
    fs::write(dir.join("storage.db-wal"), b"wal bytes").unwrap();

    let engine = StorageEngine::open_or_recover(
        &db_path,
        StorageOptions {
            use_wal: false,
            cache_dir: Some(dir.join("cache")),
        },
    )
    .expect("corrupt db recovers");

    let digest = blake3::hash(&garbage).to_hex().to_string();
    let expected_backup = dir.join(format!("storage.db.bak.{}", &digest[..12]));
    assert!(
        expected_backup.is_file(),
        "digest-suffixed backup preserved"
    );
    assert_eq!(fs::read(&expected_backup).unwrap(), garbage);
    assert!(
        dir.join(format!("storage.db.bak.{}-wal", &digest[..12]))
            .is_file(),
        "wal sidecar moved too"
    );
    assert_eq!(engine.schema_version().expect("version"), 10);
}

#[test]
fn legacy_v4_schema_gains_missing_columns() {
    let dir = scratch("legacy-v4");
    let db_path = dir.join("storage.db");
    {
        let conn = rusqlite::Connection::open(&db_path).expect("raw conn");
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL);
             INSERT INTO schema_migrations VALUES (4, datetime('now'));
             CREATE TABLE forensic_sessions (
                 session_id TEXT PRIMARY KEY, repo_id TEXT NOT NULL, actor_kind TEXT NOT NULL,
                 actor_name TEXT NOT NULL, baseline_snap_id TEXT NOT NULL,
                 current_snap_id TEXT NOT NULL, status TEXT NOT NULL);
             CREATE TABLE trajectory_events (
                 event_seq INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT NOT NULL,
                 job_id TEXT, workflow_id TEXT, event_type TEXT NOT NULL,
                 target_symbol TEXT, target_file TEXT, before_snap_id TEXT,
                 after_snap_id TEXT, verdict TEXT NOT NULL, summary TEXT NOT NULL,
                 evidence_json TEXT NOT NULL, blake3_receipt TEXT NOT NULL);
             CREATE TABLE ai_working_cache (
                 cache_key TEXT PRIMARY KEY, repo_id TEXT NOT NULL, snapshot_id TEXT NOT NULL,
                 query_kind TEXT NOT NULL, target_id TEXT NOT NULL, compact_payload TEXT NOT NULL,
                 token_estimate INTEGER NOT NULL, hit_count INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE snapshots (
                 snapshot_id TEXT PRIMARY KEY, revision TEXT NOT NULL,
                 config_hash TEXT NOT NULL, file_set_digest TEXT NOT NULL,
                 analyzer_version TEXT NOT NULL, created_at TEXT NOT NULL,
                 snapshot_json TEXT NOT NULL);
             CREATE TABLE graph_edges (
                 snapshot_id TEXT NOT NULL, edge_id TEXT NOT NULL, source_stable_id TEXT NOT NULL,
                 source_file TEXT NOT NULL, source_line INTEGER NOT NULL,
                 target_stable_id TEXT NOT NULL, target_file TEXT NOT NULL,
                 target_line INTEGER NOT NULL, edge_kind TEXT NOT NULL,
                 confidence TEXT NOT NULL, PRIMARY KEY (snapshot_id, edge_id));",
        )
        .expect("legacy schema");
    }

    let engine = open_engine(&dir);
    assert_eq!(engine.schema_version().expect("migrated"), 10);

    // Migrated columns accept token-bearing trajectory events + cache rows.
    engine
        .create_forensic_session(&autopsy_storage::ForensicSessionRecord {
            session_id: "sess-legacy".to_string(),
            repo_id: "repo-1".to_string(),
            actor_kind: "AI_AGENT".to_string(),
            actor_name: "test".to_string(),
            baseline_snap_id: "snap-1".to_string(),
            current_snap_id: "snap-1".to_string(),
            status: "ACTIVE".to_string(),
        })
        .expect("session creates");
    let seq = engine
        .record_trajectory_event(&autopsy_storage::TrajectoryEventRecord {
            event_seq: 0,
            session_id: "sess-legacy".to_string(),
            job_id: None,
            workflow_id: None,
            event_type: "note".to_string(),
            target_symbol: None,
            target_file: None,
            before_snap_id: None,
            after_snap_id: None,
            verdict: "INFO".to_string(),
            summary: "legacy migration works".to_string(),
            evidence_json: "{}".to_string(),
            blake3_receipt: "blake3:00".to_string(),
            tokens_spent: 3,
            tokens_saved: 4,
        })
        .expect("token-bearing event records after column migration");
    assert!(seq > 0);
}

#[test]
fn artifact_hash_validation_and_cache_edges() {
    let dir = scratch("artifacts");
    let engine = open_engine(&dir);

    // Invalid hash shapes rejected before any path is built from them.
    let short = engine
        .put_file_artifact("xyz", b"data")
        .expect_err("short hash rejected");
    assert!(
        short.to_string().contains("invalid content hash"),
        "{short}"
    );
    let upper = engine
        .put_file_artifact(&"AB".repeat(32), b"data")
        .expect_err("uppercase hash rejected");
    assert!(
        upper.to_string().contains("invalid content hash"),
        "{upper}"
    );
    assert!(engine.get_file_artifact("nope").is_err());

    // Valid round-trip.
    let hash = blake3::hash(b"artifact-body").to_hex().to_string();
    engine
        .put_file_artifact(&hash, b"artifact-body")
        .expect("put artifact");
    assert_eq!(
        engine
            .get_file_artifact(&hash)
            .expect("get artifact")
            .as_deref(),
        Some(b"artifact-body".as_slice())
    );
    // Unknown (valid-shaped) hash reads as None.
    let missing = blake3::hash(b"absent").to_hex().to_string();
    assert_eq!(
        engine.get_file_artifact(&missing).expect("missing ok"),
        None
    );

    // Cache objects: short hash reads None without touching disk; a real
    // put/get round-trips.
    assert_eq!(engine.get_cache_object("ab").expect("short hash"), None);
    let cache_hash = engine
        .put_cache_object(b"blob-body")
        .expect("put cache object");
    assert_eq!(
        engine
            .get_cache_object(&cache_hash)
            .expect("get")
            .as_deref(),
        Some(b"blob-body".as_slice())
    );
    let absent = blake3::hash(b"nope").to_hex().to_string();
    assert_eq!(engine.get_cache_object(&absent).expect("absent"), None);
}

#[test]
fn no_cache_dir_engine_puts_hash_only() {
    let dir = scratch("nocache");
    let engine = StorageEngine::open(
        dir.join("storage.db"),
        StorageOptions {
            use_wal: false,
            cache_dir: None,
        },
    )
    .expect("engine without cache dir");
    let hash = engine
        .put_cache_object(b"x")
        .expect("hash computed without cache");
    assert_eq!(hash, blake3::hash(b"x").to_hex().to_string());
    assert_eq!(engine.get_cache_object(&hash).expect("get"), None);
    engine
        .put_file_artifact(&blake3::hash(b"y").to_hex().to_string(), b"y")
        .expect("artifact put is a no-op without cache dir");
}

#[test]
fn schema_version_errors_when_migrations_table_dropped() {
    let dir = scratch("schema-version-err");
    let engine = open_engine(&dir);
    {
        let conn = engine.raw_connection();
        let guard = conn.lock().unwrap();
        guard
            .execute("DROP TABLE schema_migrations", [])
            .expect("drop");
    }
    assert!(
        engine.schema_version().is_err(),
        "missing migrations table errors, not 0"
    );
}

#[test]
fn row_lists_round_trip_and_empty_reads() {
    let dir = scratch("rows-roundtrip");
    let engine = open_engine(&dir);

    // Empty reads are honest empties, not errors.
    assert!(
        engine
            .load_temporal_facts()
            .expect("empty facts")
            .is_empty()
    );
    assert!(
        engine
            .load_test_mappings()
            .expect("empty mappings")
            .is_empty()
    );
    assert!(
        engine
            .load_co_change_edges(None)
            .expect("empty edges")
            .is_empty()
    );
    assert!(
        engine
            .load_contract_rows()
            .expect("empty contracts")
            .is_empty()
    );
    assert!(
        engine
            .static_findings_for_snapshot("snap-1", 1)
            .expect("empty findings")
            .is_empty()
    );

    engine
        .save_temporal_facts(&[TemporalFactRow {
            fact_id: "f1".to_string(),
            subject: "pkg::a".to_string(),
            predicate: "calls".to_string(),
            object: "pkg::b".to_string(),
            valid_from: "2026-01-01T00:00:00Z".to_string(),
            valid_to: None,
            evidence_digest: "blake3:aa".to_string(),
            coverage: "verified".to_string(),
        }])
        .expect("save facts");
    let facts = engine.load_temporal_facts().expect("load facts");
    assert_eq!(facts.len(), 1);
    assert_eq!(facts[0].fact_id, "f1");

    engine
        .save_test_mappings(&[TestMappingRow {
            test_suite_id: "suite-1".to_string(),
            target_symbol_id: "pkg::a".to_string(),
            mapping_source: "inventory".to_string(),
            evidence_digest: "blake3:bb".to_string(),
        }])
        .expect("save mappings");
    assert_eq!(engine.load_test_mappings().expect("load mappings").len(), 1);

    engine
        .save_co_change_edges(&[CoChangeEdgeRow {
            entity_a: "a.ts".to_string(),
            entity_b: "b.ts".to_string(),
            window_id: "win-1".to_string(),
            commits_together: 3,
            support_ppm: 500_000,
            confidence_a_to_b_ppm: 750_000,
            lift_ppm: 1_200_000,
            claim: "often together".to_string(),
            coverage: "partial".to_string(),
        }])
        .expect("save co-change");
    assert_eq!(
        engine
            .load_co_change_edges(Some("win-1"))
            .expect("load edges")
            .len(),
        1
    );
    assert!(
        engine
            .load_co_change_edges(Some("other-window"))
            .expect("filtered")
            .is_empty()
    );

    engine
        .save_contract_rows(&[ContractRow {
            contract_id: "c1".to_string(),
            protocol: "asyncapi".to_string(),
            service_id: "svc".to_string(),
            endpoint_or_channel: "orders".to_string(),
            spec_digest: "blake3:cc".to_string(),
            parsed_json: "{}".to_string(),
        }])
        .expect("save contracts");
    assert_eq!(
        engine.load_contract_rows().expect("load contracts").len(),
        1
    );

    // static_findings.snapshot_id is a FK into snapshots: seed the parent.
    engine
        .save_snapshot(&autopsy_domain::RepoSnapshot {
            snapshot_id: autopsy_domain::SnapshotId::new("snap-1"),
            revision: "HEAD".to_string(),
            config_hash: "cfg".to_string(),
            file_set_digest: "files".to_string(),
            files: Default::default(),
            skipped_oversize_files: Vec::new(),
            traversal_limit_reached: false,
        })
        .expect("seed snapshot for FK");
    let finding = StaticFindingRecord {
        finding_id: "find-1".to_string(),
        snapshot_id: "snap-1".to_string(),
        stable_id: "pkg::dead".to_string(),
        evidence_version: 1,
        finding_state: "candidate".to_string(),
        evidence_basis: "graph".to_string(),
        coverage_state: "verified".to_string(),
        reason: "unreferenced".to_string(),
        evidence_digest: "blake3:dd".to_string(),
    };
    engine
        .replace_static_findings("snap-1", 1, &[finding])
        .expect("replace findings");
    let loaded = engine
        .static_findings_for_snapshot("snap-1", 1)
        .expect("load findings");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].finding_id, "find-1");
}
