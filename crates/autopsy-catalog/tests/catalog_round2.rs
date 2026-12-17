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
fn manifest_source_classification_arms() {
    use autopsy_catalog::manifests::DependencySource;
    let manifest = parse_manifest(
        "package.json",
        r#"{
          "dependencies": {
            "local-ws": "workspace:*",
            "local-file": "file:../shared/lib",
            "local-link": "link:../shared/lib2",
            "local-rel": "./local/pkg",
            "local-parent": "../sibling/pkg",
            "local-abs": "/opt/pkg",
            "local-path": "path:../pkg3",
            "git-pkg": "git+https://github.com/x/y.git",
            "git-pkg2": "git:ssh://git@github.com/x/y.git",
            "reg": "^1.2.3"
          },
          "devDependencies": { "numeric": 42 }
        }"#,
    )
    .expect("package.json parses");
    let by_name: std::collections::BTreeMap<String, DependencySource> = manifest
        .dependencies
        .iter()
        .map(|d| (d.package.clone(), d.source))
        .collect();
    assert_eq!(by_name["local-ws"], DependencySource::Workspace);
    for n in [
        "local-file",
        "local-link",
        "local-rel",
        "local-parent",
        "local-abs",
        "local-path",
    ] {
        assert_eq!(by_name[n], DependencySource::Path, "{n}");
    }
    assert_eq!(by_name["git-pkg"], DependencySource::Git);
    assert_eq!(by_name["git-pkg2"], DependencySource::Git);
    assert_eq!(by_name["reg"], DependencySource::Registry);
    assert!(
        manifest
            .unmodelled
            .keys()
            .any(|k| k.contains("devDependencies[numeric] is not a string")),
        "non-string dep counted unmodelled: {:?}",
        manifest.unmodelled
    );

    // Non-object package.json document.
    let err = parse_manifest("package.json", "[1, 2]").expect_err("array doc rejected");
    assert!(err.to_string().contains("not an object"), "{err}");

    // Bare pip name: no requirement clause -> Registry source, None req.
    let pip = parse_manifest("requirements.txt", "requests\nflask==2.0\n").expect("pip parses");
    let bare = pip
        .dependencies
        .iter()
        .find(|d| d.package == "requests")
        .expect("bare dep recorded");
    assert_eq!(bare.source, DependencySource::Registry);
    assert_eq!(bare.requirement, None);
}

#[test]
fn cargo_dependency_shape_arms() {
    use autopsy_catalog::manifests::DependencySource;
    let manifest = parse_manifest(
        "Cargo.toml",
        "[dependencies]\ngitonly = { git = \"https://github.com/x/y\" }\npathonly = { path = \"../y\" }\nfeatureonly = { features = [\"fast\"] }\nversioned = \"1.0\"\nbroken = 42\n",
    )
    .expect("cargo parses");
    let by_name: std::collections::BTreeMap<String, DependencySource> = manifest
        .dependencies
        .iter()
        .map(|d| (d.package.clone(), d.source))
        .collect();
    assert_eq!(by_name["gitonly"], DependencySource::Git);
    assert_eq!(by_name["pathonly"], DependencySource::Path);
    assert_eq!(
        by_name["featureonly"],
        DependencySource::Registry,
        "no version/workspace/path/git keys -> default source"
    );
    assert_eq!(by_name["versioned"], DependencySource::Registry);
    assert!(
        manifest
            .unmodelled
            .keys()
            .any(|k| k.contains("broken") && k.contains("neither a string nor a table")),
        "integer dep counted unmodelled: {:?}",
        manifest.unmodelled
    );
    assert!(
        manifest
            .unmodelled
            .keys()
            .any(|k| k.contains("featureonly") && k.contains("features")),
        "features recorded unmodelled: {:?}",
        manifest.unmodelled
    );
}

#[test]
fn backstage_refusals_and_resource_kind() {
    use autopsy_catalog::backstage::EntityRef;
    // Empty entity reference is a hard parse error.
    assert!(EntityRef::parse("   ", "component").is_err());

    // Multi-document stream hitting every refusal arm plus one valid
    // Resource entity (exercises its modelled-key list).
    let yaml = "---\napiVersion: backstage.io/v1alpha1\nkind: Resource\nmetadata:\n  name: bucket\nspec:\n  type: storage\n  owner: team-a\n---\n- just\n- a list\n---\napiVersion: example.com/v9\nkind: Component\nmetadata:\n  name: x\n---\nkind: Component\nmetadata:\n  name: y\n---\napiVersion: backstage.io/v1alpha1\nmetadata:\n  name: z\n---\napiVersion: backstage.io/v1alpha1\nkind: Component\nmetadata: {}\n---\n";
    let parsed = parse_catalog("multi.yaml", yaml).expect("stream parses");
    assert_eq!(
        parsed.entities.len(),
        1,
        "only the Resource survives: {:?}",
        parsed.entities
    );
    assert!(parsed.entities[0].kind.as_str() == "resource");
    let refusal_text = format!("{:?}", parsed.refusals);
    for needle in [
        "not a mapping",
        "example.com/v9",
        "no apiVersion",
        "no kind",
        "metadata.name",
    ] {
        assert!(
            refusal_text.contains(needle),
            "refusal `{needle}` recorded: {refusal_text}"
        );
    }
}

#[test]
fn discover_non_utf8_and_symlink_skips() {
    // Non-UTF8 manifest content is a hard NotUtf8 error.
    let dir = scratch("discover-utf8");
    fs::write(dir.join("package.json"), [0xff, 0xfe, 0x00]).unwrap();
    let err = match discover(&dir, &DiscoveryOptions::default()) {
        Ok(_) => panic!("non-utf8 manifest must be rejected"),
        Err(e) => e,
    };
    assert!(
        err.to_string().contains("UTF-8") || format!("{err:?}").contains("NotUtf8"),
        "{err:?}"
    );

    // Symlinked manifest inside the tree is skipped and counted;
    // scan() surfaces the symbolic-link note.
    let dir = scratch("discover-symlink");
    let outside = scratch("discover-symlink-outside");
    fs::write(outside.join("package.json"), "{\"name\":\"x\"}").unwrap();
    let link = dir.join("package.json");
    #[cfg(windows)]
    let created = std::os::windows::fs::symlink_file(outside.join("package.json"), &link);
    #[cfg(not(windows))]
    let created = std::os::unix::fs::symlink(outside.join("package.json"), &link);
    if created.is_ok() {
        let (files, report) = discover(&dir, &DiscoveryOptions::default()).expect("discover runs");
        assert!(files.is_empty(), "symlinked manifest not read: {files:?}");
        assert_eq!(report.skipped_symlinks, 1, "skip counted: {report:?}");
        assert!(!report.is_complete());
    }
}

#[cfg(unix)]
#[test]
fn discover_unreadable_manifest_is_io_error() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = scratch("discover-unreadable");
    let file = dir.join("package.json");
    fs::write(&file, "{\"name\":\"x\"}").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
    let err = match discover(&dir, &DiscoveryOptions::default()) {
        Ok(_) => panic!("unreadable manifest must error"),
        Err(e) => e,
    };
    let _ = fs::set_permissions(&file, fs::Permissions::from_mode(0o644));
    assert!(format!("{err:?}").contains("File"), "{err:?}");
}

#[test]
fn ownership_unresolved_references_are_reported() {
    // Bare dependsOn name (no kind prefix) falls back to the
    // "component" unmodelled-kind bucket in the index.
    let yaml = "\
apiVersion: backstage.io/v1alpha1
kind: Component
metadata:
  name: a
spec:
  dependsOn:
    - checkout
    - api:default/ghost-api
  providesApis:
    - api:default/ghost-provided
";
    let parsed = parse_catalog("a.yaml", yaml).expect("entity parses");
    let mut entities = parsed.entities;
    // An unmodelled-kind target (`widget:...`) lands in the
    // unmodelled_reference_kinds bucket. (The colon-less fallback in
    // that arm is dead: kind defaults to "component" before parse,
    // which always parses — measured by inspection.)
    entities[0]
        .depends_on
        .push("widget:default/gadget".to_string());
    let index = OwnershipIndex::new(&entities);
    assert!(
        index
            .unmodelled_reference_kinds
            .iter()
            .any(|(kind, _)| kind == "widget"),
        "unmodelled kind bucketed: {:?}",
        index.unmodelled_reference_kinds
    );
    let radius = index
        .blast_radius(&entities, "component:default/a")
        .expect("radius computes");
    assert!(
        radius
            .unresolved
            .iter()
            .any(|u| u.contains("ghost-api") || u.contains("ghost-provided")),
        "unresolved api references listed: {:?}",
        radius.unresolved
    );

    // Missing system + missing subcomponent parent resolve to no
    // system without a loop note.
    let yaml = "\
apiVersion: backstage.io/v1alpha1
kind: Component
metadata:
  name: orphan
spec:
  system: system:default/missing-sys
  subcomponentOf: component:default/ghost-parent
";
    let parsed = parse_catalog("orphan.yaml", yaml).expect("orphan parses");
    let entities = parsed.entities;
    let index = OwnershipIndex::new(&entities);
    let radius = index
        .blast_radius(&entities, "component:default/orphan")
        .expect("radius computes");
    // Declared system is reported verbatim (the canonical reference
    // from the entity's spec.system field). The system is "found"
    // because the component itself declares it (by_system includes
    // the component itself). The absence of a System entity is not
    // flagged as unresolved here; instead the dangling subcomponentOf
    // is reported in notes.
    assert_eq!(radius.system.as_deref(), Some("system:default/missing-sys"));
    assert!(
        radius
            .notes
            .iter()
            .any(|n| n.contains("dangling reference")),
        "dangling subcomponentOf disclosed in notes: {:?} notes={:?}",
        radius.unresolved,
        radius.notes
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
