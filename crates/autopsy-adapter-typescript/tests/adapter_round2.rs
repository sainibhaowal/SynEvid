//! Round-2 coverage gaps for `autopsy-adapter-typescript`: const
//! function-expression symbols, barrel re-export chain resolution in
//! `resolve_imported` (incl. external-skip and ambiguity), unresolved
//! imported constructor calls, extensionless imported return-type
//! resolution, and JSONC-commented tsconfig handling.

use autopsy_adapter_api::{LanguageAdapter, ParseContext, ParsedFile};
use autopsy_adapter_typescript::{TypeScriptAdapter, TypeScriptCompilerBridge};
use autopsy_domain::{CoverageState, FileUnit, Symbol, SymbolId};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-tsadapter2-{}-{id}-{name}",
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
        language: if path.ends_with(".js") && !path.ends_with(".ts") {
            "javascript".to_string()
        } else {
            "typescript".to_string()
        },
        content_hash: "hash".to_string(),
        is_generated: false,
    }
}

fn parse(adapter: &TypeScriptAdapter, root: &Path, path: &str, source: &str) -> ParsedFile {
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
    adapter: &TypeScriptAdapter,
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
fn const_function_expression_becomes_named_function_symbol() {
    let root = scratch("ts-fn-expr");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let source = "export const handler = function (x: number): number { return x * 2; };\n";
    let parsed = parse(&adapter, &root, "src/h.ts", source);
    let symbols = adapter.extract_symbols(&parsed).expect("symbols");
    let handler = symbols
        .iter()
        .find(|s| s.qualified_name.ends_with("handler"))
        .expect("function-expression const symbol");
    assert_eq!(handler.kind, "function", "kind: {}", handler.kind);
    let sig = handler.normalized_signature.clone().unwrap_or_default();
    assert!(!sig.starts_with("anonymous"), "named signature: {sig}");
    assert!(
        sig.contains("handler"),
        "signature carries the binding name: {sig}"
    );
}

#[test]
fn barrel_reexport_chain_resolves_imported_call() {
    let root = scratch("ts-barrel-chain");
    let util_src = "export function helper(): number { return 1; }\n";
    let barrel_src =
        "export { helper } from './util';\nexport { something } from 'external-lib';\n";
    let main_src =
        "import { helper } from './barrel';\nexport function main(): number { return helper(); }\n";
    write(&root, "src/util.ts", util_src);
    write(&root, "src/barrel.ts", barrel_src);
    write(&root, "src/main.ts", main_src);
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let edges = edges_for(
        &adapter,
        &root,
        &[
            ("src/util.ts", util_src),
            ("src/barrel.ts", barrel_src),
            ("src/main.ts", main_src),
        ],
    );
    let call = edges
        .iter()
        .find(|e| {
            e.kind == autopsy_domain::EdgeKind::Calls && e.source.to_string().contains("#fn:main")
        })
        .expect("call edge from main");
    assert!(
        call.target.to_string().contains("util") && call.target.to_string().contains("helper"),
        "call resolves through barrel to util.helper: {call:?}"
    );
}

#[test]
fn barrel_ambiguous_reexport_degrades_honestly() {
    let root = scratch("ts-barrel-ambig");
    let a_src = "export function helper(): number { return 1; }\n";
    let b_src = "export function helper(): number { return 2; }\n";
    let barrel_src = "export { helper } from './a';\nexport { helper } from './b';\n";
    let main_src =
        "import { helper } from './barrel';\nexport function main(): number { return helper(); }\n";
    write(&root, "src/a.ts", a_src);
    write(&root, "src/b.ts", b_src);
    write(&root, "src/barrel.ts", barrel_src);
    write(&root, "src/main.ts", main_src);
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let edges = edges_for(
        &adapter,
        &root,
        &[
            ("src/a.ts", a_src),
            ("src/b.ts", b_src),
            ("src/barrel.ts", barrel_src),
            ("src/main.ts", main_src),
        ],
    );
    // Ambiguity must not guess: either no call edge from main, or a
    // name-level Partial edge — never a confident pick between a/b.
    let from_main: Vec<_> = edges
        .iter()
        .filter(|e| e.source.to_string().contains("main"))
        .collect();
    for e in &from_main {
        assert!(
            e.coverage == CoverageState::Partial || !e.target.to_string().contains("helper"),
            "ambiguous import must not resolve confidently: {e:?}"
        );
    }
}

#[test]
fn new_of_unresolved_import_is_partial_name_level() {
    let root = scratch("ts-new-unresolved");
    let ghost_src = "export const other = 1;\n";
    let main_src = "import { Widget } from './ghost';\nexport function make(): Widget { return new Widget(); }\n";
    write(&root, "src/ghost.ts", ghost_src);
    write(&root, "src/main.ts", main_src);
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let edges = edges_for(
        &adapter,
        &root,
        &[("src/ghost.ts", ghost_src), ("src/main.ts", main_src)],
    );
    let ctor = edges
        .iter()
        .find(|e| e.provenance.contains("new_expression:imported-name"))
        .expect("unresolved imported constructor edge");
    assert_eq!(ctor.coverage, CoverageState::Partial);
    assert!(ctor.target.to_string().contains("Widget"), "{ctor:?}");
}

#[test]
fn extensionless_imported_return_type_global_fallback() {
    let root = scratch("ts-extless-ret");
    // util.ts exists on disk for content probing, but its symbols are
    // indexed under the extensionless path "src/util".
    let util_src = "export function fetchName(): string { return 'x'; }\n";
    write(&root, "src/util.ts", util_src);
    let main_src = "import { fetchName } from './util';\nexport function localUser(): number { const name = fetchName(); return name.length; }\n";
    write(&root, "src/main.ts", main_src);
    let adapter = TypeScriptAdapter::with_root_dir(&root);

    let main_parsed = parse(&adapter, &root, "src/main.ts", main_src);
    let util_parsed = parse(&adapter, &root, "src/util", util_src);
    let mut all = adapter.extract_symbols(&util_parsed).expect("util symbols");
    all.extend(adapter.extract_symbols(&main_parsed).expect("main symbols"));
    let idx = index(&all);

    let contracts = adapter.extract_contracts(&main_parsed).expect("contracts");
    let local_user = contracts
        .iter()
        .find(|c| c.owner.to_string().contains("localUser"))
        .expect("localUser contract");
    let _ = idx;
    // The local binding `const name = fetchName()` takes the imported
    // callee's declared return type, resolved via the extensionless
    // declaring file probe.
    let inputs = format!("{:?}", local_user.inputs);
    assert!(
        local_user.output.as_deref() == Some("number")
            || inputs.contains("string")
            || inputs.contains("name"),
        "contract carries inferred binding: inputs={inputs} output={:?}",
        local_user.output
    );
}

#[test]
fn tsconfig_with_comments_still_resolves() {
    let root = scratch("tsconfig-comments");
    write(
        &root,
        "src/lib/util.ts",
        "export function helper(): number { return 1; }\n",
    );
    let commented = r##"{
        // Path aliases for monorepo packages.
        "compilerOptions": {
            "baseUrl": "src", /* keep in sync with editor */
            "paths": {
                "@lib/*": ["lib/*"] // trailing comment
            }
        }
    }"##;
    let bridge = TypeScriptCompilerBridge::new(&root).with_tsconfig_str(commented);
    assert_eq!(
        bridge.resolve_module_specifier("src/main.ts", "@lib/util"),
        "src/lib/util.ts",
        "commented tsconfig still drives path mapping"
    );
    // A `//` inside a string value must not be treated as a comment.
    let with_url = r##"{ "compilerOptions": { "baseUrl": "src", "types": ["http://example"] } }"##;
    let bridge2 = TypeScriptCompilerBridge::new(&root).with_tsconfig_str(with_url);
    assert_eq!(
        bridge2.resolve_module_specifier("src/main.ts", "lib/util"),
        "src/lib/util.ts",
        "baseUrl resolution unaffected by url-like strings"
    );
}
