//! Coverage-gap tests for `autopsy-adapter-rust` (llvm-cov all-targets:
//! lib.rs 86.49% before this batch): `super::`/`self::` module resolution
//! (bridge-level arithmetic), glob use edges (resolved + unresolved) and
//! glob-marker qualified-call fallback, `super::`/`self::` named-use
//! bindings, duplicate-name overload suffixes, and the name-level
//! fallback for non-identifier call surfaces (subscript callees).

use autopsy_adapter_api::{LanguageAdapter, ParseContext, ParsedFile};
use autopsy_adapter_rust::{RustAdapter, RustModuleBridge};
use autopsy_domain::{CoverageState, EdgeKind, FileUnit, Symbol, SymbolId};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-rsadapter-{}-{id}-{name}",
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
        language: "rust".to_string(),
        content_hash: "hash".to_string(),
        is_generated: false,
    }
}

fn parse(adapter: &RustAdapter, root: &Path, path: &str, source: &str) -> ParsedFile {
    let ctx = ParseContext::new(root);
    adapter
        .parse(&ctx, &unit(path), source)
        .expect("parse succeeds")
}

fn index(symbols: &[Symbol]) -> BTreeMap<String, SymbolId> {
    symbols
        .iter()
        .map(|s| (s.qualified_name.clone(), s.stable_id.clone()))
        .collect()
}

fn edges_for(
    adapter: &RustAdapter,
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
fn bridge_super_and_self_resolution_arithmetic() {
    let root = scratch("rs-bridge-super-self");
    write(&root, "src/sibling.rs", "pub fn thing() -> i32 { 1 }\n");
    write(&root, "src/util.rs", "pub fn helper() -> i32 { 2 }\n");
    write(&root, "src/nested/local.rs", "");
    let bridge = RustModuleBridge::new(&root);

    // super:: with a parent segment: probes dir/sibling first.
    assert_eq!(
        bridge.resolve_use_path("src/nested/inner.rs", "super::sibling::thing"),
        Some("src/sibling.rs".to_string())
    );
    // super:: single segment: parent empty, only the full candidate.
    assert_eq!(
        bridge.resolve_use_path("src/nested/inner.rs", "super::sibling"),
        Some("src/sibling.rs".to_string())
    );
    // Bare super:: resolves to the climbed directory itself.
    assert_eq!(
        bridge.resolve_use_path("src/nested/inner.rs", "super"),
        Some("src".to_string())
    );
    // Double super climbs twice: src/nested -> src -> "" (repo root).
    assert_eq!(
        bridge.resolve_use_path("src/nested/inner.rs", "super::super"),
        Some(String::new())
    );

    // self:: with a parent segment.
    assert_eq!(
        bridge.resolve_use_path("src/main.rs", "self::util::helper"),
        Some("src/util.rs".to_string())
    );
    // self:: single segment.
    assert_eq!(
        bridge.resolve_use_path("src/main.rs", "self::util"),
        Some("src/util.rs".to_string())
    );
    // Bare self:: resolves to the importing directory.
    assert_eq!(
        bridge.resolve_use_path("src/main.rs", "self"),
        Some("src".to_string())
    );

    // External crates never resolve into the repository.
    assert_eq!(
        bridge.resolve_use_path("src/main.rs", "serde::Serialize"),
        None
    );
    assert_eq!(
        bridge.resolve_use_path("src/main.rs", "std::vec::Vec"),
        None
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn glob_use_edges_and_glob_marker_qualified_call() {
    let root = scratch("rs-glob");
    let util_src = "pub fn helper() -> i32 { 1 }\n";
    let main_src = "\
use self::util::*;
use external_crate::*;

fn run() -> i32 {
    util::helper()
}
";
    write(&root, "src/util.rs", util_src);
    write(&root, "src/main.rs", main_src);
    let adapter = RustAdapter::with_root_dir(&root);
    let edges = edges_for(
        &adapter,
        &root,
        &[("src/util.rs", util_src), ("src/main.rs", main_src)],
    );

    let resolved_glob = edges
        .iter()
        .find(|e| e.provenance == "use_declaration:self::util");
    assert!(
        resolved_glob.is_some(),
        "resolved glob edge: {:?}",
        edges.iter().map(|e| &e.provenance).collect::<Vec<_>>()
    );
    assert_eq!(
        resolved_glob.unwrap().target.to_string(),
        "file::src/util.rs"
    );
    assert_eq!(resolved_glob.unwrap().kind, EdgeKind::Imports);

    let unresolved_glob = edges
        .iter()
        .find(|e| e.provenance == "use_declaration_unresolved:external_crate");
    assert!(
        unresolved_glob.is_some(),
        "unresolved glob edge: {:?}",
        edges.iter().map(|e| &e.provenance).collect::<Vec<_>>()
    );
    assert_eq!(unresolved_glob.unwrap().coverage, CoverageState::Partial);
    assert!(
        unresolved_glob
            .unwrap()
            .target
            .to_string()
            .contains("external_crate")
    );

    // `util::helper()` resolves through the glob marker binding
    // ("*self::util") via the binding-suffix fallback.
    assert!(
        edges
            .iter()
            .any(|e| e.provenance == "call_expression:path-qualified"
                && e.target.to_string().contains("helper")),
        "glob-marker qualified call: {:?}",
        edges
            .iter()
            .map(|e| (&e.provenance, e.target.to_string()))
            .collect::<Vec<_>>()
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn super_and_self_named_use_bindings() {
    let root = scratch("rs-super-self-uses");
    let sibling_src = "\
pub fn thing() -> i32 { 1 }
pub fn other() -> i32 { 2 }
";
    let local_src = "pub mod sub { pub fn deep() -> i32 { 3 } }\n";
    let inner_src = "\
use super::sibling::thing;
use super::sibling;
use super;
use self::local::sub;

fn run() -> i32 {
    thing() + sibling::other()
}
";
    write(&root, "src/sibling.rs", sibling_src);
    write(&root, "src/nested/local.rs", local_src);
    write(&root, "src/nested/inner.rs", inner_src);
    let adapter = RustAdapter::with_root_dir(&root);
    let edges = edges_for(
        &adapter,
        &root,
        &[
            ("src/sibling.rs", sibling_src),
            ("src/nested/local.rs", local_src),
            ("src/nested/inner.rs", inner_src),
        ],
    );
    let provenances: Vec<&str> = edges.iter().map(|e| e.provenance.as_str()).collect();
    assert!(
        provenances.contains(&"use_declaration:super::sibling"),
        "super::sibling named-use edges: {provenances:?}"
    );
    assert!(
        provenances.contains(&"use_declaration:super"),
        "bare super use edge: {provenances:?}"
    );
    assert!(
        provenances.contains(&"use_declaration:self::local"),
        "self::local named-use edge: {provenances:?}"
    );
    // Measured: `use super::sibling;` binds the climbed directory ("src"),
    // so the qualified-call search finds no unique file and `sibling::other()`
    // honestly degrades to a name-level Partial edge (never guessed).
    let degraded = edges.iter().find(|e| {
        e.provenance == "call_expression:name-level" && e.target.to_string().contains("other")
    });
    assert!(
        degraded.is_some(),
        "sibling::other() degrades honestly: {:?}",
        edges
            .iter()
            .map(|e| (&e.provenance, e.target.to_string()))
            .collect::<Vec<_>>()
    );
    assert_eq!(degraded.unwrap().coverage, CoverageState::Partial);
    // The bare `thing()` call resolves uniquely through the index.
    assert!(
        edges
            .iter()
            .any(|e| e.provenance == "call_expression:bare"
                && e.target.to_string().contains("thing")),
        "bare thing() resolves: {:?}",
        edges
            .iter()
            .map(|e| (&e.provenance, e.target.to_string()))
            .collect::<Vec<_>>()
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn duplicate_function_names_get_overload_suffixes() {
    let root = scratch("rs-overloads");
    let adapter = RustAdapter::with_root_dir(&root);
    let source = "\
fn helper(x: i32) -> i32 { x }
fn helper(x: u32) -> u32 { x }
";
    let parsed = parse(&adapter, &root, "src/ov.rs", source);
    let symbols = adapter.extract_symbols(&parsed).expect("symbols extract");
    let helpers: Vec<&Symbol> = symbols
        .iter()
        .filter(|s| s.qualified_name.ends_with("::helper"))
        .collect();
    assert_eq!(helpers.len(), 2, "both duplicate defs emitted");
    let ids: Vec<&str> = helpers.iter().map(|s| s.stable_id.as_str()).collect();
    assert_ne!(ids[0], ids[1], "overload identities differ: {ids:?}");
    assert!(
        ids.iter().any(|id| id.ends_with(":overload:2")),
        "rank-1 suffix: {ids:?}"
    );
    assert!(
        ids.iter().any(|id| !id.contains("overload")),
        "rank-0 keeps base id: {ids:?}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn proc_macro_emit_site_is_generated_code_construct() {
    let root = scratch("rs-proc-macro");
    let adapter = RustAdapter::with_root_dir(&root);
    let source = "#[proc_macro_derive(HelloWorld)]\npub fn derive_hello(_item: proc_macro::TokenStream) -> proc_macro::TokenStream {\n    proc_macro::TokenStream::new()\n}\n";
    let parsed = parse(&adapter, &root, "src/lib.rs", source);
    assert!(
        parsed.dynamic_constructs.iter().any(|d| d
            .description
            .contains("procedural macro emit site (proc_macro_derive)")),
        "proc-macro emit site disclosed: {:?}",
        parsed.dynamic_constructs
    );
}

#[test]
fn subscript_callee_falls_back_to_honest_name_level() {
    let root = scratch("rs-subscript-call");
    let adapter = RustAdapter::with_root_dir(&root);
    let source = "\
fn run(handlers: &[fn() -> i32]) -> i32 {
    handlers[0]()
}
";
    let edges = edges_for(&adapter, &root, &[("src/calls.rs", source)]);
    let edge = edges
        .iter()
        .find(|e| e.kind == EdgeKind::Calls && e.provenance == "call_expression:name-level");
    assert!(
        edge.is_some(),
        "subscript callee degrades to name-level: {:?}",
        edges
            .iter()
            .map(|e| (&e.provenance, e.target.to_string()))
            .collect::<Vec<_>>()
    );
    assert_eq!(edge.unwrap().coverage, CoverageState::Partial);
    assert!(edge.unwrap().target.to_string().contains("handlers"));
    let _ = fs::remove_dir_all(&root);
}
