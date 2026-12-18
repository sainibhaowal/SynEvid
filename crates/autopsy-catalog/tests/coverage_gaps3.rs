//! Round-3 coverage gaps for `autopsy-catalog` (llvm-cov all-targets):
//! the `CatalogFs` error arms in `discover_with`, the `scan_with` symlink
//! note, the `parse_catalog` YAML-document refusal and non-mapping
//! annotations/spec shapes, the package.json unknown-key and Cargo.toml
//! conditional-dependency coverage arms, and the remaining `OwnershipIndex`
//! blast-radius arms (non-component refusal, dangling system, missing
//! `dependsOn` target, `Unknown` entity coverage, missing `subcomponentOf`
//! parent).

use autopsy_catalog::backstage::{CatalogEntity, EntityKind, parse_catalog};
use autopsy_catalog::manifests::parse_manifest;
use autopsy_catalog::ownership::OwnershipIndex;
use autopsy_catalog::{CatalogFs, DirItem, DiscoveryOptions, EntryMeta, discover_with, scan_with};
use autopsy_domain::CoverageState;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------------------
// Fake filesystem for the `CatalogFs` seam
// ---------------------------------------------------------------------------

#[derive(Default)]
struct FakeFs {
    metas: BTreeMap<PathBuf, EntryMeta>,
    dirs: BTreeMap<PathBuf, Vec<DirItem>>,
    files: BTreeMap<PathBuf, Vec<u8>>,
    fail_stat: BTreeSet<PathBuf>,
    fail_read_dir: BTreeSet<PathBuf>,
    fail_read: BTreeSet<PathBuf>,
}

impl FakeFs {
    fn dir(&mut self, path: &Path) -> &mut Self {
        self.metas.insert(path.to_path_buf(), dir_meta());
        self
    }

    fn entry(&mut self, dir: &Path, name: &str, meta: EntryMeta) -> PathBuf {
        let path = dir.join(name);
        self.metas.insert(path.clone(), meta);
        self.dirs
            .entry(dir.to_path_buf())
            .or_default()
            .push(DirItem {
                name: name.to_string(),
                path: path.clone(),
            });
        path
    }

    fn file(&mut self, path: &Path, content: &[u8]) -> &mut Self {
        self.files.insert(path.to_path_buf(), content.to_vec());
        self
    }
}

fn io_error() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "injected failure")
}

impl CatalogFs for FakeFs {
    fn read_dir(&self, path: &Path) -> io::Result<Vec<DirItem>> {
        if self.fail_read_dir.contains(path) {
            return Err(io_error());
        }
        Ok(self.dirs.get(path).cloned().unwrap_or_default())
    }

    fn symlink_metadata(&self, path: &Path) -> io::Result<EntryMeta> {
        if self.fail_stat.contains(path) {
            return Err(io_error());
        }
        self.metas
            .get(path)
            .copied()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such entry"))
    }

    fn read_file(&self, path: &Path) -> io::Result<Vec<u8>> {
        if self.fail_read.contains(path) {
            return Err(io_error());
        }
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such file"))
    }
}

fn dir_meta() -> EntryMeta {
    EntryMeta {
        is_dir: true,
        is_file: false,
        is_symlink: false,
        len: 0,
    }
}

fn file_meta(len: u64) -> EntryMeta {
    EntryMeta {
        is_dir: false,
        is_file: true,
        is_symlink: false,
        len,
    }
}

fn special_meta() -> EntryMeta {
    EntryMeta {
        is_dir: false,
        is_file: false,
        is_symlink: false,
        len: 0,
    }
}

fn link_meta() -> EntryMeta {
    EntryMeta {
        is_dir: false,
        is_file: false,
        is_symlink: true,
        len: 0,
    }
}

fn options() -> DiscoveryOptions {
    DiscoveryOptions::new()
}

// ---------------------------------------------------------------------------
// discover_with: the I/O error arms a real filesystem cannot be raced into
// ---------------------------------------------------------------------------

#[test]
fn discover_with_reports_a_read_dir_failure() {
    let root = Path::new("root");
    let mut fs = FakeFs::default();
    fs.dir(root);
    fs.fail_read_dir.insert(root.to_path_buf());

    let error = discover_with(root, &options(), &fs).expect_err("read_dir failure is an error");
    assert!(matches!(error, autopsy_catalog::CatalogError::File { .. }));
}

#[test]
fn discover_with_counts_a_stat_failure_as_a_skipped_link() {
    // `symlink_metadata` failing on an entry means the walk cannot tell what the
    // entry is, so it is skipped and counted exactly like a symlink: following
    // an entry whose type is unknown is the escape `INV-SANDBOX-002` forbids.
    let root = Path::new("root");
    let mut fs = FakeFs::default();
    fs.dir(root);
    let ghost = fs.entry(root, "catalog-info.yaml", file_meta(4));
    fs.fail_stat.insert(ghost);

    let (files, report) = discover_with(root, &options(), &fs).expect("walk completes");
    assert!(files.is_empty());
    assert_eq!(report.skipped_symlinks, 1);
    assert!(!report.is_complete());
    assert!(report.truncated);
}

#[test]
fn discover_with_skips_non_files_and_non_manifest_names() {
    // Both sides of `!is_file || !is_manifest_name`: a socket-like entry with a
    // manifest name is refused by the first disjunct, an ordinary file with a
    // foreign name by the second.
    let root = Path::new("root");
    let mut fs = FakeFs::default();
    fs.dir(root);
    let socket = fs.entry(root, "catalog-info.yaml", special_meta());
    let readme = fs.entry(root, "readme.txt", file_meta(5));
    let manifest = fs.entry(root, "package.json", file_meta(2));
    fs.file(&manifest, b"{}");

    let (files, report) = discover_with(root, &options(), &fs).expect("walk completes");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "package.json");
    assert!(report.is_complete());
    // The skipped entries left no trace in the report: they were never candidates.
    assert!(report.skipped_oversize_files.is_empty());
    let _ = (socket, readme);
}

#[test]
fn discover_with_reports_a_read_failure() {
    let root = Path::new("root");
    let mut fs = FakeFs::default();
    fs.dir(root);
    let manifest = fs.entry(root, "package.json", file_meta(10));
    fs.fail_read.insert(manifest);

    let error = discover_with(root, &options(), &fs).expect_err("read failure is an error");
    match error {
        autopsy_catalog::CatalogError::File { path, .. } => {
            assert_eq!(path, "package.json");
        }
        other => panic!("expected a file error, got {other:?}"),
    }
}

#[test]
fn scan_with_surfaces_the_symlink_note() {
    // A tree whose only entry is a symlink: nothing is read, the scan is
    // incomplete, and the report must say so rather than claim an empty catalog.
    let root = Path::new("root");
    let mut fs = FakeFs::default();
    fs.dir(root);
    let link = fs.entry(root, "linked", link_meta());
    let _ = link;

    let report = scan_with(root, &options(), &fs).expect("scan completes");
    assert!(
        report
            .notes
            .iter()
            .any(|note| note.contains("symbolic link(s) were not followed")),
        "notes: {:?}",
        report.notes
    );
    assert_eq!(report.discovery.skipped_symlinks, 1);
}

// ---------------------------------------------------------------------------
// parse_catalog: document-level refusals and non-mapping shapes
// ---------------------------------------------------------------------------

#[test]
fn parse_catalog_refuses_a_document_that_is_not_yaml() {
    // A multi-document stream where the second document is a syntax error:
    // `serde_yaml` yields it, `Value::deserialize` fails, and the refusal is
    // counted by reason while the good document still parses.
    // serde_yaml 0.9 hangs or panics on scanner-level errors, so the broken
    // document is a *semantic* failure instead: nesting far past the
    // deserializer's recursion limit makes `Value::deserialize` return `Err`
    // cleanly, which is the arm under test.
    let deep = format!("{}x{}", "[".repeat(400), "]".repeat(400));
    let content = format!(
        "apiVersion: backstage.io/v1alpha1\nkind: Component\nmetadata:\n  name: good\nspec:\n  owner: group:default/team\n---\n{deep}\n"
    );
    let parsed = parse_catalog("mixed.yaml", &content).expect("stream parses");
    assert_eq!(parsed.entities.len(), 1);
    assert_eq!(parsed.entities[0].name, "good");
    let refusal = parsed
        .refusals
        .keys()
        .find(|reason| reason.starts_with("not YAML:"))
        .expect("the broken document is refused as not YAML");
    assert!(parsed.refusals[refusal] >= 1);
}

#[test]
fn parse_catalog_tolerates_non_mapping_annotations_and_spec() {
    // `metadata.annotations` present but not a mapping carries no readable
    // keys; `spec` present but not a mapping carries no readable fields. Both
    // degrade honestly rather than guessing.
    let content = "\
apiVersion: backstage.io/v1alpha1
kind: Component
metadata:
  name: shaped
  annotations: \"not-a-mapping\"
spec: \"not-a-mapping-either\"
";
    let parsed = parse_catalog("shaped.yaml", content).expect("entity parses");
    assert_eq!(parsed.entities.len(), 1);
    let entity = &parsed.entities[0];
    assert!(entity.github_project.is_none());
    assert!(entity.owner.is_none());
    assert_eq!(entity.coverage, CoverageState::Partial);
}

#[test]
fn parse_catalog_rejects_bad_reference_segments() {
    // Each `?` on a reference parse is an error arm: a bad kind segment, a bad
    // namespace segment, and bad `providesApis`/`consumesApis` entries all
    // refuse the document rather than guessing at the relationship.
    let owner_bad_kind = "\
apiVersion: backstage.io/v1alpha1
kind: Component
metadata:
  name: a
spec:
  owner: grou!:ns/team
";
    assert!(parse_catalog("a.yaml", owner_bad_kind).is_err());

    let depends_on_bad_namespace = "\
apiVersion: backstage.io/v1alpha1
kind: Component
metadata:
  name: a
spec:
  dependsOn:
    - component:bad!/x
";
    assert!(parse_catalog("b.yaml", depends_on_bad_namespace).is_err());

    let provides_bad_namespace = "\
apiVersion: backstage.io/v1alpha1
kind: Component
metadata:
  name: a
spec:
  providesApis:
    - api:bad!/x
";
    assert!(parse_catalog("c.yaml", provides_bad_namespace).is_err());

    let consumes_bad_namespace = "\
apiVersion: backstage.io/v1alpha1
kind: Component
metadata:
  name: a
spec:
  consumesApis:
    - api:bad!/x
";
    assert!(parse_catalog("d.yaml", consumes_bad_namespace).is_err());
}

#[test]
fn parse_catalog_rejects_bad_entity_name_and_namespace() {
    // `metadata.name` and `metadata.namespace` go through the same segment
    // validation as references; a bad segment is a refusal, not a kept string.
    let bad_name = "\
apiVersion: backstage.io/v1alpha1
kind: Component
metadata:
  name: bad!name
spec:
  owner: group:default/team
";
    assert!(parse_catalog("e.yaml", bad_name).is_err());

    let bad_namespace = "\
apiVersion: backstage.io/v1alpha1
kind: Component
metadata:
  name: ok
  namespace: bad!ns
spec:
  owner: group:default/team
";
    assert!(parse_catalog("f.yaml", bad_namespace).is_err());
}

#[test]
fn parse_catalog_ignores_non_string_spec_keys() {
    // YAML permits non-string mapping keys; `spec.keys().filter_map(as_str)`
    // passes over them rather than recording a key it cannot name.
    let content = "\
apiVersion: backstage.io/v1alpha1
kind: Component
metadata:
  name: numeric-key
spec:
  42: answer
  owner: group:default/team
";
    let parsed = parse_catalog("numeric.yaml", content).expect("entity parses");
    assert_eq!(parsed.entities.len(), 1);
    let entity = &parsed.entities[0];
    assert!(
        !entity
            .unmodelled_spec_keys
            .iter()
            .any(|key| key.contains('4')),
        "unmodelled keys: {:?}",
        entity.unmodelled_spec_keys
    );
}

// ---------------------------------------------------------------------------
// manifests: the remaining coverage arms
// ---------------------------------------------------------------------------

#[test]
fn package_json_unknown_top_level_key_is_recorded_by_name() {
    let manifest = parse_manifest(
        "web/package.json",
        r#"{"name":"demo","version":"1.0.0","customField":{"nested":true}}"#,
    )
    .expect("package.json parses");
    assert!(
        manifest.unmodelled.contains_key("top-level `customField`"),
        "unmodelled: {:?}",
        manifest.unmodelled
    );
    assert_eq!(manifest.coverage, CoverageState::Partial);
}

#[test]
fn cargo_optional_dependency_is_conditional_without_unmodelled_keys() {
    // `optional = true` marks the dependency conditional; with no unread
    // sections the manifest is still `Partial`, and the reason is the
    // dependency itself, not an unmodelled key.
    let manifest = parse_manifest(
        "crates/demo/Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[dependencies]\nserde = { version = \"1\", optional = true }\n",
    )
    .expect("Cargo.toml parses");
    assert!(
        manifest.unmodelled.is_empty(),
        "unmodelled: {:?}",
        manifest.unmodelled
    );
    assert_eq!(manifest.dependencies.len(), 1);
    assert!(manifest.dependencies[0].conditional);
    assert_eq!(manifest.coverage, CoverageState::Partial);
}

#[test]
fn cargo_fully_modelled_manifest_is_verified() {
    // The complement of every degraded case above: a manifest whose sections
    // are all read and whose dependencies are all unconditional stays
    // `Verified`, which is the only way the `Partial` downgrade is skipped.
    let manifest = parse_manifest(
        "crates/demo/Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[dependencies]\nserde = \"1\"\n",
    )
    .expect("Cargo.toml parses");
    assert!(manifest.unmodelled.is_empty());
    assert_eq!(manifest.dependencies.len(), 1);
    assert!(!manifest.dependencies[0].conditional);
    assert_eq!(manifest.coverage, CoverageState::Verified);
}

// ---------------------------------------------------------------------------
// OwnershipIndex: the remaining blast-radius arms
// ---------------------------------------------------------------------------

fn bare_entity(kind: EntityKind, reference: &str, coverage: CoverageState) -> CatalogEntity {
    CatalogEntity {
        kind,
        name: reference
            .rsplit('/')
            .next()
            .unwrap_or(reference)
            .to_string(),
        namespace: "default".to_string(),
        reference: reference.to_string(),
        title: None,
        description: None,
        owner: None,
        owner_kind: None,
        owner_is_team: false,
        system: None,
        domain: None,
        subcomponent_of: None,
        lifecycle: None,
        component_type: None,
        depends_on: Vec::new(),
        provides_apis: Vec::new(),
        consumes_apis: Vec::new(),
        github_project: None,
        source_path: "catalog-info.yaml".to_string(),
        unmodelled_spec_keys: Vec::new(),
        coverage,
    }
}

#[test]
fn blast_radius_refuses_a_non_component_as_unsupported() {
    // An API entity is found but the organisational radius is component-shaped;
    // reporting an empty radius for it would read as "touches nothing".
    let entities = vec![bare_entity(
        EntityKind::Api,
        "api:default/checkout",
        CoverageState::Verified,
    )];
    let index = OwnershipIndex::new(&entities);
    let radius = index
        .blast_radius(&entities, "api:default/checkout")
        .expect("radius computes");
    assert!(radius.found);
    assert_eq!(radius.coverage, CoverageState::Unsupported);
    assert!(
        radius
            .notes
            .iter()
            .any(|note| note.contains("not a component")),
        "notes: {:?}",
        radius.notes
    );
}

#[test]
fn blast_radius_reports_a_system_with_no_indexed_members() {
    // `blast_radius` takes the entity set explicitly; when it differs from the
    // set the index was built over, a resolved system may have no `by_system`
    // entry, and the radius says the reference is incomplete rather than
    // silently treating the system as empty.
    let indexed = vec![bare_entity(
        EntityKind::Component,
        "component:default/local",
        CoverageState::Verified,
    )];
    let mut queried = bare_entity(
        EntityKind::Component,
        "component:default/remote",
        CoverageState::Verified,
    );
    queried.system = Some("system:default/ghost".to_string());
    let queried = vec![queried];

    let index = OwnershipIndex::new(&indexed);
    let radius = index
        .blast_radius(&queried, "component:default/remote")
        .expect("radius computes");
    assert!(
        radius
            .unresolved
            .iter()
            .any(|entry| entry.contains("referenced as the system")),
        "unresolved: {:?}",
        radius.unresolved
    );
}

#[test]
fn blast_radius_reports_a_depends_on_target_that_is_absent() {
    let mut component = bare_entity(
        EntityKind::Component,
        "component:default/needs",
        CoverageState::Verified,
    );
    component.depends_on = vec!["component:default/ghost".to_string()];
    let entities = vec![component];
    let index = OwnershipIndex::new(&entities);
    let radius = index
        .blast_radius(&entities, "component:default/needs")
        .expect("radius computes");
    assert!(
        radius
            .unresolved
            .iter()
            .any(|entry| entry.contains("declared dependency")),
        "unresolved: {:?}",
        radius.unresolved
    );
}

#[test]
fn blast_radius_ignores_a_depends_on_target_that_resolves() {
    // The unresolved-dependency note fires only for absent targets; a
    // `dependsOn` that names a present component is simply not unresolved.
    let mut dependent = bare_entity(
        EntityKind::Component,
        "component:default/dependent",
        CoverageState::Verified,
    );
    dependent.depends_on = vec!["component:default/base".to_string()];
    let base = bare_entity(
        EntityKind::Component,
        "component:default/base",
        CoverageState::Verified,
    );
    let entities = vec![dependent, base];
    let index = OwnershipIndex::new(&entities);
    let radius = index
        .blast_radius(&entities, "component:default/dependent")
        .expect("radius computes");
    assert!(
        !radius
            .unresolved
            .iter()
            .any(|entry| entry.contains("declared dependency")),
        "unresolved: {:?}",
        radius.unresolved
    );
    assert!(radius.dependents.is_empty());
}

#[test]
fn blast_radius_keeps_unknown_entity_coverage_unknown() {
    // An entity whose own coverage is `Unknown` and which still accrues notes
    // (here: no `spec.owner`) must report `Unknown`, not `Partial` — the weaker
    // claim would overstate what is known.
    let entities = vec![bare_entity(
        EntityKind::Component,
        "component:default/mystery",
        CoverageState::Unknown,
    )];
    let index = OwnershipIndex::new(&entities);
    let radius = index
        .blast_radius(&entities, "component:default/mystery")
        .expect("radius computes");
    assert!(!radius.notes.is_empty(), "notes: {:?}", radius.notes);
    assert_eq!(radius.coverage, CoverageState::Unknown);
}

#[test]
fn blast_radius_stops_at_a_missing_subcomponent_parent() {
    // `subcomponentOf` naming an absent component ends the chain quietly: the
    // dangling reference is reported by the index, not by a loop note.
    let mut component = bare_entity(
        EntityKind::Component,
        "component:default/child",
        CoverageState::Verified,
    );
    component.subcomponent_of = Some("component:default/ghost-parent".to_string());
    let entities = vec![component];
    let index = OwnershipIndex::new(&entities);
    let radius = index
        .blast_radius(&entities, "component:default/child")
        .expect("radius computes");
    assert!(radius.system.is_none());
    assert!(
        !radius.notes.iter().any(|note| note.contains("loop")),
        "notes: {:?}",
        radius.notes
    );
}
