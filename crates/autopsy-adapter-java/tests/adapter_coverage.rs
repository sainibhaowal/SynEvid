//! Coverage-gap tests for `autopsy-adapter-java` (llvm-cov all-targets:
//! lib.rs 85.18% before this batch): bridge class-file candidate layouts
//! (flat / Maven / test / Kotlin / monorepo), marker-annotation name
//! extraction into signatures, package-only and comment-only fallback
//! package symbols, and `extends` / constructor-call edges.

use autopsy_adapter_api::{LanguageAdapter, ParseContext, ParsedFile};
use autopsy_adapter_java::{JavaAdapter, JavaModuleBridge};
use autopsy_domain::{EdgeKind, FileUnit, Symbol, SymbolId};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-javaadapter-{}-{id}-{name}",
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

fn unit(path: &str) -> FileUnit {
    FileUnit {
        path: path.to_string(),
        language: "java".to_string(),
        content_hash: "hash".to_string(),
        is_generated: false,
    }
}

fn parse(adapter: &JavaAdapter, root: &Path, path: &str, source: &str) -> ParsedFile {
    let ctx = ParseContext::new(root);
    adapter
        .parse(&ctx, &unit(path), source)
        .expect("parse succeeds")
}

fn symbols_of(adapter: &JavaAdapter, root: &Path, path: &str, source: &str) -> Vec<Symbol> {
    let parsed = parse(adapter, root, path, source);
    adapter.extract_symbols(&parsed).expect("symbols extract")
}

fn index(symbols: &[Symbol]) -> BTreeMap<String, SymbolId> {
    symbols
        .iter()
        .map(|s| (s.qualified_name.clone(), s.stable_id.clone()))
        .collect()
}

fn edges_for(
    adapter: &JavaAdapter,
    root: &Path,
    files: &[(&str, &str)],
) -> Vec<autopsy_domain::Edge> {
    let mut all_symbols: Vec<Symbol> = Vec::new();
    let mut parseds: Vec<ParsedFile> = Vec::new();
    for (path, source) in files {
        let parsed = parse(adapter, root, path, source);
        all_symbols.extend(adapter.extract_symbols(&parsed).expect("symbols extract"));
        parseds.push(parsed);
    }
    let idx = index(&all_symbols);
    let mut edges = Vec::new();
    for parsed in &parseds {
        edges.extend(adapter.extract_edges(parsed, &idx).expect("edges extract"));
    }
    edges
}

#[test]
fn bridge_candidate_layouts_flat_maven_test_kotlin() {
    let root = scratch("java-bridge-layouts");
    write(
        &root,
        "com/example/Flat.java",
        "package com.example;\nclass Flat {}\n",
    );
    write(
        &root,
        "src/main/java/com/example/Main.java",
        "package com.example;\nclass Main {}\n",
    );
    write(
        &root,
        "src/test/java/com/example/Tester.java",
        "package com.example;\nclass Tester {}\n",
    );
    write(
        &root,
        "com/example/Kt.kt",
        "package com.example\nclass Kt\n",
    );
    write(
        &root,
        "src/main/kotlin/com/example/KtMain.kt",
        "package com.example\nclass KtMain\n",
    );
    let bridge = JavaModuleBridge::new(&root);

    assert_eq!(
        bridge.resolve_class("com.example.Flat"),
        Some("com/example/Flat.java".to_string())
    );
    assert_eq!(
        bridge.resolve_class("com.example.Main"),
        Some("src/main/java/com/example/Main.java".to_string())
    );
    assert_eq!(
        bridge.resolve_class("com.example.Tester"),
        Some("src/test/java/com/example/Tester.java".to_string())
    );
    assert_eq!(
        bridge.resolve_class("com.example.Kt"),
        Some("com/example/Kt.kt".to_string())
    );
    assert_eq!(
        bridge.resolve_class("com.example.KtMain"),
        Some("src/main/kotlin/com/example/KtMain.kt".to_string())
    );
    assert_eq!(bridge.resolve_class("com.example.Ghost"), None);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn bridge_monorepo_package_search() {
    let root = scratch("java-bridge-monorepo");
    write(
        &root,
        "package.json",
        r#"{"name":"root","workspaces":["packages/*"]}"#,
    );
    write(
        &root,
        "packages/a/package.json",
        r#"{"name":"@org/a","version":"1.0.0"}"#,
    );
    write(
        &root,
        "packages/a/com/example/Mono.java",
        "package com.example;\nclass Mono {}\n",
    );
    let bridge = JavaModuleBridge::new(&root);
    assert!(
        bridge.monorepo.is_some(),
        "monorepo detected from workspace layout"
    );
    assert_eq!(
        bridge.resolve_class("com.example.Mono"),
        Some("packages/a/com/example/Mono.java".to_string()),
        "monorepo package-relative candidate wins when root candidates miss"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn marker_annotations_flow_into_method_signatures() {
    let root = scratch("java-annotations");
    let adapter = JavaAdapter::with_root_dir(&root);
    let source = "\
package com.example;

class Service {
    @Override
    public String toString() {
        return \"s\";
    }

    @Deprecated(since = \"1.0\")
    void old() {
    }
}
";
    let symbols = symbols_of(&adapter, &root, "Service.java", source);
    let to_string = symbols
        .iter()
        .find(|s| s.qualified_name.ends_with("::toString"))
        .expect("annotated method symbol");
    let sig = to_string.normalized_signature.clone().unwrap_or_default();
    assert!(
        sig.contains("@Override"),
        "marker annotation name in signature: {sig}"
    );
    let old = symbols
        .iter()
        .find(|s| s.qualified_name.ends_with("::old"))
        .expect("deprecated method symbol");
    let old_sig = old.normalized_signature.clone().unwrap_or_default();
    assert!(
        old_sig.contains("@Deprecated"),
        "valued annotation name in signature: {old_sig}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn package_only_and_comment_only_files_get_package_symbols() {
    let root = scratch("java-package-fallback");
    let adapter = JavaAdapter::with_root_dir(&root);

    // package-info style file: a package declaration and no types.
    let pkg_src = "package com.example;\n";
    let symbols = symbols_of(&adapter, &root, "package-info.java", pkg_src);
    assert_eq!(
        symbols.len(),
        1,
        "exactly the fallback package symbol: {:?}",
        symbols.iter().map(|s| &s.stable_id).collect::<Vec<_>>()
    );
    assert!(
        symbols[0].qualified_name.ends_with("::com.example"),
        "named package symbol: {}",
        symbols[0].qualified_name
    );
    assert_eq!(symbols[0].normalized_signature.as_deref(), Some("package"));

    // Comment-only file: no package either -> honest "default" package.
    let comment_src = "// just a comment, no declarations\n";
    let symbols2 = symbols_of(&adapter, &root, "Notes.java", comment_src);
    assert_eq!(
        symbols2.len(),
        1,
        "fallback symbol for declaration-free file"
    );
    assert!(
        symbols2[0].qualified_name.ends_with("::default"),
        "default package symbol: {}",
        symbols2[0].qualified_name
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn enum_constant_annotations_extract() {
    // Enum constants carry annotations as direct children (not via a
    // modifiers node) in tree-sitter-java.
    let root = scratch("java-enum-ann");
    let adapter = JavaAdapter::with_root_dir(&root);
    let source = "\
package com.example;

public enum State {
    @Deprecated
    OLD,
    NEW
}
";
    let symbols = symbols_of(&adapter, &root, "State.java", source);
    assert!(
        symbols.iter().any(|s| s.qualified_name.contains("State")),
        "enum extracted: {:?}",
        symbols
            .iter()
            .map(|s| &s.qualified_name)
            .collect::<Vec<_>>()
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn extends_implements_and_constructor_edges() {
    let root = scratch("java-extends-ctor");
    let adapter = JavaAdapter::with_root_dir(&root);
    let src = "\
package com.example;

interface Printable {
}

class Parent {
}

class Child extends Parent implements Printable {
    Child make() {
        return new Child();
    }
}
";
    write(&root, "Child.java", src);
    let edges = edges_for(&adapter, &root, &[("Child.java", src)]);

    let extends = edges.iter().find(|e| e.provenance == "class_extends");
    assert!(
        extends.is_some(),
        "extends edge: {:?}",
        edges.iter().map(|e| &e.provenance).collect::<Vec<_>>()
    );
    assert_eq!(extends.unwrap().kind, EdgeKind::Inherits);
    assert!(
        extends.unwrap().target.to_string().contains("Parent"),
        "extends target: {}",
        extends.unwrap().target
    );
    assert!(
        extends.unwrap().source.to_string().contains("Child"),
        "extends source is Child: {}",
        extends.unwrap().source
    );

    let implements = edges.iter().find(|e| e.provenance == "class_implements");
    assert!(
        implements.is_some(),
        "implements edge: {:?}",
        edges.iter().map(|e| &e.provenance).collect::<Vec<_>>()
    );
    assert!(implements.unwrap().target.to_string().contains("Printable"));

    let ctor = edges.iter().find(|e| e.provenance == "constructor_call");
    assert!(
        ctor.is_some(),
        "constructor_call edge: {:?}",
        edges.iter().map(|e| &e.provenance).collect::<Vec<_>>()
    );
    assert_eq!(ctor.unwrap().kind, EdgeKind::Calls);
    assert!(
        ctor.unwrap().target.to_string().contains("Child"),
        "ctor target: {}",
        ctor.unwrap().target
    );
    let _ = fs::remove_dir_all(&root);
}
