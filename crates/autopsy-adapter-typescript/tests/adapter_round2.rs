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
    // util.ts exists on disk (for the extensionless content probe), but
    // its symbols are indexed under the extensionless path "src/util", so
    // the prefixed lookup misses and resolution must fall back to the
    // unique global match, then probe "src/util" + ".ts" on disk. The
    // inferred receiver type (UserService) makes svc.greet() resolve.
    let root = scratch("ts-extless-ret");
    let util_src = "export class UserService {\n  greet(): string { return \"hi\"; }\n}\nexport function makeService(): UserService { return new UserService(); }\n";
    write(&root, "src/util.ts", util_src);
    let main_src = "import { makeService } from './util';\nexport function main(): string { const svc = makeService(); return svc.greet(); }\n";
    write(&root, "src/main.ts", main_src);
    let adapter = TypeScriptAdapter::with_root_dir(&root);

    let edges = edges_for(
        &adapter,
        &root,
        &[("src/util", util_src), ("src/main.ts", main_src)],
    );
    let greet = edges
        .iter()
        .find(|e| {
            e.kind == autopsy_domain::EdgeKind::Calls && e.target.to_string().contains("greet")
        })
        .expect("greet() call edge exists");
    assert!(
        greet.target.to_string().contains("#method:")
            || greet.target.to_string().contains("UserService"),
        "receiver type inferred via imported return type: {greet:?}"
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

#[test]
fn tsconfig_extends_without_extension_loads_parent() {
    // `extends: "./base"` (no .json suffix) must still load base.json.
    let root = scratch("tsconfig-extends-noext");
    write(
        &root,
        "src/lib/util.ts",
        "export function helper(): number { return 1; }\n",
    );
    write(
        &root,
        "tsconfig.json",
        r##"{ "extends": "./base", "compilerOptions": {} }"##,
    );
    write(
        &root,
        "base.json",
        r##"{ "compilerOptions": { "baseUrl": "src", "paths": { "@lib/*": ["lib/*"] } } }"##,
    );
    let bridge = TypeScriptCompilerBridge::new(&root);
    assert_eq!(
        bridge.resolve_module_specifier("src/main.ts", "@lib/util"),
        "src/lib/util.ts",
        "extensionless extends loads the parent config"
    );
}

#[test]
fn tsconfig_extends_cycle_terminates_and_child_wins() {
    let root = scratch("tsconfig-cycle");
    write(
        &root,
        "src/lib/util.ts",
        "export function helper(): number { return 1; }\n",
    );
    write(
        &root,
        "tsconfig.json",
        r##"{ "extends": "./loop.json", "compilerOptions": { "baseUrl": "src", "paths": { "@lib/*": ["lib/*"] } } }"##,
    );
    write(
        &root,
        "loop.json",
        r##"{ "extends": "./tsconfig.json", "compilerOptions": {} }"##,
    );
    let bridge = TypeScriptCompilerBridge::new(&root);
    assert_eq!(
        bridge.resolve_module_specifier("src/main.ts", "@lib/util"),
        "src/lib/util.ts",
        "cyclic extends terminates via visited-set; child mapping wins"
    );
}

#[test]
fn tsconfig_deep_extends_chain_is_capped() {
    // Chain deeper than the loader cap (depth > 4): mappings living
    // only in the deepest ancestor must NOT take effect.
    let root = scratch("tsconfig-deep");
    write(
        &root,
        "src/lib/util.ts",
        "export function helper(): number { return 1; }\n",
    );
    write(
        &root,
        "tsconfig.json",
        r##"{ "extends": "./c1.json", "compilerOptions": {} }"##,
    );
    for i in 1..6 {
        write(
            &root,
            &format!("c{i}.json"),
            &format!(
                r##"{{ "extends": "./c{}.json", "compilerOptions": {{}} }}"##,
                i + 1
            ),
        );
    }
    write(
        &root,
        "c6.json",
        r##"{ "compilerOptions": { "baseUrl": "src", "paths": { "@lib/*": ["lib/*"] } } }"##,
    );
    let bridge = TypeScriptCompilerBridge::new(&root);
    assert_ne!(
        bridge.resolve_module_specifier("src/main.ts", "@lib/util"),
        "src/lib/util.ts",
        "deep ancestor beyond depth cap is not consulted"
    );
}

#[test]
fn tsconfig_paths_string_form_and_nonstring_targets() {
    let root = scratch("tsconfig-paths-forms");
    write(
        &root,
        "src/lib/util.ts",
        "export function helper(): number { return 1; }\n",
    );
    // Bare-string target form (lenient parser): still a mapping.
    let bridge = TypeScriptCompilerBridge::new(&root).with_tsconfig_str(
        r##"{ "compilerOptions": { "baseUrl": "src", "paths": { "@lib/*": "lib/*" } } }"##,
    );
    assert_eq!(
        bridge.resolve_module_specifier("src/main.ts", "@lib/util"),
        "src/lib/util.ts",
        "string-form paths target resolves"
    );
    // Array of non-strings: no usable targets, mapping skipped.
    let bridge2 = TypeScriptCompilerBridge::new(&root).with_tsconfig_str(
        r##"{ "compilerOptions": { "baseUrl": "src", "paths": { "@lib/*": [42, null] } } }"##,
    );
    assert_ne!(
        bridge2.resolve_module_specifier("src/main.ts", "@lib/util"),
        "src/lib/util.ts",
        "non-string targets yield no mapping"
    );
}

#[test]
fn tsconfig_path_targets_normalise_dots() {
    // "./" and "../" segments inside baseUrl-joined targets are
    // normalised away (CurDir skip + ParentDir pop).
    let root = scratch("tsconfig-dots");
    write(
        &root,
        "src/lib/util.ts",
        "export function helper(): number { return 1; }\n",
    );
    let bridge = TypeScriptCompilerBridge::new(&root).with_tsconfig_str(
        r##"{ "compilerOptions": { "baseUrl": "src/nested", "paths": { "@lib/*": ["../lib/*"] } } }"##,
    );
    assert_eq!(
        bridge.resolve_module_specifier("src/main.ts", "@lib/util"),
        "src/lib/util.ts",
        "parent-dir segment in target pops correctly"
    );
    let bridge2 = TypeScriptCompilerBridge::new(&root).with_tsconfig_str(
        r##"{ "compilerOptions": { "baseUrl": "src", "paths": { "@lib/*": ["./lib/*"] } } }"##,
    );
    assert_eq!(
        bridge2.resolve_module_specifier("src/main.ts", "@lib/util"),
        "src/lib/util.ts",
        "cur-dir segment in target is dropped"
    );
}

#[test]
fn resolver_branch_coverage() {
    let root = scratch("resolver-branches");
    write(
        &root,
        "util.ts",
        "export function helper(): number { return 1; }\n",
    );
    write(
        &root,
        "src/lib/exact.ts",
        "export function exact(): number { return 1; }\n",
    );
    write(
        &root,
        "src/lib/util.tsx",
        "export function helper(): number { return 1; }\n",
    );

    // Importing file at the repo root: the joined "./util" keeps a
    // leading CurDir component that normalisation must drop.
    let plain = TypeScriptCompilerBridge::new(&root);
    assert_eq!(
        plain.resolve_module_specifier("main.ts", "./util"),
        "util.ts"
    );

    // Absolute importing path: Prefix/RootDir components hit the
    // catch-all arm of the component normaliser.
    let abs = plain.resolve_module_specifier("C:/proj/src/main.ts", "./util");
    assert!(
        abs.ends_with("util.ts"),
        "absolute importing path resolves: {abs}"
    );

    // Wildcard pattern whose target has NO trailing '*': the target is
    // used verbatim for every match.
    let b2 = TypeScriptCompilerBridge::new(&root).with_tsconfig_str(
        r##"{ "compilerOptions": { "baseUrl": "src", "paths": { "@lib/*": ["lib/exact"] } } }"##,
    );
    assert_eq!(
        b2.resolve_module_specifier("src/main.ts", "@lib/anything"),
        "src/lib/exact.ts"
    );

    // No baseUrl configured: target used as-is from the root.
    let b3 = TypeScriptCompilerBridge::new(&root)
        .with_tsconfig_str(r##"{ "compilerOptions": { "paths": { "@lib/*": ["src/lib/*"] } } }"##);
    assert_eq!(
        b3.resolve_module_specifier("src/main.ts", "@lib/exact"),
        "src/lib/exact.ts"
    );

    // Exact (non-wildcard) pattern match.
    let b4 = TypeScriptCompilerBridge::new(&root).with_tsconfig_str(
        r##"{ "compilerOptions": { "baseUrl": "src", "paths": { "@lib": ["lib/exact"] } } }"##,
    );
    assert_eq!(
        b4.resolve_module_specifier("src/main.ts", "@lib"),
        "src/lib/exact.ts"
    );

    // baseUrl-only resolution probing past .ts to .tsx.
    let b5 = TypeScriptCompilerBridge::new(&root)
        .with_tsconfig_str(r##"{ "compilerOptions": { "baseUrl": "src" } }"##);
    assert_eq!(
        b5.resolve_module_specifier("src/main.ts", "lib/util"),
        "src/lib/util.tsx"
    );
}

#[test]
fn extract_without_source_content_reads_from_disk_and_empty_is_empty() {
    // ParsedFile without source_content: extraction re-reads the file
    // from disk. With empty content both extractors return empty.
    let root = scratch("extract-fallback");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let src = "export function helper(): number { return helper2(); }\nfunction helper2(): number { return 1; }\n";
    write(&root, "src/util.ts", src);
    let mut parsed = parse(&adapter, &root, "src/util.ts", src);
    parsed.source_content = None;
    parsed.file.path = root
        .join("src/util.ts")
        .to_string_lossy()
        .replace('\\', "/");
    let symbols = adapter
        .extract_symbols(&parsed)
        .expect("symbols read from disk");
    assert!(
        symbols.iter().any(|s| s.qualified_name.contains("helper")),
        "disk fallback symbol: {symbols:?}"
    );
    let edges = adapter
        .extract_edges(&parsed, &BTreeMap::new())
        .expect("edges read from disk");
    assert!(!edges.is_empty(), "disk fallback produced edges");

    parsed.source_content = Some(String::new());
    assert!(
        adapter
            .extract_symbols(&parsed)
            .expect("empty symbols")
            .is_empty(),
        "empty content yields no symbols"
    );
    assert!(
        adapter
            .extract_edges(&parsed, &BTreeMap::new())
            .expect("empty edges")
            .is_empty(),
        "empty content yields no edges"
    );
}

fn calls_of<'a>(edges: &'a [autopsy_domain::Edge], needle: &str) -> Vec<&'a autopsy_domain::Edge> {
    edges
        .iter()
        .filter(|e| {
            e.kind == autopsy_domain::EdgeKind::Calls && e.target.to_string().contains(needle)
        })
        .collect()
}

#[test]
fn enclosing_function_and_arrow_are_edge_sources() {
    let root = scratch("enclosing-source");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let src = "export function helper(): number { return 1; }\nexport function caller(): number { return helper(); }\nexport const arrowCaller = (): number => helper();\n";
    write(&root, "src/util.ts", src);
    let edges = edges_for(&adapter, &root, &[("src/util.ts", src)]);
    let from_caller = calls_of(&edges, "helper");
    assert!(
        from_caller
            .iter()
            .any(|e| e.source.to_string().contains("caller")),
        "function_declaration enclosing source: {from_caller:?}"
    );
    assert!(
        from_caller
            .iter()
            .any(|e| e.source.to_string().contains("arrowCaller")),
        "arrow declarator enclosing source: {from_caller:?}"
    );
}

#[test]
fn unresolved_call_shapes_emit_no_edge() {
    let root = scratch("unresolved-shapes");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let src = "export class A {\n  #hidden(): number { return 1; }\n  m1(): number { return this.missing(); }\n  m2(): number { return this.#hidden(); }\n  b = { c(): number { return 1; } };\n  m3(): number { return this.b.c(); }\n}\nconst ns = { inner: { go(): number { return 1; } } };\nexport function main(): number { return ns.inner.go(); }\nexport function make(): unknown { return new Ghost(); }\nconst fsx = [(): number => 1];\nexport function viaSubscript(): number { return fsx[0](); }\n";
    write(&root, "src/shapes.ts", src);
    let edges = edges_for(&adapter, &root, &[("src/shapes.ts", src)]);
    for needle in ["missing", "hidden", "Ghost"] {
        let hits = calls_of(&edges, needle);
        assert!(
            hits.is_empty(),
            "no call edge for unresolved `{needle}`: {hits:?}"
        );
    }
    let subscript = calls_of(&edges, "fsx");
    assert!(
        subscript.is_empty(),
        "subscript call emits no edge: {subscript:?}"
    );
}

#[test]
fn typed_receiver_same_file_with_empty_index() {
    // Annotated parameter receiver: Svc resolves locally; with an
    // EMPTY symbol index the method is known only via file_symbols.
    let root = scratch("typed-receiver");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let src = "export class Svc {\n  greet(): number { return 1; }\n}\nexport function main(svc: Svc): number { return svc.greet(); }\nexport function bad(svc: Svc): number { return svc.nope(); }\n";
    write(&root, "src/svc.ts", src);
    let parsed = parse(&adapter, &root, "src/svc.ts", src);
    let edges = adapter
        .extract_edges(&parsed, &BTreeMap::new())
        .expect("edges with empty index");
    let greet = calls_of(&edges, "greet");
    assert_eq!(greet.len(), 1, "typed receiver resolves greet: {edges:?}");
    let nope = calls_of(&edges, "nope");
    assert!(
        nope.is_empty(),
        "unknown typed method emits no edge: {nope:?}"
    );
}

#[test]
fn barrel_chain_beyond_eight_hops_terminates() {
    // b1 -> b2 -> ... -> b10 -> util. Traversal must stop at the hop
    // bound instead of walking the whole chain forever; the call edge
    // is still emitted (name-level) and nothing hangs.
    let root = scratch("barrel-long-chain");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let util_src = "export function helper(): number { return 1; }\n";
    write(&root, "src/util.ts", util_src);
    let mut files: Vec<(String, String)> = vec![("src/util.ts".to_string(), util_src.to_string())];
    write(&root, "src/b10.ts", "export { helper } from './util';\n");
    files.push((
        "src/b10.ts".to_string(),
        "export { helper } from './util';\n".to_string(),
    ));
    for i in (1..10).rev() {
        let src = format!("export {{ helper }} from './b{}';\n", i + 1);
        write(&root, &format!("src/b{i}.ts"), &src);
        files.push((format!("src/b{i}.ts"), src));
    }
    let main_src =
        "import { helper } from './b1';\nexport function main(): number { return helper(); }\n";
    write(&root, "src/main.ts", main_src);
    files.push(("src/main.ts".to_string(), main_src.to_string()));
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(p, s)| (p.as_str(), s.as_str()))
        .collect();
    let edges = edges_for(&adapter, &root, &refs);
    let call = calls_of(&edges, "helper");
    assert!(
        !call.is_empty(),
        "long barrel chain still yields a helper call edge: {edges:?}"
    );
}

#[test]
fn typed_field_and_ctor_param_property_receivers() {
    // `private svc: Svc;` field + `constructor(private svc: Svc)` param
    // property both register field types for this.svc.greet().
    let root = scratch("typed-fields");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let src = "export class Svc {\n  greet(): number { return 1; }\n}\nexport class Ctrl {\n  private svc: Svc;\n  run(): number { return this.svc.greet(); }\n}\nexport class Ctrl2 {\n  constructor(private svc: Svc) {}\n  run(): number { return this.svc.greet(); }\n}\n";
    write(&root, "src/ctrl.ts", src);
    let edges = edges_for(&adapter, &root, &[("src/ctrl.ts", src)]);
    let greet = calls_of(&edges, "greet");
    assert!(
        greet.iter().any(|e| e.source.to_string().contains("Ctrl")),
        "this.svc.greet() resolves via field types: {greet:?}"
    );
}

#[test]
fn arrow_typed_and_rest_params_receiver() {
    // Measured limitation (collect_receiver_types_inner records arrow
    // params under the ENCLOSING function scope key, "" at module
    // level, while emission looks up the arrow's own key): typed
    // arrow-param receivers stay unresolved today. The walk still
    // exercises the rest-param skip and typed-param recording arms;
    // encode the honest outcome rather than a fake resolution.
    let root = scratch("arrow-typed-params");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let src = "export class Svc {\n  greet(): number { return 1; }\n}\nexport const run = (svc: Svc, ...rest: Svc[]): number => svc.greet();\n";
    write(&root, "src/arrow.ts", src);
    let parsed = parse(&adapter, &root, "src/arrow.ts", src);
    let symbols = adapter.extract_symbols(&parsed).expect("symbols");
    assert!(
        symbols.iter().any(|s| s.qualified_name.contains("run")),
        "arrow const symbol exists: {symbols:?}"
    );
    let edges = edges_for(&adapter, &root, &[("src/arrow.ts", src)]);
    let greet = calls_of(&edges, "greet");
    assert!(
        greet.is_empty(),
        "arrow typed-param receiver unresolved (documented): {greet:?}"
    );
}

#[test]
fn block_scoped_declarator_is_internal_not_public() {
    // A declarator inside a block: visibility walk hits a
    // non-boundary parent and breaks to Internal.
    let root = scratch("block-declarator");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let src = "export function outer(): void {}\nif (true) {\n  const g = (): number => 1;\n}\n";
    write(&root, "src/block.ts", src);
    let parsed = parse(&adapter, &root, "src/block.ts", src);
    let symbols = adapter.extract_symbols(&parsed).expect("symbols");
    let g = symbols
        .iter()
        .find(|s| s.qualified_name.ends_with("g"))
        .expect("block declarator symbol");
    assert_eq!(
        g.visibility,
        autopsy_domain::Visibility::Internal,
        "block declarator: {g:?}"
    );
}

#[test]
fn imported_and_global_class_typed_receivers() {
    // Tier 2: imported class binding. Tier 3: unique global class.
    let root = scratch("class-tiers");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let svc_src = "export class Svc {\n  greet(): number { return 1; }\n}\n";
    let main_src = "import { Svc } from './svc';\nexport function main(svc: Svc): number { return svc.greet(); }\n";
    let other_src = "export function other(svc: Svc): number { return svc.greet(); }\n";
    write(&root, "src/svc.ts", svc_src);
    write(&root, "src/main.ts", main_src);
    write(&root, "src/other.ts", other_src);
    let edges = edges_for(
        &adapter,
        &root,
        &[
            ("src/svc.ts", svc_src),
            ("src/main.ts", main_src),
            ("src/other.ts", other_src),
        ],
    );
    let greet = calls_of(&edges, "greet");
    assert!(
        greet.iter().any(|e| e.source.to_string().contains("main")),
        "imported-class typed receiver: {greet:?}"
    );
    assert!(
        greet.iter().any(|e| e.source.to_string().contains("other")),
        "global-unique class typed receiver: {greet:?}"
    );
}

#[test]
fn module_level_typed_binding_call() {
    // Top-level `const svc: Svc = new Svc(); svc.greet();` — receiver
    // locals keyed by the empty enclosing-fn key.
    let root = scratch("module-level-binding");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let src = "export class Svc {\n  greet(): number { return 1; }\n}\nconst svc: Svc = new Svc();\nexport const answer: number = svc.greet();\n";
    write(&root, "src/top.ts", src);
    let edges = edges_for(&adapter, &root, &[("src/top.ts", src)]);
    let greet = calls_of(&edges, "greet");
    assert!(
        !greet.is_empty(),
        "module-level typed binding greet() edge: {edges:?}"
    );
}

#[test]
fn single_param_arrow_without_parens_symbol() {
    let root = scratch("arrow-noparens");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let src = "export const id = (x: number): number => x;\n";
    write(&root, "src/id.ts", src);
    let parsed = parse(&adapter, &root, "src/id.ts", src);
    let symbols = adapter.extract_symbols(&parsed).expect("symbols");
    assert!(
        symbols
            .iter()
            .any(|s| s.qualified_name.contains("id") && s.kind == "function"),
        "arrow const symbol: {symbols:?}"
    );
}

#[test]
fn arrow_const_declared_return_type_flows_to_receiver() {
    // `export const makeSvc = (): Svc => ...` registers a declared
    // return for the const-arrow, so `const svc = makeSvc()` types svc.
    let root = scratch("arrow-returns");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let util_src = "export class Svc {\n  greet(): number { return 1; }\n}\nexport const makeSvc = (): Svc => new Svc();\n";
    let main_src = "import { makeSvc } from './util';\nexport function main(): number { const svc = makeSvc(); return svc.greet(); }\n";
    write(&root, "src/util.ts", util_src);
    write(&root, "src/main.ts", main_src);
    let edges = edges_for(
        &adapter,
        &root,
        &[("src/util.ts", util_src), ("src/main.ts", main_src)],
    );
    let greet = calls_of(&edges, "greet");
    assert!(
        !greet.is_empty(),
        "arrow-const return type resolves receiver: {greet:?}"
    );
}

#[test]
fn phantom_declaring_file_return_resolution_is_none() {
    // makeService indexed under src/phantom.ts, but that file does not
    // exist on disk: read_file_content returns None and the receiver
    // stays unresolved (no panic, no fabricated type).
    let root = scratch("phantom-return");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let phantom_src = "export class Svc {\n  greet(): number { return 1; }\n}\nexport function makeService(): Svc { return new Svc(); }\n";
    let main_src = "import { makeService } from './phantom';\nexport function main(): string { const svc = makeService(); return svc.greet(); }\n";
    write(&root, "src/main.ts", main_src);
    // NOTE: src/phantom.ts intentionally NOT written.
    let edges = edges_for(
        &adapter,
        &root,
        &[("src/phantom.ts", phantom_src), ("src/main.ts", main_src)],
    );
    let greet = calls_of(&edges, "greet");
    assert!(
        greet.is_empty(),
        "phantom declaring file leaves receiver unresolved: {greet:?}"
    );
}

#[test]
fn external_and_ambiguous_imported_returns_are_none() {
    // External module: return-type resolution exits at the external
    // guard; the debounce call itself is still a name-level edge.
    // Ambiguous global: two makeSvc symbols, prefix miss -> None.
    let root = scratch("external-ambiguous");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let a_src = "export class Ka {\n  greet(): number { return 1; }\n}\nexport function makeSvc(): Ka { return new Ka(); }\n";
    let b_src = "export class Kb {\n  greet(): number { return 2; }\n}\nexport function makeSvc(): Kb { return new Kb(); }\n";
    let main_src = "import { debounce } from 'lodash-es';\nimport { makeSvc } from './nowhere/x';\nexport function main(): number {\n  const d = debounce((): number => 1);\n  const svc = makeSvc();\n  return svc.greet();\n}\n";
    write(&root, "src/a.ts", a_src);
    write(&root, "src/b.ts", b_src);
    write(&root, "src/main.ts", main_src);
    let edges = edges_for(
        &adapter,
        &root,
        &[
            ("src/a.ts", a_src),
            ("src/b.ts", b_src),
            ("src/main.ts", main_src),
        ],
    );
    let debounce = calls_of(&edges, "debounce");
    assert!(
        !debounce.is_empty(),
        "external call still emitted name-level: {edges:?}"
    );
    let greet = calls_of(&edges, "greet");
    assert!(
        greet.is_empty(),
        "ambiguous global return type stays unresolved: {greet:?}"
    );
}

#[test]
fn index_barrel_ambiguity_falls_back_to_directory_prefix() {
    // lib/index.ts re-exports helper from two shared modules (chain
    // candidates = 2, ambiguous) — the directory-prefix fallback finds
    // the single helper declared under src/lib/ itself.
    let root = scratch("index-dir-fallback");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let a_src = "export function helper(): number { return 1; }\n";
    let b_src = "export function helper(): number { return 2; }\n";
    let local_src = "export function helper(): number { return 3; }\n";
    let index_src =
        "export { helper } from '../shared/a';\nexport { helper } from '../shared/b';\n";
    let main_src =
        "import { helper } from './lib';\nexport function main(): number { return helper(); }\n";
    write(&root, "src/shared/a.ts", a_src);
    write(&root, "src/shared/b.ts", b_src);
    write(&root, "src/lib/local.ts", local_src);
    write(&root, "src/lib/index.ts", index_src);
    write(&root, "src/main.ts", main_src);
    let edges = edges_for(
        &adapter,
        &root,
        &[
            ("src/shared/a.ts", a_src),
            ("src/shared/b.ts", b_src),
            ("src/lib/local.ts", local_src),
            ("src/lib/index.ts", index_src),
            ("src/main.ts", main_src),
        ],
    );
    let call = calls_of(&edges, "helper");
    assert!(
        call.iter()
            .any(|e| e.target.to_string().contains("src/lib/local")),
        "dir-prefix fallback resolves to src/lib local helper: {call:?}"
    );
}

#[test]
fn identical_signature_overloads_order_by_range() {
    // Two overloads with byte-identical signatures: the disambiguation
    // sort must fall through to the range tie-break.
    let root = scratch("overload-identical");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let src = "export function f(a: string): void;\nexport function f(a: string): void;\nexport function f(a: unknown): void {}\n";
    write(&root, "src/f.ts", src);
    let parsed = parse(&adapter, &root, "src/f.ts", src);
    let symbols = adapter.extract_symbols(&parsed).expect("symbols");
    let fns: Vec<_> = symbols
        .iter()
        .filter(|s| s.qualified_name.contains("f"))
        .collect();
    assert_eq!(fns.len(), 3, "two overloads + implementation: {symbols:?}");
    let mut ids: Vec<(u32, String)> = fns
        .iter()
        .map(|s| {
            (
                s.range.as_ref().map(|r| r.start_line).unwrap_or(0),
                s.stable_id.to_string(),
            )
        })
        .collect();
    ids.sort();
    // Measured ranking: signature sort, then range tie-break; the
    // earliest identical-signature overload keeps the base stable id
    // and later signatures get :overload:<rank> suffixes.
    assert_eq!(
        ids[0].1, "src/f.ts#fn:f",
        "earliest overload keeps base id: {ids:?}"
    );
    assert!(
        ids[1].1.contains(":overload:"),
        "later overload suffixed: {ids:?}"
    );
}

#[test]
fn default_import_binding_resolves_calls() {
    // `import helper from './util'` (no braces): the import clause's
    // bare identifier child is the local binding.
    let root = scratch("default-import");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let util_src = "export default function helper(): number { return 1; }\n";
    let main_src =
        "import helper from './util';\nexport function main(): number { return helper(); }\n";
    write(&root, "src/util.ts", util_src);
    write(&root, "src/main.ts", main_src);
    let edges = edges_for(
        &adapter,
        &root,
        &[("src/util.ts", util_src), ("src/main.ts", main_src)],
    );
    let call = edges
        .iter()
        .find(|e| e.kind == autopsy_domain::EdgeKind::Calls)
        .expect("default-imported call edge exists");
    assert!(
        call.target.to_string().contains("helper"),
        "default import resolves to helper: {call:?}"
    );
}

#[test]
fn named_function_expression_const_symbol() {
    // `const f = function g() {}`: signature does not start with
    // "anonymous", exercising the keep-signature branch.
    let root = scratch("named-fn-expr");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let src = "export const f = function g(): number { return 1; };\n";
    write(&root, "src/f.ts", src);
    let parsed = parse(&adapter, &root, "src/f.ts", src);
    let symbols = adapter.extract_symbols(&parsed).expect("symbols");
    assert!(
        symbols
            .iter()
            .any(|s| s.qualified_name.contains("f") && s.kind == "function"),
        "const function-expression symbol: {symbols:?}"
    );
}

#[test]
fn contracts_disk_fallback_and_empty_content() {
    let root = scratch("contracts-fallback");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let src = "export function helper(x: number): number { return x; }\n";
    write(&root, "src/util.ts", src);
    let mut parsed = parse(&adapter, &root, "src/util.ts", src);
    parsed.source_content = None;
    parsed.file.path = root
        .join("src/util.ts")
        .to_string_lossy()
        .replace('\\', "/");
    let contracts = adapter
        .extract_contracts(&parsed)
        .expect("contracts read from disk");
    assert!(
        contracts
            .iter()
            .any(|c| c.owner.to_string().contains("helper")),
        "disk fallback contract for helper: {contracts:?}"
    );

    parsed.source_content = Some(String::new());
    let contracts = adapter.extract_contracts(&parsed).expect("empty contracts");
    assert!(contracts.is_empty(), "empty content yields no contracts");
}

#[test]
fn barrel_with_unterminated_reexport_quote_does_not_panic() {
    // The barrel chain scan extracts specifiers line-by-line; an
    // unterminated quote yields no specifier (None arm) and resolution
    // degrades instead of panicking or hanging.
    let root = scratch("barrel-unterminated");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let util_src = "export function helper(): number { return 1; }\n";
    let barrel_src = "export { helper } from './util;\n";
    let main_src =
        "import { helper } from './barrel';\nexport function main(): number { return helper(); }\n";
    write(&root, "src/util.ts", util_src);
    write(&root, "src/barrel.ts", barrel_src);
    write(&root, "src/main.ts", main_src);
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
        .find(|e| e.kind == autopsy_domain::EdgeKind::Calls)
        .expect("call edge produced despite unterminated barrel line");
    assert!(
        call.target.to_string().contains("helper"),
        "call still names helper: {call:?}"
    );
}

#[test]
fn tsx_file_parses_with_jsx_grammar() {
    let root = scratch("tsx-parse");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let src = "export function Badge(): string {\n  return '<span>hi</span>';\n}\n";
    write(&root, "src/Badge.tsx", src);
    let parsed = parse(&adapter, &root, "src/Badge.tsx", src);
    let symbols = adapter.extract_symbols(&parsed).expect("tsx symbols");
    assert!(
        symbols.iter().any(|s| s.qualified_name.contains("Badge")),
        "tsx symbol extracted: {symbols:?}"
    );
}

#[test]
fn default_adapter_has_typescript_identity() {
    let adapter = TypeScriptAdapter::default();
    assert_eq!(adapter.language_id(), "typescript");
    assert!(!adapter.version().is_empty());
}

#[test]
fn tsconfig_malformed_json_falls_back_to_relative_resolution() {
    let root = scratch("tsconfig-malformed");
    write(
        &root,
        "src/util.ts",
        "export function helper(): number { return 1; }\n",
    );
    let bridge = TypeScriptCompilerBridge::new(&root).with_tsconfig_str("{ not json");
    assert_eq!(
        bridge.resolve_module_specifier("src/main.ts", "./util"),
        "src/util.ts",
        "malformed tsconfig leaves relative resolution intact"
    );
}
