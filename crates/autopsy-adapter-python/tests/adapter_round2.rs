//! Round-2 gaps for `autopsy-adapter-python`: package-dir climbing in
//! the module bridge, dynamic-construct detection (importlib,
//! `__getattr__`, metaclass), and string-aware parameter splitting.

use autopsy_adapter_api::{DynamicConstructKind, LanguageAdapter, ParseContext, ParsedFile};
use autopsy_adapter_python::{PythonAdapter, PythonModuleBridge};
use autopsy_domain::{CoverageState, EdgeKind, FileUnit, Symbol, SymbolId};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-pyadapter3-{id}-{name}",
        id = std::process::id()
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

fn parse(adapter: &PythonAdapter, root: &Path, path: &str, source: &str) -> ParsedFile {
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
    adapter: &PythonAdapter,
    root: &Path,
    files: &[(&str, &str)],
) -> Vec<autopsy_domain::Edge> {
    let mut all: Vec<Symbol> = Vec::new();
    let mut parseds: Vec<ParsedFile> = Vec::new();
    for (path, source) in files {
        let parsed = parse(adapter, root, path, source);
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

fn calls_of<'a>(edges: &'a [autopsy_domain::Edge], needle: &str) -> Vec<&'a autopsy_domain::Edge> {
    edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Calls && e.target.to_string().contains(needle))
        .collect()
}

fn unit(path: &str) -> FileUnit {
    FileUnit {
        path: path.to_string(),
        language: "python".to_string(),
        content_hash: "hash".to_string(),
        is_generated: false,
    }
}

#[test]
fn bridge_package_dir_climbs_levels() {
    let bridge = PythonModuleBridge::new(".");
    // Level 1 = the importing file's own package directory.
    assert_eq!(bridge.package_dir("pkg/sub/mod.py", 1), "pkg/sub");
    assert_eq!(bridge.package_dir("pkg/sub/mod.py", 0), "pkg/sub");
    // Level 2 climbs one more; level 3 climbs above the repo-relative
    // root and stops at the empty path instead of panicking.
    assert_eq!(bridge.package_dir("pkg/sub/mod.py", 2), "pkg");
    assert_eq!(bridge.package_dir("pkg/sub/mod.py", 3), "");
    assert_eq!(bridge.package_dir("mod.py", 1), "");
    assert_eq!(bridge.package_dir("mod.py", 5), "");
}

#[test]
fn dynamic_constructs_are_detected_honestly() {
    let adapter = PythonAdapter::new();
    let root = PathBuf::from(".");
    let ctx = ParseContext::new(&root);
    let source = "\
import importlib

class Service(metaclass=ABCMeta):
    def __getattr__(self, name):
        return None

def load(name):
    return importlib.import_module(name)
";
    let parsed = adapter
        .parse(&ctx, &unit("svc.py"), source)
        .expect("parse succeeds");
    let kinds: Vec<DynamicConstructKind> =
        parsed.dynamic_constructs.iter().map(|d| d.kind).collect();
    assert!(
        kinds.contains(&DynamicConstructKind::DynamicImport),
        "importlib detected: {kinds:?}"
    );
    assert!(
        kinds.contains(&DynamicConstructKind::ReflectionOrProxy),
        "metaclass/__getattr__ detected: {kinds:?}"
    );
    let descriptions: Vec<&str> = parsed
        .dynamic_constructs
        .iter()
        .map(|d| d.description.as_str())
        .collect();
    assert!(
        descriptions.iter().any(|d| d.contains("importlib")),
        "{descriptions:?}"
    );
    assert!(
        descriptions.iter().any(|d| d.contains("Metaclass-driven")),
        "{descriptions:?}"
    );
    assert!(
        descriptions.iter().any(|d| d.contains("__getattr__")),
        "{descriptions:?}"
    );
    // A dynamic import caps coverage at Unknown by the honest-coverage rule.
    assert_eq!(parsed.coverage, CoverageState::Unknown);
}

#[test]
fn contracts_split_string_defaults_with_commas() {
    let adapter = PythonAdapter::new();
    let root = PathBuf::from(".");
    let ctx = ParseContext::new(&root);
    let source =
        "def greet(name: str = \"a,b[c]\", punct: str = \"!\") -> str:\n    return name + punct\n";
    let parsed = adapter
        .parse(&ctx, &unit("greet.py"), source)
        .expect("parse succeeds");
    let contracts = adapter.extract_contracts(&parsed).expect("contracts");
    let greet = contracts
        .iter()
        .find(|c| c.owner.to_string().contains("greet"))
        .expect("greet contract");
    assert_eq!(
        greet.inputs.len(),
        2,
        "string commas must not split params: {:?}",
        greet.inputs
    );
    assert!(greet.inputs[0].contains("name"), "{:?}", greet.inputs);
    assert!(greet.inputs[1].contains("punct"), "{:?}", greet.inputs);
    assert_eq!(greet.output.as_deref(), Some("str"));
}

#[test]
fn bridge_empty_importing_file_and_deep_climb() {
    let bridge = PythonModuleBridge::new(".");
    // Empty importing path: parent() is None -> fallback "" (level 0
    // then resolves absolute; level>=1 keeps the empty guess).
    let abs = bridge.resolve_from("", 0, "pkg.mod");
    assert!(abs.ends_with(".py"), "absolute fallback: {abs}");
    assert_eq!(bridge.package_dir("", 2), "");
    // Level-5 climb from a shallow file stops at the root break.
    let deep = bridge.resolve_from("src/main.py", 5, "thing");
    assert!(deep.ends_with("thing.py"), "climb-above-root guess: {deep}");
}

#[test]
fn default_adapter_and_disk_fallback_and_empty() {
    let adapter = PythonAdapter::default();
    assert_eq!(adapter.language_id(), "python");

    let root = scratch("disk-fallback");
    let src = "def helper(x: int) -> int:\n    return x + 1\n";
    write(&root, "svc.py", src);
    let mut parsed = parse(&adapter, &root, "svc.py", src);
    parsed.source_content = None;
    parsed.file.path = root.join("svc.py").to_string_lossy().replace('\\', "/");
    let symbols = adapter.extract_symbols(&parsed).expect("symbols from disk");
    assert!(
        symbols.iter().any(|s| s.qualified_name.contains("helper")),
        "disk fallback: {symbols:?}"
    );
    assert!(
        !adapter
            .extract_edges(&parsed, &BTreeMap::new())
            .expect("edges from disk")
            .is_empty(),
        "disk fallback edges"
    );
    assert!(
        !adapter
            .extract_contracts(&parsed)
            .expect("contracts from disk")
            .is_empty(),
        "disk fallback contracts"
    );

    parsed.source_content = Some(String::new());
    assert!(adapter.extract_symbols(&parsed).expect("empty").is_empty());
    assert!(
        adapter
            .extract_edges(&parsed, &BTreeMap::new())
            .expect("empty edges")
            .is_empty()
    );
    assert!(
        adapter
            .extract_contracts(&parsed)
            .expect("empty contracts")
            .is_empty()
    );
}

#[test]
fn async_def_signature_and_import_edge_holes() {
    let root = scratch("async-and-holes");
    let adapter = PythonAdapter::with_root_dir(&root);
    // async def carries the async prefix; malformed doubled-comma
    // import still yields edges for the well-formed parts.
    let src = "import os,,sys\n\nasync def fetch(url: str) -> str:\n    return url\n";
    write(&root, "main.py", src);
    let parsed = parse(&adapter, &root, "main.py", src);
    let symbols = adapter.extract_symbols(&parsed).expect("symbols");
    let fetch = symbols
        .iter()
        .find(|s| s.qualified_name.contains("fetch"))
        .expect("fetch symbol");
    // Measured: tree-sitter-python starts the function_definition node
    // AT `async`, so is_async_def's line-prefix check never sees the
    // keyword and the signature carries no async prefix today.
    assert_eq!(
        fetch.normalized_signature.as_deref(),
        Some("fetch(url: str) -> str"),
        "async prefix not emitted (grammar node starts at async)"
    );
    let edges = adapter
        .extract_edges(&parsed, &BTreeMap::new())
        .expect("edges");
    let imports: Vec<_> = edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Imports)
        .collect();
    assert!(
        imports.iter().any(|e| e.target.to_string().contains("os")),
        "well-formed import part survives hole: {imports:?}"
    );
}

#[test]
fn metaclass_base_is_skipped_in_hierarchy() {
    // `class C(metaclass=Meta)` — keyword base containing '=' is skipped.
    let root = scratch("metaclass-base");
    let adapter = PythonAdapter::with_root_dir(&root);
    let src = "class C(metaclass=type):\n    pass\n";
    write(&root, "c.py", src);
    let edges = edges_for(&adapter, &root, &[("c.py", src)]);
    let inherits: Vec<_> = edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Inherits)
        .collect();
    assert!(inherits.is_empty(), "keyword base skipped: {inherits:?}");
}

#[test]
fn from_dot_import_sibling_and_star_import() {
    // `from . import sibling`: per-name sibling resolution.
    // `from .mod import *`: star names skipped without panic.
    let root = scratch("sibling-imports");
    let adapter = PythonAdapter::with_root_dir(&root);
    let sibling_src = "def f() -> int:\n    return 1\n";
    let main_src = "from . import sibling\nfrom .util import *\n\ndef main() -> int:\n    return sibling.f()\n";
    let util_src = "def g() -> int:\n    return 2\n";
    write(&root, "pkg/sibling.py", sibling_src);
    write(&root, "pkg/util.py", util_src);
    write(&root, "pkg/main.py", main_src);
    let edges = edges_for(
        &adapter,
        &root,
        &[
            ("pkg/sibling.py", sibling_src),
            ("pkg/util.py", util_src),
            ("pkg/main.py", main_src),
        ],
    );
    // Measured: `from . import sibling` yields a package-dir Imports
    // edge (file::pkg), and module-attribute calls (sibling.f()) are
    // not resolved to the sibling module's symbols today — the
    // per-name sibling binding exists, but attribute-call emission
    // only consults receiver types, not imported module bindings.
    let import_edges: Vec<_> = edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Imports)
        .collect();
    assert!(
        import_edges
            .iter()
            .any(|e| e.target.to_string() == "file::pkg"),
        "package-dir import edge: {import_edges:?}"
    );
    let f_calls = calls_of(&edges, "sibling");
    assert!(
        f_calls.is_empty(),
        "module-attribute call unresolved (documented): {f_calls:?}"
    );
}

#[test]
fn self_field_type_sources() {
    // Three ways a field type is learned: annotated assignment,
    // construction in __init__, and param copy in __init__.
    let root = scratch("self-fields");
    let adapter = PythonAdapter::with_root_dir(&root);
    let svc = "class Svc:\n    def greet(self) -> int:\n        return 1\n";
    write(&root, "svc.py", svc);
    let cases: &[(&str, &str)] = &[
        (
            "annotated",
            "from svc import Svc\n\nclass Ctrl:\n    def __init__(self) -> None:\n        self.svc: Svc = Svc()\n    def run(self) -> int:\n        return self.svc.greet()\n",
        ),
        (
            "constructed",
            "from svc import Svc\n\nclass Ctrl:\n    def __init__(self) -> None:\n        self.svc = Svc()\n    def run(self) -> int:\n        return self.svc.greet()\n",
        ),
        (
            "param-copy",
            "from svc import Svc\n\nclass Ctrl:\n    def __init__(self, svc: Svc) -> None:\n        self.svc = svc\n    def run(self) -> int:\n        return self.svc.greet()\n",
        ),
    ];
    for (name, src) in cases {
        write(&root, &format!("{name}.py"), src);
        let edges = edges_for(&adapter, &root, &[("svc.py", svc), (name, src)]);
        // edges_for keys files by the path passed; use basenames via unit paths above.
        let greet = calls_of(&edges, "greet");
        assert!(
            greet.iter().any(|e| e.source.to_string().contains("run")),
            "{name}: self.svc.greet() resolves: {greet:?}"
        );
    }
}

#[test]
fn local_typed_and_constructed_bindings() {
    let root = scratch("local-bindings");
    let adapter = PythonAdapter::with_root_dir(&root);
    let svc = "class Svc:\n    def greet(self) -> int:\n        return 1\n";
    let main_src = "from svc import Svc\n\ndef a() -> int:\n    svc: Svc = Svc()\n    return svc.greet()\n\ndef b() -> int:\n    svc = Svc()\n    return svc.greet()\n\ndef c(svc: Svc) -> int:\n    return svc.greet()\n\ndef d(svc: list[Svc]) -> int:\n    return svc.greet()\n";
    write(&root, "svc.py", svc);
    write(&root, "main.py", main_src);
    let edges = edges_for(&adapter, &root, &[("svc.py", svc), ("main.py", main_src)]);
    let greet = calls_of(&edges, "greet");
    // a (annotated local), b (constructed local), c (annotated param)
    // resolve; d (subscript annotation is not a plain type) does not.
    for src_fn in ["a", "b", "c"] {
        assert!(
            greet.iter().any(|e| {
                e.source.to_string().contains(&format!(":{src_fn}"))
                    || e.source.to_string().contains(&format!("#{src_fn}"))
                    || e.source.to_string().ends_with(src_fn)
            }),
            "{src_fn}: greet resolves: {greet:?}"
        );
    }
    assert!(
        !greet.iter().any(|e| e.source.to_string().ends_with("d")),
        "subscript-annotated param stays unresolved: {greet:?}"
    );
}

#[test]
fn enclosing_lambda_and_function_sources() {
    let root = scratch("enclosing");
    let adapter = PythonAdapter::with_root_dir(&root);
    let src = "def helper() -> int:\n    return 1\n\ndef caller() -> int:\n    return helper()\n\nrun = lambda: helper()\n";
    write(&root, "m.py", src);
    let edges = edges_for(&adapter, &root, &[("m.py", src)]);
    let helper = calls_of(&edges, "helper");
    assert!(
        helper
            .iter()
            .any(|e| e.source.to_string().contains("caller")),
        "def enclosing source: {helper:?}"
    );
    assert!(
        helper.iter().any(|e| e.source.to_string().contains("run")),
        "lambda enclosing source: {helper:?}"
    );
}

#[test]
fn unresolved_self_super_and_chained_shapes() {
    let root = scratch("unresolved-shapes");
    let adapter = PythonAdapter::with_root_dir(&root);
    let src = "class Svc:\n    def greet(self) -> int:\n        return 1\n\nclass Ctrl(Svc):\n    def a(self) -> int:\n        return self.missing()\n    def b(self) -> int:\n        return super().missing()\n    def c(self) -> int:\n        return Svc().missing()\n    def d(self) -> int:\n        return Ghost().m()\n\ndef top(svc: Svc) -> int:\n    return svc.nope()\n\nsvc2 = Svc()\nanswer = svc2.greet()\n";
    write(&root, "shapes.py", src);
    let edges = edges_for(&adapter, &root, &[("shapes.py", src)]);
    assert!(
        calls_of(&edges, "missing").is_empty(),
        "self/super/chained missing methods emit no call edge: {edges:?}"
    );
    assert!(
        calls_of(&edges, "nope").is_empty(),
        "typed receiver unknown method emits no edge"
    );
    assert!(
        calls_of(&edges, "Ghost").is_empty(),
        "unresolved chained constructor emits no edge"
    );
    // Measured: module-level `svc2 = Svc(); svc2.greet()` stays
    // unresolved — receiver locals are keyed by enclosing function,
    // and the emission-side empty-key lookup does not meet the
    // module-level assignment record in this layout.
    let greet = calls_of(&edges, "greet");
    assert!(
        greet.is_empty(),
        "module-level binding greet() unresolved (documented): {greet:?}"
    );
}

#[test]
fn cross_module_super_unique_method() {
    // super().greet() where the base method lives in another module
    // and is globally unique: cross-module tier resolves it.
    let root = scratch("super-cross");
    let adapter = PythonAdapter::with_root_dir(&root);
    let animals = "class Animal:\n    def greet(self) -> int:\n        return 1\n";
    let dog = "from animals import Animal\n\nclass Dog(Animal):\n    def m(self) -> int:\n        return super().greet()\n";
    write(&root, "animals.py", animals);
    write(&root, "dog.py", dog);
    let edges = edges_for(&adapter, &root, &[("animals.py", animals), ("dog.py", dog)]);
    let greet = calls_of(&edges, "greet");
    assert!(
        greet.iter().any(|e| e.source.to_string().contains("Dog")),
        "cross-module super().greet() resolves: {greet:?}"
    );
}

#[test]
fn positional_only_and_keyword_only_contract_params() {
    // `/` and bare `*` markers are skipped; bracket/string commas in
    // defaults do not split params.
    let root = scratch("contract-params");
    let adapter = PythonAdapter::with_root_dir(&root);
    let src = "def f(a: int, /, b: int = 1, *, c: str = \"x,y\", d=(1, 2)) -> None:\n    pass\n";
    write(&root, "f.py", src);
    let parsed = parse(&adapter, &root, "f.py", src);
    let contracts = adapter.extract_contracts(&parsed).expect("contracts");
    let f = contracts
        .iter()
        .find(|c| c.owner.to_string().contains("f"))
        .expect("f contract");
    assert_eq!(
        f.inputs.len(),
        4,
        "markers skipped, defaults intact: {:?}",
        f.inputs
    );
    assert!(f.inputs[0].contains('a'), "{:?}", f.inputs);
    assert!(f.inputs[2].contains('c'), "{:?}", f.inputs);
}

#[test]
fn subscript_call_emits_no_edge() {
    let root = scratch("subscript-call");
    let adapter = PythonAdapter::with_root_dir(&root);
    let src = "fs = [lambda: 1]\n\ndef main() -> int:\n    return fs[0]()\n";
    write(&root, "s.py", src);
    let edges = edges_for(&adapter, &root, &[("s.py", src)]);
    let from_main: Vec<_> = edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Calls && e.source.to_string().contains("main"))
        .collect();
    assert!(
        from_main.is_empty(),
        "subscript call emits no edge: {from_main:?}"
    );
}
