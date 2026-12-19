//! autopsy-adapter-c: Production-grade C language adapter.
//!
//! Tree-sitter bootstrap, `#include` resolution bridge, stable symbol
//! identification via `autopsy-symbols` (identity/shape split), typed
//! multigraph edge extraction (contains, imports, name-level call edges),
//! normalized contract extraction, and honest coverage classification for
//! C's own escape hatches (dynamic loading via `dlopen`/`dlsym`,
//! function-pointer calls, inline assembly, generated code) — never
//! collapsing dynamic to verified (FR-014, FR-030).
//!
//! Honest scope notes captured in `AdapterCapabilities::unsupported_constructs`:
//! C has no type-driven call resolution at this layer; calls through
//! function pointers and any call that does not uniquely match a declared
//! function are recorded as name-level (`Partial`) edges only.

use autopsy_adapter_api::{
    AdapterCapabilities, AdapterError, DynamicConstruct, DynamicConstructKind, LanguageAdapter,
    ParseContext, ParseDiagnostic, ParsedFile,
};
use autopsy_domain::{
    Contract, CoverageState, Edge, EdgeKind, FileUnit, Severity, SourceLocation, Symbol, SymbolId,
    Visibility,
};
use autopsy_symbols::{SymbolKind, overload_id, qualified_name, stable_symbol_id};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use tree_sitter::{Node, Parser, Tree};

pub const ADAPTER_VERSION: &str = "0.0.1";
pub const LANGUAGE_ID: &str = "c";

/// Include bridge resolving `#include` directives to repository-relative paths.
///
/// Quoted includes (`"header.h"`) probe the including file's directory first,
/// then the repository root; angle includes (`<header.h>`) probe the
/// repository root. When neither probe hits, a deterministic suffix search
/// over the repository tree returns the lexicographically-first file whose
/// path ends with the include name. Unresolved includes degrade to a
/// `symbol::` name edge with `Partial` coverage (mirroring the Go adapter).
#[derive(Debug, Clone, Default)]
pub struct CBridge {
    pub root_dir: PathBuf,
}

impl CBridge {
    pub fn new(root_dir: impl Into<PathBuf>) -> Self {
        Self {
            root_dir: root_dir.into(),
        }
    }

    fn slash(path: &Path) -> String {
        path.to_string_lossy().replace('\\', "/")
    }

    /// Resolves an `#include` name to a repository-relative file path.
    pub fn resolve_include(
        &self,
        including_file: &str,
        name: &str,
        quoted: bool,
    ) -> Option<String> {
        let name = name
            .trim()
            .trim_matches('"')
            .trim_matches('<')
            .trim_matches('>');
        if name.is_empty() {
            return None;
        }
        let name_slash = name.replace('\\', "/");
        let mut probes: Vec<String> = Vec::new();
        if quoted
            && let Some(parent) = Path::new(including_file).parent()
            && !parent.as_os_str().is_empty()
        {
            probes.push(Self::slash(&parent.join(&name_slash)));
        }
        probes.push(name_slash.clone());
        for rel in &probes {
            if self.root_dir.join(rel).is_file() {
                return Some(rel.clone());
            }
        }
        self.suffix_search(&name_slash)
    }

    /// Lexicographically-first repository file whose path ends with `name`.
    /// Deterministic by construction; traversal never follows symlinks and
    /// skips VCS/build/vendor directories.
    fn suffix_search(&self, name: &str) -> Option<String> {
        let root = &self.root_dir;
        if !root.is_dir() {
            return None;
        }
        const MAX_VISITED: usize = 50_000;
        let mut candidates: Vec<String> = Vec::new();
        let mut stack: Vec<PathBuf> = vec![root.clone()];
        let mut visited = 0usize;
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut paths: Vec<_> = entries.filter_map(Result::ok).collect();
            paths.sort_by_key(|e| e.file_name());
            for entry in paths {
                visited += 1;
                if visited > MAX_VISITED {
                    break;
                }
                let Ok(ft) = entry.file_type() else {
                    continue;
                };
                let path = entry.path();
                if ft.is_dir() {
                    let dir_name = entry.file_name().to_string_lossy().to_string();
                    if matches!(
                        dir_name.as_str(),
                        ".git" | "target" | "node_modules" | ".autopsy"
                    ) || dir_name.starts_with('.')
                    {
                        continue;
                    }
                    stack.push(path);
                } else if ft.is_file() {
                    let slash_path = Self::slash(&path);
                    if slash_path == name || slash_path.ends_with(&format!("/{name}")) {
                        let rel = path.strip_prefix(root).unwrap_or(&path);
                        candidates.push(Self::slash(rel));
                    }
                }
            }
            if visited > MAX_VISITED {
                break;
            }
        }
        candidates.sort();
        candidates.dedup();
        candidates.into_iter().next()
    }
}

/// The C adapter.
#[derive(Debug, Clone)]
pub struct CAdapter {
    capabilities: AdapterCapabilities,
    module_bridge: CBridge,
}

impl Default for CAdapter {
    fn default() -> Self {
        Self::new()
    }
}

fn normalize_ws(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn node_text<'a>(node: Node, content: &'a str) -> &'a str {
    &content[node.byte_range()]
}

/// Innermost declared name of a declarator subtree.
fn declarator_name(node: Node, content: &str) -> Option<String> {
    match node.kind() {
        "identifier" | "type_identifier" | "field_identifier" => {
            let text = node_text(node, content).trim();
            if text.is_empty() {
                None
            } else {
                Some(text.to_string())
            }
        }
        "pointer_declarator"
        | "array_declarator"
        | "function_declarator"
        | "parenthesized_declarator"
        | "init_declarator" => {
            // `parenthesized_declarator` wraps its inner declarator without a
            // field name (`(*fp)`), so fall back to the first named child.
            let inner = node
                .child_by_field_name("declarator")
                .or_else(|| node.named_child(0))?;
            declarator_name(inner, content)
        }
        _ => None,
    }
}

/// The outermost `function_declarator` of a declarator chain, if any.
fn find_function_declarator(node: Node<'_>) -> Option<Node<'_>> {
    if node.kind() == "function_declarator" {
        return Some(node);
    }
    let inner = node.child_by_field_name("declarator")?;
    find_function_declarator(inner)
}

/// True when the subtree rooted at `node` contains a node of `kind`.
fn subtree_contains_kind(node: Node, kind: &str) -> bool {
    let mut stack = vec![node];
    while let Some(current) = stack.pop() {
        if current.kind() == kind {
            return true;
        }
        let mut cursor = current.walk();
        for child in current.children(&mut cursor) {
            stack.push(child);
        }
    }
    false
}

/// Function name when `declarator` directly declares a function (as opposed
/// to a function pointer): the `function_declarator`'s inner declarator is an
/// identifier, possibly behind pointer layers (`int *foo()` returns pointer).
fn direct_function_name(declarator: Node, content: &str) -> Option<String> {
    let fd = find_function_declarator(declarator)?;
    let mut inner = fd.child_by_field_name("declarator")?;
    loop {
        match inner.kind() {
            "identifier" => {
                let text = node_text(inner, content).trim();
                return if text.is_empty() {
                    None
                } else {
                    Some(text.to_string())
                };
            }
            "pointer_declarator" => {
                inner = inner.child_by_field_name("declarator")?;
            }
            _ => return None,
        }
    }
}

/// Parameter text of a declarator's outermost function declarator.
fn function_parameters(declarator: Node, content: &str) -> String {
    match find_function_declarator(declarator).and_then(|fd| fd.child_by_field_name("parameters")) {
        Some(params) => normalize_ws(node_text(params, content)),
        None => "()".to_string(),
    }
}

/// Normalized signature: `{return_type} {name}{parameters}`.
fn compute_function_signature(node: Node, content: &str, name: &str) -> String {
    let ret = node
        .child_by_field_name("type")
        .map(|t| normalize_ws(node_text(t, content)))
        .unwrap_or_default();
    let params = node
        .child_by_field_name("declarator")
        .map(|d| function_parameters(d, content))
        .unwrap_or_else(|| "()".to_string());
    if ret.is_empty() {
        format!("{name}{params}")
    } else {
        format!("{ret} {name}{params}")
    }
}

/// True when a declaration's declarator declares a function pointer
/// (`int (*fp)(int)`): a `function_declarator` whose inner declarator holds a
/// `pointer_declarator`.
fn is_function_pointer_declarator(declarator: Node) -> bool {
    let Some(fd) = find_function_declarator(declarator) else {
        return false;
    };
    let Some(inner) = fd.child_by_field_name("declarator") else {
        return false;
    };
    inner.kind() == "parenthesized_declarator" && subtree_contains_kind(inner, "pointer_declarator")
}

/// Names of function-pointer variables declared anywhere in the file.
fn collect_function_pointer_names(root: Node, content: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if matches!(node.kind(), "declaration" | "field_declaration") {
            let mut cursor = node.walk();
            for decl in node.children_by_field_name("declarator", &mut cursor) {
                if is_function_pointer_declarator(decl)
                    && let Some(name) = declarator_name(decl, content)
                {
                    names.insert(name);
                }
            }
        }
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            stack.push(child);
        }
    }
    names
}

/// True when a declaration carries a direct `static` storage-class specifier.
fn is_static_decl(node: Node, content: &str) -> bool {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .any(|c| c.kind() == "storage_class_specifier" && node_text(c, content).trim() == "static")
}

impl CAdapter {
    pub fn new() -> Self {
        let capabilities = AdapterCapabilities {
            language_id: LANGUAGE_ID.to_string(),
            adapter_version: ADAPTER_VERSION.to_string(),
            supported_extensions: vec!["c".to_string(), "h".to_string()],
            supports_ast_parsing: true,
            supports_symbol_extraction: true,
            supports_edge_extraction: true,
            supports_contract_extraction: true,
            // C call resolution is name-level only; function pointers and
            // unresolved callees never bind to a single declaration.
            supports_type_resolution: false,
            unsupported_constructs: vec![
                "function_pointer_calls".to_string(),
                "dynamic_loading_dlopen_dlsym".to_string(),
                "inline_asm".to_string(),
                "preprocessor_conditional_compilation".to_string(),
                "macro_expansion".to_string(),
                "generated_code".to_string(),
            ],
        };
        Self {
            capabilities,
            module_bridge: CBridge::new("."),
        }
    }

    pub fn with_root_dir(root_dir: impl Into<PathBuf>) -> Self {
        let mut adapter = Self::new();
        adapter.module_bridge = CBridge::new(root_dir);
        adapter
    }

    fn init_parser(&self) -> Result<Parser, AdapterError> {
        let mut parser = Parser::new();
        let language = tree_sitter_c::LANGUAGE.into();
        parser.set_language(&language).map_err(|e| {
            AdapterError::Internal(format!("Failed to configure tree-sitter language: {:?}", e))
        })?;
        Ok(parser)
    }

    fn parse_tree(&self, content: &str) -> Result<Tree, AdapterError> {
        let mut parser = self.init_parser()?;
        parser.parse(content, None).ok_or_else(|| {
            AdapterError::ParseFailed("Tree-sitter returned no syntax tree".to_string())
        })
    }

    fn symbol_identity(
        &self,
        file_path: &str,
        kind: SymbolKind,
        parent_scope: &str,
        name: &str,
    ) -> SymbolId {
        stable_symbol_id(file_path, kind, parent_scope, name)
    }

    fn node_location(&self, node: Node, file_path: &str) -> SourceLocation {
        let start = node.start_position();
        let end = node.end_position();
        SourceLocation {
            path: file_path.to_string(),
            start_line: (start.row + 1) as u32,
            end_line: (end.row + 1) as u32,
            start_col: Some((start.column + 1) as u32),
            end_col: Some((end.column + 1) as u32),
            symbol_id: None,
        }
    }
}

impl LanguageAdapter for CAdapter {
    fn language_id(&self) -> &str {
        LANGUAGE_ID
    }

    fn version(&self) -> &str {
        ADAPTER_VERSION
    }

    fn capabilities(&self) -> &AdapterCapabilities {
        &self.capabilities
    }

    fn discover(&self, path: &Path) -> bool {
        path.extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("c") || ext.eq_ignore_ascii_case("h"))
            .unwrap_or(false)
    }

    fn parse(
        &self,
        _context: &ParseContext,
        file: &FileUnit,
        content: &str,
    ) -> Result<ParsedFile, AdapterError> {
        let tree = self.parse_tree(content)?;
        let root = tree.root_node();

        let mut diagnostics = Vec::new();
        let mut dynamic_constructs = Vec::new();
        let mut has_syntax_errors = false;

        let loc = |node: Node| self.node_location(node, &file.path);
        let fp_names = collect_function_pointer_names(root, content);

        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            if node.is_error() || node.is_missing() {
                has_syntax_errors = true;
                diagnostics.push(ParseDiagnostic {
                    severity: Severity::Error,
                    message: format!(
                        "Syntax error at {}:{}: unexpected token",
                        node.start_position().row + 1,
                        node.start_position().column + 1
                    ),
                    location: Some(loc(node)),
                });
                continue;
            }

            let kind = node.kind();

            // Dynamic loading: dlopen/dlsym resolve code at runtime.
            if kind == "call_expression"
                && let Some(func) = node.child_by_field_name("function")
                && func.kind() == "identifier"
            {
                let callee = node_text(func, content).trim();
                if callee == "dlopen" || callee == "dlsym" {
                    dynamic_constructs.push(DynamicConstruct {
                        kind: DynamicConstructKind::DynamicImport,
                        description: format!("Runtime dynamic loading via '{}'", callee),
                        location: Some(loc(node)),
                    });
                } else if fp_names.contains(callee) {
                    dynamic_constructs.push(DynamicConstruct {
                        kind: DynamicConstructKind::ReflectionOrProxy,
                        description: format!("Call through function pointer '{}'", callee),
                        location: Some(loc(node)),
                    });
                }
            }

            // Function-pointer call expressions: any callee that is not a
            // plain identifier is invoked indirectly.
            if kind == "call_expression"
                && let Some(func) = node.child_by_field_name("function")
                && func.kind() != "identifier"
            {
                dynamic_constructs.push(DynamicConstruct {
                    kind: DynamicConstructKind::ReflectionOrProxy,
                    description: format!(
                        "Indirect call through function pointer expression '{}'",
                        normalize_ws(node_text(func, content))
                    ),
                    location: Some(loc(node)),
                });
            }

            // Inline assembly escapes the analyzable fragment.
            if kind.to_ascii_lowercase().contains("asm")
                || (kind == "identifier"
                    && matches!(node_text(node, content).trim(), "asm" | "__asm" | "__asm__"))
            {
                dynamic_constructs.push(DynamicConstruct {
                    kind: DynamicConstructKind::UnknownDynamic,
                    description: format!(
                        "Inline assembly: {}",
                        normalize_ws(node_text(node, content))
                    ),
                    location: Some(loc(node)),
                });
            }

            // Generated-code markers in comments.
            if kind == "comment" {
                let text = node_text(node, content);
                let lower = text.to_ascii_lowercase();
                if lower.contains("@generated")
                    || lower.contains("@auto-generated")
                    || lower.contains("generated by")
                    || text.contains("DO NOT EDIT")
                {
                    dynamic_constructs.push(DynamicConstruct {
                        kind: DynamicConstructKind::GeneratedCode,
                        description: "Source generation marker in comment".to_string(),
                        location: Some(loc(node)),
                    });
                }
            }

            let mut child_cursor = node.walk();
            for child in node.children(&mut child_cursor) {
                stack.push(child);
            }
        }

        let lower_content = content.to_ascii_lowercase();
        if file.is_generated
            || content.contains("@generated")
            || content.contains("@auto-generated")
            || content.contains("DO NOT EDIT")
            || content.contains("GENERATED FILE")
            || lower_content.contains("generated by")
        {
            dynamic_constructs.push(DynamicConstruct {
                kind: DynamicConstructKind::GeneratedCode,
                description: "Source file is tagged as generated code".to_string(),
                location: Some(loc(root)),
            });
        }

        // Coverage mirrors the Go adapter: dynamic loading and indirect
        // calls make behavior unknowable (Unknown); assembly, generation
        // markers, and syntax errors only narrow it (Partial).
        let coverage = if dynamic_constructs.iter().any(|d| {
            matches!(
                d.kind,
                DynamicConstructKind::DynamicImport | DynamicConstructKind::ReflectionOrProxy
            )
        }) {
            CoverageState::Unknown
        } else if !dynamic_constructs.is_empty() || has_syntax_errors {
            CoverageState::Partial
        } else {
            CoverageState::Verified
        };

        Ok(ParsedFile {
            file: file.clone(),
            syntax_valid: !has_syntax_errors,
            coverage,
            diagnostics,
            dynamic_constructs,
            raw_ast_summary: Some(format!(
                "C tree with {} top-level children",
                root.child_count()
            )),
            source_content: Some(content.to_string()),
        })
    }

    fn extract_symbols(&self, parsed: &ParsedFile) -> Result<Vec<Symbol>, AdapterError> {
        let content = parsed
            .source_content
            .as_deref()
            .unwrap_or_default()
            .to_string();
        if content.is_empty() {
            return Ok(Vec::new());
        }
        let tree = self.parse_tree(&content)?;
        let root = tree.root_node();
        let mut symbols = Vec::new();
        self.collect_symbols(root, &content, &parsed.file.path, "", &mut symbols);
        self.disambiguate_collisions(&mut symbols);
        Ok(symbols)
    }

    fn extract_edges(
        &self,
        parsed: &ParsedFile,
        symbol_index: &BTreeMap<String, SymbolId>,
    ) -> Result<Vec<Edge>, AdapterError> {
        let content = parsed
            .source_content
            .as_deref()
            .unwrap_or_default()
            .to_string();
        if content.is_empty() {
            return Ok(Vec::new());
        }
        let tree = self.parse_tree(&content)?;
        let root = tree.root_node();

        let file_symbol = SymbolId::new(format!("file::{}", parsed.file.path));
        let extracted_symbols = self.extract_symbols(parsed)?;

        let mut edges = Vec::new();
        // 1. Contains edges: the file owns every symbol declared in it.
        for sym in &extracted_symbols {
            edges.push(Edge {
                source: file_symbol.clone(),
                target: sym.stable_id.clone(),
                kind: EdgeKind::Contains,
                coverage: parsed.coverage,
                location: sym.range.clone(),
                provenance: "ast_contains".to_string(),
            });
        }
        // 2. Import edges from #include directives (honestly resolved).
        self.collect_include_edges(
            root,
            &content,
            &parsed.file.path,
            &file_symbol,
            parsed.coverage,
            &mut edges,
        );
        // 3. Call edges (unique-match only; indirect/unresolved stay Partial).
        let call_ctx = CallContext {
            symbols: &extracted_symbols,
            index: symbol_index,
            fp_names: collect_function_pointer_names(root, &content),
        };
        self.collect_call_edges(
            root,
            &content,
            &parsed.file.path,
            &file_symbol,
            parsed.coverage,
            &call_ctx,
            &mut edges,
        );
        Ok(edges)
    }

    fn extract_contracts(&self, parsed: &ParsedFile) -> Result<Vec<Contract>, AdapterError> {
        let content = parsed
            .source_content
            .as_deref()
            .unwrap_or_default()
            .to_string();
        if content.is_empty() {
            return Ok(Vec::new());
        }
        let tree = self.parse_tree(&content)?;
        let root = tree.root_node();
        let contracts = self.collect_contracts(root, &content, &parsed.file.path);

        // Canonical per-owner contract: one contract per callable identity.
        let mut by_owner: BTreeMap<SymbolId, Contract> = BTreeMap::new();
        for contract in contracts {
            by_owner.insert(contract.owner.clone(), contract);
        }
        Ok(by_owner.into_values().collect())
    }
}

impl CAdapter {
    fn collect_symbols(
        &self,
        node: Node,
        content: &str,
        file_path: &str,
        scope: &str,
        symbols: &mut Vec<Symbol>,
    ) {
        match node.kind() {
            "function_definition" => {
                if let Some(decl) = node.child_by_field_name("declarator")
                    && let Some(name) = direct_function_name(decl, content)
                {
                    symbols.push(Symbol {
                        stable_id: self.symbol_identity(file_path, SymbolKind::Function, "", &name),
                        language_id: LANGUAGE_ID.to_string(),
                        kind: SymbolKind::Function.kind_str().to_string(),
                        qualified_name: qualified_name(file_path, "", &name),
                        range: Some(self.node_location(node, file_path)),
                        normalized_signature: Some(compute_function_signature(
                            node, content, &name,
                        )),
                        visibility: if is_static_decl(node, content) {
                            Visibility::Private
                        } else {
                            Visibility::Public
                        },
                    });
                }
                // Locals inside a function body are deliberately excluded.
                return;
            }
            "struct_specifier" | "union_specifier" => {
                let is_struct = node.kind() == "struct_specifier";
                let name_opt = node
                    .child_by_field_name("name")
                    .map(|n| node_text(n, content).trim().to_string())
                    .filter(|n| !n.is_empty());
                // Only definitions (with a body) declare a type; a bare
                // reference (`struct Vault *v`) must not redeclare it.
                let has_body = node.child_by_field_name("body").is_some() || {
                    let mut cursor = node.walk();
                    node.children(&mut cursor)
                        .any(|c| c.kind() == "field_declaration_list")
                };
                if has_body && let Some(name) = &name_opt {
                    symbols.push(Symbol {
                        stable_id: self.symbol_identity(file_path, SymbolKind::Class, scope, name),
                        language_id: LANGUAGE_ID.to_string(),
                        kind: SymbolKind::Class.kind_str().to_string(),
                        qualified_name: qualified_name(file_path, scope, name),
                        range: Some(self.node_location(node, file_path)),
                        normalized_signature: Some(format!(
                            "{} {}",
                            if is_struct { "struct" } else { "union" },
                            name
                        )),
                        visibility: Visibility::Public,
                    });
                }
                let new_scope = name_opt.unwrap_or_else(|| scope.to_string());
                let mut cursor = node.walk();
                for child in node.children(&mut cursor) {
                    self.collect_symbols(child, content, file_path, &new_scope, symbols);
                }
                return;
            }
            "enum_specifier" => {
                let name_opt = node
                    .child_by_field_name("name")
                    .map(|n| node_text(n, content).trim().to_string())
                    .filter(|n| !n.is_empty());
                // Definitions only: bare enum references declare nothing.
                let has_body = node.child_by_field_name("body").is_some() || {
                    let mut cursor = node.walk();
                    node.children(&mut cursor)
                        .any(|c| c.kind() == "enumerator_list")
                };
                if has_body && let Some(name) = &name_opt {
                    symbols.push(Symbol {
                        stable_id: self.symbol_identity(file_path, SymbolKind::Enum, scope, name),
                        language_id: LANGUAGE_ID.to_string(),
                        kind: SymbolKind::Enum.kind_str().to_string(),
                        qualified_name: qualified_name(file_path, scope, name),
                        range: Some(self.node_location(node, file_path)),
                        normalized_signature: Some(format!("enum {name}")),
                        visibility: Visibility::Public,
                    });
                }
                let enum_scope = name_opt.unwrap_or_else(|| scope.to_string());
                if let Some(body) = node.child_by_field_name("body").or_else(|| {
                    let mut cursor = node.walk();
                    node.children(&mut cursor)
                        .find(|c| c.kind() == "enumerator_list")
                }) {
                    let mut cursor = body.walk();
                    for child in body.children(&mut cursor) {
                        if child.kind() == "enumerator"
                            && let Some(name_node) = child.child_by_field_name("name")
                        {
                            let name = node_text(name_node, content).trim();
                            if !name.is_empty() {
                                symbols.push(Symbol {
                                    stable_id: self.symbol_identity(
                                        file_path,
                                        SymbolKind::Variable,
                                        &enum_scope,
                                        name,
                                    ),
                                    language_id: LANGUAGE_ID.to_string(),
                                    kind: SymbolKind::Variable.kind_str().to_string(),
                                    qualified_name: qualified_name(file_path, &enum_scope, name),
                                    range: Some(self.node_location(child, file_path)),
                                    normalized_signature: Some(normalize_ws(node_text(
                                        child, content,
                                    ))),
                                    visibility: Visibility::Public,
                                });
                            }
                        }
                    }
                }
                return;
            }
            "type_definition" => {
                if let Some(decl) = node.child_by_field_name("declarator")
                    && let Some(name) = declarator_name(decl, content)
                {
                    symbols.push(Symbol {
                        stable_id: self.symbol_identity(file_path, SymbolKind::Type, scope, &name),
                        language_id: LANGUAGE_ID.to_string(),
                        kind: SymbolKind::Type.kind_str().to_string(),
                        qualified_name: qualified_name(file_path, scope, &name),
                        range: Some(self.node_location(node, file_path)),
                        normalized_signature: Some(normalize_ws(node_text(node, content))),
                        visibility: Visibility::Public,
                    });
                }
                // Fall through: catch struct/enum types in the typedef type.
            }
            "declaration" => {
                let mut cursor = node.walk();
                for decl in node.children_by_field_name("declarator", &mut cursor) {
                    if let Some(name) = direct_function_name(decl, content) {
                        symbols.push(Symbol {
                            stable_id: self.symbol_identity(
                                file_path,
                                SymbolKind::Function,
                                "",
                                &name,
                            ),
                            language_id: LANGUAGE_ID.to_string(),
                            kind: SymbolKind::Function.kind_str().to_string(),
                            qualified_name: qualified_name(file_path, "", &name),
                            range: Some(self.node_location(node, file_path)),
                            normalized_signature: Some(compute_function_signature(
                                node, content, &name,
                            )),
                            visibility: if is_static_decl(node, content) {
                                Visibility::Private
                            } else {
                                Visibility::Public
                            },
                        });
                    } else if let Some(name) = declarator_name(decl, content) {
                        symbols.push(Symbol {
                            stable_id: self.symbol_identity(
                                file_path,
                                SymbolKind::Variable,
                                scope,
                                &name,
                            ),
                            language_id: LANGUAGE_ID.to_string(),
                            kind: SymbolKind::Variable.kind_str().to_string(),
                            qualified_name: qualified_name(file_path, scope, &name),
                            range: Some(self.node_location(node, file_path)),
                            normalized_signature: Some(normalize_ws(node_text(node, content))),
                            visibility: if is_static_decl(node, content) {
                                Visibility::Private
                            } else {
                                Visibility::Public
                            },
                        });
                    }
                }
                // Fall through: catch struct/enum types in this declaration.
            }
            "field_declaration" if !scope.is_empty() => {
                let mut cursor = node.walk();
                for decl in node.children_by_field_name("declarator", &mut cursor) {
                    if let Some(name) = declarator_name(decl, content) {
                        symbols.push(Symbol {
                            stable_id: self.symbol_identity(
                                file_path,
                                SymbolKind::Variable,
                                scope,
                                &name,
                            ),
                            language_id: LANGUAGE_ID.to_string(),
                            kind: SymbolKind::Variable.kind_str().to_string(),
                            qualified_name: qualified_name(file_path, scope, &name),
                            range: Some(self.node_location(node, file_path)),
                            normalized_signature: Some(normalize_ws(node_text(node, content))),
                            visibility: Visibility::Public,
                        });
                    }
                }
                // Fall through: catch nested struct/enum field types.
            }
            _ => {}
        }

        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.collect_symbols(child, content, file_path, scope, symbols);
        }
    }

    /// Deterministic `:overload:N` suffixes for colliding identities
    /// (adapters guarantee the identity is total, even for sources that a
    /// compiler would reject). Copied from the Go adapter.
    fn disambiguate_collisions(&self, symbols: &mut [Symbol]) {
        let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (idx, sym) in symbols.iter().enumerate() {
            groups
                .entry(sym.stable_id.as_str().to_string())
                .or_default()
                .push(idx);
        }
        for indices in groups.values() {
            if indices.len() < 2 {
                continue;
            }
            let mut ordered = indices.clone();
            ordered.sort_by(|&a, &b| {
                symbols[a]
                    .normalized_signature
                    .cmp(&symbols[b].normalized_signature)
                    .then_with(|| symbols[a].range.cmp(&symbols[b].range))
            });
            for (rank, &sym_idx) in ordered.iter().enumerate() {
                let base = symbols[sym_idx].stable_id.clone();
                symbols[sym_idx].stable_id = overload_id(&base, rank);
            }
        }
        symbols.sort_by(|a, b| {
            a.stable_id
                .cmp(&b.stable_id)
                .then_with(|| a.qualified_name.cmp(&b.qualified_name))
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_include_edges(
        &self,
        node: Node,
        content: &str,
        file_path: &str,
        file_symbol: &SymbolId,
        coverage: CoverageState,
        edges: &mut Vec<Edge>,
    ) {
        if node.kind() == "preproc_include" {
            let mut found: Option<(String, bool)> = None;
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                match child.kind() {
                    "string_literal" => {
                        let raw = node_text(child, content).trim();
                        let name = raw
                            .strip_prefix('"')
                            .and_then(|t| t.strip_suffix('"'))
                            .unwrap_or(raw)
                            .to_string();
                        found = Some((name, true));
                    }
                    "system_lib_string" => {
                        let raw = node_text(child, content).trim();
                        let name = raw
                            .strip_prefix('<')
                            .and_then(|t| t.strip_suffix('>'))
                            .unwrap_or(raw)
                            .to_string();
                        found = Some((name, false));
                    }
                    "identifier" => {
                        found = Some((node_text(child, content).trim().to_string(), false));
                    }
                    _ => {}
                }
                if found.is_some() {
                    break;
                }
            }
            if let Some((name, quoted)) = found
                && !name.is_empty()
            {
                let (target, provenance, edge_coverage) =
                    match self.module_bridge.resolve_include(file_path, &name, quoted) {
                        Some(resolved) => (
                            SymbolId::new(format!("file::{}", resolved)),
                            format!("c_include:{}", name),
                            coverage,
                        ),
                        None => (
                            SymbolId::new(format!(
                                "symbol::{}",
                                name.rsplit('/').next().unwrap_or(&name)
                            )),
                            format!("c_include_unresolved:{}", name),
                            CoverageState::Partial,
                        ),
                    };
                edges.push(Edge {
                    source: file_symbol.clone(),
                    target,
                    kind: EdgeKind::Imports,
                    coverage: edge_coverage,
                    location: Some(self.node_location(node, file_path)),
                    provenance,
                });
            }
            return;
        }
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.collect_include_edges(child, content, file_path, file_symbol, coverage, edges);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_call_edges(
        &self,
        node: Node,
        content: &str,
        file_path: &str,
        file_symbol: &SymbolId,
        coverage: CoverageState,
        ctx: &CallContext,
        edges: &mut Vec<Edge>,
    ) {
        if node.kind() == "call_expression"
            && let Some(func) = node.child_by_field_name("function")
        {
            let callee = node_text(func, content).trim();
            if !callee.is_empty() {
                let (target, provenance, edge_coverage) = match func.kind() {
                    "identifier" => {
                        if ctx.fp_names.contains(callee) {
                            (
                                SymbolId::new(format!("symbol::{}", callee)),
                                "call_expression:function-pointer".to_string(),
                                CoverageState::Partial,
                            )
                        } else {
                            match resolve_unique_bare_call(ctx, callee) {
                                Some(target) => {
                                    (target, "call_expression:bare".to_string(), coverage)
                                }
                                None => (
                                    SymbolId::new(format!("symbol::{}", callee)),
                                    "call_expression:name-level".to_string(),
                                    CoverageState::Partial,
                                ),
                            }
                        }
                    }
                    "parenthesized_expression" | "pointer_expression" => (
                        SymbolId::new(format!("symbol::{}", indirect_callee_name(func, content))),
                        "call_expression:function-pointer".to_string(),
                        CoverageState::Partial,
                    ),
                    "field_expression" => {
                        let short = func
                            .child_by_field_name("field")
                            .map(|f| node_text(f, content).trim().to_string())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| {
                                callee.rsplit('.').next().unwrap_or(callee).to_string()
                            });
                        (
                            SymbolId::new(format!("symbol::{}", short)),
                            "call_expression:name-level".to_string(),
                            CoverageState::Partial,
                        )
                    }
                    _ => (
                        SymbolId::new(format!("symbol::{}", indirect_callee_name(func, content))),
                        "call_expression:name-level".to_string(),
                        CoverageState::Partial,
                    ),
                };
                edges.push(Edge {
                    source: self.edge_source_for(node, content, file_path, file_symbol, ctx),
                    target,
                    kind: EdgeKind::Calls,
                    coverage: edge_coverage,
                    location: Some(self.node_location(node, file_path)),
                    provenance,
                });
            }
        }
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.collect_call_edges(child, content, file_path, file_symbol, coverage, ctx, edges);
        }
    }

    /// The calling symbol of a call expression: the narrowest extracted
    /// function whose range covers the call site, else the innermost
    /// enclosing function definition, else the file module node.
    fn edge_source_for(
        &self,
        call: Node,
        _content: &str,
        file_path: &str,
        file_symbol: &SymbolId,
        ctx: &CallContext,
    ) -> SymbolId {
        let row = (call.start_position().row + 1) as u32;
        let covering: Vec<&Symbol> = ctx
            .symbols
            .iter()
            .filter(|s| s.kind == "function")
            .filter(|s| s.range.as_ref().is_some_and(|r| r.path == file_path))
            .filter(|s| {
                s.range
                    .as_ref()
                    .is_some_and(|r| r.start_line <= row && r.end_line >= row)
            })
            .collect();
        if let Some(sym) = covering.iter().min_by(|a, b| {
            let span = |s: &Symbol| {
                s.range
                    .as_ref()
                    .map(|r| r.end_line.saturating_sub(r.start_line))
                    .unwrap_or(u32::MAX)
            };
            span(a)
                .cmp(&span(b))
                .then_with(|| a.stable_id.cmp(&b.stable_id))
        }) {
            return sym.stable_id.clone();
        }
        let mut current = call.parent();
        while let Some(node) = current {
            if node.kind() == "function_definition"
                && let Some(decl) = node.child_by_field_name("declarator")
                && let Some(name) = direct_function_name(decl, _content)
            {
                let id = self.symbol_identity(file_path, SymbolKind::Function, "", &name);
                if ctx.symbols.iter().any(|s| s.stable_id == id) {
                    return id;
                }
            }
            current = node.parent();
        }
        file_symbol.clone()
    }

    fn collect_contracts(&self, node: Node, content: &str, file_path: &str) -> Vec<Contract> {
        let mut contracts = Vec::new();
        self.collect_contracts_inner(node, content, file_path, &mut contracts);
        contracts
    }

    fn collect_contracts_inner(
        &self,
        node: Node,
        content: &str,
        file_path: &str,
        contracts: &mut Vec<Contract>,
    ) {
        match node.kind() {
            "function_definition" => {
                if let Some(decl) = node.child_by_field_name("declarator")
                    && let Some(name) = direct_function_name(decl, content)
                {
                    contracts.push(self.make_contract(node, decl, content, file_path, &name));
                }
                return;
            }
            "declaration" => {
                let mut cursor = node.walk();
                for decl in node.children_by_field_name("declarator", &mut cursor) {
                    if let Some(name) = direct_function_name(decl, content) {
                        contracts.push(self.make_contract(node, decl, content, file_path, &name));
                    }
                }
            }
            _ => {}
        }
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.collect_contracts_inner(child, content, file_path, contracts);
        }
    }

    fn make_contract(
        &self,
        node: Node,
        declarator: Node,
        content: &str,
        file_path: &str,
        name: &str,
    ) -> Contract {
        let mut inputs = Vec::new();
        if let Some(fd) = find_function_declarator(declarator)
            && let Some(params) = fd.child_by_field_name("parameters")
        {
            let mut cursor = params.walk();
            for param in params.children(&mut cursor) {
                if param.kind() != "parameter_declaration" {
                    continue;
                }
                if let Some(param_type) = param.child_by_field_name("type") {
                    inputs.push(normalize_ws(node_text(param_type, content)));
                }
            }
        }
        let output = node.child_by_field_name("type").and_then(|t| {
            let text = normalize_ws(node_text(t, content));
            if text.is_empty() { None } else { Some(text) }
        });
        Contract {
            owner: self.symbol_identity(file_path, SymbolKind::Function, "", name),
            visibility: if is_static_decl(node, content) {
                Visibility::Private
            } else {
                Visibility::Public
            },
            inputs,
            output,
            effects: Vec::new(),
        }
    }
}

/// Best-effort short name for indirectly invoked callees: `(*fp)` -> `fp`.
fn indirect_callee_name(func: Node, content: &str) -> String {
    let raw = node_text(func, content).trim();
    let cleaned = raw
        .trim_start_matches('(')
        .trim_end_matches(')')
        .trim()
        .trim_start_matches('*')
        .trim()
        .trim_start_matches('(')
        .trim_end_matches(')')
        .trim()
        .to_string();
    if cleaned.is_empty() {
        raw.rsplit(['.', '>', ':', '/'])
            .next()
            .unwrap_or(raw)
            .trim()
            .to_string()
    } else {
        cleaned
            .rsplit(['.', '>', ':', '/'])
            .next()
            .unwrap_or(&cleaned)
            .trim()
            .to_string()
    }
}

/// Per-file context handed to call-edge extraction.
struct CallContext<'a> {
    symbols: &'a [Symbol],
    index: &'a BTreeMap<String, SymbolId>,
    fp_names: BTreeSet<String>,
}

/// Resolves a bare call to a unique file-level identity in the index
/// (qualified name with exactly `file::name` shape). Ambiguity never guesses.
fn resolve_unique_bare_call(ctx: &CallContext, callee: &str) -> Option<SymbolId> {
    let hits: Vec<SymbolId> = ctx
        .index
        .iter()
        .filter(|(qname, _)| {
            let qname = qname.as_str();
            qname.matches("::").count() == 1 && qname.rsplit("::").next() == Some(callee)
        })
        .map(|(_, id)| id.clone())
        .collect();
    if hits.len() != 1 {
        return None;
    }
    hits.into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;
    use autopsy_adapter_api::conformance::verify_adapter_conformance;
    use tree_sitter::Parser;

    fn test_file_unit(path: &str) -> FileUnit {
        FileUnit {
            path: path.to_string(),
            language: "c".to_string(),
            content_hash: "test".to_string(),
            is_generated: false,
        }
    }

    fn symbol_index_of(symbols: &[Symbol]) -> BTreeMap<String, SymbolId> {
        let mut index = BTreeMap::new();
        for s in symbols {
            index.insert(s.qualified_name.clone(), s.stable_id.clone());
        }
        index
    }

    const VALID_C: &str = r#"
#include <stdio.h>
#include "vault.h"

struct Vault {
    int balance;
    int limit;
};

enum Color {
    RED,
    GREEN
};

typedef int Count;

int global_counter;

static int helper(int x) {
    return x + 1;
}

int charge(struct Vault *v, int amount) {
    if (amount > v->balance) {
        return -1;
    }
    return helper(amount);
}

int main(void) {
    struct Vault v = {100, 10};
    printf("%d", charge(&v, 5));
    return 0;
}
"#;

    const INVALID_C: &str = "int broken( {";

    const DYNAMIC_C: &str = r#"
#include <dlfcn.h>

void *load_library(void) {
    void *handle = dlopen("libexample.so", 1);
    return handle;
}

void *find_symbol(void *handle) {
    return dlsym(handle, "entry");
}
"#;

    #[test]
    fn test_c_adapter_conformance() {
        let adapter = CAdapter::new();
        verify_adapter_conformance(
            &adapter,
            VALID_C,
            INVALID_C,
            DYNAMIC_C,
            "src/checkout/vault.c",
        );
    }

    #[test]
    fn test_c_symbols_and_edges() {
        let adapter = CAdapter::new();
        let ctx = ParseContext::new(".");
        let file = test_file_unit("src/checkout/vault.c");
        let parsed = adapter.parse(&ctx, &file, VALID_C).unwrap();
        assert_eq!(parsed.coverage, CoverageState::Verified);
        let symbols = adapter.extract_symbols(&parsed).unwrap();
        let ids: Vec<&str> = symbols.iter().map(|s| s.stable_id.as_str()).collect();
        assert!(ids.contains(&"src/checkout/vault.c#fn:charge"), "{ids:?}");
        assert!(ids.contains(&"src/checkout/vault.c#fn:helper"), "{ids:?}");
        assert!(ids.contains(&"src/checkout/vault.c#class:Vault"), "{ids:?}");
        assert!(ids.contains(&"src/checkout/vault.c#enum:Color"), "{ids:?}");
        assert!(ids.contains(&"src/checkout/vault.c#type:Count"), "{ids:?}");
        assert!(
            ids.contains(&"src/checkout/vault.c#variable:global_counter"),
            "{ids:?}"
        );
        assert!(
            ids.contains(&"src/checkout/vault.c#variable:RED"),
            "{ids:?}"
        );
        // `struct Vault` references in parameters/locals must not redeclare it.
        assert_eq!(
            symbols
                .iter()
                .filter(|s| s.qualified_name == "src/checkout/vault.c::Vault")
                .count(),
            1
        );

        let edges = adapter
            .extract_edges(&parsed, &symbol_index_of(&symbols))
            .unwrap();
        let contains = edges
            .iter()
            .filter(|e| e.kind == EdgeKind::Contains)
            .count();
        assert_eq!(contains, symbols.len());
        // <stdio.h> is external: honest name-level Partial edge.
        let stdio_edge = edges
            .iter()
            .find(|e| e.kind == EdgeKind::Imports && e.provenance.contains("stdio.h"))
            .expect("external include must be disclosed");
        assert_eq!(stdio_edge.coverage, CoverageState::Partial);

        // Bare call helper() inside charge resolves uniquely when the index
        // carries exactly this file's symbols.
        let helper_call = edges
            .iter()
            .find(|e| {
                e.kind == EdgeKind::Calls && e.source.as_str() == "src/checkout/vault.c#fn:charge"
            })
            .expect("charge helper call must exist");
        assert_eq!(
            helper_call.target.as_str(),
            "src/checkout/vault.c#fn:helper"
        );
        assert_eq!(helper_call.provenance, "call_expression:bare");

        // Deterministic re-extraction.
        let again = adapter.extract_symbols(&parsed).unwrap();
        assert_eq!(format!("{symbols:?}"), format!("{again:?}"));
    }

    #[test]
    fn test_c_dynamic_constructs_honesty() {
        let adapter = CAdapter::new();
        let ctx = ParseContext::new(".");
        let file = test_file_unit("src/checkout/vault.c");

        let parsed_dynamic = adapter.parse(&ctx, &file, DYNAMIC_C).unwrap();
        assert_eq!(parsed_dynamic.coverage, CoverageState::Unknown);
        assert!(
            parsed_dynamic
                .dynamic_constructs
                .iter()
                .any(|d| d.kind == DynamicConstructKind::DynamicImport)
        );

        let fp_source = "int (*fp)(int);\nint run(void) { return fp(3); }\n";
        let parsed_fp = adapter.parse(&ctx, &file, fp_source).unwrap();
        assert_eq!(parsed_fp.coverage, CoverageState::Unknown);
        assert!(
            parsed_fp
                .dynamic_constructs
                .iter()
                .any(|d| d.kind == DynamicConstructKind::ReflectionOrProxy)
        );

        let asm_source = "void f(void) { __asm__ volatile (\"nop\"); }\n";
        let parsed_asm = adapter.parse(&ctx, &file, asm_source).unwrap();
        assert_ne!(parsed_asm.coverage, CoverageState::Verified);

        let gen_source = "// @generated by tool\nint f(void) { return 1; }\n";
        let parsed_gen = adapter.parse(&ctx, &file, gen_source).unwrap();
        assert_eq!(parsed_gen.coverage, CoverageState::Partial);
    }

    #[test]
    fn test_c_parser_direct_smoke() {
        let mut parser = Parser::new();
        parser
            .set_language(&tree_sitter_c::LANGUAGE.into())
            .expect("grammar loads");
        let tree = parser
            .parse("int main(void) { return 0; }\n", None)
            .unwrap();
        assert!(!tree.root_node().has_error());
    }

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "autopsy_adapter_c_{}_{}",
                name,
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn test_c_bridge_include_resolution_and_default() {
        let _default_adapter = CAdapter::default();
        let tmp = TempDirGuard::new("bridge");
        let root = &tmp.0;
        std::fs::create_dir_all(root.join("include/sub")).unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/local.h"), "int local_fn(void);\n").unwrap();
        std::fs::write(root.join("include/sub/deep.h"), "int deep_fn(void);\n").unwrap();
        std::fs::write(root.join(".git/ignored.h"), "int ignored(void);\n").unwrap();

        let bridge = CBridge::new(root);
        assert_eq!(bridge.resolve_include("src/main.c", "", true), None);
        assert_eq!(
            bridge.resolve_include("src/main.c", "\"local.h\"", true),
            Some("src/local.h".to_string())
        );
        assert_eq!(
            bridge.resolve_include("src/main.c", "<deep.h>", false),
            Some("include/sub/deep.h".to_string())
        );
        assert_eq!(
            bridge.resolve_include("src/main.c", "ignored.h", false),
            None
        );

        let missing_bridge = CBridge::new(root.join("does_not_exist"));
        assert_eq!(missing_bridge.resolve_include("a.c", "x.h", false), None);

        let adapter = CAdapter::with_root_dir(root);
        let ctx = ParseContext::new(root.to_string_lossy().as_ref());
        let file = test_file_unit("src/main.c");
        let src = r#"
#include "local.h"
#include <deep.h>
#include HEADER_MACRO
int run(void) { return 0; }
"#;
        let parsed = adapter.parse(&ctx, &file, src).unwrap();
        let symbols = adapter.extract_symbols(&parsed).unwrap();
        let edges = adapter
            .extract_edges(&parsed, &symbol_index_of(&symbols))
            .unwrap();
        assert!(
            edges
                .iter()
                .any(|e| e.kind == EdgeKind::Imports && e.target.as_str() == "file::src/local.h")
        );
        assert!(edges.iter().any(|e| {
            e.kind == EdgeKind::Imports && e.target.as_str() == "file::include/sub/deep.h"
        }));
        assert!(edges.iter().any(|e| {
            e.kind == EdgeKind::Imports && e.provenance == "c_include_unresolved:HEADER_MACRO"
        }));
    }

    #[test]
    fn test_c_empty_source_and_advanced_decls_calls_contracts() {
        let adapter = CAdapter::new();
        let ctx = ParseContext::new(".");
        let file = test_file_unit("src/adv.c");

        let empty = adapter.parse(&ctx, &file, "").unwrap();
        assert!(adapter.extract_symbols(&empty).unwrap().is_empty());
        assert!(
            adapter
                .extract_edges(&empty, &BTreeMap::new())
                .unwrap()
                .is_empty()
        );
        assert!(adapter.extract_contracts(&empty).unwrap().is_empty());

        let src = r#"
/* DO NOT EDIT: generated by codegen */
union Data {
    int i;
    float f;
};

static int hidden_global = 0;

int forward_fn(int a, const char *b);
int forward_fn(int a, const char *b) { return a; }
static void *make_ptr(void);
void *make_ptr(void) { return 0; }

int (*fp)(int);

struct Ops {
    int (*cb)(int);
};

int invoke_all(struct Ops *ops, int (*cbs[])(int)) {
    fp(1);
    (*fp)(2);
    ops->cb(3);
    cbs[0](4);
    return forward_fn(hidden_global, "ok");
}
"#;
        let parsed = adapter.parse(&ctx, &file, src).unwrap();
        assert_eq!(parsed.coverage, CoverageState::Unknown);
        assert!(
            parsed
                .dynamic_constructs
                .iter()
                .any(|d| d.kind == DynamicConstructKind::GeneratedCode)
        );
        assert!(
            parsed
                .dynamic_constructs
                .iter()
                .any(|d| d.kind == DynamicConstructKind::ReflectionOrProxy)
        );

        let symbols = adapter.extract_symbols(&parsed).unwrap();
        assert!(symbols.iter().any(|s| s.qualified_name.ends_with("::Data")));
        assert!(
            symbols
                .iter()
                .any(|s| s.stable_id.as_str().contains(":overload:"))
        );
        assert!(
            symbols
                .iter()
                .any(|s| s.qualified_name.ends_with("::hidden_global")
                    && s.visibility == Visibility::Private)
        );
        assert!(
            symbols
                .iter()
                .any(|s| s.qualified_name.ends_with("::make_ptr"))
        );

        let edges = adapter
            .extract_edges(&parsed, &symbol_index_of(&symbols))
            .unwrap();
        assert!(edges.iter().any(
            |e| e.kind == EdgeKind::Calls && e.provenance == "call_expression:function-pointer"
        ));
        assert!(
            edges
                .iter()
                .any(|e| e.kind == EdgeKind::Calls && e.target.as_str() == "symbol::cb")
        );
        assert!(
            edges
                .iter()
                .any(|e| e.kind == EdgeKind::Calls && e.provenance == "call_expression:name-level")
        );

        let contracts = adapter.extract_contracts(&parsed).unwrap();
        assert!(
            contracts
                .iter()
                .any(|c| c.owner.as_str().ends_with("#fn:forward_fn") && c.inputs.len() == 2)
        );
        assert!(
            contracts
                .iter()
                .any(|c| c.owner.as_str().ends_with("#fn:make_ptr"))
        );
    }

    #[test]
    fn test_c_disambiguate_and_indirect_helpers() {
        let adapter = CAdapter::new();
        let ctx = ParseContext::new(".");
        let file = test_file_unit("src/helpers.c");
        let parsed = adapter
            .parse(&ctx, &file, "int implicit_ret(int x) { return x; }\n")
            .unwrap();
        let tree = adapter
            .parse_tree("int (*fp)(int);\nvoid g(void) { (*fp)(1); }\n")
            .unwrap();
        let root = tree.root_node();
        assert!(direct_function_name(root, "").is_none());
        assert!(!is_function_pointer_declarator(root));
        assert_eq!(function_parameters(root, ""), "()");
        assert!(
            !parsed
                .source_content
                .as_deref()
                .unwrap_or_default()
                .is_empty()
        );

        let mut dup_ctx_syms = Vec::new();
        for line in [1u32, 5u32] {
            dup_ctx_syms.push(Symbol {
                stable_id: SymbolId::new("a.c#fn:dup"),
                language_id: "c".to_string(),
                kind: "function".to_string(),
                qualified_name: "a.c::dup".to_string(),
                range: Some(SourceLocation {
                    path: "a.c".to_string(),
                    start_line: line,
                    end_line: line + 1,
                    start_col: Some(1),
                    end_col: Some(1),
                    symbol_id: None,
                }),
                normalized_signature: Some("int dup(void)".to_string()),
                visibility: Visibility::Public,
            });
        }
        adapter.disambiguate_collisions(&mut dup_ctx_syms);
        assert_ne!(dup_ctx_syms[0].stable_id, dup_ctx_syms[1].stable_id);

        let mut ambig_index = BTreeMap::new();
        ambig_index.insert("a.c::x".to_string(), SymbolId::new("a.c#fn:x"));
        ambig_index.insert("b.c::x".to_string(), SymbolId::new("b.c#fn:x"));
        let call_ctx = CallContext {
            symbols: &dup_ctx_syms,
            index: &ambig_index,
            fp_names: BTreeSet::new(),
        };
        assert_eq!(resolve_unique_bare_call(&call_ctx, "x"), None);
    }

    #[test]
    fn test_c_remaining_edge_and_helper_branches() {
        let adapter = CAdapter::new();
        let ctx = ParseContext::new(".");
        let file = test_file_unit("src/edges_cov.c");
        let src = r#"
/* DO NOT EDIT */
int helper_top(void) { return 1; }
int top_init = helper_top();
implicit_ret(int x) { return x; }
int (not_a_fp)(int x);
struct OnlyDecl;
enum OnlyEnum;
int call_empty(void) {
    return helper_top();
}
"#;
        let parsed = adapter.parse(&ctx, &file, src).unwrap();
        assert_eq!(parsed.coverage, CoverageState::Partial);
        assert!(
            parsed
                .dynamic_constructs
                .iter()
                .any(|d| d.kind == DynamicConstructKind::GeneratedCode)
        );
        let symbols = adapter.extract_symbols(&parsed).unwrap();
        let edges = adapter
            .extract_edges(&parsed, &symbol_index_of(&symbols))
            .unwrap();
        assert!(edges.iter().any(|e| {
            e.kind == EdgeKind::Calls && e.source.as_str() == "file::src/edges_cov.c"
        }));

        // Exercise declarator_name fallback and indirect_callee_name empty-clean branch.
        let tree = adapter.parse_tree("int f(void) { return 0; }\n").unwrap();
        let root = tree.root_node();
        assert_eq!(declarator_name(root, ""), None);
        assert!(!subtree_contains_kind(root, "nonexistent_kind"));
        let star_tree = adapter.parse_tree("(*)").unwrap();
        let _ = indirect_callee_name(star_tree.root_node(), "(*)");

        // Exercise edge_source_for min_by comparator with two overlapping function symbols.
        let call_tree = adapter.parse_tree("void g(void) { helper(); }\n").unwrap();
        let mut stack = vec![call_tree.root_node()];
        let mut call_node = None;
        while let Some(n) = stack.pop() {
            if n.kind() == "call_expression" {
                call_node = Some(n);
                break;
            }
            let mut cursor = n.walk();
            for c in n.children(&mut cursor) {
                stack.push(c);
            }
        }
        let mk_fn = |id: &str, end_line: u32| Symbol {
            stable_id: SymbolId::new(id),
            language_id: "c".to_string(),
            kind: "function".to_string(),
            qualified_name: format!("src/edges_cov.c::{id}"),
            range: Some(SourceLocation {
                path: "src/edges_cov.c".to_string(),
                start_line: 1,
                end_line,
                start_col: Some(1),
                end_col: Some(1),
                symbol_id: None,
            }),
            normalized_signature: None,
            visibility: Visibility::Public,
        };
        let overlap_syms = vec![mk_fn("a#fn:outer", 10), mk_fn("a#fn:inner", 2)];
        let overlap_ctx = CallContext {
            symbols: &overlap_syms,
            index: &BTreeMap::new(),
            fp_names: BTreeSet::new(),
        };
        let file_sym = SymbolId::new("file::src/edges_cov.c");
        let picked = adapter.edge_source_for(
            call_node.unwrap(),
            "void g(void) { helper(); }\n",
            "src/edges_cov.c",
            &file_sym,
            &overlap_ctx,
        );
        assert_eq!(picked.as_str(), "a#fn:inner");
    }
}
