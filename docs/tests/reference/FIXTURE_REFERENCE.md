# Fixture Reference

Complete reference for all test fixtures in the SynEvid test infrastructure.

---

## Repository Fixtures — `tests/fixtures/repos/`

Each fixture is a self-contained repository with source code and a `MANIFEST.json` describing expected analysis results.

### Fixture Structure

```
tests/fixtures/repos/<fixture-name>/
├── MANIFEST.json          # Expected symbols, edges, invariants, verdicts
├── src/                   # Source code (language-specific)
├── Cargo.toml             # Rust projects
├── package.json           # TypeScript/Node projects
├── pyproject.toml         # Python projects
├── go.mod                 # Go projects
└── ...                    # Additional language files
```

### MANIFEST.json Schema

```json
{
  "fixture": "fixture-name",
  "language": "rust|typescript|python|go|java|kotlin|csharp|c|cpp|multi",
  "expected": {
    "symbols": 42,
    "edges": 15,
    "invariants": {
      "pass": 3,
      "fail": 0,
      "partial": 1,
      "unknown": 0
    },
    "verdict": "PASS|FAIL|PARTIAL"
  },
  "description": "Human-readable description"
}
```

---

## Core Fixtures

### `minimal`
- **Language**: Rust
- **Structure**: 1 file (`src/lib.rs`), 1 function, 0 edges
- **Purpose**: Baseline sanity check, fastest execution
- **Expected**: 1 symbol, 0 edges, PASS

### `rust_lib`
- **Language**: Rust
- **Structure**: Real crate subset (serde-like), multiple modules
- **Purpose**: Real-world Rust crate analysis
- **Expected**: ~50 symbols, ~30 edges, PASS

### `ts_monorepo`
- **Language**: TypeScript
- **Structure**: Nx-style monorepo with `packages/core/src/index.ts`, `packages/ui/src/index.ts`
- **Purpose**: Monorepo resolution, cross-package imports
- **Expected**: ~30 symbols, ~20 edges, PASS

### `python_pkg`
- **Language**: Python
- **Structure**: Package with C extensions (`src/mypkg/__init__.py`)
- **Purpose**: Python analysis, C extension handling
- **Expected**: ~25 symbols, ~15 edges, PARTIAL (C extensions)

### `go_module`
- **Language**: Go
- **Structure**: Module with CGO (`main.go`)
- **Purpose**: Go analysis, CGO handling
- **Expected**: ~20 symbols, ~10 edges, PARTIAL (CGO)

### `git_complex`
- **Language**: Rust
- **Structure**: 100 commits, 5 branches, merges, rebases
- **Purpose**: Git history analysis, temporal queries
- **Expected**: 100 commits traversed, temporal queries valid

---

## Impact Analysis Fixtures

### `impact_baseline`
- **Language**: Rust
- **Structure**: Base crate with `calculate` function calling `helper`
- **Purpose**: Baseline for impact analysis
- **Expected**: 2 functions, 1 call edge

### `impact_add_function`
- **Language**: Rust
- **Change**: Add new function `new_feature` called by `calculate`
- **Purpose**: Verify blast radius expands correctly
- **Expected**: Blast radius includes `new_feature`

### `impact_delete_function`
- **Language**: Rust
- **Change**: Remove `helper` function
- **Purpose**: Verify blast radius contracts correctly
- **Expected**: `calculate` impacted (lost dependency)

### `impact_change_signature`
- **Language**: Rust
- **Change**: `calculate(a: i32) -> i32` → `calculate(a: i32, b: i32) -> i32`
- **Purpose**: Signature change propagates to callers
- **Expected**: Callers flagged as breaking

### `impact_add_import`
- **Language**: Rust
- **Change**: Add `use crate::external::dependency;`
- **Purpose**: Import addition tracked in blast radius
- **Expected**: New dependency edge tracked

---

## Verification Fixtures

### `verify_invariants_pass`
- **Language**: Rust
- **Structure**: Clean code, no cycles, no unused
- **Expected**: All invariants PASS, coverage VERIFIED

### `verify_invariants_fail`
- **Language**: Rust
- **Structure**: Intentional cycle `a → b → a`
- **Expected**: Cycle invariant FAIL, coverage VERIFIED

### `verify_partial`
- **Language**: Rust
- **Structure**: Dynamic import `import(path)` 
- **Expected**: PARTIAL coverage, dynamic import flagged UNKNOWN

### `verify_unknown`
- **Language**: Rust
- **Structure**: `eval()`, FFI calls, generated code
- **Expected**: UNKNOWN coverage, eval/FFI flagged UNKNOWN

---

## Session Fixtures

### `session_basic`
- **Language**: Rust
- **Structure**: Single file, single edit
- **Purpose**: Basic session start/edit/close
- **Expected**: 1 session step recorded

### `session_complex`
- **Language**: Rust
- **Structure**: Multi-file, multi-commit session
- **Purpose**: Complex forensic trajectory
- **Expected**: Multiple steps, replay valid

### `session_replay`
- **Language**: Rust
- **Structure**: Pre-recorded session with divergence
- **Purpose**: Replay with intentional divergence
- **Expected**: Divergence detected, evidence captured

---

## Cross-Client Fixture

### `cross_client`
- **Language**: Multi (Rust, TypeScript, Python, Go; C/C++ repos classify via `autopsy-repo::classify_language` since evidence 133)
- **Structure**: Identical symbol graph across languages
- **Purpose**: CLI/TUI/MCP/Web digest parity
- **Expected**: Identical envelope digests across all clients

---

## Chaos Fixtures — `tests/fixtures/repos/chaos/`

| Fixture | Purpose | Trigger |
|---------|---------|---------|
| `corrupt_sqlite/` | Corrupt SQLite WAL | Truncate WAL, flip bytes |
| `truncate_git/` | Truncate git pack/index | Delete pack file |
| `deleted_objects/` | Delete referenced git objects | Delete blobs/trees |
| `read_only/` | Read-only repository | `chmod 555` |

Each chaos fixture includes source code to trigger the condition and expected error handling behavior.

---

## Golden Fixtures — `tests/fixtures/golden/`

### Envelopes (`envelopes/`)
| File | Purpose |
|------|---------|
| `baseline_minimal.bin` | Minimal repo baseline envelope |
| `impact_add_function.bin` | Impact analysis envelope |
| `verify_pass.bin` | Successful verification envelope |
| `verify_fail.bin` | Failed verification envelope |
| `verify_partial.bin` | Partial coverage envelope |

### Receipts (`receipts/`)
| File | Purpose |
|------|---------|
| `baseline_receipt.json` | Baseline evidence receipt |
| `impact_receipt.json` | Impact analysis receipt |
| `verify_receipt.json` | Verification receipt |

### Schemas (`schemas/`)
| File | Purpose |
|------|---------|
| `evidence-envelope.schema.json` | JSON Schema for EvidenceEnvelope |
| `receipt.schema.json` | JSON Schema for EvidenceReceipt |

### Digests (`digests/`)
| File | Purpose |
|------|---------|
| `SHA256SUMS.txt` | SHA256 checksums for all golden fixtures |

---

## Adding New Fixtures

### 1. Create Repository Structure
```bash
mkdir -p tests/fixtures/repos/new-fixture/src
```

### 2. Add Source Code
Place language-appropriate source files in `src/`.

### 3. Create MANIFEST.json
```json
{
  "fixture": "new-fixture",
  "language": "rust",
  "expected": {
    "symbols": 10,
    "edges": 5,
    "invariants": {
      "pass": 2,
      "fail": 0,
      "partial": 0,
      "unknown": 0
    },
    "verdict": "PASS"
  },
  "description": "New fixture for testing X"
}
```

### 4. Generate Golden Fixtures (First Run)
```bash
make generate-golden
```

This executes integration tests once to produce golden envelope binaries in `tests/fixtures/golden/envelopes/`.

### 5. Update Test Catalog
Add entry to `docs/tests/reference/TEST_CATALOG.md`.

---

## Fixture Validation

Run fixture validation:
```bash
cargo test -p tests_integration --lib test_repo_lifecycle_minimal -- --nocapture
```

Validates:
- Fixture loads correctly
- MANIFEST.json matches actual analysis
- Golden envelope matches expected digest
- Invariants evaluate as expected