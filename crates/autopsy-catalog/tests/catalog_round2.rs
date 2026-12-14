//! Round-2 gaps for `autopsy-catalog`: dependency-scope vocabulary,
//! malformed package.json sections, unmodelled requirement directives,
//! discover root-shape errors, deep subcomponent chains, and malformed
//! backstage relationship fields.

use autopsy_catalog::backstage::parse_catalog;
use autopsy_catalog::discover::{DiscoveryOptions, discover};
use autopsy_catalog::manifests::{DependencyScope, parse_manifest};
use autopsy_catalog::ownership::OwnershipIndex;
use autopsy_domain::CoverageState;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-catalog-r2-{}-{id}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch");
    dir
}

#[test]
fn dependency_scope_vocabulary_is_total() {
    assert_eq!(DependencyScope::Runtime.as_str(), "runtime");
    assert_eq!(DependencyScope::Development.as_str(), "development");
    assert_eq!(DependencyScope::Build.as_str(), "build");
    assert_eq!(DependencyScope::Peer.as_str(), "peer");
    assert_eq!(DependencyScope::Optional.as_str(), "optional");
}

#[test]
fn package_json_non_object_section_is_malformed() {
    let err = parse_manifest("package.json", r#"{"dependencies": []}"#)
        .expect_err("array dependencies is malformed");
    assert!(err.to_string().contains("is not an object"), "{err}");
}

#[test]
fn requirement_unknown_directive_is_counted_unmodelled() {
    let manifest = parse_manifest(
        "requirements.txt",
        "--weird-directive https://example.invalid\nrequests==2.0\n",
    )
    .expect("requirements parse");
    assert!(
        manifest.unmodelled.keys().any(|k| k.contains("directive")),
        "unmodelled directive recorded: {:?}",
        manifest.unmodelled
    );
    assert_eq!(manifest.coverage, CoverageState::Partial);
}

#[test]
fn discover_rejects_file_root() {
    let dir = scratch("discover-file-root");
    let file = dir.join("not-a-dir.txt");
    fs::write(&file, "x").unwrap();
    let err = discover(&file, &DiscoveryOptions::default()).expect_err("file root rejected");
    assert!(err.to_string().contains("not a directory"), "{err}");
}

#[test]
fn discover_symlink_root_rejected_when_linkable() {
    let dir = scratch("discover-symlink-root");
    let target = dir.join("real");
    fs::create_dir_all(&target).unwrap();
    let link = dir.join("link");
    #[cfg(windows)]
    let created = std::os::windows::fs::symlink_dir(&target, &link);
    #[cfg(not(windows))]
    let created = std::os::unix::fs::symlink(&target, &link);
    if created.is_err() {
        // Symlink creation needs privilege on some Windows setups; the
        // rejection arm is then unreachable in this environment.
        return;
    }
    let err = discover(&link, &DiscoveryOptions::default()).expect_err("symlink root rejected");
    assert!(err.to_string().contains("symlink"), "{err}");
}

fn entity_yaml(name: &str, parent: Option<&str>) -> String {
    let parent_line = parent
        .map(|p| format!("  subcomponentOf: {p}\n"))
        .unwrap_or_default();
    format!(
        "apiVersion: backstage.io/v1alpha1\nkind: Component\nmetadata:\n  name: {name}\nspec:\n  type: service\n{parent_line}"
    )
}

#[test]
fn deep_subcomponent_chain_reports_unresolvable_system() {
    // 40-deep chain exceeds MAX_COMPONENT_DEPTH (32): blast_radius must
    // say so honestly instead of looping or guessing a system.
    let mut entities = Vec::new();
    for depth in 0..40 {
        let name = format!("c{depth}");
        let parent = if depth == 0 {
            None
        } else {
            Some(format!("c{}", depth - 1))
        };
        let parsed = parse_catalog(
            &format!("c{depth}.yaml"),
            &entity_yaml(&name, parent.as_deref()),
        )
        .expect("entity parses");
        entities.extend(parsed.entities);
    }
    // Root the chain at a system entity so resolution has somewhere to
    // (fail to) land: attach c0 under a System.
    let system_yaml = "apiVersion: backstage.io/v1alpha1\nkind: System\nmetadata:\n  name: root-sys\nspec:\n  owner: team\n";
    let system = parse_catalog("sys.yaml", system_yaml).expect("system parses");
    entities.extend(system.entities);

    let index = OwnershipIndex::new(&entities);
    let radius = index
        .blast_radius(&entities, "component:default/c39")
        .expect("blast radius computes");
    assert!(
        radius.notes.iter().any(|n| n.contains("deeper than")),
        "deep chain disclosed: {:?}",
        radius.notes
    );
}

#[test]
fn backstage_non_list_relationship_is_malformed() {
    let yaml = "\
apiVersion: backstage.io/v1alpha1
kind: Component
metadata:
  name: svc
spec:
  type: service
  dependsOn: component:default/not-a-list
";
    let err = parse_catalog("svc.yaml", yaml).expect_err("string dependsOn is malformed");
    assert!(
        err.to_string().contains("is not a list of references"),
        "{err}"
    );
}

#[test]
fn go_mod_unknown_directive_and_remote_replace_are_unmodelled() {
    // `godebug`/`retract` lines hit the catch-all directive arm;
    // a replace to another module (not a local path) is recorded with
    // the "another module" target wording. Both degrade coverage.
    let manifest = parse_manifest(
        "go.mod",
        "module example.com/app\n\ngo 1.22\n\ngodebug default=go1.22\n\nretract v1.0.0\n\nreplace example.com/a => example.com/b v1.2.3\n\nrequire example.com/c v0.1.0\n",
    )
    .expect("go.mod parses");
    assert!(
        manifest
            .unmodelled
            .keys()
            .any(|k| k.contains("directive `godebug`")),
        "godebug recorded unmodelled: {:?}",
        manifest.unmodelled
    );
    assert!(
        manifest
            .unmodelled
            .keys()
            .any(|k| k.contains("another module")),
        "remote replace recorded: {:?}",
        manifest.unmodelled
    );
    assert_eq!(manifest.coverage, CoverageState::Partial);
    assert_eq!(manifest.dependencies.len(), 1, "require still modelled");
}
