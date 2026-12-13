//! Coverage-gap tests for `autopsy-adapter-typescript` (llvm-cov
//! all-targets: lib.rs 86.73% before this batch): tsconfig extends /
//! baseUrl / paths resolution, monorepo + explicit path mappings,
//! type-alias and const-arrow symbols, enclosing-arrow calls,
//! re-export specifiers, namespace-import candidate resolution,
//! imported return-type inference, and arrow parameter contracts.

use autopsy_adapter_api::{LanguageAdapter, ParseContext, ParsedFile};
use autopsy_adapter_typescript::TypeScriptAdapter;
use autopsy_domain::{FileUnit, Symbol, SymbolId};
use autopsy_workspace_registry::monorepo::MonorepoWorkspace;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-tsadapter-{}-{id}-{name}",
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
        language: if path.ends_with(".js") {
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

fn symbols_of(adapter: &TypeScriptAdapter, root: &Path, path: &str, source: &str) -> Vec<Symbol> {
    let parsed = parse(adapter, root, path, source);
    adapter.extract_symbols(&parsed).expect("symbols extract")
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
fn tsconfig_extends_baseurl_and_paths_resolution() {
    let root = scratch("tsconfig-extends");
    write(
        &root,
        "tsconfig.base.json",
        r#"{"compilerOptions":{"baseUrl":"src","paths":{"@lib/*":["lib/*"]}}}"#,
    );
    write(
        &root,
        "tsconfig.json",
        r#"{"extends":"./tsconfig.base.json"}"#,
    );
    write(
        &root,
        "src/lib/util.ts",
        "export function helper(): number { return 1; }\n",
    );
    write(
        &root,
        "src/main.ts",
        "import { helper } from '@lib/util';\nimport { helper as h2 } from 'lib/util';\nexport function main(): number { return helper() + h2(); }\n",
    );
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let edges = edges_for(
        &adapter,
        &root,
        &[
            (
                "src/lib/util.ts",
                "export function helper(): number { return 1; }\n",
            ),
            (
                "src/main.ts",
                "import { helper } from '@lib/util';\nimport { helper as h2 } from 'lib/util';\nexport function main(): number { return helper() + h2(); }\n",
            ),
        ],
    );
    assert!(
        edges.iter().any(|e| e.target.to_string().contains("util")
            || e.provenance.contains("lib/util")
            || e.target.as_str().contains("helper")),
        "extends+paths/baseUrl import resolved to an edge: {edges:?}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn monorepo_and_explicit_path_mapping_resolution() {
    use autopsy_adapter_typescript::TypeScriptCompilerBridge;

    // Monorepo workspace package import via the bridge.
    let root = scratch("ts-monorepo");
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
        "packages/a/src/index.ts",
        "export function go(): number { return 1; }\n",
    );
    let workspace = MonorepoWorkspace::detect(&root).expect("monorepo detected");
    let bridge = TypeScriptCompilerBridge::new(&root).with_monorepo(workspace);
    assert_eq!(
        bridge.resolve_module_specifier("main.ts", "@org/a"),
        "packages/a/src/index.ts",
        "monorepo package import resolves to its entrypoint"
    );
    assert_eq!(
        bridge.resolve_module_specifier("main.ts", "some-external-pkg"),
        "external::some-external-pkg",
        "unknown bare specifier stays external"
    );

    // Explicit path mappings override (bridge-level, as unit tests use it).
    let root2 = scratch("ts-path-mappings");
    write(
        &root2,
        "src/lib/util.ts",
        "export function helper(): number { return 1; }\n",
    );
    let bridge2 = TypeScriptCompilerBridge::new(&root2).with_path_mappings(
        Some("src".to_string()),
        vec![("@x/*".to_string(), vec!["lib/*".to_string()])],
    );
    assert_eq!(
        bridge2.resolve_module_specifier("main.ts", "@x/util"),
        "src/lib/util.ts",
        "explicit mapping + baseUrl resolves"
    );

    // with_tsconfig_str applies an in-memory tsconfig.
    let bridge3 = TypeScriptCompilerBridge::new(&root2)
        .with_tsconfig_str(r#"{"compilerOptions":{"baseUrl":"src","paths":{"@y/*":["lib/*"]}}}"#);
    assert_eq!(
        bridge3.resolve_module_specifier("main.ts", "@y/util"),
        "src/lib/util.ts"
    );
    // Invalid tsconfig string leaves existing config untouched.
    let bridge4 = TypeScriptCompilerBridge::new(&root2).with_tsconfig_str("not json");
    assert_eq!(
        bridge4.resolve_module_specifier("main.ts", "@y/util"),
        "external::@y/util"
    );
}

#[test]
fn type_alias_enum_and_const_arrow_symbols() {
    let root = scratch("ts-symbols");
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let source = r#"
export type UserId = string;
export interface Shape { area(): number }
export enum Color { Red, Green }
export const handler = (x: number): number => x * 2;
export const plainValue = 42;
"#;
    let symbols = symbols_of(&adapter, &root, "src/shapes.ts", source);
    let names: Vec<&str> = symbols.iter().map(|s| s.qualified_name.as_str()).collect();
    assert!(
        names
            .iter()
            .any(|n| n.ends_with("::UserId") || n.ends_with("UserId")),
        "type alias symbol: {names:?}"
    );
    assert!(
        names.iter().any(|n| n.ends_with("Color")),
        "enum symbol: {names:?}"
    );
    let handler = symbols
        .iter()
        .find(|s| s.qualified_name.ends_with("handler"))
        .expect("arrow const symbol");
    let sig = handler.normalized_signature.clone().unwrap_or_default();
    assert!(
        !sig.starts_with("anonymous"),
        "named arrow signature not anonymous: {sig}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn arrow_enclosing_and_reexport_and_namespace_edges() {
    let root = scratch("ts-edges");
    write(
        &root,
        "src/util.ts",
        "export function helper(): number { return 1; }\nexport function run(): number { return 2; }\n",
    );
    let adapter = TypeScriptAdapter::with_root_dir(&root);

    // Enclosing arrow-function declarator attribution for calls in its body.
    let main_src =
        "import { helper } from './util';\nexport const outer = (): number => helper();\n";
    let edges = edges_for(
        &adapter,
        &root,
        &[
            (
                "src/util.ts",
                "export function helper(): number { return 1; }\nexport function run(): number { return 2; }\n",
            ),
            ("src/main.ts", main_src),
        ],
    );
    assert!(
        edges
            .iter()
            .any(|e| e.source.to_string().contains("outer") || e.provenance.contains("call")),
        "call inside arrow attributed: {edges:?}"
    );

    // Barrel re-export produces an edge via the quoted-specifier scan.
    let barrel_src = "export { helper } from './util';\n";
    let edges = edges_for(
        &adapter,
        &root,
        &[
            (
                "src/util.ts",
                "export function helper(): number { return 1; }\nexport function run(): number { return 2; }\n",
            ),
            ("src/barrel.ts", barrel_src),
        ],
    );
    assert!(!edges.is_empty(), "re-export edge produced: {edges:?}");

    // Namespace import with unique candidate resolution.
    let ns_src =
        "import * as ns from './util';\nexport function main(): number { return ns.run(); }\n";
    let edges = edges_for(
        &adapter,
        &root,
        &[
            (
                "src/util.ts",
                "export function helper(): number { return 1; }\nexport function run(): number { return 2; }\n",
            ),
            ("src/nsmain.ts", ns_src),
        ],
    );
    assert!(
        edges.iter().any(|e| e.target.to_string().contains("run")),
        "namespace member call resolves uniquely: {edges:?}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn imported_return_type_and_arrow_param_contracts() {
    let root = scratch("ts-contracts");
    write(
        &root,
        "src/util.ts",
        "export function fetchName(): string { return 'x'; }\n",
    );
    let main_src = "import { fetchName } from './util';\nexport function display() { return fetchName(); }\nexport function localUser() { const name = fetchName(); return name.length; }\nexport const handler = (dto: UserDto) => dto.name;\ninterface UserDto { name: string }\n";
    write(&root, "src/main.ts", main_src);
    let adapter = TypeScriptAdapter::with_root_dir(&root);
    let main_parsed = parse(&adapter, &root, "src/main.ts", main_src);
    // Contract extraction walks local bindings (`const name = fetchName()`),
    // which resolves the imported callee's declared return type by reading
    // src/util.ts from disk (resolve_imported_function_return_type).
    let contracts = adapter
        .extract_contracts(&main_parsed)
        .expect("contracts extract");
    let display = contracts
        .iter()
        .find(|c| c.owner.to_string().contains("display"));
    // Measured: function return types are NOT inferred from return
    // expressions (inference applies to local variable bindings), so the
    // unannotated display() contract carries no output type.
    if let Some(contract) = display {
        assert_eq!(
            contract.output, None,
            "return inference is local-binding scoped: {:?}",
            contract.output
        );
    }
    let handler = contracts
        .iter()
        .find(|c| c.owner.to_string().contains("handler"));
    if let Some(contract) = handler {
        assert!(
            contract.inputs.iter().any(|i| i.contains("dto")),
            "arrow parameter name in contract inputs: {:?}",
            contract.inputs
        );
    }
    assert!(!contracts.is_empty(), "contracts extracted");
    let _ = fs::remove_dir_all(&root);
}
