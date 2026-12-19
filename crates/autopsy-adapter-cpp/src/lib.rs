//! autopsy-adapter-cpp: Production-grade C++ language adapter.
//!
//! Tree-sitter bootstrap, `#include` resolution bridge, stable symbol
//! identification via `autopsy-symbols` (identity/shape split), typed
//! multigraph edge extraction (contains, imports, namespace/class-qualified
//! call edges, base-class inheritance), normalized contract extraction, and
//! honest coverage classification for C++'s own escape hatches — virtual
//! dispatch, function-pointer calls, dynamic loading via `dlopen`/`dlsym`,
//! inline assembly, and generated code — never collapsing dynamic to
//! verified (FR-014, FR-030).
//!
//! Honest scope notes captured in `AdapterCapabilities::unsupported_constructs`:
//! template instantiation semantics, multiple-inheritance resolution, and
//! overload selection are not modeled; calls that do not uniquely match a
//! declared callable are recorded as name-level (`Partial`) edges only, and
//! declarations of `virtual` functions mark their file `Partial` because
//! the derived override receiving a call cannot be known statically here.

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
pub const LANGUAGE_ID: &str = "cpp";

const EXTENSIONS: [&str; 8] = ["cpp", "cc", "cxx", "c++", "hpp", "hh", "hxx", "h++"];

/// Include bridge resolving `#include` directives to repository-relative paths.
///
/// Quoted includes (`"header.hpp"`) probe the including file's directory
/// first, then the repository root; angle includes (`<header.hpp>`) probe
/// the repository root. When neither probe hits, a deterministic suffix
/// search over the repository tree returns the lexicographically-first file
/// whose path ends with the include name. Unresolved includes degrade to a
/// `symbol::` name edge with `Partial` coverage (mirroring the Go adapter).
#[derive(Debug, Clone, Default)]
pub struct CppBridge {
    pub root_dir: PathBuf,
}

impl CppBridge {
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

/// The C++ adapter.
#[derive(Debug, Clone)]
pub struct CppAdapter {
    capabilities: AdapterCapabilities,
    module_bridge: CppBridge,
}

impl Default for CppAdapter {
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

/// One `::`-segment without template arguments: `Foo<int>` -> `Foo`.
fn strip_template_args(segment: &str) -> &str {
    match segment.find('<') {
        Some(pos) => segment[..pos].trim(),
        None => segment.trim(),
    }
}

/// Normalized qualified text: whitespace collapsed, template arguments
/// stripped per segment, segments rejoined with `::`.
fn normalize_qualified(text: &str) -> String {
    text.split("::")
        .map(strip_template_args)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("::")
}

/// Declared name of a declarator subtree (last segment for qualified names).
fn cpp_declarator_name(node: Node, content: &str) -> Option<String> {
    match node.kind() {
        "identifier" | "field_identifier" | "type_identifier" => {
            let text = node_text(node, content).trim();
            if text.is_empty() {
                None
            } else {
                Some(text.to_string())
            }
        }
        "qualified_identifier" => {
            let qualified = normalize_qualified(node_text(node, content));
            let last = qualified.rsplit("::").next()?.to_string();
            if last.is_empty() { None } else { Some(last) }
        }
        "template_identifier" => node
            .child_by_field_name("name")
            .map(|n| node_text(n, content).trim().to_string())
            .filter(|s| !s.is_empty()),
        "destructor_name" => {
            let text = normalize_ws(node_text(node, content));
            let last = text.rsplit("::").next().unwrap_or(&text).trim().to_string();
            if last.is_empty() { None } else { Some(last) }
        }
        "operator_name" | "conversion_function_name" => {
            let text = normalize_ws(node_text(node, content));
            if text.is_empty() { None } else { Some(text) }
        }
        "pointer_declarator"
        | "reference_declarator"
        | "array_declarator"
        | "function_declarator"
        | "parenthesized_declarator"
        | "init_declarator" => {
            // `parenthesized_declarator` wraps its inner declarator without a
            // field name, so fall back to the first named child.
            let inner = node
                .child_by_field_name("declarator")
                .or_else(|| node.named_child(0))?;
            cpp_declarator_name(inner, content)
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

/// Name/scope facts of a directly-declared callable declarator.
struct CallableInfo {
    name: String,
    /// Full `a::b::Name` text when declared through a qualified_identifier.
    qualified: Option<String>,
}

/// Callable facts when `declarator` directly declares a function/method (as
/// opposed to a function pointer): the `function_declarator`'s inner
/// declarator is a name (possibly qualified), behind pointer layers only.
fn direct_callable(declarator: Node, content: &str) -> Option<CallableInfo> {
    let fd = find_function_declarator(declarator)?;
    let mut inner = fd.child_by_field_name("declarator")?;
    loop {
        match inner.kind() {
            "pointer_declarator" | "reference_declarator" => {
                inner = inner.child_by_field_name("declarator")?;
            }
            "identifier"
            | "field_identifier"
            | "type_identifier"
            | "destructor_name"
            | "operator_name"
            | "conversion_function_name" => {
                return Some(CallableInfo {
                    name: cpp_declarator_name(inner, content)?,
                    qualified: None,
                });
            }
            "template_identifier" => {
                return Some(CallableInfo {
                    name: cpp_declarator_name(inner, content)?,
                    qualified: None,
                });
            }
            "qualified_identifier" => {
                let qualified = normalize_qualified(node_text(inner, content));
                let name = qualified.rsplit("::").next()?.to_string();
                if name.is_empty() {
                    return None;
                }
                return Some(CallableInfo {
                    name,
                    qualified: Some(qualified),
                });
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

/// Normalized signature: `{return_type} {name}{parameters}` (+ trailing
/// return when present). Constructors legitimately have no return type.
fn compute_callable_signature(node: Node, declarator: Node, content: &str, name: &str) -> String {
    let ret = node
        .child_by_field_name("type")
        .map(|t| normalize_ws(node_text(t, content)))
        .unwrap_or_default();
    let params = function_parameters(declarator, content);
    let trailing = find_function_declarator(declarator)
        .and_then(|fd| fd.child_by_field_name("trailing_return_type"))
        .map(|t| normalize_ws(node_text(t, content)))
        .unwrap_or_default();
    let base = if ret.is_empty() {
        format!("{name}{params}")
    } else {
        format!("{ret} {name}{params}")
    };
    if trailing.is_empty() {
        base
    } else {
        format!("{base} -> {trailing}")
    }
}

/// True when a declarator declares a function pointer variable.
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
                    && let Some(name) = cpp_declarator_name(decl, content)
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

/// True when the node carries a direct `static` storage-class specifier.
fn is_static_decl(node: Node, content: &str) -> bool {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .any(|c| c.kind() == "storage_class_specifier" && node_text(c, content).trim() == "static")
}

/// True when the subtree declares a `virtual` specifier token.
fn subtree_contains_virtual(node: Node) -> bool {
    let mut stack = vec![node];
    while let Some(current) = stack.pop() {
        if current.kind() == "virtual" || current.kind() == "virtual_specifier" {
            return true;
        }
        let mut cursor = current.walk();
        for child in current.children(&mut cursor) {
            stack.push(child);
        }
    }
    false
}

/// Joins two scope fragments with `::` (either may be empty).
fn join_scope(a: &str, b: &str) -> String {
    if a.is_empty() {
        b.to_string()
    } else if b.is_empty() {
        a.to_string()
    } else {
        format!("{a}::{b}")
    }
}

/// Visibility from an access context: an explicit access label wins;
/// namespace-scope `static` is private; everything else is public.
fn visibility_for(access: &str, is_static: bool) -> Visibility {
    match access {
        "private" => Visibility::Private,
        "protected" => Visibility::Protected,
        "public" => Visibility::Public,
        _ => {
            if is_static {
                Visibility::Private
            } else {
                Visibility::Public
            }
        }
    }
}

impl CppAdapter {
    pub fn new() -> Self {
        let capabilities = AdapterCapabilities {
            language_id: LANGUAGE_ID.to_string(),
            adapter_version: ADAPTER_VERSION.to_string(),
            supported_extensions: EXTENSIONS.iter().map(|e| e.to_string()).collect(),
            supports_ast_parsing: true,
            supports_symbol_extraction: true,
            supports_edge_extraction: true,
            supports_contract_extraction: true,
            // Overload selection and virtual dispatch are not resolved by
            // this adapter; such calls stay name-level (`Partial`).
            supports_type_resolution: false,
            unsupported_constructs: vec![
                "virtual_dispatch".to_string(),
                "template_instantiation_semantics".to_string(),
                "multiple_inheritance_resolution".to_string(),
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
            module_bridge: CppBridge::new("."),
        }
    }

    pub fn with_root_dir(root_dir: impl Into<PathBuf>) -> Self {
        let mut adapter = Self::new();
        adapter.module_bridge = CppBridge::new(root_dir);
        adapter
    }

    fn init_parser(&self) -> Result<Parser, AdapterError> {
        let mut parser = Parser::new();
        let language = tree_sitter_cpp::LANGUAGE.into();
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

impl LanguageAdapter for CppAdapter {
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
            .map(|ext| {
                EXTENSIONS
                    .iter()
                    .any(|known| ext.eq_ignore_ascii_case(known))
            })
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

            // Function-pointer call expressions: callees that are not plain
            // identifiers, qualified names, or template names are indirect.
            if kind == "call_expression"
                && let Some(func) = node.child_by_field_name("function")
                && !matches!(
                    func.kind(),
                    "identifier"
                        | "qualified_identifier"
                        | "template_identifier"
                        | "field_expression"
                )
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

            // Virtual dispatch: the override receiving a call is not fixed
            // by this declaration alone, so coverage stays honest (Partial).
            if matches!(
                kind,
                "field_declaration" | "declaration" | "function_definition"
            ) && subtree_contains_virtual(node)
            {
                dynamic_constructs.push(DynamicConstruct {
                    kind: DynamicConstructKind::UnknownDynamic,
                    description: "Virtual function dispatch prevents exact call resolution"
                        .to_string(),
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

        // Coverage mirrors the Go/C adapters: dynamic loading and indirect
        // calls make behavior unknowable (Unknown); virtual dispatch,
        // assembly, generation markers, and syntax errors narrow (Partial).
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
                "C++ tree with {} top-level children",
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
        self.collect_symbols(root, &content, &parsed.file.path, "", "", "", &mut symbols);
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
        // 3. Inheritance edges from base-class clauses.
        self.collect_inheritance_edges(
            root,
            &content,
            &parsed.file.path,
            parsed.coverage,
            &extracted_symbols,
            symbol_index,
            &mut edges,
        );
        // 4. Call edges (unique-match only; indirect/unresolved stay Partial).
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
        let contracts = self.collect_contracts(root, &content, &parsed.file.path, "", "", "");

        // Canonical per-owner contract: one contract per callable identity.
        let mut by_owner: BTreeMap<SymbolId, Contract> = BTreeMap::new();
        for contract in contracts {
            by_owner.insert(contract.owner.clone(), contract);
        }
        Ok(by_owner.into_values().collect())
    }
}

impl CppAdapter {
    /// Emits the symbol for a callable declaration.
    #[allow(clippy::too_many_arguments)]
    fn push_callable(
        &self,
        node: Node,
        content: &str,
        file_path: &str,
        ns_scope: &str,
        class_scope: &str,
        access: &str,
        declarator: Node,
        info: &CallableInfo,
        symbols: &mut Vec<Symbol>,
    ) {
        let (kind, parent, qname_parent) = callable_scopes(info, ns_scope, class_scope);
        symbols.push(Symbol {
            stable_id: self.symbol_identity(file_path, kind, &parent, &info.name),
            language_id: LANGUAGE_ID.to_string(),
            kind: kind.kind_str().to_string(),
            qualified_name: qualified_name(file_path, &qname_parent, &info.name),
            range: Some(self.node_location(node, file_path)),
            normalized_signature: Some(compute_callable_signature(
                node, declarator, content, &info.name,
            )),
            visibility: visibility_for(access, is_static_decl(node, content)),
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_symbols(
        &self,
        node: Node,
        content: &str,
        file_path: &str,
        ns_scope: &str,
        class_scope: &str,
        access: &str,
        symbols: &mut Vec<Symbol>,
    ) {
        let parent_scope = if class_scope.is_empty() {
            ns_scope
        } else {
            class_scope
        }
        .to_string();
        match node.kind() {
            "namespace_definition" => {
                let name_text = node
                    .child_by_field_name("name")
                    .map(|n| normalize_qualified(node_text(n, content)))
                    .unwrap_or_default();
                let new_ns = join_scope(ns_scope, &name_text);
                let mut cursor = node.walk();
                for child in node.children(&mut cursor) {
                    // Access labels do not cross namespace boundaries.
                    self.collect_symbols(
                        child,
                        content,
                        file_path,
                        &new_ns,
                        class_scope,
                        "",
                        symbols,
                    );
                }
                return;
            }
            "class_specifier" | "struct_specifier" | "union_specifier" => {
                let name_opt = node
                    .child_by_field_name("name")
                    .map(|n| node_text(n, content).trim().to_string())
                    .filter(|n| !n.is_empty());
                // Only definitions (with a body) declare a type; a bare
                // reference (`Vault *v`) must not redeclare it.
                let has_body = node.child_by_field_name("body").is_some() || {
                    let mut cursor = node.walk();
                    node.children(&mut cursor)
                        .any(|c| c.kind() == "field_declaration_list")
                };
                if has_body && let Some(name) = &name_opt {
                    symbols.push(Symbol {
                        stable_id: self.symbol_identity(
                            file_path,
                            SymbolKind::Class,
                            &parent_scope,
                            name,
                        ),
                        language_id: LANGUAGE_ID.to_string(),
                        kind: SymbolKind::Class.kind_str().to_string(),
                        qualified_name: qualified_name(file_path, &parent_scope, name),
                        range: Some(self.node_location(node, file_path)),
                        normalized_signature: Some(format!(
                            "{} {}",
                            match node.kind() {
                                "class_specifier" => "class",
                                "union_specifier" => "union",
                                _ => "struct",
                            },
                            name
                        )),
                        visibility: visibility_for(access, false),
                    });
                }
                let full_class = match &name_opt {
                    Some(name) => join_scope(&parent_scope, name),
                    None => class_scope.to_string(),
                };
                if let Some(body) = node.child_by_field_name("body").or_else(|| {
                    let mut cursor = node.walk();
                    node.children(&mut cursor)
                        .find(|c| c.kind() == "field_declaration_list")
                }) {
                    let default_access = if node.kind() == "class_specifier" {
                        "private"
                    } else {
                        "public"
                    };
                    let mut cur_access = default_access.to_string();
                    let mut cursor = body.walk();
                    for child in body.children(&mut cursor) {
                        if child.kind() == "access_specifier" {
                            cur_access = node_text(child, content)
                                .trim()
                                .trim_end_matches(':')
                                .trim()
                                .to_string();
                            continue;
                        }
                        self.collect_symbols(
                            child,
                            content,
                            file_path,
                            ns_scope,
                            &full_class,
                            &cur_access,
                            symbols,
                        );
                    }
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
                        stable_id: self.symbol_identity(
                            file_path,
                            SymbolKind::Enum,
                            &parent_scope,
                            name,
                        ),
                        language_id: LANGUAGE_ID.to_string(),
                        kind: SymbolKind::Enum.kind_str().to_string(),
                        qualified_name: qualified_name(file_path, &parent_scope, name),
                        range: Some(self.node_location(node, file_path)),
                        normalized_signature: Some(format!("enum {name}")),
                        visibility: visibility_for(access, false),
                    });
                }
                let enum_scope = match &name_opt {
                    Some(name) => join_scope(&parent_scope, name),
                    None => parent_scope.clone(),
                };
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
                            let name = node_text(name_node, content).trim().to_string();
                            if !name.is_empty() {
                                symbols.push(Symbol {
                                    stable_id: self.symbol_identity(
                                        file_path,
                                        SymbolKind::Variable,
                                        &enum_scope,
                                        &name,
                                    ),
                                    language_id: LANGUAGE_ID.to_string(),
                                    kind: SymbolKind::Variable.kind_str().to_string(),
                                    qualified_name: qualified_name(file_path, &enum_scope, &name),
                                    range: Some(self.node_location(child, file_path)),
                                    normalized_signature: Some(normalize_ws(node_text(
                                        child, content,
                                    ))),
                                    visibility: visibility_for(access, false),
                                });
                            }
                        }
                    }
                }
                return;
            }
            "function_definition" => {
                if let Some(decl) = node.child_by_field_name("declarator")
                    && let Some(info) = direct_callable(decl, content)
                {
                    self.push_callable(
                        node,
                        content,
                        file_path,
                        ns_scope,
                        class_scope,
                        access,
                        decl,
                        &info,
                        symbols,
                    );
                }
                // Locals inside a function body are deliberately excluded.
                return;
            }
            "declaration" => {
                // Namespace-scope declarations only; class members arrive as
                // field_declaration. Friend declarations inside a class are
                // skipped here (honest scope limit) but still recursed below.
                if class_scope.is_empty() {
                    let mut cursor = node.walk();
                    for decl in node.children_by_field_name("declarator", &mut cursor) {
                        if let Some(info) = direct_callable(decl, content) {
                            self.push_callable(
                                node,
                                content,
                                file_path,
                                ns_scope,
                                class_scope,
                                access,
                                decl,
                                &info,
                                symbols,
                            );
                        } else if let Some(name) = cpp_declarator_name(decl, content) {
                            symbols.push(Symbol {
                                stable_id: self.symbol_identity(
                                    file_path,
                                    SymbolKind::Variable,
                                    ns_scope,
                                    &name,
                                ),
                                language_id: LANGUAGE_ID.to_string(),
                                kind: SymbolKind::Variable.kind_str().to_string(),
                                qualified_name: qualified_name(file_path, ns_scope, &name),
                                range: Some(self.node_location(node, file_path)),
                                normalized_signature: Some(normalize_ws(node_text(node, content))),
                                visibility: visibility_for(access, is_static_decl(node, content)),
                            });
                        }
                    }
                }
                // Fall through: catch class/enum definitions in this type.
            }
            "field_declaration" if !class_scope.is_empty() => {
                let mut emitted = false;
                let mut cursor = node.walk();
                for decl in node.children_by_field_name("declarator", &mut cursor) {
                    emitted = true;
                    if let Some(info) = direct_callable(decl, content) {
                        self.push_callable(
                            node,
                            content,
                            file_path,
                            ns_scope,
                            class_scope,
                            access,
                            decl,
                            &info,
                            symbols,
                        );
                    } else if let Some(name) = cpp_declarator_name(decl, content) {
                        symbols.push(Symbol {
                            stable_id: self.symbol_identity(
                                file_path,
                                SymbolKind::Variable,
                                class_scope,
                                &name,
                            ),
                            language_id: LANGUAGE_ID.to_string(),
                            kind: SymbolKind::Variable.kind_str().to_string(),
                            qualified_name: qualified_name(file_path, class_scope, &name),
                            range: Some(self.node_location(node, file_path)),
                            normalized_signature: Some(normalize_ws(node_text(node, content))),
                            visibility: visibility_for(access, is_static_decl(node, content)),
                        });
                    }
                }
                if !emitted {
                    // Bitfield members may carry no `declarator` field;
                    // a direct field_identifier child still names them.
                    let mut cursor = node.walk();
                    for child in node.children(&mut cursor) {
                        if child.kind() == "field_identifier" {
                            let name = node_text(child, content).trim().to_string();
                            if !name.is_empty() {
                                symbols.push(Symbol {
                                    stable_id: self.symbol_identity(
                                        file_path,
                                        SymbolKind::Variable,
                                        class_scope,
                                        &name,
                                    ),
                                    language_id: LANGUAGE_ID.to_string(),
                                    kind: SymbolKind::Variable.kind_str().to_string(),
                                    qualified_name: qualified_name(file_path, class_scope, &name),
                                    range: Some(self.node_location(node, file_path)),
                                    normalized_signature: Some(normalize_ws(node_text(
                                        node, content,
                                    ))),
                                    visibility: visibility_for(access, false),
                                });
                            }
                        }
                    }
                }
                // Fall through: catch nested class/enum member types.
            }
            "type_definition" => {
                if let Some(decl) = node.child_by_field_name("declarator")
                    && let Some(name) = cpp_declarator_name(decl, content)
                {
                    symbols.push(Symbol {
                        stable_id: self.symbol_identity(
                            file_path,
                            SymbolKind::Type,
                            &parent_scope,
                            &name,
                        ),
                        language_id: LANGUAGE_ID.to_string(),
                        kind: SymbolKind::Type.kind_str().to_string(),
                        qualified_name: qualified_name(file_path, &parent_scope, &name),
                        range: Some(self.node_location(node, file_path)),
                        normalized_signature: Some(normalize_ws(node_text(node, content))),
                        visibility: visibility_for(access, false),
                    });
                }
                // Fall through.
            }
            "alias_declaration" => {
                if let Some(name_node) = node.child_by_field_name("name") {
                    let name = node_text(name_node, content).trim().to_string();
                    if !name.is_empty() {
                        symbols.push(Symbol {
                            stable_id: self.symbol_identity(
                                file_path,
                                SymbolKind::Type,
                                &parent_scope,
                                &name,
                            ),
                            language_id: LANGUAGE_ID.to_string(),
                            kind: SymbolKind::Type.kind_str().to_string(),
                            qualified_name: qualified_name(file_path, &parent_scope, &name),
                            range: Some(self.node_location(node, file_path)),
                            normalized_signature: Some(normalize_ws(node_text(node, content))),
                            visibility: visibility_for(access, false),
                        });
                    }
                }
                // Fall through.
            }
            "enumerator" => {
                if let Some(name_node) = node.child_by_field_name("name") {
                    let name = node_text(name_node, content).trim().to_string();
                    if !name.is_empty() {
                        symbols.push(Symbol {
                            stable_id: self.symbol_identity(
                                file_path,
                                SymbolKind::Variable,
                                &parent_scope,
                                &name,
                            ),
                            language_id: LANGUAGE_ID.to_string(),
                            kind: SymbolKind::Variable.kind_str().to_string(),
                            qualified_name: qualified_name(file_path, &parent_scope, &name),
                            range: Some(self.node_location(node, file_path)),
                            normalized_signature: Some(normalize_ws(node_text(node, content))),
                            visibility: visibility_for(access, false),
                        });
                    }
                }
                return;
            }
            _ => {}
        }

        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.collect_symbols(
                child,
                content,
                file_path,
                ns_scope,
                class_scope,
                access,
                symbols,
            );
        }
    }

    /// Deterministic `:overload:N` suffixes for colliding identities.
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
                            format!("cpp_include:{}", name),
                            coverage,
                        ),
                        None => (
                            SymbolId::new(format!(
                                "symbol::{}",
                                name.rsplit('/').next().unwrap_or(&name)
                            )),
                            format!("cpp_include_unresolved:{}", name),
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
    fn collect_inheritance_edges(
        &self,
        node: Node,
        content: &str,
        file_path: &str,
        coverage: CoverageState,
        extracted: &[Symbol],
        symbol_index: &BTreeMap<String, SymbolId>,
        edges: &mut Vec<Edge>,
    ) {
        self.collect_inheritance_inner(
            node,
            content,
            file_path,
            coverage,
            extracted,
            symbol_index,
            "",
            "",
            edges,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_inheritance_inner(
        &self,
        node: Node,
        content: &str,
        file_path: &str,
        coverage: CoverageState,
        extracted: &[Symbol],
        symbol_index: &BTreeMap<String, SymbolId>,
        ns_scope: &str,
        class_scope: &str,
        edges: &mut Vec<Edge>,
    ) {
        match node.kind() {
            "namespace_definition" => {
                let name_text = node
                    .child_by_field_name("name")
                    .map(|n| normalize_qualified(node_text(n, content)))
                    .unwrap_or_default();
                let new_ns = join_scope(ns_scope, &name_text);
                let mut cursor = node.walk();
                for child in node.children(&mut cursor) {
                    self.collect_inheritance_inner(
                        child,
                        content,
                        file_path,
                        coverage,
                        extracted,
                        symbol_index,
                        &new_ns,
                        class_scope,
                        edges,
                    );
                }
                return;
            }
            "class_specifier" | "struct_specifier" | "union_specifier" => {
                let parent_scope = if class_scope.is_empty() {
                    ns_scope.to_string()
                } else {
                    class_scope.to_string()
                };
                let name_opt = node
                    .child_by_field_name("name")
                    .map(|n| node_text(n, content).trim().to_string())
                    .filter(|n| !n.is_empty());
                let full_class = match &name_opt {
                    Some(name) => join_scope(&parent_scope, name),
                    None => class_scope.to_string(),
                };
                // The clause is an unlabelled child in this grammar version.
                let bases = node.child_by_field_name("bases").or_else(|| {
                    let mut cursor = node.walk();
                    node.children(&mut cursor)
                        .find(|c| c.kind() == "base_class_clause")
                });
                if let (Some(name), Some(bases)) = (&name_opt, bases) {
                    let owner = resolve_extracted_id(
                        extracted,
                        self.symbol_identity(file_path, SymbolKind::Class, &parent_scope, name),
                        qualified_name(file_path, &parent_scope, name),
                    );
                    let mut cursor = bases.walk();
                    for base in bases.named_children(&mut cursor) {
                        if !matches!(
                            base.kind(),
                            "type_identifier" | "qualified_identifier" | "template_identifier"
                        ) {
                            continue;
                        }
                        let qualified_base = normalize_qualified(node_text(base, content));
                        if qualified_base.is_empty() {
                            continue;
                        }
                        let short = qualified_base
                            .rsplit("::")
                            .next()
                            .unwrap_or(&qualified_base)
                            .to_string();
                        let (target, edge_coverage) =
                            match resolve_unique_suffix(symbol_index, &qualified_base) {
                                Some(id) if id != owner => (id, coverage),
                                _ => (
                                    SymbolId::new(format!("symbol::{}", short)),
                                    CoverageState::Partial,
                                ),
                            };
                        edges.push(Edge {
                            source: owner.clone(),
                            target,
                            kind: EdgeKind::Inherits,
                            coverage: edge_coverage,
                            location: Some(self.node_location(base, file_path)),
                            provenance: "base_class_clause".to_string(),
                        });
                    }
                }
                // Recurse (nested classes may declare their own bases).
                let mut cursor = node.walk();
                for child in node.children(&mut cursor) {
                    self.collect_inheritance_inner(
                        child,
                        content,
                        file_path,
                        coverage,
                        extracted,
                        symbol_index,
                        ns_scope,
                        &full_class,
                        edges,
                    );
                }
                return;
            }
            _ => {}
        }
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.collect_inheritance_inner(
                child,
                content,
                file_path,
                coverage,
                extracted,
                symbol_index,
                ns_scope,
                class_scope,
                edges,
            );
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
                            match resolve_unique_short_name(ctx, callee) {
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
                    "template_identifier" => {
                        let name = func
                            .child_by_field_name("name")
                            .map(|n| node_text(n, content).trim().to_string())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| callee.to_string());
                        match resolve_unique_short_name(ctx, &name) {
                            Some(target) => (target, "call_expression:bare".to_string(), coverage),
                            None => (
                                SymbolId::new(format!("symbol::{}", name)),
                                "call_expression:name-level".to_string(),
                                CoverageState::Partial,
                            ),
                        }
                    }
                    "qualified_identifier" => {
                        let qualified = normalize_qualified(callee);
                        let short = qualified
                            .rsplit("::")
                            .next()
                            .unwrap_or(&qualified)
                            .to_string();
                        match resolve_unique_suffix(ctx.index, &qualified) {
                            Some(target) => {
                                (target, "call_expression:qualified".to_string(), coverage)
                            }
                            None => (
                                SymbolId::new(format!("symbol::{}", short)),
                                "call_expression:name-level".to_string(),
                                CoverageState::Partial,
                            ),
                        }
                    }
                    "field_expression" => {
                        let short = func
                            .child_by_field_name("field")
                            .map(|f| node_text(f, content).trim().to_string())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| {
                                callee
                                    .rsplit(['.', '>'])
                                    .next()
                                    .unwrap_or(callee)
                                    .to_string()
                            });
                        (
                            SymbolId::new(format!("symbol::{}", short)),
                            "call_expression:name-level".to_string(),
                            CoverageState::Partial,
                        )
                    }
                    "parenthesized_expression" | "pointer_expression" => (
                        SymbolId::new(format!("symbol::{}", indirect_callee_name(func, content))),
                        "call_expression:function-pointer".to_string(),
                        CoverageState::Partial,
                    ),
                    _ => (
                        SymbolId::new(format!("symbol::{}", indirect_callee_name(func, content))),
                        "call_expression:name-level".to_string(),
                        CoverageState::Partial,
                    ),
                };
                edges.push(Edge {
                    source: self.edge_source_for(node, file_path, file_symbol, ctx),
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

    /// The calling symbol: the narrowest extracted callable whose range
    /// covers the call site, else the file module node.
    fn edge_source_for(
        &self,
        call: Node,
        file_path: &str,
        file_symbol: &SymbolId,
        ctx: &CallContext,
    ) -> SymbolId {
        let row = (call.start_position().row + 1) as u32;
        let covering: Vec<&Symbol> = ctx
            .symbols
            .iter()
            .filter(|s| s.kind == "function" || s.kind == "method")
            .filter(|s| s.range.as_ref().is_some_and(|r| r.path == file_path))
            .filter(|s| {
                s.range
                    .as_ref()
                    .is_some_and(|r| r.start_line <= row && r.end_line >= row)
            })
            .collect();
        covering
            .iter()
            .min_by(|a, b| {
                let span = |s: &Symbol| {
                    s.range
                        .as_ref()
                        .map(|r| r.end_line.saturating_sub(r.start_line))
                        .unwrap_or(u32::MAX)
                };
                span(a)
                    .cmp(&span(b))
                    .then_with(|| a.stable_id.cmp(&b.stable_id))
            })
            .map(|s| s.stable_id.clone())
            .unwrap_or_else(|| file_symbol.clone())
    }

    fn collect_contracts(
        &self,
        node: Node,
        content: &str,
        file_path: &str,
        ns_scope: &str,
        class_scope: &str,
        access: &str,
    ) -> Vec<Contract> {
        let mut contracts = Vec::new();
        self.collect_contracts_inner(
            node,
            content,
            file_path,
            ns_scope,
            class_scope,
            access,
            &mut contracts,
        );
        contracts
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_contracts_inner(
        &self,
        node: Node,
        content: &str,
        file_path: &str,
        ns_scope: &str,
        class_scope: &str,
        access: &str,
        contracts: &mut Vec<Contract>,
    ) {
        let parent_scope = if class_scope.is_empty() {
            ns_scope
        } else {
            class_scope
        }
        .to_string();
        match node.kind() {
            "namespace_definition" => {
                let name_text = node
                    .child_by_field_name("name")
                    .map(|n| normalize_qualified(node_text(n, content)))
                    .unwrap_or_default();
                let new_ns = join_scope(ns_scope, &name_text);
                let mut cursor = node.walk();
                for child in node.children(&mut cursor) {
                    self.collect_contracts_inner(
                        child,
                        content,
                        file_path,
                        &new_ns,
                        class_scope,
                        "",
                        contracts,
                    );
                }
                return;
            }
            "class_specifier" | "struct_specifier" | "union_specifier" => {
                let name_opt = node
                    .child_by_field_name("name")
                    .map(|n| node_text(n, content).trim().to_string())
                    .filter(|n| !n.is_empty());
                let full_class = match &name_opt {
                    Some(name) => join_scope(&parent_scope, name),
                    None => class_scope.to_string(),
                };
                if let Some(body) = node.child_by_field_name("body").or_else(|| {
                    let mut cursor = node.walk();
                    node.children(&mut cursor)
                        .find(|c| c.kind() == "field_declaration_list")
                }) {
                    let default_access = if node.kind() == "class_specifier" {
                        "private"
                    } else {
                        "public"
                    };
                    let mut cur_access = default_access.to_string();
                    let mut cursor = body.walk();
                    for child in body.children(&mut cursor) {
                        if child.kind() == "access_specifier" {
                            cur_access = node_text(child, content)
                                .trim()
                                .trim_end_matches(':')
                                .trim()
                                .to_string();
                            continue;
                        }
                        self.collect_contracts_inner(
                            child,
                            content,
                            file_path,
                            ns_scope,
                            &full_class,
                            &cur_access,
                            contracts,
                        );
                    }
                }
                return;
            }
            "function_definition" => {
                if let Some(decl) = node.child_by_field_name("declarator")
                    && let Some(info) = direct_callable(decl, content)
                {
                    contracts.push(self.make_contract(
                        node,
                        decl,
                        content,
                        file_path,
                        ns_scope,
                        class_scope,
                        access,
                        &info,
                    ));
                }
                return;
            }
            "declaration" => {
                if class_scope.is_empty() {
                    let mut cursor = node.walk();
                    for decl in node.children_by_field_name("declarator", &mut cursor) {
                        if let Some(info) = direct_callable(decl, content) {
                            contracts.push(self.make_contract(
                                node,
                                decl,
                                content,
                                file_path,
                                ns_scope,
                                class_scope,
                                access,
                                &info,
                            ));
                        }
                    }
                }
            }
            "field_declaration" if !class_scope.is_empty() => {
                let mut cursor = node.walk();
                for decl in node.children_by_field_name("declarator", &mut cursor) {
                    if let Some(info) = direct_callable(decl, content) {
                        contracts.push(self.make_contract(
                            node,
                            decl,
                            content,
                            file_path,
                            ns_scope,
                            class_scope,
                            access,
                            &info,
                        ));
                    }
                }
            }
            _ => {}
        }
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.collect_contracts_inner(
                child,
                content,
                file_path,
                ns_scope,
                class_scope,
                access,
                contracts,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn make_contract(
        &self,
        node: Node,
        declarator: Node,
        content: &str,
        file_path: &str,
        ns_scope: &str,
        class_scope: &str,
        access: &str,
        info: &CallableInfo,
    ) -> Contract {
        let (kind, parent, _) = callable_scopes(info, ns_scope, class_scope);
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
            owner: self.symbol_identity(file_path, kind, &parent, &info.name),
            visibility: visibility_for(access, is_static_decl(node, content)),
            inputs,
            output,
            effects: Vec::new(),
        }
    }
}

/// (kind, stable-id parent scope, qualified-name parent scope) for a callable.
fn callable_scopes(
    info: &CallableInfo,
    ns_scope: &str,
    class_scope: &str,
) -> (SymbolKind, String, String) {
    if let Some(qualified) = &info.qualified {
        // Out-of-line declaration: `ns::Class::method` — everything before
        // the last segment is the method's scope.
        let prefix = qualified
            .rsplit_once("::")
            .map(|(p, _)| p.to_string())
            .unwrap_or_default();
        return (SymbolKind::Method, prefix.clone(), prefix);
    }
    if !class_scope.is_empty() {
        return (
            SymbolKind::Method,
            class_scope.to_string(),
            class_scope.to_string(),
        );
    }
    (SymbolKind::Function, String::new(), ns_scope.to_string())
}

/// Extracted symbol id for a constructed identity, preferring an exact
/// stable-id match and falling back to the qualified name (overload
/// suffixes make constructed ids differ from stored ones).
fn resolve_extracted_id(symbols: &[Symbol], constructed: SymbolId, qualified: String) -> SymbolId {
    if symbols.iter().any(|s| s.stable_id == constructed) {
        return constructed;
    }
    symbols
        .iter()
        .find(|s| s.qualified_name == qualified)
        .map(|s| s.stable_id.clone())
        .unwrap_or(constructed)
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
    let base = if cleaned.is_empty() { raw } else { &cleaned };
    let normalized = normalize_qualified(base);
    normalized
        .rsplit("::")
        .next()
        .unwrap_or(&normalized)
        .trim()
        .to_string()
}

/// Per-file context handed to call-edge extraction.
struct CallContext<'a> {
    symbols: &'a [Symbol],
    index: &'a BTreeMap<String, SymbolId>,
    fp_names: BTreeSet<String>,
}

/// Resolves a bare call when exactly one indexed symbol carries the short
/// name. Ambiguity never guesses.
fn resolve_unique_short_name(ctx: &CallContext, callee: &str) -> Option<SymbolId> {
    let hits: Vec<SymbolId> = ctx
        .index
        .iter()
        .filter(|(qname, _)| qname.rsplit("::").next() == Some(callee))
        .map(|(_, id)| id.clone())
        .collect();
    if hits.len() != 1 {
        return None;
    }
    hits.into_iter().next()
}

/// Resolves a qualified name (`ns::Class::method`, file prefix unknown) when
/// exactly one indexed qualified name ends with `::{qualified}`.
fn resolve_unique_suffix(index: &BTreeMap<String, SymbolId>, qualified: &str) -> Option<SymbolId> {
    let suffix = format!("::{qualified}");
    let hits: Vec<SymbolId> = index
        .iter()
        .filter(|(qname, _)| qname.ends_with(&suffix))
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
            language: "cpp".to_string(),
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

    const VALID_CPP: &str = r#"
#include <string>
#include "vault.hpp"

namespace checkout {

enum class Color {
    kRed,
    kGreen
};

typedef int Count;

int global_counter;

class Vault {
public:
    int balance;
    int limit;

    int Charge(int amount) {
        return helper(amount);
    }

    int Status() const {
        return balance;
    }

private:
    int secret_;
};

struct Store {
    int Calm(int amount) {
        return amount;
    }
};

int helper(int x) {
    return x + 1;
}

int Run() {
    Vault v;
    v.balance = 100;
    Store s;
    return v.Charge(5) + s.Calm(1) + checkout::helper(2);
}

}  // namespace checkout

int checkout::FreeFunction(int x) {
    return x;
}
"#;

    const INVALID_CPP: &str = "class Broken { void f( {";

    const DYNAMIC_CPP: &str = r#"
class Shape {
public:
    virtual int Area() const = 0;
};

class Square : public Shape {
public:
    int Area() const override {
        return 4;
    }
};

int Draw(Shape &shape) {
    return shape.Area();
}
"#;

    #[test]
    fn test_cpp_adapter_conformance() {
        let adapter = CppAdapter::new();
        verify_adapter_conformance(
            &adapter,
            VALID_CPP,
            INVALID_CPP,
            DYNAMIC_CPP,
            "src/checkout/vault.cpp",
        );
    }

    #[test]
    fn test_cpp_symbols_namespaces_classes_methods() {
        let adapter = CppAdapter::new();
        let ctx = ParseContext::new(".");
        let file = test_file_unit("src/checkout/vault.cpp");
        let parsed = adapter.parse(&ctx, &file, VALID_CPP).unwrap();
        assert_eq!(parsed.coverage, CoverageState::Verified, "{parsed:?}");
        let symbols = adapter.extract_symbols(&parsed).unwrap();
        let qnames: Vec<&str> = symbols.iter().map(|s| s.qualified_name.as_str()).collect();
        assert!(
            qnames.contains(&"src/checkout/vault.cpp::checkout::Vault"),
            "{qnames:?}"
        );
        assert!(
            qnames.contains(&"src/checkout/vault.cpp::checkout::Vault::Charge"),
            "{qnames:?}"
        );
        assert!(
            qnames.contains(&"src/checkout/vault.cpp::checkout::helper"),
            "{qnames:?}"
        );
        assert!(
            qnames.contains(&"src/checkout/vault.cpp::checkout::Color"),
            "{qnames:?}"
        );
        assert_eq!(
            symbols
                .iter()
                .filter(|s| s.qualified_name == "src/checkout/vault.cpp::checkout::Vault")
                .count(),
            1
        );

        // Deterministic re-extraction.
        let again = adapter.extract_symbols(&parsed).unwrap();
        assert_eq!(format!("{symbols:?}"), format!("{again:?}"));
    }

    #[test]
    fn test_cpp_edges_inheritance_and_calls() {
        let adapter = CppAdapter::new();
        let ctx = ParseContext::new(".");
        let file = test_file_unit("src/checkout/vault.cpp");
        let parsed = adapter.parse(&ctx, &file, VALID_CPP).unwrap();
        let symbols = adapter.extract_symbols(&parsed).unwrap();
        let edges = adapter
            .extract_edges(&parsed, &symbol_index_of(&symbols))
            .unwrap();
        let contains = edges
            .iter()
            .filter(|e| e.kind == EdgeKind::Contains)
            .count();
        assert_eq!(contains, symbols.len());

        // Qualified call checkout::helper(2) inside Run resolves uniquely.
        let run_calls: Vec<&Edge> = edges
            .iter()
            .filter(|e| {
                e.kind == EdgeKind::Calls && e.source.as_str() == "src/checkout/vault.cpp#fn:helper"
                    || (e.kind == EdgeKind::Calls && e.provenance == "call_expression:qualified")
            })
            .collect();
        assert!(!run_calls.is_empty(), "{edges:?}");

        // Inheritance fixture: Square inherits Shape.
        let dyn_file = test_file_unit("src/shapes.cpp");
        let parsed_dyn = adapter.parse(&ctx, &dyn_file, DYNAMIC_CPP).unwrap();
        assert_eq!(parsed_dyn.coverage, CoverageState::Partial);
        let dyn_symbols = adapter.extract_symbols(&parsed_dyn).unwrap();
        let dyn_edges = adapter
            .extract_edges(&parsed_dyn, &symbol_index_of(&dyn_symbols))
            .unwrap();
        let inherits = dyn_edges
            .iter()
            .find(|e| e.kind == EdgeKind::Inherits)
            .expect("base-class inheritance edge must exist");
        assert!(
            inherits.source.as_str().ends_with("#class:Square"),
            "{inherits:?}"
        );
        assert_eq!(inherits.provenance, "base_class_clause");
    }

    #[test]
    fn test_cpp_dynamic_honesty() {
        let adapter = CppAdapter::new();
        let ctx = ParseContext::new(".");
        let file = test_file_unit("src/shapes.cpp");

        // Virtual dispatch: Partial, never Verified.
        let parsed_virtual = adapter.parse(&ctx, &file, DYNAMIC_CPP).unwrap();
        assert_eq!(parsed_virtual.coverage, CoverageState::Partial);
        assert!(
            parsed_virtual
                .dynamic_constructs
                .iter()
                .any(|d| d.kind == DynamicConstructKind::UnknownDynamic)
        );

        // dlopen: Unknown.
        let dl_source = "void *load() { return dlopen(\"libx.so\", 1); }\n";
        let parsed_dl = adapter.parse(&ctx, &file, dl_source).unwrap();
        assert_eq!(parsed_dl.coverage, CoverageState::Unknown);

        // Template declaration still yields its inner callable symbol.
        let tmpl_source = "template <typename T>\nT Twice(T x) { return x; }\n";
        let parsed_tmpl = adapter.parse(&ctx, &file, tmpl_source).unwrap();
        assert_eq!(parsed_tmpl.coverage, CoverageState::Verified);
        let tmpl_symbols = adapter.extract_symbols(&parsed_tmpl).unwrap();
        assert!(
            tmpl_symbols
                .iter()
                .any(|s| s.qualified_name.ends_with("::Twice")),
            "{tmpl_symbols:?}"
        );
    }

    #[test]
    fn test_cpp_parser_direct_smoke() {
        let mut parser = Parser::new();
        parser
            .set_language(&tree_sitter_cpp::LANGUAGE.into())
            .expect("grammar loads");
        let tree = parser
            .parse("namespace a { int f() { return 1; } }\n", None)
            .unwrap();
        assert!(!tree.root_node().has_error());
    }

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "autopsy_adapter_cpp_{}_{}",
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
    fn test_cpp_bridge_include_resolution_and_default() {
        let _default_adapter = CppAdapter::default();
        let tmp = TempDirGuard::new("bridge");
        let root = &tmp.0;
        std::fs::create_dir_all(root.join("include/sub")).unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/local.hpp"), "int local_fn();\n").unwrap();
        std::fs::write(root.join("include/sub/deep.hpp"), "int deep_fn();\n").unwrap();
        std::fs::write(root.join(".git/ignored.hpp"), "int ignored();\n").unwrap();

        let bridge = CppBridge::new(root);
        assert_eq!(bridge.resolve_include("src/main.cpp", "", true), None);
        assert_eq!(
            bridge.resolve_include("src/main.cpp", "\"local.hpp\"", true),
            Some("src/local.hpp".to_string())
        );
        assert_eq!(
            bridge.resolve_include("src/main.cpp", "<deep.hpp>", false),
            Some("include/sub/deep.hpp".to_string())
        );
        assert_eq!(
            bridge.resolve_include("src/main.cpp", "ignored.hpp", false),
            None
        );

        let missing_bridge = CppBridge::new(root.join("does_not_exist"));
        assert_eq!(
            missing_bridge.resolve_include("a.cpp", "x.hpp", false),
            None
        );

        let adapter = CppAdapter::with_root_dir(root);
        let ctx = ParseContext::new(root.to_string_lossy().as_ref());
        let file = test_file_unit("src/main.cpp");
        let src = r#"
#include "local.hpp"
#include <deep.hpp>
#include HEADER_MACRO
int run() { return 0; }
"#;
        let parsed = adapter.parse(&ctx, &file, src).unwrap();
        let symbols = adapter.extract_symbols(&parsed).unwrap();
        let edges = adapter
            .extract_edges(&parsed, &symbol_index_of(&symbols))
            .unwrap();
        assert!(
            edges
                .iter()
                .any(|e| e.kind == EdgeKind::Imports && e.target.as_str() == "file::src/local.hpp")
        );
        assert!(edges.iter().any(|e| {
            e.kind == EdgeKind::Imports && e.target.as_str() == "file::include/sub/deep.hpp"
        }));
        assert!(edges.iter().any(|e| {
            e.kind == EdgeKind::Imports && e.provenance == "cpp_include_unresolved:HEADER_MACRO"
        }));
    }

    #[test]
    fn test_cpp_empty_source_and_advanced_constructs() {
        let adapter = CppAdapter::new();
        let ctx = ParseContext::new(".");
        let file = test_file_unit("src/adv.cpp");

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
// @generated by tool
namespace {
static int anon_helper() { return 0; }
}

using MyAlias = int;

union Data {
    int i;
    double d;
};

int forward_decl(int a, double b);
int overloaded(int x) { return x; }
int overloaded(double x) { return static_cast<int>(x); }
int *ptr_ret(int &x) { return &x; }
auto trailing_add(int a, int b) -> int { return a + b; }

template <typename T>
T Twice(T v) { return v; }

int (*fp)(int);

class Base {
protected:
    int prot_val;
    unsigned flags : 4;
public:
    Base() {}
    ~Base() {}
    int operator+(int rhs) const { return prot_val + rhs; }
    operator int() const { return prot_val; }
    int Compute(int a);
    class Nested : public ExternalBase {};
};

int run(Base *b, int (*cbs[])(int)) {
    __asm__ volatile ("nop");
    fp(1);
    (*fp)(2);
    cbs[0](3);
    unknown_fn(4);
    Twice<int>(5);
    Missing<int>(6);
    other::missing(7);
    return b->Compute(8) + anon_helper() + trailing_add(1, 2);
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
        assert!(
            parsed
                .dynamic_constructs
                .iter()
                .any(|d| d.kind == DynamicConstructKind::UnknownDynamic)
        );

        let symbols = adapter.extract_symbols(&parsed).unwrap();
        assert!(
            symbols
                .iter()
                .any(|s| s.qualified_name.ends_with("::MyAlias"))
        );
        assert!(symbols.iter().any(|s| s.qualified_name.ends_with("::Data")));
        assert!(
            symbols
                .iter()
                .any(|s| s.qualified_name.ends_with("::prot_val")
                    && s.visibility == Visibility::Protected)
        );
        assert!(
            symbols
                .iter()
                .any(|s| s.qualified_name.ends_with("::anon_helper")
                    && s.visibility == Visibility::Private)
        );
        assert!(
            symbols
                .iter()
                .any(|s| s.qualified_name.ends_with("::flags"))
        );
        assert!(
            symbols
                .iter()
                .any(|s| s.qualified_name.ends_with("::~Base"))
        );
        assert!(
            symbols
                .iter()
                .any(|s| s.qualified_name.ends_with("::operator+"))
        );
        assert!(
            symbols
                .iter()
                .any(|s| s.stable_id.as_str().contains(":overload:"))
        );
        assert!(
            symbols
                .iter()
                .any(|s| s.qualified_name.ends_with("::trailing_add"))
        );

        let edges = adapter
            .extract_edges(&parsed, &symbol_index_of(&symbols))
            .unwrap();
        assert!(edges.iter().any(|e| {
            e.kind == EdgeKind::Inherits
                && e.target.as_str() == "symbol::ExternalBase"
                && e.coverage == CoverageState::Partial
        }));
        assert!(edges.iter().any(
            |e| e.kind == EdgeKind::Calls && e.provenance == "call_expression:function-pointer"
        ));
        assert!(
            edges
                .iter()
                .any(|e| e.kind == EdgeKind::Calls && e.target.as_str() == "symbol::unknown_fn")
        );
        assert!(
            edges
                .iter()
                .any(|e| e.kind == EdgeKind::Calls && e.target.as_str() == "symbol::missing")
        );
        assert!(
            edges
                .iter()
                .any(|e| e.kind == EdgeKind::Calls && e.target.as_str() == "symbol::Missing")
        );
        assert!(
            edges
                .iter()
                .any(|e| e.kind == EdgeKind::Calls && e.target.as_str() == "symbol::Compute")
        );

        let contracts = adapter.extract_contracts(&parsed).unwrap();
        assert!(
            contracts
                .iter()
                .any(|c| c.owner.as_str().ends_with("#fn:forward_decl") && c.inputs.len() == 2)
        );
        assert!(
            contracts
                .iter()
                .any(|c| c.owner.as_str().contains("Compute"))
        );
    }

    #[test]
    fn test_cpp_helpers_ambiguity_and_scopes() {
        assert_eq!(join_scope("ns", ""), "ns");
        assert_eq!(join_scope("", "cls"), "cls");
        assert_eq!(strip_template_args("Foo<int>"), "Foo");

        let mut index = BTreeMap::new();
        index.insert("a.cpp::Foo::do".to_string(), SymbolId::new("a.cpp#m:do"));
        index.insert("b.cpp::Bar::do".to_string(), SymbolId::new("b.cpp#m:do"));
        let call_ctx = CallContext {
            symbols: &[],
            index: &index,
            fp_names: BTreeSet::new(),
        };
        assert_eq!(resolve_unique_short_name(&call_ctx, "do"), None);
        assert_eq!(resolve_unique_suffix(&index, "do"), None);

        let sym = Symbol {
            stable_id: SymbolId::new("a.cpp#class:X:overload:0"),
            language_id: "cpp".to_string(),
            kind: "class".to_string(),
            qualified_name: "a.cpp::X".to_string(),
            range: None,
            normalized_signature: None,
            visibility: Visibility::Public,
        };
        let resolved = resolve_extracted_id(
            std::slice::from_ref(&sym),
            SymbolId::new("a.cpp#class:X"),
            "a.cpp::X".to_string(),
        );
        assert_eq!(resolved, sym.stable_id);
    }

    #[test]
    fn test_cpp_remaining_edge_and_helper_branches() {
        let adapter = CppAdapter::new();
        let ctx = ParseContext::new(".");
        let file = test_file_unit("src/edges_cov.cpp");
        let src = r#"
/* DO NOT EDIT */
struct OnlyFwd;
enum OnlyEnumFwd : int;
struct { int anon_field; } anon_instance;
enum { ANON_ONE, ANON_TWO };
int top_helper() { return 1; }
int top_init = top_helper();
namespace a::b {
struct Scoped {
    int m(int x) { return x; }
};
int (not_fp)(int x);
}
int a::b::Scoped::m(int x);
template <typename T>
struct Box { T val; };
template <>
struct Box<int> { int val; };
"#;
        let parsed = adapter.parse(&ctx, &file, src).unwrap();
        assert_eq!(parsed.coverage, CoverageState::Partial);
        let symbols = adapter.extract_symbols(&parsed).unwrap();
        assert!(
            symbols
                .iter()
                .any(|s| s.qualified_name.ends_with("::ANON_ONE"))
        );
        assert!(symbols.iter().any(|s| s.qualified_name.ends_with("::Box")));
        let edges = adapter
            .extract_edges(&parsed, &symbol_index_of(&symbols))
            .unwrap();
        assert!(edges.iter().any(|e| {
            e.kind == EdgeKind::Calls && e.source.as_str() == "file::src/edges_cov.cpp"
        }));

        // Exercise helper fallback branches directly.
        let tree = adapter.parse_tree("int f() { return 0; }\n").unwrap();
        let root = tree.root_node();
        assert_eq!(cpp_declarator_name(root, ""), None);
        assert!(!subtree_contains_kind(root, "nonexistent_kind"));
        assert!(direct_callable(root, "").is_none());
        assert_eq!(function_parameters(root, ""), "()");
        assert!(!is_function_pointer_declarator(root));
        assert_eq!(strip_template_args("Plain"), "Plain");

        // Exercise qualified_identifier / template_identifier inside cpp_declarator_name.
        let q_tree = adapter
            .parse_tree("int Foo::bar = 1;\ntemplate <> struct Box<int> {};\n")
            .unwrap();
        let mut stack = vec![q_tree.root_node()];
        while let Some(n) = stack.pop() {
            if matches!(n.kind(), "qualified_identifier" | "template_identifier") {
                let _ =
                    cpp_declarator_name(n, "int Foo::bar = 1;\ntemplate <> struct Box<int> {};\n");
            }
            let mut cursor = n.walk();
            for c in n.children(&mut cursor) {
                stack.push(c);
            }
        }

        // Exercise edge_source_for min_by comparator with overlapping callables.
        let call_tree = adapter.parse_tree("void g() { helper(); }\n").unwrap();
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
            language_id: "cpp".to_string(),
            kind: "function".to_string(),
            qualified_name: format!("src/edges_cov.cpp::{id}"),
            range: Some(SourceLocation {
                path: "src/edges_cov.cpp".to_string(),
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
        let file_sym = SymbolId::new("file::src/edges_cov.cpp");
        let picked = adapter.edge_source_for(
            call_node.unwrap(),
            "src/edges_cov.cpp",
            &file_sym,
            &overlap_ctx,
        );
        assert_eq!(picked.as_str(), "a#fn:inner");
    }
}
