//! Coverage-gap tests for `autopsy-adapter-python` (llvm-cov all-targets:
//! lib.rs 82.84% before this batch): decorated definitions (symbols +
//! contracts), overload disambiguation suffixes, multi-import/alias edges
//! and bindings, imported-class construction (tier-2 and tier-3 class
//! resolution), unresolved imported names, `super().m()` same-file and
//! cross-module, `Class().m()` chains (local and imported), and lambda
//! enclosing attribution.

use autopsy_adapter_api::{LanguageAdapter, ParseContext, ParsedFile};
use autopsy_adapter_python::PythonAdapter;
use autopsy_domain::{CoverageState, EdgeKind, FileUnit, Symbol, SymbolId};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-pyadapter-{}-{id}-{name}",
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
        language: "python".to_string(),
        content_hash: "hash".to_string(),
        is_generated: false,
    }
}

fn parse(adapter: &PythonAdapter, root: &Path, path: &str, source: &str) -> ParsedFile {
    let ctx = ParseContext::new(root);
    adapter
        .parse(&ctx, &unit(path), source)
        .expect("parse succeeds")
}

fn symbols_of(adapter: &PythonAdapter, root: &Path, path: &str, source: &str) -> Vec<Symbol> {
    let parsed = parse(adapter, root, path, source);
    adapter.extract_symbols(&parsed).expect("symbols extract")
}

fn index(symbols: &[Symbol]) -> BTreeMap<String, SymbolId> {
    symbols
        .iter()
        .map(|s| (s.qualified_name.clone(), s.stable_id.clone()))
        .collect()
}

/// Parses every file, then extracts edges for each with the union index.
fn edges_for(
    adapter: &PythonAdapter,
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
fn decorated_definitions_produce_symbols_and_contracts() {
    let root = scratch("py-decorated");
    let adapter = PythonAdapter::with_root_dir(&root);
    let source = "\
import functools

@functools.lru_cache(maxsize=None)
def cached_fn(key: str) -> str:
    return key.upper()

@register
class Plain:
    pass

class Service:
    @property
    def label(self) -> str:
        return 'svc'
";
    write(&root, "svc.py", &source);
    let symbols = symbols_of(&adapter, &root, "svc.py", &source);
    let names: Vec<&str> = symbols.iter().map(|s| s.qualified_name.as_str()).collect();
    assert!(
        names.iter().any(|n| n.ends_with("::cached_fn")),
        "decorated fn symbol: {names:?}"
    );
    assert!(
        names.iter().any(|n| n.ends_with("::Plain")),
        "decorated class symbol: {names:?}"
    );
    let label = symbols
        .iter()
        .find(|s| s.qualified_name.ends_with("::label"))
        .expect("decorated method");
    assert_eq!(
        label.kind, "method",
        "decorated method inside class keeps method kind"
    );

    let parsed = parse(&adapter, &root, "svc.py", &source);
    let contracts = adapter
        .extract_contracts(&parsed)
        .expect("contracts extract");
    assert!(
        contracts
            .iter()
            .any(|c| c.owner.to_string().contains("cached_fn")),
        "decorated fn contract unwrapped: {:?}",
        contracts
            .iter()
            .map(|c| c.owner.to_string())
            .collect::<Vec<_>>()
    );
    assert!(
        contracts
            .iter()
            .any(|c| c.owner.to_string().contains("label")),
        "decorated method contract unwrapped"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn same_name_functions_get_deterministic_overload_suffixes() {
    let root = scratch("py-overloads");
    let adapter = PythonAdapter::with_root_dir(&root);
    let source = "\
def parse(x: int) -> int:
    return x

def parse(x: str) -> str:
    return x
";
    let symbols = symbols_of(&adapter, &root, "ov.py", source);
    let parses: Vec<&Symbol> = symbols
        .iter()
        .filter(|s| s.qualified_name.ends_with("::parse"))
        .collect();
    assert_eq!(
        parses.len(),
        2,
        "both same-name defs emitted: {:?}",
        symbols.iter().map(|s| &s.stable_id).collect::<Vec<_>>()
    );
    let ids: Vec<&str> = parses.iter().map(|s| s.stable_id.as_str()).collect();
    assert_ne!(ids[0], ids[1], "overload identities differ");
    assert!(
        ids.iter().any(|id| id.ends_with(":overload:2")),
        "rank-1 overload carries the :overload:2 suffix: {ids:?}"
    );
    assert!(
        ids.iter().any(|id| !id.contains("overload")),
        "rank-0 overload keeps the base identity: {ids:?}"
    );
    // Deterministic: re-extraction yields the identical identity set.
    let again = symbols_of(&adapter, &root, "ov.py", source);
    let again_ids: Vec<&str> = again
        .iter()
        .filter(|s| s.qualified_name.ends_with("::parse"))
        .map(|s| s.stable_id.as_str())
        .collect();
    assert_eq!(ids, again_ids);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn multi_import_and_alias_edges_and_bindings() {
    let root = scratch("py-imports");
    write(&root, "pkg/sub.py", "def go() -> int:\n    return 1\n");
    write(&root, "os.py", "");
    let adapter = PythonAdapter::with_root_dir(&root);
    let source = "\
import os, sys as system, json
import pkg.sub as submod

def main() -> int:
    return submod.go()
";
    write(&root, "main.py", source);
    let edges = edges_for(
        &adapter,
        &root,
        &[
            ("pkg/sub.py", "def go() -> int:\n    return 1\n"),
            ("main.py", source),
        ],
    );
    let import_edges: Vec<_> = edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Imports && e.provenance == "import_statement")
        .collect();
    let targets: Vec<String> = import_edges.iter().map(|e| e.target.to_string()).collect();
    assert!(
        targets.iter().any(|t| t.contains("os.py")),
        "os import edge: {targets:?}"
    );
    assert!(
        targets.iter().any(|t| t.contains("sys.py")),
        "aliased sys import edge resolves dotted name: {targets:?}"
    );
    assert!(
        targets.iter().any(|t| t.contains("json.py")),
        "json import edge: {targets:?}"
    );
    assert!(
        targets.iter().any(|t| t.contains("pkg/sub.py")),
        "dotted alias import edge: {targets:?}"
    );
    assert_eq!(
        import_edges.len(),
        4,
        "one edge per comma/alias part: {}",
        import_edges.len()
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn imported_function_and_class_construction_resolution() {
    let root = scratch("py-imported");
    let util_src = "\
def fetch_name() -> str:
    return 'x'

class Widget:
    def render(self) -> str:
        return 'w'
";
    write(&root, "util.py", util_src);
    let main_src = "\
from util import fetch_name, Widget

def main() -> str:
    name = fetch_name()
    w = Widget()
    return name + w.render()
";
    write(&root, "main.py", main_src);
    let adapter = PythonAdapter::with_root_dir(&root);
    let edges = edges_for(
        &adapter,
        &root,
        &[("util.py", util_src), ("main.py", main_src)],
    );
    assert!(
        edges
            .iter()
            .any(|e| e.provenance == "call_expression:imported-resolved:util.py"),
        "imported function resolves uniquely: {:?}",
        edges.iter().map(|e| &e.provenance).collect::<Vec<_>>()
    );
    assert!(
        edges
            .iter()
            .any(|e| e.provenance == "call_expression:typed-receiver"
                && e.target.to_string().contains("render")),
        "typed receiver w.render() resolves to Widget.render: {:?}",
        edges
            .iter()
            .map(|e| (&e.provenance, e.target.to_string()))
            .collect::<Vec<_>>()
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn imported_class_tier2_and_tier3_and_unresolved_name() {
    // Tier 2: the imported module carries TWO qnames with the short name
    // Widget (top-level class + nested class), so unique-import resolution
    // is ambiguous, but the class binding lookup (`{module}::{name}`)
    // still resolves as an imported-class edge.
    let root = scratch("py-tier2");
    let dual_src = "\
class Widget:
    pass

class Outer:
    class Widget:
        pass
";
    write(&root, "dual.py", dual_src);
    let main_src = "\
from dual import Widget

def main() -> int:
    return Widget()
";
    write(&root, "main.py", main_src);
    let adapter = PythonAdapter::with_root_dir(&root);
    let edges = edges_for(
        &adapter,
        &root,
        &[("dual.py", dual_src), ("main.py", main_src)],
    );
    assert!(
        edges
            .iter()
            .any(|e| e.provenance.starts_with("call_expression:imported-class:")),
        "tier-2 imported-class edge: {:?}",
        edges.iter().map(|e| &e.provenance).collect::<Vec<_>>()
    );

    // Tier 3: the import names a module that does NOT define the class;
    // a unique same-named class elsewhere in the index wins.
    let root3 = scratch("py-tier3");
    let stale_src = "def other() -> int:\n    return 0\n";
    let y_src = "class Widget:\n    pass\n";
    let main3 = main_src.replace("from dual import Widget", "from stale import Widget");
    write(&root3, "stale.py", stale_src);
    write(&root3, "y.py", y_src);
    write(&root3, "main.py", &main3);
    let adapter3 = PythonAdapter::with_root_dir(&root3);
    let edges3 = edges_for(
        &adapter3,
        &root3,
        &[
            ("stale.py", stale_src),
            ("y.py", y_src),
            ("main.py", &main3),
        ],
    );
    let tier3 = edges3
        .iter()
        .find(|e| e.provenance.starts_with("call_expression:imported-class:"));
    assert!(
        tier3.is_some(),
        "tier-3 imported-class edge: {:?}",
        edges3.iter().map(|e| &e.provenance).collect::<Vec<_>>()
    );
    assert!(
        tier3.unwrap().target.to_string().contains("y.py"),
        "tier-3 resolves to the unique class in y.py: {}",
        tier3.unwrap().target
    );

    // Unresolved: imported name defined nowhere -> honest Partial edge.
    let root4 = scratch("py-unresolved");
    write(
        &root4,
        "ghost_mod.py",
        "def unrelated() -> int:\n    return 0\n",
    );
    let ghost_src = "\
from ghost_mod import ghost

def main() -> int:
    return ghost()
";
    write(&root4, "main.py", ghost_src);
    let adapter4 = PythonAdapter::with_root_dir(&root4);
    let edges4 = edges_for(
        &adapter4,
        &root4,
        &[
            ("ghost_mod.py", "def unrelated() -> int:\n    return 0\n"),
            ("main.py", ghost_src),
        ],
    );
    let unresolved = edges4
        .iter()
        .find(|e| e.provenance.starts_with("call_expression:imported-name:"));
    assert!(
        unresolved.is_some(),
        "unresolved imported-name edge: {:?}",
        edges4.iter().map(|e| &e.provenance).collect::<Vec<_>>()
    );
    assert_eq!(unresolved.unwrap().coverage, CoverageState::Partial);
    assert!(unresolved.unwrap().target.to_string().contains("ghost"));
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&root3);
    let _ = fs::remove_dir_all(&root4);
}

#[test]
fn super_method_same_file_and_cross_module() {
    // Same-file base.
    let root = scratch("py-super-same");
    let src = "\
class Base:
    def greet(self) -> int:
        return 1

class Child(Base):
    def greet(self) -> int:
        return super().greet()
";
    write(&root, "fam.py", src);
    let adapter = PythonAdapter::with_root_dir(&root);
    let edges = edges_for(&adapter, &root, &[("fam.py", src)]);
    assert!(
        edges
            .iter()
            .any(|e| e.provenance == "call_expression:super-method"
                && e.target.to_string().contains("Base")),
        "same-file super() resolves to Base.greet: {:?}",
        edges
            .iter()
            .map(|e| (&e.provenance, e.target.to_string()))
            .collect::<Vec<_>>()
    );

    // Cross-module base: unique method name outside this file wins.
    let root2 = scratch("py-super-cross");
    let other_src = "\
class Base:
    def greet(self) -> int:
        return 1
";
    let child_src = "\
from other import Base

class Child(Base):
    def greet(self) -> int:
        return super().greet()
";
    write(&root2, "other.py", other_src);
    write(&root2, "child.py", child_src);
    let adapter2 = PythonAdapter::with_root_dir(&root2);
    let edges2 = edges_for(
        &adapter2,
        &root2,
        &[("other.py", other_src), ("child.py", child_src)],
    );
    assert!(
        edges2
            .iter()
            .any(|e| e.provenance == "call_expression:super-method"
                && e.target.to_string().contains("other.py")),
        "cross-module super() resolves uniquely: {:?}",
        edges2
            .iter()
            .map(|e| (&e.provenance, e.target.to_string()))
            .collect::<Vec<_>>()
    );
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&root2);
}

#[test]
fn chained_constructor_local_and_imported() {
    // Local class chain: Widget().render() with no local binding.
    let root = scratch("py-chain-local");
    let src = "\
class Widget:
    def render(self) -> int:
        return 1

def main() -> int:
    return Widget().render()
";
    write(&root, "local.py", src);
    let adapter = PythonAdapter::with_root_dir(&root);
    let edges = edges_for(&adapter, &root, &[("local.py", src)]);
    assert!(
        edges
            .iter()
            .any(|e| e.provenance == "call_expression:chained-constructor"
                && e.target.to_string().contains("render")),
        "local Class().m() chain: {:?}",
        edges
            .iter()
            .map(|e| (&e.provenance, e.target.to_string()))
            .collect::<Vec<_>>()
    );

    // Imported class chain.
    let root2 = scratch("py-chain-imported");
    let w_src = "\
class Widget:
    def render(self) -> int:
        return 1
";
    let main_src = "\
from w import Widget

def main() -> int:
    return Widget().render()
";
    write(&root2, "w.py", w_src);
    write(&root2, "main.py", main_src);
    let adapter2 = PythonAdapter::with_root_dir(&root2);
    let edges2 = edges_for(&adapter2, &root2, &[("w.py", w_src), ("main.py", main_src)]);
    assert!(
        edges2
            .iter()
            .any(|e| e.provenance == "call_expression:chained-constructor"
                && e.target.to_string().contains("render")),
        "imported Class().m() chain: {:?}",
        edges2
            .iter()
            .map(|e| (&e.provenance, e.target.to_string()))
            .collect::<Vec<_>>()
    );
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&root2);
}

#[test]
fn lambda_enclosing_attribution() {
    let root = scratch("py-lambda");
    let src = "\
def helper() -> int:
    return 1

make = lambda: helper()
";
    write(&root, "lam.py", src);
    let adapter = PythonAdapter::with_root_dir(&root);
    let symbols = symbols_of(&adapter, &root, "lam.py", src);
    let make_sym = symbols
        .iter()
        .find(|s| s.qualified_name.ends_with("::make"))
        .expect("lambda variable symbol");
    let edges = edges_for(&adapter, &root, &[("lam.py", src)]);
    assert!(
        edges
            .iter()
            .any(|e| e.source == make_sym.stable_id && e.target.to_string().contains("helper")),
        "call inside lambda attributed to the lambda variable: {:?}",
        edges
            .iter()
            .map(|e| (e.source.to_string(), e.target.to_string()))
            .collect::<Vec<_>>()
    );
    let _ = fs::remove_dir_all(&root);
}
