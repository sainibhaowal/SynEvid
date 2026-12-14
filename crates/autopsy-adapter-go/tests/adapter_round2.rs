//! Round-2 gaps for `autopsy-adapter-go`: reflection/plugin dynamic
//! constructs, unresolved bare calls, subscript callees, and the
//! range-based enclosing-symbol fallback under syntax-error recovery.

use autopsy_adapter_api::{DynamicConstructKind, LanguageAdapter, ParseContext, ParsedFile};
use autopsy_adapter_go::GoAdapter;
use autopsy_domain::{CoverageState, EdgeKind, FileUnit, Symbol, SymbolId};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn unit(path: &str) -> FileUnit {
    FileUnit {
        path: path.to_string(),
        language: "go".to_string(),
        content_hash: "hash".to_string(),
        is_generated: false,
    }
}

fn parse(adapter: &GoAdapter, path: &str, source: &str) -> ParsedFile {
    let ctx = ParseContext::new(PathBuf::from("."));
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

fn edges_for(adapter: &GoAdapter, files: &[(&str, &str)]) -> Vec<autopsy_domain::Edge> {
    let mut all: Vec<Symbol> = Vec::new();
    let mut parseds: Vec<ParsedFile> = Vec::new();
    for (path, source) in files {
        let parsed = parse(adapter, path, source);
        all.extend(adapter.extract_symbols(&parsed).expect("symbols"));
        parseds.push(parsed);
    }
    let idx = index(&all);
    let mut edges = Vec::new();
    for parsed in &parseds {
        edges.extend(adapter.extract_edges(parsed, &idx).expect("edges"));
    }
    edges
}

#[test]
fn reflection_and_plugin_open_are_dynamic_constructs() {
    let adapter = GoAdapter::new();
    let source = "\
package p

import (
\t\"plugin\"
\t\"reflect\"
)

func Probe(x interface{}) {
\t_ = reflect.ValueOf(x)
\t_, _ = plugin.Open(\"x.so\")
}
";
    let parsed = parse(&adapter, "p.go", source);
    let kinds: Vec<DynamicConstructKind> =
        parsed.dynamic_constructs.iter().map(|d| d.kind).collect();
    assert!(
        kinds.contains(&DynamicConstructKind::ReflectionOrProxy),
        "reflect call detected: {kinds:?}"
    );
    assert!(
        kinds.contains(&DynamicConstructKind::DynamicImport),
        "plugin.Open detected: {kinds:?}"
    );
    assert!(
        parsed
            .dynamic_constructs
            .iter()
            .any(|d| d.description.contains("reflect.ValueOf")),
        "{:?}",
        parsed.dynamic_constructs
    );
}

#[test]
fn unresolved_bare_and_subscript_calls_are_name_level() {
    let adapter = GoAdapter::new();
    let source = "\
package p

func Run(handlers []func() int) int {
\t_ = missing()
\treturn handlers[0]()
}
";
    let edges = edges_for(&adapter, &[("p.go", source)]);
    let calls: Vec<_> = edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Calls && e.provenance == "call_expression:name-level")
        .collect();
    assert_eq!(calls.len(), 2, "both degrade honestly: {calls:?}");
    assert!(
        calls.iter().all(|e| e.coverage == CoverageState::Partial),
        "{calls:?}"
    );
    assert!(
        calls
            .iter()
            .any(|e| e.target.to_string().contains("missing")),
        "bare missing(): {calls:?}"
    );
    assert!(
        calls
            .iter()
            .any(|e| e.target.to_string().contains("handlers")),
        "subscript callee: {calls:?}"
    );
}

#[test]
fn broken_syntax_call_source_uses_range_fallback_or_file() {
    // Syntax-error recovery may detach a call from its enclosing
    // function_declaration; edge_source_for then falls back to the
    // range-covering symbol (max_by_key arm) or the file node. Either
    // way the call edge must exist and carry an honest source.
    let adapter = GoAdapter::new();
    let source = "\
package p

func Outer() int {
\treturn helper(
}

var X = other()

func helper() int { return 1 }

func other() int { return 2 }
";
    let edges = edges_for(&adapter, &[("p.go", source)]);
    let call = edges
        .iter()
        .find(|e| e.kind == EdgeKind::Calls && e.target.to_string().contains("other"))
        .expect("other() call edge exists despite broken syntax");
    assert!(
        call.source.to_string().contains("Outer") || call.source.to_string().starts_with("file::"),
        "source is enclosing fn or file fallback: {call:?}"
    );
}

#[test]
fn package_level_func_literal_call_source() {
    // A call inside a package-level func literal has no
    // function_declaration ancestor: edge_source_for walks func_literal
    // -> var_declaration -> file, then falls back to a range-covering
    // symbol or the file node. The edge must exist with an honest source.
    let adapter = GoAdapter::new();
    let source = "\
package p

var F = func() int { return helper() }

func helper() int { return 1 }
";
    let edges = edges_for(&adapter, &[("p.go", source)]);
    let call = edges
        .iter()
        .find(|e| e.kind == EdgeKind::Calls && e.target.to_string().contains("helper"))
        .expect("helper() call edge exists from func literal");
    assert!(
        call.source.to_string().contains("F") || call.source.to_string().starts_with("file::"),
        "source is F or file fallback: {call:?}"
    );
}
