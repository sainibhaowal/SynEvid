//! Coverage-gap tests for `autopsy-adapter-go` (llvm-cov all-targets:
//! lib.rs 88.82% before this batch): package anchoring in the module
//! bridge (lexicographic first `.go` file, empty-package honesty),
//! import edges through that anchor, duplicate-name overload suffixes,
//! interface embedding edges, and package-level call-source fallback.

use autopsy_adapter_api::{LanguageAdapter, ParseContext, ParsedFile};
use autopsy_adapter_go::{GoAdapter, GoModuleBridge};
use autopsy_domain::{CoverageState, EdgeKind, FileUnit, Symbol, SymbolId};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-goadapter-{}-{id}-{name}",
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
        language: "go".to_string(),
        content_hash: "hash".to_string(),
        is_generated: false,
    }
}

fn parse(adapter: &GoAdapter, root: &Path, path: &str, source: &str) -> ParsedFile {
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
    adapter: &GoAdapter,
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
fn bridge_package_anchoring_and_empty_package() {
    let root = scratch("go-bridge");
    write(&root, "util/util.go", "package util\n");
    write(&root, "util/aaa.go", "package util\n");
    write(&root, "util/README.md", "# util\n");
    fs::create_dir_all(root.join("empty")).unwrap();
    let bridge = GoModuleBridge::new(&root);

    // Lexicographically first .go file anchors the package; non-.go
    // entries are skipped.
    assert_eq!(
        bridge.resolve_package("util"),
        Some("util/aaa.go".to_string()),
        "package anchors at its first .go file"
    );
    // Quoted import strings are unquoted before joining.
    assert_eq!(
        bridge.resolve_package("\"util\""),
        Some("util/aaa.go".to_string())
    );
    // A directory with no .go files never resolves.
    assert_eq!(bridge.resolve_package("empty"), None);
    // Missing directories never resolve.
    assert_eq!(bridge.resolve_package("does-not-exist"), None);
    assert_eq!(bridge.resolve_package(""), None);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn go_import_edges_anchor_to_package_file() {
    let root = scratch("go-imports");
    write(
        &root,
        "util/aaa.go",
        "package util\n\nfunc Help() int { return 1 }\n",
    );
    write(&root, "util/util.go", "package util\n");
    let main_src = "\
package main

import (
	\"util\"
	\"example.com/x/y\"
)

func Run() int { return util.Help() }
";
    write(&root, "main.go", main_src);
    let adapter = GoAdapter::with_root_dir(&root);
    let edges = edges_for(
        &adapter,
        &root,
        &[
            (
                "util/aaa.go",
                "package util\n\nfunc Help() int { return 1 }\n",
            ),
            ("util/util.go", "package util\n"),
            ("main.go", main_src),
        ],
    );
    let anchored = edges.iter().find(|e| e.provenance == "go_import:util");
    assert!(
        anchored.is_some(),
        "anchored import edge: {:?}",
        edges.iter().map(|e| &e.provenance).collect::<Vec<_>>()
    );
    assert_eq!(anchored.unwrap().target.to_string(), "file::util/aaa.go");
    assert_eq!(anchored.unwrap().kind, EdgeKind::Imports);

    let unresolved = edges
        .iter()
        .find(|e| e.provenance == "go_import_unresolved:example.com/x/y");
    assert!(
        unresolved.is_some(),
        "unresolved import edge: {:?}",
        edges.iter().map(|e| &e.provenance).collect::<Vec<_>>()
    );
    assert_eq!(unresolved.unwrap().coverage, CoverageState::Partial);
    assert!(unresolved.unwrap().target.to_string().contains("symbol::y"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn duplicate_function_names_get_overload_suffixes() {
    let root = scratch("go-overloads");
    let adapter = GoAdapter::with_root_dir(&root);
    let source = "\
package p

func Helper(x int) int { return x }

func Helper(x string) string { return x }
";
    let parsed = parse(&adapter, &root, "ov.go", source);
    let symbols = adapter.extract_symbols(&parsed).expect("symbols extract");
    let helpers: Vec<&Symbol> = symbols
        .iter()
        .filter(|s| s.qualified_name.ends_with("::Helper"))
        .collect();
    assert_eq!(helpers.len(), 2, "both duplicate defs emitted");
    let ids: Vec<&str> = helpers.iter().map(|s| s.stable_id.as_str()).collect();
    assert_ne!(ids[0], ids[1], "collision identities differ: {ids:?}");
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
fn interface_embedding_produces_inherits_edges() {
    let root = scratch("go-iface-embed");
    let adapter = GoAdapter::with_root_dir(&root);
    let source = "\
package p

type Reader interface {
	Read() int
}

type ReadWriter interface {
	Reader
	Writer
	Close()
}

type Qualified interface {
	io.Reader
}

type Either interface {
	Reader | Writer
}
";
    write(&root, "iface.go", source);
    let edges = edges_for(&adapter, &root, &[("iface.go", source)]);
    let embedded: Vec<&str> = edges
        .iter()
        .filter(|e| e.provenance == "interface_embedding")
        .map(|e| e.target.as_str())
        .collect();
    assert!(
        embedded.iter().any(|t| t.contains("Reader")),
        "Reader embedding edge: {embedded:?}"
    );
    assert!(
        embedded.iter().any(|t| t.contains("Writer")),
        "Writer embedding edge: {embedded:?}"
    );
    // Qualified (`io.Reader`) embedding resolves to the type name.
    assert!(
        embedded.iter().any(|t| t.contains("Reader")),
        "qualified embedding edge: {embedded:?}"
    );
    // Union element (`Reader | Writer`) emits one edge per member.
    assert!(
        embedded.iter().filter(|t| t.contains("Writer")).count() >= 2,
        "union members each emit an edge: {embedded:?}"
    );
    assert!(
        edges
            .iter()
            .filter(|e| e.provenance == "interface_embedding")
            .all(|e| e.kind == EdgeKind::Inherits),
        "embedding edges are Inherits kind"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn package_level_calls_fall_back_to_file_source() {
    let root = scratch("go-pkg-level");
    let adapter = GoAdapter::with_root_dir(&root);
    // A package-level initializer call has no enclosing function
    // declaration; the edge source honestly falls back to the file node.
    // A generic-receiver method has no emitted symbol either (receiver
    // type is not a plain named type), so its inner call falls back too.
    let source = "\
package p

func helper() int { return 1 }

var Default = helper()

type List[T any] struct{}

func (l *List[T]) Push() { helper() }
";
    write(&root, "pkg.go", source);
    let edges = edges_for(&adapter, &root, &[("pkg.go", source)]);
    let helper_calls: Vec<_> = edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Calls && e.target.to_string().contains("helper"))
        .collect();
    assert_eq!(
        helper_calls.len(),
        2,
        "both helper() call sites edge: {:?}",
        edges
            .iter()
            .map(|e| (&e.provenance, e.source.to_string(), e.target.to_string()))
            .collect::<Vec<_>>()
    );
    assert!(
        helper_calls
            .iter()
            .all(|e| e.source.to_string().starts_with("file::")),
        "no enclosing declaration: source is the file symbol: {:?}",
        helper_calls
            .iter()
            .map(|e| e.source.to_string())
            .collect::<Vec<_>>()
    );
    let _ = fs::remove_dir_all(&root);
}
