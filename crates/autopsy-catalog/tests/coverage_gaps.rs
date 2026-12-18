//! Coverage-gap tests for `autopsy-catalog` scan paths not exercised by
//! step43 (llvm-cov all-targets zero lines, 2026-12-13): modelled
//! ecosystems (lib.rs 400–405), discovery-bound notes (lib.rs 253–273:
//! symlink / oversize / file-limit), partial entity note (305–313),
//! partial manifest note (315–329), catalog refusals aggregation (189–191).

use autopsy_catalog::{DiscoveryOptions, modelled_ecosystems, scan};
use autopsy_domain::CoverageState;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_SCRATCH: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT_SCRATCH.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-catalog-gaps-{}-{id}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch directory");
    dir
}

fn write(root: &Path, relative: &str, content: &str) {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("parent directory");
    }
    fs::write(&path, content).expect("fixture file");
}

const VALID_PACKAGE_JSON: &str =
    "{\"name\":\"demo\",\"version\":\"1.0.0\",\"dependencies\":{\"react\":\"^18.2.0\"}}";

#[test]
fn modelled_ecosystems_is_exactly_the_trusted_set() {
    let expected: BTreeSet<&str> = ["cargo", "go", "npm", "pip"].into_iter().collect();
    assert_eq!(modelled_ecosystems(), expected);
}

#[test]
fn scan_oversize_file_is_recorded_and_degrades_coverage() {
    // Discovery only considers manifest-named files (discover.rs
    // is_manifest_name gate), so the oversize candidate must be a manifest.
    let root = scratch("oversize");
    write(&root, "package.json", VALID_PACKAGE_JSON);
    let big = format!(
        "{{\"name\":\"{}\",\"version\":\"1.0.0\"}}",
        "x".repeat(4096)
    );
    write(&root, "sub/package.json", &big);

    let report = scan(&root, &DiscoveryOptions::new().with_max_file_bytes(1024)).unwrap();
    assert_eq!(report.coverage, CoverageState::Partial);
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.contains("exceeded the size bound") && n.contains("sub/package.json")),
        "notes: {:?}",
        report.notes
    );
}

#[test]
fn scan_file_limit_is_recorded_and_degrades_coverage() {
    let root = scratch("filelimit");
    write(&root, "package.json", VALID_PACKAGE_JSON);
    write(&root, "a/package.json", VALID_PACKAGE_JSON);
    write(&root, "b/package.json", VALID_PACKAGE_JSON);
    write(&root, "c/package.json", VALID_PACKAGE_JSON);

    let report = scan(&root, &DiscoveryOptions::new().with_max_files(2)).unwrap();
    assert_eq!(report.coverage, CoverageState::Partial);
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.contains("file bound was reached")),
        "notes: {:?}",
        report.notes
    );
}

#[test]
fn scan_entity_without_owner_degrades_with_note() {
    let root = scratch("ownerless");
    write(
        &root,
        "catalog-info.yaml",
        "apiVersion: backstage.io/v1alpha1\nkind: Component\nmetadata:\n  name: orphan\nspec:\n  type: service\n",
    );

    let report = scan(&root, &DiscoveryOptions::new()).unwrap();
    assert_eq!(report.coverage, CoverageState::Partial);
    assert!(
        report.notes.iter().any(|n| n.contains("declare no owner")),
        "notes: {:?}",
        report.notes
    );
}

#[test]
fn scan_manifest_with_optional_deps_degrades_with_note() {
    let root = scratch("optional");
    write(
        &root,
        "package.json",
        "{\"name\":\"demo\",\"version\":\"1.0.0\",\"optionalDependencies\":{\"fsevents\":\"^2.3.0\"}}",
    );

    let report = scan(&root, &DiscoveryOptions::new()).unwrap();
    assert_eq!(report.coverage, CoverageState::Partial);
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.contains("conditional dependencies")),
        "notes: {:?}",
        report.notes
    );
}

#[test]
fn scan_catalog_refusals_are_counted_not_fatal() {
    let root = scratch("refusals");
    write(
        &root,
        "catalog-info.yaml",
        "apiVersion: backstage.io/v1alpha1\nkind: Component\nmetadata:\n  name: ok\nspec:\n  owner: group:default/team\n---\napiVersion: backstage.io/v1alpha1\nmetadata:\n  name: broken\n",
    );
    write(&root, "package.json", VALID_PACKAGE_JSON);

    let report = scan(&root, &DiscoveryOptions::new()).unwrap();
    assert_eq!(report.coverage, CoverageState::Partial);
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.contains("document(s) refused: no kind")),
        "notes: {:?}",
        report.notes
    );
    // The valid entity and manifest still landed despite the refusal.
    assert!(
        !report.entities.is_empty(),
        "valid entity must survive a refused sibling"
    );
}

#[cfg(unix)]
#[test]
fn scan_does_not_follow_symlinked_trees() {
    let root = scratch("symlink-root");
    let outside = scratch("symlink-outside");
    write(&outside, "package.json", VALID_PACKAGE_JSON);
    // A local manifest keeps `files` non-empty: an empty scan is `Unknown`
    // (step43 gate), and the symlink degradation under test here is `Partial`.
    write(
        &root,
        "package.json",
        "{\"name\":\"local\",\"version\":\"1.0.0\",\"dependencies\":{\"vue\":\"^3.5.0\"}}",
    );
    std::os::unix::fs::symlink(&outside, root.join("linked")).expect("create symlink");

    let report = scan(&root, &DiscoveryOptions::new()).unwrap();
    assert_eq!(report.coverage, CoverageState::Partial);
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.contains("symbolic link(s) were not followed")),
        "notes: {:?}",
        report.notes
    );
    assert_eq!(
        report
            .dependencies
            .iter()
            .map(|dependency| dependency.package.as_str())
            .collect::<Vec<_>>(),
        vec!["vue"],
        "manifest behind symlink must not be read: {:?}",
        report.dependencies
    );
}
