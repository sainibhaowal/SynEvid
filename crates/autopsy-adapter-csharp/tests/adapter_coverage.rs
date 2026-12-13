//! Coverage-gap tests for `autopsy-adapter-csharp` (llvm-cov all-targets:
//! lib.rs 78.98% before this batch): bridge type resolution (flat / src /
//! monorepo layouts), block-scoped nested namespaces, property symbols
//! with attribute prefixes, declaration-free root fallback, base-list
//! inheritance edges, object-creation edges, and method contracts.

use autopsy_adapter_api::{LanguageAdapter, ParseContext, ParsedFile};
use autopsy_adapter_csharp::{CSharpAdapter, CSharpModuleBridge};
use autopsy_domain::{EdgeKind, FileUnit, Symbol, SymbolId, Visibility};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-csadapter-{}-{id}-{name}",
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
        language: "csharp".to_string(),
        content_hash: "hash".to_string(),
        is_generated: false,
    }
}

fn parse(adapter: &CSharpAdapter, root: &Path, path: &str, source: &str) -> ParsedFile {
    let ctx = ParseContext::new(root);
    adapter
        .parse(&ctx, &unit(path), source)
        .expect("parse succeeds")
}

fn symbols_of(adapter: &CSharpAdapter, root: &Path, path: &str, source: &str) -> Vec<Symbol> {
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
    adapter: &CSharpAdapter,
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
fn bridge_resolve_type_layouts() {
    let root = scratch("cs-bridge-layouts");
    write(&root, "Foo/Flat.cs", "class Flat {}\n");
    write(&root, "src/Foo/Src.cs", "class Src {}\n");
    let bridge = CSharpModuleBridge::new(&root);
    assert_eq!(
        bridge.resolve_type("Foo.Flat"),
        Some("Foo/Flat.cs".to_string())
    );
    assert_eq!(
        bridge.resolve_type("Foo.Src"),
        Some("src/Foo/Src.cs".to_string())
    );
    assert_eq!(bridge.resolve_type("Foo.Ghost"), None);
    let _ = fs::remove_dir_all(&root);

    // Monorepo package-relative candidate.
    let root2 = scratch("cs-bridge-monorepo");
    write(
        &root2,
        "package.json",
        r#"{"name":"root","workspaces":["packages/*"]}"#,
    );
    write(
        &root2,
        "packages/a/package.json",
        r#"{"name":"@org/a","version":"1.0.0"}"#,
    );
    write(&root2, "packages/a/Foo/Mono.cs", "class Mono {}\n");
    let bridge2 = CSharpModuleBridge::new(&root2);
    assert!(bridge2.monorepo.is_some(), "monorepo detected");
    assert_eq!(
        bridge2.resolve_type("Foo.Mono"),
        Some("packages/a/Foo/Mono.cs".to_string())
    );
    let _ = fs::remove_dir_all(&root2);
}

#[test]
fn block_scoped_nested_namespaces() {
    let root = scratch("cs-namespaces");
    let adapter = CSharpAdapter::with_root_dir(&root);
    let source = "\
namespace Outer {
    namespace Inner {
        class Widget {
            public string Render() { return \"w\"; }
        }
    }
}
";
    let symbols = symbols_of(&adapter, &root, "Widget.cs", source);
    let widget = symbols
        .iter()
        .find(|s| s.qualified_name.ends_with("::Widget") || s.qualified_name.ends_with("Widget"))
        .expect("nested-namespace class symbol");
    assert!(
        widget.qualified_name.contains("Outer") && widget.qualified_name.contains("Inner"),
        "qualified name carries both namespace segments: {}",
        widget.qualified_name
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn property_symbols_with_attribute_prefixes() {
    let root = scratch("cs-properties");
    let adapter = CSharpAdapter::with_root_dir(&root);
    let source = "\
class Widget {
    public string Name { get; set; }

    [Obsolete]
    public int Count { get; }
}
";
    let symbols = symbols_of(&adapter, &root, "Widget.cs", source);
    let name = symbols
        .iter()
        .find(|s| s.qualified_name.ends_with("::Name"))
        .expect("property symbol Name");
    let name_sig = name.normalized_signature.clone().unwrap_or_default();
    assert!(
        name_sig.contains("prop Name: string"),
        "plain property signature: {name_sig}"
    );
    let count = symbols
        .iter()
        .find(|s| s.qualified_name.ends_with("::Count"))
        .expect("property symbol Count");
    let count_sig = count.normalized_signature.clone().unwrap_or_default();
    assert!(
        count_sig.contains("[Obsolete]"),
        "attribute prefix in signature: {count_sig}"
    );
    assert!(
        count_sig.contains("prop Count: int"),
        "attributed property signature: {count_sig}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn declaration_free_file_gets_root_fallback_symbol() {
    let root = scratch("cs-root-fallback");
    let adapter = CSharpAdapter::with_root_dir(&root);
    let symbols = symbols_of(&adapter, &root, "Notes.cs", "// no declarations here\n");
    assert_eq!(symbols.len(), 1, "only the root fallback symbol");
    assert!(
        symbols[0].qualified_name.ends_with("::Program"),
        "root symbol qname: {}",
        symbols[0].qualified_name
    );
    assert_eq!(symbols[0].normalized_signature.as_deref(), Some("root"));
    assert_eq!(symbols[0].visibility, Visibility::Public);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn base_list_and_object_creation_edges() {
    let root = scratch("cs-edges");
    let adapter = CSharpAdapter::with_root_dir(&root);
    let src = "\
interface IPrintable {
}

class Parent {
}

class Child : Parent, IPrintable {
    Child Make() {
        return new Child();
    }
}
";
    write(&root, "Child.cs", src);
    let edges = edges_for(&adapter, &root, &[("Child.cs", src)]);

    let bases: Vec<&str> = edges
        .iter()
        .filter(|e| e.provenance == "base_type_list")
        .map(|e| e.target.as_str())
        .collect();
    assert!(
        bases.iter().any(|t| t.contains("Parent")),
        "base class edge: {bases:?}"
    );
    assert!(
        bases.iter().any(|t| t.contains("IPrintable")),
        "base interface edge: {bases:?}"
    );
    assert!(
        edges
            .iter()
            .filter(|e| e.provenance == "base_type_list")
            .all(|e| e.kind == EdgeKind::Inherits),
        "base edges are Inherits kind"
    );

    let creation = edges.iter().find(|e| e.provenance == "object_creation");
    assert!(
        creation.is_some(),
        "object_creation edge: {:?}",
        edges.iter().map(|e| &e.provenance).collect::<Vec<_>>()
    );
    assert_eq!(creation.unwrap().kind, EdgeKind::Calls);
    assert!(
        creation.unwrap().target.to_string().contains("Child"),
        "created type: {}",
        creation.unwrap().target
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn method_contracts_carry_param_and_return_types() {
    let root = scratch("cs-contracts");
    let adapter = CSharpAdapter::with_root_dir(&root);
    let src = "\
namespace App {
    class Service {
        public string Fetch(int id, string key) { return key; }
        private void Reset() { }
    }
}
";
    write(&root, "Service.cs", src);
    let parsed = parse(&adapter, &root, "Service.cs", src);
    let contracts = adapter
        .extract_contracts(&parsed)
        .expect("contracts extract");
    let fetch = contracts
        .iter()
        .find(|c| c.owner.to_string().contains("Fetch"))
        .expect("Fetch contract");
    assert_eq!(
        fetch.inputs,
        vec!["int".to_string(), "string".to_string()],
        "param types in order"
    );
    assert_eq!(fetch.output.as_deref(), Some("string"));
    assert_eq!(fetch.visibility, Visibility::Public);
    let reset = contracts
        .iter()
        .find(|c| c.owner.to_string().contains("Reset"))
        .expect("Reset contract");
    assert_eq!(reset.visibility, Visibility::Private);
    assert_eq!(reset.output.as_deref(), Some("void"));
    let _ = fs::remove_dir_all(&root);
}
