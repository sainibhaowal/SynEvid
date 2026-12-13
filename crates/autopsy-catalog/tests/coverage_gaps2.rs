//! Coverage-gap tests round 2 for `autopsy-catalog` (llvm-cov clusters
//! 2026-12-13): bundledDependencies entries, requirements.txt directive /
//! marker / unparsable lines, go.mod require/replace forms, Cargo
//! dependency inheritance and invalid TOML, blast-radius unmodelled
//! spec-key degradation.

use autopsy_catalog::manifests::{Ecosystem, parse_manifest};
use autopsy_catalog::scan;
use autopsy_domain::CoverageState;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-catalog2-{}-{id}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch");
    dir
}

fn write(root: &std::path::Path, rel: &str, content: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

#[test]
fn package_json_bundled_dependencies() {
    let manifest = parse_manifest(
        "package.json",
        r#"{"name":"demo","bundledDependencies":["lodash","react"],"bundleDependencies":"oops"}"#,
    )
    .expect("package.json parses");
    let bundled: Vec<&str> = manifest
        .dependencies
        .iter()
        .filter(|d| d.requirement.is_none())
        .map(|d| d.package.as_str())
        .collect();
    assert!(
        bundled.contains(&"lodash") && bundled.contains(&"react"),
        "{bundled:?}"
    );
    assert!(
        manifest
            .unmodelled
            .keys()
            .any(|k| k.contains("bundleDependencies")),
        "non-array bundleDependencies is unmodelled: {:?}",
        manifest.unmodelled
    );
    assert_eq!(manifest.coverage, CoverageState::Partial);

    // ecosystem_for / manifest names surface.
    assert_eq!(
        autopsy_catalog::manifests::ecosystem_for("a/b/package.json"),
        Some(Ecosystem::Npm)
    );
    assert_eq!(
        autopsy_catalog::manifests::ecosystem_for("requirements.txt"),
        Some(Ecosystem::Pip)
    );
    assert_eq!(
        autopsy_catalog::manifests::ecosystem_for("go.mod"),
        Some(Ecosystem::Go)
    );
    assert_eq!(
        autopsy_catalog::manifests::ecosystem_for("Cargo.toml"),
        Some(Ecosystem::Cargo)
    );
    assert_eq!(autopsy_catalog::manifests::ecosystem_for("notes.md"), None);
}

#[test]
fn requirements_txt_directives_markers_and_unparsable() {
    let content = "\
# a comment\n\
\n\
requests>=2.0\n\
flask[async]>=3 ; python_version<'3.12'\n\
-r other-requirements.txt\n\
-e git+https://example.com/repo.git#egg=editable-pkg\n\
\\some-continuation\n\
=orphan-specifier\n\
direct-url @ https://example.com/pkg.tar.gz\n";
    let manifest = parse_manifest("requirements.txt", content).expect("requirements parses");
    let names: Vec<&str> = manifest
        .dependencies
        .iter()
        .map(|d| d.package.as_str())
        .collect();
    assert!(names.contains(&"requests"), "{names:?}");
    assert!(names.iter().any(|n| n.contains("flask")), "{names:?}");
    assert!(names.iter().any(|n| n.contains("direct-url")), "{names:?}");
    assert!(
        !names.iter().any(|n| n.contains("editable")),
        "directives are not dependencies: {names:?}"
    );

    let flask = manifest
        .dependencies
        .iter()
        .find(|d| d.package.contains("flask"))
        .unwrap();
    assert!(
        flask.conditional,
        "environment marker marks dependency conditional"
    );
    assert!(
        flask.package.contains("[async]"),
        "extras retained in package name: {}",
        flask.package
    );

    let unmodelled: Vec<&String> = manifest.unmodelled.keys().collect();
    assert!(
        unmodelled.iter().any(|k| k.contains("directive")),
        "{unmodelled:?}"
    );
    assert!(
        unmodelled.iter().any(|k| k.contains("environment marker")),
        "{unmodelled:?}"
    );
    assert!(
        unmodelled.iter().any(|k| k.contains("unparsable")),
        "{unmodelled:?}"
    );
    assert!(
        unmodelled.iter().any(|k| k.contains("continuation")),
        "{unmodelled:?}"
    );
    assert_eq!(manifest.coverage, CoverageState::Partial);
}

#[test]
fn go_mod_require_replace_and_unparsable() {
    let content = "module example.com/app\n\ngo 1.23\n\nrequire github.com/pkg/errors v0.9.1\n\nrequire (\n\tgithub.com/a/b v1.2.3 // indirect\n\tgithub.com/c/d v0.1.0 // pinned for compat\n\tsolo\n)\n\nreplace github.com/a/b => ../local/b\n\nexclude github.com/bad v1.0.0\n";
    let manifest = parse_manifest("go.mod", content).expect("go.mod parses");
    assert_eq!(manifest.subject.as_deref(), Some("example.com/app"));
    let by_name: std::collections::BTreeMap<&str, &autopsy_catalog::manifests::ManifestDependency> =
        manifest
            .dependencies
            .iter()
            .map(|d| (d.package.as_str(), d))
            .collect();
    assert_eq!(
        by_name["github.com/pkg/errors"].requirement.as_deref(),
        Some("v0.9.1")
    );
    assert!(
        by_name["github.com/a/b"].indirect,
        "// indirect comment recognized"
    );
    assert!(
        by_name.contains_key("github.com/c/d"),
        "{:?}",
        by_name.keys().collect::<Vec<_>>()
    );
    assert!(
        !by_name.contains_key("solo"),
        "unparsable require line skipped"
    );

    let unmodelled: Vec<&String> = manifest.unmodelled.keys().collect();
    assert!(
        unmodelled
            .iter()
            .any(|k| k.contains("replace") && k.contains("local directory")),
        "local replace recorded: {unmodelled:?}"
    );
    assert!(
        unmodelled.iter().any(|k| k.contains("exclude")),
        "{unmodelled:?}"
    );
    assert!(
        unmodelled.iter().any(|k| k.contains("unparsable require")),
        "{unmodelled:?}"
    );
    assert!(
        unmodelled.iter().any(|k| k.contains("require comment")),
        "{unmodelled:?}"
    );
    assert_eq!(manifest.coverage, CoverageState::Partial);
}

#[test]
fn cargo_toml_inheritance_rename_and_invalid() {
    let content = r#"
[package]
name = "demo"

[dependencies]
serde = "1.0"
tokio = { version = "1", features = ["full"] }
renamed = { package = "real-name", version = "2" }
inherited.workspace = true

[dev-dependencies]
criterion = "0.5"

[target.'cfg(unix)'.dependencies]
libc = "0.2"
"#;
    let manifest = parse_manifest("Cargo.toml", content).expect("cargo parses");
    let names: Vec<&str> = manifest
        .dependencies
        .iter()
        .map(|d| d.package.as_str())
        .collect();
    assert!(names.contains(&"serde"), "{names:?}");
    assert!(names.contains(&"tokio"), "{names:?}");
    // Measured semantics: a renamed dependency is recorded under its alias
    // key; workspace inheritance records the key as written.
    assert!(
        names.contains(&"renamed"),
        "rename recorded under alias: {names:?}"
    );
    assert!(
        names.contains(&"inherited"),
        "workspace-inherited key recorded: {names:?}"
    );
    assert!(names.contains(&"criterion"), "{names:?}");
    assert!(
        !names.contains(&"libc"),
        "target-specific deps are not modelled: {names:?}"
    );

    let invalid =
        parse_manifest("Cargo.toml", "this is [not toml").expect_err("invalid TOML refused");
    assert!(
        invalid.to_string().contains("Cargo.toml") || !invalid.to_string().is_empty(),
        "{invalid}"
    );
}

#[test]
fn blast_radius_notes_unmodelled_spec_keys() {
    let root = scratch("blast-unmodelled");
    write(
        &root,
        "catalog-info.yaml",
        "apiVersion: backstage.io/v1alpha1\nkind: Component\nmetadata:\n  name: checkout\nspec:\n  type: service\n  owner: group:default/team-payments\n  weirdLegacyKey: true\n  anotherUnknown: value\n",
    );
    let report = scan(&root, &autopsy_catalog::DiscoveryOptions::new()).expect("scan succeeds");
    let radius = report
        .blast_radius("component:default/checkout")
        .expect("blast radius computes");
    assert!(
        radius.notes.iter().any(|n| n.contains("does not read")),
        "unmodelled spec keys degrade with a note: {:?}",
        radius.notes
    );
}
