//! Coverage-gap tests for `autopsy-workspace-registry` monorepo detection
//! (llvm-cov all-targets: monorepo.rs ~10% before this batch, 2026-12-13):
//! every ecosystem scanner, glob/direct patterns, invalid manifests,
//! import resolution fallbacks, enclosing-package and dependents queries.

use autopsy_domain::CoverageState;
use autopsy_workspace_registry::monorepo::{MonorepoKind, MonorepoWorkspace};
use autopsy_workspace_registry::{Registry, RepoEntry, federation_coverage};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir =
        std::env::temp_dir().join(format!("autopsy-wsreg-{}-{id}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch");
    dir
}

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn node_pkg(root: &Path, rel: &str, name: &str, deps: &[&str]) {
    let dep_str = deps
        .iter()
        .map(|d| format!("\"{d}\": \"workspace:*\""))
        .collect::<Vec<_>>()
        .join(",");
    write(
        root,
        &format!("{rel}/package.json"),
        &format!(
            "{{\"name\": \"{name}\", \"version\": \"1.0.0\", \"dependencies\": {{{dep_str}}}}}"
        ),
    );
}

#[test]
fn detect_none_and_kind_only_workspaces() {
    let empty = scratch("empty");
    assert!(
        MonorepoWorkspace::detect(&empty).is_none(),
        "empty dir detects nothing"
    );

    let turbo = scratch("turbo-only");
    write(&turbo, "turbo.json", "{}");
    let ws = MonorepoWorkspace::detect(&turbo).expect("turbo kind detected");
    assert!(ws.kinds.contains(&MonorepoKind::Turborepo));
    assert!(ws.packages.is_empty());

    let nx = scratch("nx-only");
    write(&nx, "nx.json", "{}");
    let ws = MonorepoWorkspace::detect(&nx).expect("nx kind detected");
    assert!(ws.kinds.contains(&MonorepoKind::Nx));
}

#[test]
fn npm_workspaces_array_and_object_forms() {
    // Array form.
    let root = scratch("npm-array");
    write(
        &root,
        "package.json",
        "{\"name\":\"root\",\"workspaces\":[\"packages/*\"]}",
    );
    node_pkg(&root, "packages/a", "@org/a", &["@org/b"]);
    node_pkg(&root, "packages/b", "@org/b", &[]);
    let ws = MonorepoWorkspace::detect(&root).expect("npm workspace detected");
    assert!(ws.kinds.contains(&MonorepoKind::NpmYarn));
    assert_eq!(ws.packages.len(), 2);
    assert!(
        ws.packages["@org/a"]
            .internal_dependencies
            .contains("@org/b")
    );
    assert_eq!(ws.package_by_dir["packages/a"], "@org/a");

    // Object form {packages: [...]}.
    let root2 = scratch("npm-object");
    write(
        &root2,
        "package.json",
        "{\"name\":\"root\",\"workspaces\":{\"packages\":[\"packages/*\"]}}",
    );
    node_pkg(&root2, "packages/solo", "solo", &[]);
    let ws2 = MonorepoWorkspace::detect(&root2).expect("npm object workspace detected");
    assert!(ws2.kinds.contains(&MonorepoKind::NpmYarn));
    assert!(ws2.packages.contains_key("solo"));

    // package.json without workspaces: no kind, nothing detected.
    let root3 = scratch("npm-none");
    write(&root3, "package.json", "{\"name\":\"lonely\"}");
    assert!(MonorepoWorkspace::detect(&root3).is_none());
}

#[test]
fn npm_direct_pattern_and_invalid_packages_skipped() {
    let root = scratch("npm-direct");
    write(
        &root,
        "package.json",
        "{\"name\":\"root\",\"workspaces\":[\"libs/solo\",\"packages/*\"]}",
    );
    node_pkg(&root, "libs/solo", "solo-pkg", &[]);
    node_pkg(&root, "packages/good", "good-pkg", &[]);
    write(&root, "packages/bad/package.json", "not json{{");
    write(
        &root,
        "packages/noname/package.json",
        "{\"version\":\"1.0.0\"}",
    );
    fs::create_dir_all(root.join("packages/empty-dir")).unwrap();

    let ws = MonorepoWorkspace::detect(&root).expect("workspace detected");
    assert!(
        ws.packages.contains_key("solo-pkg"),
        "direct pattern registered: {:?}",
        ws.packages.keys().collect::<Vec<_>>()
    );
    assert!(ws.packages.contains_key("good-pkg"));
    assert_eq!(ws.packages.len(), 2, "invalid/nameless/empty dirs skipped");
}

#[test]
fn pnpm_comments_quotes_and_list_termination() {
    let root = scratch("pnpm-forms");
    write(
        &root,
        "pnpm-workspace.yaml",
        "# workspace config\npackages:\n  # comment inside list\n  - 'packages/*'\n  - \"apps/*\"\n\ncatalog:\n  react: 18\n ignored-after-termination:\n  - 'nope/*'\n",
    );
    node_pkg(&root, "packages/a", "@org/a", &[]);
    node_pkg(&root, "apps/web", "web", &[]);
    node_pkg(&root, "nope/x", "should-not-register", &[]);

    let ws = MonorepoWorkspace::detect(&root).expect("pnpm detected");
    assert!(ws.kinds.contains(&MonorepoKind::Pnpm));
    assert!(
        ws.packages.contains_key("@org/a"),
        "{:?}",
        ws.packages.keys().collect::<Vec<_>>()
    );
    assert!(ws.packages.contains_key("web"));
    assert!(
        !ws.packages.contains_key("should-not-register"),
        "patterns after list termination ignored"
    );
}

#[test]
fn cargo_multiline_glob_and_non_workspace() {
    let root = scratch("cargo-forms");
    write(
        &root,
        "Cargo.toml",
        "[workspace]\nmembers = [\n    \"crates/*\",\n    \"solo\",\n]\nresolver = \"2\"\n",
    );
    write(
        &root,
        "crates/one/Cargo.toml",
        "[package]\nname = \"one\"\nversion = \"0.1.0\"\n",
    );
    write(
        &root,
        "crates/two/Cargo.toml",
        "[package]\nname = \"two\"\n",
    );
    write(&root, "solo/Cargo.toml", "[lib]\nname = \"noname\"\n");
    fs::create_dir_all(root.join("crates/empty")).unwrap();

    let ws = MonorepoWorkspace::detect(&root).expect("cargo workspace detected");
    assert!(ws.kinds.contains(&MonorepoKind::Cargo));
    assert!(
        ws.packages.contains_key("one"),
        "{:?}",
        ws.packages.keys().collect::<Vec<_>>()
    );
    assert!(ws.packages.contains_key("two"));
    assert_eq!(
        ws.packages.len(),
        2,
        "nameless member and empty dir skipped"
    );

    // Cargo.toml without [workspace]: nothing detected.
    let root2 = scratch("cargo-plain");
    write(&root2, "Cargo.toml", "[package]\nname = \"lonely\"\n");
    assert!(MonorepoWorkspace::detect(&root2).is_none());

    // Single-line members form.
    let root3 = scratch("cargo-single-line");
    write(
        &root3,
        "Cargo.toml",
        "[workspace]\nmembers = [\"a\", \"b\"]\n",
    );
    write(&root3, "a/Cargo.toml", "[package]\nname = \"aa\"\n");
    write(&root3, "b/Cargo.toml", "[package]\nname = 'bb'\n");
    let ws3 = MonorepoWorkspace::detect(&root3).expect("single-line members");
    assert!(
        ws3.packages.contains_key("aa") && ws3.packages.contains_key("bb"),
        "{:?}",
        ws3.packages.keys().collect::<Vec<_>>()
    );
}

#[test]
fn gowork_single_and_block_forms() {
    let root = scratch("gowork-forms");
    write(
        &root,
        "go.work",
        "go 1.23\n\nuse ./svc1\n\nuse (\n    ./svc2\n    // ./commented-out\n    ./svc3\n)\n",
    );
    write(&root, "svc1/go.mod", "module example.com/svc1\n\ngo 1.23\n");
    // svc2 has no go.mod: falls back to the relative dir as the name.
    write(&root, "svc3/go.mod", "go 1.23\n");

    let ws = MonorepoWorkspace::detect(&root).expect("go workspace detected");
    assert!(ws.kinds.contains(&MonorepoKind::GoWork));
    assert!(
        ws.packages.contains_key("example.com/svc1"),
        "{:?}",
        ws.packages.keys().collect::<Vec<_>>()
    );
    assert!(
        ws.packages.contains_key("svc2"),
        "missing go.mod falls back to dir name"
    );
    assert!(
        ws.packages.contains_key("svc3"),
        "module-less go.mod falls back to dir name"
    );
    assert_eq!(ws.packages.len(), 3);
}

#[test]
fn maven_and_gradle_detection() {
    let root = scratch("maven-forms");
    write(
        &root,
        "pom.xml",
        "<project>\n  <modules>\n    <module>mod-a</module>\n    <module>group/mod-b</module>\n  </modules>\n</project>\n",
    );
    let ws = MonorepoWorkspace::detect(&root).expect("maven detected");
    assert!(ws.kinds.contains(&MonorepoKind::Maven));
    assert!(ws.packages.contains_key("mod-a"));
    assert!(ws.packages.contains_key("group/mod-b"));

    let root2 = scratch("maven-none");
    write(&root2, "pom.xml", "<project></project>\n");
    assert!(
        MonorepoWorkspace::detect(&root2).is_none(),
        "pom without modules detects nothing"
    );

    let gradle = scratch("gradle-forms");
    write(&gradle, "settings.gradle", "include ':app', ':lib:core'\n");
    let ws = MonorepoWorkspace::detect(&gradle).expect("gradle detected");
    assert!(ws.kinds.contains(&MonorepoKind::Gradle));
    assert!(
        ws.packages.contains_key("app"),
        "{:?}",
        ws.packages.keys().collect::<Vec<_>>()
    );
    assert!(
        ws.packages.contains_key("lib/core"),
        "colon segments become slashes"
    );

    let kts = scratch("gradle-kts");
    write(&kts, "settings.gradle.kts", "include(\":svc\")\n");
    let ws = MonorepoWorkspace::detect(&kts).expect("gradle kts detected");
    assert!(ws.packages.contains_key("svc"));

    let plain = scratch("gradle-none");
    write(&plain, "settings.gradle", "rootProject.name = 'x'\n");
    assert!(
        MonorepoWorkspace::detect(&plain).is_none(),
        "settings without include detects nothing"
    );
}

#[test]
fn resolve_package_import_forms_and_fallbacks() {
    let root = scratch("resolve-forms");
    write(
        &root,
        "package.json",
        "{\"name\":\"root\",\"workspaces\":[\"packages/*\",\"libs/java-pkg\",\"libs/bare\"]}",
    );
    node_pkg(&root, "packages/a", "@org/a", &["@org/b"]);
    write(&root, "packages/a/src/index.ts", "export const a = 1;\n");
    write(&root, "packages/a/src/utils.ts", "export const u = 1;\n");
    node_pkg(&root, "packages/b", "@org/b", &[]);
    write(&root, "packages/b/index.ts", "export const b = 1;\n");
    node_pkg(&root, "libs/java-pkg", "java-pkg", &[]);
    fs::create_dir_all(root.join("libs/java-pkg/src/main/java")).unwrap();
    node_pkg(&root, "libs/bare", "bare-pkg", &[]);

    let ws = MonorepoWorkspace::detect(&root).expect("workspace detected");
    assert_eq!(
        ws.resolve_package_import("@org/a").as_deref(),
        Some("packages/a/src/index.ts"),
        "direct name resolves src/index"
    );
    assert_eq!(
        ws.resolve_package_import("@org/a/utils").as_deref(),
        Some("packages/a/src/utils.ts"),
        "subpath resolves under src/"
    );
    assert_eq!(
        ws.resolve_package_import("@org/b").as_deref(),
        Some("packages/b/index.ts"),
        "root index fallback"
    );
    assert_eq!(
        ws.resolve_package_import("java-pkg").as_deref(),
        Some("libs/java-pkg/src/main/java"),
        "java source-root anchor"
    );
    assert_eq!(
        ws.resolve_package_import("bare-pkg").as_deref(),
        Some("libs/bare"),
        "no entrypoint falls back to the package dir"
    );
    assert_eq!(ws.resolve_package_import("@org/a/missing"), None);
    assert_eq!(ws.resolve_package_import("react"), None);
    assert_eq!(ws.resolve_package_import(""), None);
}

#[test]
fn enclosing_package_longest_prefix_and_dependents() {
    let root = scratch("enclosing");
    write(
        &root,
        "package.json",
        "{\"name\":\"root\",\"workspaces\":[\"packages/*\",\"packages/a/nested\"]}",
    );
    node_pkg(&root, "packages/a", "@org/a", &["@org/b"]);
    node_pkg(&root, "packages/a/nested", "@org/nested", &["@org/a"]);
    node_pkg(&root, "packages/b", "@org/b", &[]);

    let ws = MonorepoWorkspace::detect(&root).expect("workspace detected");
    let enclosed = ws
        .find_enclosing_package("packages/a/nested/src/deep/file.ts")
        .expect("nested wins by longest prefix");
    assert_eq!(enclosed.name, "@org/nested");
    let enclosed2 = ws
        .find_enclosing_package("packages\\a\\src\\legacy.ts")
        .expect("backslashes normalized");
    assert_eq!(enclosed2.name, "@org/a");
    assert!(ws.find_enclosing_package("outside/file.ts").is_none());

    assert_eq!(
        ws.package_dependents("@org/b"),
        ["@org/a".to_string()].into_iter().collect()
    );
    assert_eq!(
        ws.package_dependents("@org/a"),
        ["@org/nested".to_string()].into_iter().collect()
    );
    assert!(ws.package_dependents("@org/ghost").is_empty());

    // Digest is deterministic across re-detection and content-sensitive.
    let again = MonorepoWorkspace::detect(&root).expect("re-detect");
    assert_eq!(ws.digest(), again.digest());
    let mut changed = ws.clone();
    changed.kinds.insert(MonorepoKind::Nx);
    assert_ne!(changed.digest(), ws.digest());

    assert_eq!(
        MonorepoWorkspace::normalize_slash(Path::new("a\\b\\c.ts")),
        "a/b/c.ts"
    );
}

#[test]
fn registry_and_federation_coverage_states() {
    let mut registry = Registry::new();
    assert_eq!(federation_coverage(&registry), CoverageState::Unknown);
    assert_eq!(registry.coverage_summary(), (0, 0, 0, 0));

    let entry = |id: &str, accessible: bool| RepoEntry {
        id: id.to_string(),
        provider: "local".to_string(),
        org: "org".to_string(),
        repo: format!("/tmp/{id}"),
        accessible,
    };
    registry.register(entry("a", true)).unwrap();
    assert_eq!(federation_coverage(&registry), CoverageState::Verified);
    let dup = registry.register(entry("a", true));
    assert!(dup.is_err(), "duplicate id rejected");

    registry.register(entry("b", false)).unwrap();
    assert_eq!(registry.coverage_summary(), (2, 1, 1, 1));
    assert_eq!(federation_coverage(&registry), CoverageState::Partial);
    assert_eq!(registry.digest().len(), 64);
}
