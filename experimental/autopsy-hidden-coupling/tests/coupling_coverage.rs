//! Coverage-gap tests for `autopsy-hidden-coupling` (llvm-cov
//! all-targets: lib.rs 80.77% before this batch): all four resource
//! extractors, ignored directories, unreadable files, keyword-at-EOF
//! boundaries, empty-tree coverage, determinism.

use autopsy_domain::CoverageState;
use autopsy_hidden_coupling::{ResourceKind, scan};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-coupling-{}-{id}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch");
    dir
}

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

#[test]
fn scan_extracts_all_resource_kinds_and_edges() {
    let root = scratch("all-kinds");
    let body = r#"
const url = process.env.API_URL;
const host = config.get("db.host");
queue.publish("orders.created"); // queue topic
const rows = db.query("SELECT * FROM users JOIN orders ON users.id = orders.user_id");
const again = process.env.API_URL;
"#;
    write(&root, "src/a.ts", body);
    write(&root, "src/b.ts", body);
    write(&root, "src/only-a.ts", "const solo = process.env.ONLY_A;\n");

    let report = scan(&root).expect("scan succeeds");
    assert_eq!(report.files_scanned, 3);
    assert_eq!(
        report.coverage,
        CoverageState::Partial,
        "text extraction is honestly partial"
    );

    let has = |kind: ResourceKind, key: &str| {
        report
            .resources
            .iter()
            .any(|r| r.kind == kind && r.key == key)
    };
    assert!(
        has(ResourceKind::EnvVar, "API_URL"),
        "env var: {:?}",
        report.resources
    );
    assert!(has(ResourceKind::ConfigKey, "db.host"), "config key");
    assert!(
        has(ResourceKind::QueueTopic, "orders.created"),
        "queue topic"
    );
    assert!(has(ResourceKind::DbTable, "users"), "FROM table");
    assert!(has(ResourceKind::DbTable, "orders"), "JOIN table");
    assert!(
        has(ResourceKind::EnvVar, "ONLY_A"),
        "single-file resource still listed"
    );

    // API_URL/shared keys produce a<->b edges; ONLY_A produces none.
    assert!(
        report
            .edges
            .iter()
            .any(|e| e.a == "src/a.ts" && e.b == "src/b.ts" && e.resource.key == "API_URL"),
        "shared env edge: {:?}",
        report.edges
    );
    assert!(
        report.edges.iter().all(|e| e.resource.key != "ONLY_A"),
        "single-file resource has no edge"
    );
    assert!(
        report
            .edges
            .iter()
            .all(|e| e.coverage == CoverageState::Partial)
    );

    assert_eq!(report.notes.len(), 2);
    assert!(
        report.notes[0].contains("never causation"),
        "{:?}",
        report.notes
    );

    // Deterministic: rescanning yields the identical digest.
    let again = scan(&root).expect("rescan");
    assert_eq!(again.digest, report.digest);
    assert_eq!(again.resources, report.resources);

    assert_eq!(ResourceKind::EnvVar.as_str(), "env_var");
    assert_eq!(ResourceKind::ConfigKey.as_str(), "config_key");
    assert_eq!(ResourceKind::QueueTopic.as_str(), "queue_topic");
    assert_eq!(ResourceKind::DbTable.as_str(), "db_table");
}

#[test]
fn scan_skips_ignored_dirs_unreadable_and_empty() {
    let root = scratch("skips");
    write(
        &root,
        "node_modules/pkg/index.ts",
        "process.env.HIDDEN_NM\n",
    );
    write(&root, "target/gen.ts", "process.env.HIDDEN_TARGET\n");
    write(&root, ".git/hooks/x.ts", "process.env.HIDDEN_GIT\n");
    fs::write(root.join("binary.dat"), [0xff_u8, 0xfe, 0x00]).unwrap();
    write(&root, "src/visible.ts", "process.env.VISIBLE_KEY\n");

    let report = scan(&root).expect("scan succeeds");
    assert_eq!(
        report.files_scanned, 1,
        "only the readable text file counts: {}",
        report.files_scanned
    );
    assert!(report.resources.iter().any(|r| r.key == "VISIBLE_KEY"));
    assert!(
        report
            .resources
            .iter()
            .all(|r| !r.key.starts_with("HIDDEN")),
        "{:?}",
        report.resources
    );

    // Empty tree: Unknown coverage, no resources.
    let empty = scratch("empty");
    let report = scan(&empty).expect("empty scan");
    assert_eq!(report.files_scanned, 0);
    assert_eq!(report.coverage, CoverageState::Unknown);
    assert!(report.resources.is_empty() && report.edges.is_empty());

    // Missing root behaves like an empty tree (read_dir tolerated).
    let missing = scan(&root.join("does-not-exist")).expect("missing root tolerated");
    assert_eq!(missing.files_scanned, 0);
}

#[test]
fn extraction_boundaries_do_not_panic_or_overclaim() {
    let root = scratch("boundaries");
    // Keyword at EOF, unterminated config string, quote-less topic line,
    // and process.env with an empty name (followed by punctuation).
    write(
        &root,
        "a.ts",
        "const t = \"SELECT * FROM \";\nconst broken = config.get(\"unterminated\nconst empty = process.env.;\n// topic without quotes\n",
    );
    write(&root, "b.ts", "const t2 = \"INSERT INTO \";\n");
    let report = scan(&root).expect("boundary scan succeeds");
    assert_eq!(report.files_scanned, 2);
    assert!(
        report.resources.iter().all(|r| !r.key.is_empty()),
        "no empty resources extracted: {:?}",
        report.resources
    );
    assert!(
        report
            .resources
            .iter()
            .all(|r| r.kind != ResourceKind::ConfigKey),
        "unterminated config.get yields no key: {:?}",
        report.resources
    );
}
