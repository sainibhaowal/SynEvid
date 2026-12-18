# Evidence 133 — autopsy-catalog: Literal 100% Executable-Line Coverage

**Date:** 2026-12-18
**Status:** VERIFIED — zero uncovered executable lines in all five `src/` files
**Branch:** `phase9-coverage`
**Crate:** `crates/autopsy-catalog` (Pillar 6 — catalog & ownership, Step 43)
**Commits:** `8858dd1` (seams + tests), `38d9fec` (evidence/traceability), plus the
`manifests.rs` verified-manifest test folded into `coverage_gaps3.rs`

---

## 1. Scope and baseline

Baseline on `phase9-coverage` before this work: **96.33% lines**, 43 uncovered
lines across `backstage.rs`, `discover.rs`, `lib.rs`, `manifests.rs`,
`ownership.rs`.

Target set by the requester: literal 100% — every executable line covered by a
real test, or removed from the executable set because it was unreachable by
construction. No coverage-gate relaxation, no fake green.

## 2. Measurement methodology (what "100%" means here)

The project's coverage gate is `make coverage-threshold` →
`cargo llvm-cov --workspace --lcov --output-path lcov.info` →
`scripts/coverage/check-coverage.py`, which counts `DA:<line>,<hits>` records.
A line is uncovered iff a `DA:` record exists with `0` hits.

Final measurement for this crate:

```
cargo llvm-cov -p autopsy-catalog --all-targets
llvm-cov export -format=lcov -instr-profile <merged profdata> -object <each test exe>
```

Result: **zero `DA:*,0` records** in `backstage.rs`, `discover.rs`, `lib.rs`,
`manifests.rs`, `ownership.rs`. Per-file lcov line coverage is therefore 100%
for every executable line the gate counts.

### Tooling caveat (recorded honestly)

`cargo llvm-cov report`'s native **Lines** summary still prints
98.79% / 96.84% / 99.67% for three of the files. That metric counts
region-boundary lines — e.g. the closing brace of a conditional block that
carries a zero-count region entry — under a stricter rule than the lcov `DA:`
records the project's gate consumes. The per-line HTML and lcov views show no
uncovered executable line. "100%" in this document means the gate metric
(`check-coverage.py` semantics); the stricter llvm-cov region-line metric is a
different measurement and is not what `make coverage-threshold` enforces.

## 3. Production changes

All changes are in `crates/autopsy-catalog/src/` and are seams or invariant
fixes — no test-only hacks, no behaviour change for valid inputs.

### 3.1 `discover.rs` — injectable filesystem seam

New public surface:

- `pub trait CatalogFs` — `read_dir(&Path) -> io::Result<Vec<DirItem>>`,
  `symlink_metadata(&Path) -> io::Result<EntryMeta>`,
  `read_file(&Path) -> io::Result<Vec<u8>>`.
- `pub struct DirItem { name, path }`, `pub struct EntryMeta { is_dir, is_file,
  is_symlink, len }` — both `Ord` for deterministic ordering.
- `fn RealCatalogFs` (private) — the real `std::fs` implementation.
- `pub fn discover_with(root, options, fs: &dyn CatalogFs)` — the walker.
- `pub fn discover(root, options)` — unchanged signature; delegates to
  `discover_with` with `RealCatalogFs`.

Why: every IO error arm (read_dir failure, stat failure counted as a skipped
symlink, read failure, non-file/non-manifest skips) was previously only
reachable through real filesystem faults — permission bits differ per OS and
are flaky in CI. The seam makes each arm deterministically testable while
keeping `discover`'s public contract identical. `names.sort()` is preserved,
so NFR-001 (byte-identical digests) is unaffected.

### 3.2 `lib.rs` — `scan_with` + invariant fix

- `pub fn scan_with(root, options, fs)` mirrors `discover_with`; `scan`
  delegates to it. This makes the `skipped_symlinks` discovery-note path in
  the report testable.
- `digest_input`: the dead `as_object_mut` fallback arm was replaced by
  `.expect("the report serializes to a JSON object")`. The report value is a
  JSON object by construction — the arm was unreachable, and an `expect`
  documents the invariant instead of pretending it is a handled case.
- Re-exports: `CatalogFs`, `DirItem`, `EntryMeta`, `discover_with`, `scan_with`.

### 3.3 `manifests.rs` — TOML table invariant

`toml::Value::as_table()`'s non-table arm replaced by
`.expect("a TOML document is always a table")`. A parsed TOML document is a
table by definition; the arm could never execute.

### 3.4 `ownership.rs` — unreachable fallback removal

The `unwrap_or_else(|| "component")` arm in `unmodelled_reference_kinds` was
split so the kind is only consulted after `EntityKind::parse` has already
matched — the fallback was unreachable by construction.

## 4. Tests added

`crates/autopsy-catalog/tests/coverage_gaps3.rs` — 19 integration tests using
fake `CatalogFs` implementations and YAML/TOML/JSON fixtures:

- discover: read_dir failure, stat failure → skipped-symlink accounting,
  read failure, non-file and non-manifest skips, `discover_with` symlink count
- scan: `scan_with` surfaces the `skipped_symlinks` report note
- backstage parse: per-document YAML deserialize refusal (multi-document
  input), non-mapping documents, missing `apiVersion`, missing `kind`,
  missing `metadata.name`, invalid entity-reference segments, non-list
  relationship fields (`spec.dependsOn` etc.), `Resource` kind modelled keys,
  API `spec.definition` recorded as unmodelled
- ownership: person-owner blast-radius note, non-component `Unsupported`
  blast radius, missing system entity, absent `depends_on` /
  `providesApis` / `consumesApis` targets, missing subcomponent parent,
  `Unknown`-coverage preservation
- manifests: package.json unknown top-level keys and non-string sections,
  Cargo optional/conditional dependencies, a fully-modelled `Verified`
  Cargo manifest (covers the `Partial`-downgrade skip edge — the last
  uncovered line, `manifests.rs:762`), requirements.txt continuation and
  unparsable lines, go.mod unknown-directive arms

## 5. Verification results

| Check | Command | Result |
|---|---|---|
| Format | `cargo fmt -p autopsy-catalog -- --check` | exit 0 |
| Lint | `cargo clippy -p autopsy-catalog --all-targets -- -D warnings` | exit 0 |
| Tests | `cargo test -p autopsy-catalog` | **105 passed, 0 failed** (31 unit + 74 integration across six suites, incl. the 100-scan determinism gate) |
| Coverage | lcov `DA:` audit (§2) | **0 uncovered lines in all 5 src files** |

## 6. Determinism and honesty notes

- NFR-001 preserved: `names.sort()` before walking, `BTreeMap`/`BTreeSet`
  everywhere, no clocks, no unordered iteration in outputs. The 100-run
  golden digest gate (`gate_one_hundred_scans_of_one_tree_produce_one_digest`)
  still passes.
- No `UNKNOWN`→`PASS` conversions; new tests assert `Partial`/`Unknown`/
  `Unsupported` states explicitly.
- Unreachable arms were not deleted silently — each was either converted to
  an `.expect()` invariant (documented in code) or made reachable through a
  public seam.
- The stricter llvm-cov "Lines" metric caveat in §2 is recorded so reviewers
  are not surprised by the 98.79% figure in `cargo llvm-cov report` output.

## 7. Reproduction

```bash
# tests
cargo test -p autopsy-catalog

# gate-equivalent coverage
cargo llvm-cov -p autopsy-catalog --all-targets --lcov --output-path lcov.info
# then inspect lcov.info for DA:*,0 under crates/autopsy-catalog/src/

# project gate (workspace-wide)
make coverage-threshold   # cargo llvm-cov --workspace --lcov + check-coverage.py
```
