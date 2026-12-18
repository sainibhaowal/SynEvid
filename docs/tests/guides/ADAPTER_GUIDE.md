# Language Adapter Implementation Guide

Guide for implementing new language adapters for the SynEvid engine.

---

## Overview

Language adapters implement the `LanguageAdapter` trait to provide symbol extraction, contract inference, and dependency analysis for a specific programming language.

---

## Adapter Trait

```rust
pub trait LanguageAdapter: Send + Sync {
    fn language_id(&self) -> &str;
    fn version(&self) -> &str;
    fn capabilities(&self) -> &AdapterCapabilities;
    fn discover(&self, path: &Path) -> bool;
    fn parse(
        &self,
        context: &ParseContext,
        file: &FileUnit,
        content: &str,
    ) -> Result<ParsedFile, AdapterError>;
    fn extract_symbols(&self, parsed: &ParsedFile) -> Result<Vec<Symbol>, AdapterError>;
    fn extract_edges(
        &self,
        parsed: &ParsedFile,
        symbol_index: &BTreeMap<String, SymbolId>,
    ) -> Result<Vec<Edge>, AdapterError>;
    fn extract_contracts(&self, parsed: &ParsedFile) -> Result<Vec<Contract>, AdapterError>;
}
```

### ParseContext
```rust
struct ParseContext {
    project_root: PathBuf,
    options: BTreeMap<String, String>,
}
```

### ParsedFile
```rust
struct ParsedFile {
    file: FileUnit,
    syntax_valid: bool,
    coverage: CoverageState,
    diagnostics: Vec<ParseDiagnostic>,
    dynamic_constructs: Vec<DynamicConstruct>,
    raw_ast_summary: String,
    source_content: Option<String>,
}
```

---

## Required Implementations

### 1. Symbol Extraction
Extract all declarations with stable identifiers:

```rust
fn extract_symbols(&self, ctx: &ParseContext) -> Vec<Symbol> {
    // For each declaration:
    Symbol {
        stable_id: SymbolId::new(&format!("{}::{}", ns, name)),
        name: name.to_string(),
        qualified_name: format!("{}::{}", ns, name),
        kind: SymbolKind::Function, // or Method, Class, etc.
        visibility: Visibility::Public,
        declaring_file: ctx.file_path.to_string_lossy().to_string(),
        declaration_span: SourceLocation { ... },
        normalized_signature: Some(self.normalize_signature(&decl)),
        generic_params: vec![],
        is_async: false,
        is_const: false,
        is_unsafe: false,
    }
}
```

### 2. Identity Construction
**Never use line numbers for identity.** Use canonical namespace hierarchy:

```rust
// Good: namespace + name + kind
SymbolId::new("my_crate::module::function")

// Bad: file + line number
SymbolId::new("src/lib.rs:42")
```

### 3. Signature Normalization
Normalize signatures for contract comparison:

```rust
fn normalize_signature(&self, sig: &Signature) -> String {
    // Remove whitespace, normalize types
    // Sort generic parameters
    // Canonicalize lifetimes
}
```

### 4. Call Edge Resolution
Resolve calls in tiers (honesty tiers):

1. **Same-file binding** — Direct resolution
2. **`this.` method** — Receiver type resolution
3. **`new` class** — Constructor resolution
4. **Import-resolved** — Exactly one same-named symbol in target module
5. **Typed receivers** — Declared field/parameter/local types
6. **Ambiguous/untyped** → `Partial` coverage, name-level target

```rust
fn resolve_call(&self, caller: &Symbol, callee_name: &str, ctx: &Context) -> Edge {
    match resolution_tier(caller, callee_name, ctx) {
        Tier::Resolved(target) => Edge::resolved(caller.id, target.id),
        Tier::NameLevel(name) => Edge::partial(caller.id, name),
    }
}
```

### 5. Coverage Honesty
Emit explicit coverage states:

```rust
fn coverage_for(&self, construct: &Construct) -> CoverageState {
    match construct {
        Construct::DynamicImport(_) => CoverageState::Unknown,
        Construct::Eval(_) => CoverageState::Unknown,
        Construct::Reflection(_) => CoverageState::Partial,
        Construct::Generated(_) => CoverageState::Partial,
        Construct::UnsafeBlock(_) => CoverageState::Partial,
        Construct::Resolved(_) => CoverageState::Verified,
    }
}
```

**Never** convert `Unknown`/`Partial` → `Verified`/`Pass`.

---

## Language-Specific Requirements

### TypeScript/JavaScript
- **Parser**: tree-sitter-typescript (TS + TSX)
- **Imports**: Canonicalize relative (`./foo`), package specifiers
- **Generics**: Normalize type parameters
- **Overloads**: Deterministic `:overload:N` suffixes
- **Dynamic**: `import()`, `require()`, `eval()` → `Unknown`

### Python
- **Parser**: tree-sitter-python
- **Imports**: Relative/absolute resolution
- **C Extensions**: Mark `Partial` (code outside analyzed bytes)
- **Dynamic**: `importlib`, `__import__`, `eval` → `Unknown`
- **Metaprogramming**: `__getattr__`, `__getattribute__` → `Partial`

### Go
- **Parser**: tree-sitter-go
- **CGO**: `Unknown` (code outside analyzed bytes)
- **Generics**: `unsafe`, `//go:generate` → `Partial`
- **Imports**: Package dirs via `go_import:` provenance
- **Pointer Receivers**: Assert `mutates-receiver`

### Rust
- **Parser**: tree-sitter-rust
- **Bridge**: Prefer `<path>.rs` over `<path>/mod.rs`
- **`include!`**: `Unknown`
- **Macros**: Expand or mark `Partial`

### Java/Kotlin
- **Parser**: tree-sitter-java
- **Reflection**: `Partial`
- **Annotation Processing**: `Partial`

### C#
- **Parser**: tree-sitter-c-sharp
- **Reflection**: `Partial`
- **Source Generators**: `Partial`

### C (`autopsy-adapter-c`, added 2026-12-13)
- **Parser**: tree-sitter-c (0.23.4), extensions `c`, `h`
- **Imports**: `#include "…"` probes the including file's directory, then the project root; `#include <…>` probes the root; unresolved includes stay name-level `Partial`
- **Dynamic**: `dlopen`/`dlsym` → `Unknown` (DynamicImport), function-pointer calls → `Unknown` (ReflectionOrProxy), inline asm → `Partial`
- **Symbols**: functions + prototypes, struct/union/enum types with fields/enumerators, typedefs, globals

### C++ (`autopsy-adapter-cpp`, added 2026-12-13)
- **Parser**: tree-sitter-cpp (0.23.4), extensions `cpp`, `cc`, `cxx`, `c++`, `hpp`, `hh`, `hxx`, `h++`
- **Names**: namespace/class-qualified (`file::ns::Class::method`); base classes → `Inherits` edges
- **Dynamic**: `virtual` declarations → `Partial` (dispatch not resolved), plus the C dynamic set
- **Limits (declared)**: `.h` headers classify as C (`classify_language`); template instantiation semantics and overload selection are name-level only

---

## Registration

### Build System
Add to `crates/autopsy-adapter-<lang>/Cargo.toml`:
```toml
[package]
name = "autopsy-adapter-<lang>"
version.workspace = true
edition.workspace = true

[dependencies]
autopsy-adapter-api = { path = "../autopsy-adapter-api" }
tree-sitter-<lang> = "0.23"
```

### Registry Registration
In `crates/autopsy-cli/src/lib.rs`:
```rust
use autopsy_adapter_<lang>::<Lang>Adapter;

RuntimeLanguagePlugin {
    plugin_id: "lang.<lang>",
    display_name: "<Lang> Analyzer",
    language_name: "<Lang>",
    extensions: &[".<ext>"],
    adapter_factory: |root| Arc::new(<Lang>Adapter::with_root_dir(root)),
    default_root: root.to_path_buf(),
}
```

### Full wiring checklist (all sites, learned the hard way)
Registry registration alone is **not** sufficient — hard-coded dispatch
fallbacks silently misparse unknown languages as TypeScript. A complete
adapter landing touches:
1. Workspace `Cargo.toml` members + `Cargo.lock` (via cargo).
2. `crates/autopsy-cli`: dependency, `register_builtin_language_plugins`, `is_analyzed_language`, `analyze_contents` instantiation, and **every** `match …language` fallback (single-file, buffer, overlay, assemble).
3. `crates/autopsy-git-engine/src/semantic.rs`: dependency, instantiation, `adapter_for` arm.
4. `crates/autopsy-repo/src/lib.rs`: `classify_language` extension mapping + `is_text_language`.
5. `apps/synevid-ui/src/{indexer,server}.rs` language lists; `crates/autopsy-cli/src/init.rs` detection + include globs.
6. `THIRD_PARTY_NOTICES.md` grammar row; UI capability counts if hard-coded.

Registered today: TypeScript/JavaScript, Python, Go, Rust, Java/Kotlin, C#, C, C++.

---

## Conformance Testing

### Required Test Suite
All adapters must pass `verify_adapter_conformance`:
```rust
// In crate tests (inline #[cfg(test)] module in the adapter's lib.rs)
#[test]
fn test_lang_adapter_conformance() {
    let adapter = <Lang>Adapter::with_root_dir(&root);
    autopsy_adapter_api::conformance::verify_adapter_conformance(
        &adapter,
        VALID_SOURCE,    // must parse Verified with >=1 symbol and >=1 edge
        INVALID_SOURCE,  // must be syntax-invalid with diagnostics
        DYNAMIC_SOURCE,  // must never be Verified; dynamic_constructs non-empty
        "test.<ext>",    // filename carrying a supported extension
    );
}
```

### Conformance Checks
- Symbol identity stability across edits
- Signature normalization round-trip
- Call edge resolution accuracy
- Coverage state accuracy
- Import resolution correctness
- Export enumeration completeness

---

## Testing Checklist

| Category | Test |
|----------|------|
| Symbol extraction | All declaration kinds |
| Identity stability | Line shifts, comments |
| Signature normalization | Generics, overloads |
| Call resolution | Same file, import, typed, ambiguous |
| Coverage honesty | Dynamic, eval, reflection |
| Import resolution | Relative, absolute, package |
| Export enumeration | Public, re-exports |
| Error handling | Malformed syntax |
| Performance | Large files, many files |

---

## CI Integration

Add to `.github/workflows/ci.yml`:
```yaml
- name: Test <Lang> Adapter
  run: cargo test -p autopsy-adapter-<lang> --all-targets -- --nocapture
```

---

## Common Pitfalls

| Pitfall | Solution |
|---------|----------|
| Line-based identity | Use namespace hierarchy |
| Signature hash in identity | Separate identity from shape |
| Silent fallback to `Verified` | Explicit `Unknown`/`Partial` |
| Import resolution ambiguity | Return name-level `Partial` |
| Line/column drift | Use byte offsets, not lines |
| Generated code | Mark `Partial` |
| Macro expansion | Expand or mark `Partial` |