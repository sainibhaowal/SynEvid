# Evidence 137 — Rust production dependency upgrade (Dependabot `rust-prod-dependencies`)

**Date:** 2026-12-17
**Scope:** Apply the Dependabot `rust-prod-dependencies` group update end to end and
verify the full workspace (format, clippy `-D warnings`, all tests, `cargo audit`).
**Trees:** working tree on top of local `main` (parallel in-flight edits to
`crates/autopsy-daemon`, `apps/synevid-ui`, docs and test crates were preserved,
not reverted). No commit was made by this workstream.

---

## 1. Versions pinned / resolved

| Crate | Manifest pin after upgrade | Resolved in `Cargo.lock` |
|---|---|---|
| serde | `1` (workspace) | 1.0.230 |
| serde_json | `1` / `1.0` | 1.0.157 |
| thiserror | `2` | 2.0.21 |
| blake3 | `1.5` | 1.8.9 |
| clap | `4` / `4.5` | 4.6.10 |
| toml | `1.2` | 1.2.3+spec-1.1.0 |
| ignore | `0.4` | 0.4.35 |
| rusqlite | `0.44` (`bundled`) | 0.44.0 (libsqlite3-sys 0.41.0) |
| flate2 | `1` (`rust_backend`) | 1.1.11 |
| sha1 | `0.11` | 0.11.0 |
| crossterm | `0.29` | 0.29.0 |
| notify | `9` | 9.0.0 |
| chrono | `0.4` | 0.4.46 |
| jsonschema | `0.61` | 0.61.2 |
| bincode | `2` with `serde` feature (see §2) | 2.0.1 |
| schemars | `1` | 1.2.3 |
| axum | `0.8` | 0.8.9 |
| parking_lot | `0.13` | 0.13.0 |
| serial_test | `4` | 4.0.1 |
| dirs | `7` | 7.0.0 |
| wasmi | `2` (transitive via `autopsy-wasm-plugin`) | 2.0.6 |
| wat | `1` (transitive) | 1.264.0 |
| tree-sitter | `0.27.0` (all adapters) | 0.27.3 |
| tree-sitter-python | `0.25` | 0.25.0 |
| tree-sitter-go | `0.25.0` | 0.25.0 |
| tree-sitter-rust | `0.24.2` | 0.24.2 |
| tree-sitter-c-sharp | `0.24.0` | 0.24.0 |

`cargo update` was run afterwards to pull the latest compatible patch releases for
the whole graph (serde 1.0.230, serde_json 1.0.157, blake3 1.8.9, clap 4.6.10,
wasmi 2.0.6, wat 1.264.0, rustix 1.1.6, etc.). Duplicates still present
transitively: `sha1` 0.10.7 (via `tungstenite`), `toml` 0.8.23 (via `figment`),
`parking_lot` 0.12.5 (via `crossterm`/`referencing`/`serial_test`/`tokio`).
Internal workspace path crates remain at `0.7.2` (the Dependabot `0.7.1 → 0.7.5`
entries are release-please version lines, not dependency content changes).

## 2. bincode 3.0.0 is a poisoned publish — pinned to 2.0.1

`bincode 3.0.0` on crates.io is not a working release: `src/lib.rs` contains
`compile_error!("https://xkcd.com/2347/")`. The workspace pins
`bincode = { version = "2", features = ["serde"] }` and `autopsy-envelope`
uses the workspace dependency.

Migration in `crates/autopsy-envelope/src/lib.rs`:

- `EvidenceEnvelope::to_bytes()` → `bincode::serde::encode_to_vec(self, bincode::config::standard())`.
- `EvidenceEnvelope::from_bytes()` → `bincode::serde::decode_from_slice(bytes, bincode::config::standard())`.
- Removed the `impl From<bincode::Error> for EnvelopeError` shim; bincode 2's
  error type differs and the two call sites map errors explicitly to
  `EnvelopeError::Serialization`.

Committed golden envelopes (`tests/fixtures/golden/envelopes/*.bin`) are
JSON-serialized envelopes and were left byte-for-byte unchanged; stale
"bincode v1 cannot encode `serde_json::Value`" comments in
`tests/fixtures_gen/src/generate.rs`, `tests/support/src/evidence.rs`,
`tests/fixtures/golden/README.md` were updated to state the real reason
(wire-format stability across bincode major versions).

## 3. API / compatibility migrations

- **jsonschema 0.16 → 0.61** (`tests/schema_validation/src/lib.rs`):
  `JSONSchema::compile` replaced by `jsonschema::validator_for(schema) ->
  Validator`; `Validator::validate` returns `Result<(), ValidationError>`;
  negative assertion uses `Validator::is_valid`. All schemas (draft-07 and
  2020-12) compile and validate.
- **axum 0.7 → 0.8** (`crates/autopsy-daemon/src/server.rs`): wildcard CORS
  preflight route `"/*path"` → `"/{*path}"` (axum 8's matchit syntax rejects
  the old form at router build time).
- **schemars 0.8 → 1.2** (`autopsy-envelope`, `autopsy-protocol`): derive
  usage compiles unchanged; `schema_for!` output was not regenerated into
  tracked `schemas/*.schema.json` / generated TS types (moving from draft-07 to
  2020-12 is a separate schema change, out of scope for a dependency bump).
- **tree-sitter 0.25.10 → 0.27.0** across all 8 adapters, with grammar
  companions bumped where the old grammar was ABI-15/0.23-only
  (python 0.25, go 0.25.0, rust 0.24.2, c-sharp 0.24.0).
- `sha1 0.11`: `Sha1::new()` / `Digest` usage unchanged.

## 4. Pre-existing lint/gate fixes surfaced by `--all-targets` and `-D warnings`

These were already failing in the in-flight tree and were fixed minimally so
the upgrade verification gates can pass:

- `crates/autopsy-git-engine/src/semantic.rs`: `#[allow(clippy::too_many_arguments)]`
  on private `adapter_for` (9 args after adapter additions).
- `crates/autopsy-mining/tests/coverage_gaps.rs`: `assert_eq!(bool, true)` →
  `assert!(bool)` (`clippy::bool_assert_comparison`).
- `crates/autopsy-contracts-distributed/tests/coverage_gaps.rs`:
  `Some(&d.root).filter(|_| false).or(...)` → `false.then_some(&d.root).or(...)`
  (`clippy::some_filter`).
- `tests/{chaos,cli-e2e,integration,security,soap,unit}/src/lib.rs`: added
  `#![cfg(test)]` so the plain lib target is empty (the modules' deps are
  dev-dependencies after commit `061baea`; mirrors existing `tests/stress`).
- `tests/chaos/src/truncate_git_pack.rs`: removed unreachable duplicate
  `break;` in the Windows branch (`unreachable_code`).
- `crates/autopsy-daemon/src/server.rs`: dropped the unused `use uuid::Uuid`
  import (concurrent request-id middleware uses the qualified path).

## 5. Supply-chain policy

- `deny.toml`: removed advisory ignores that are now patched by the upgraded
  lockfile — `serde_json` RUSTSEC-2026-0649 / RUSTSEC-2026-0650 / RUSTSEC-2026-0659
  (now 1.0.157) and `rustix` RUSTSEC-2026-0486 (now 1.1.6). Retained the
  informational unmaintained ignores for bincode (updated comment to 2.0.1),
  chrono, and h2 RUSTSEC-2026-0258.
- `cargo audit` (advisory DB 1659 advisories, 545 locked crates): **0
  vulnerabilities**; 3 informational `unmaintained` warnings:
  - `bincode 2.0.1` — RUSTSEC-2025-0141 (no patched release; bincode 3.0.0 is a
    non-compiling poison, see §2)
  - `chrono 0.4.46` — RUSTSEC-2026-0543 (no fixed upgrade)
  - `unsafe-libyaml 0.2.11` — RUSTSEC-2025-0092 (transitive via `serde_yaml`)
  `cargo audit` exits 1 on warnings by default.

## 6. Verification telemetry

| Gate | Command | Result |
|---|---|---|
| Format | `cargo fmt --all -- --check` | exit 0 |
| Clippy | `cargo clippy --workspace --all-targets -- -D warnings` | exit 0 (no errors; only cargo manifest warnings for unused deps/profiles) |
| Tests | `cargo test --workspace --all-targets` | exit 0 — 100 suites ok, 1175 passed, 9 ignored, 0 failed |
| Audit | `cargo audit` | 0 vulnerabilities; 3 unmaintained warnings (see §5) |

Compile check of all targets (`cargo test --workspace --all-targets --no-run`)
also exits 0.

Targeted suites run first in isolation and green: `autopsy-envelope`,
`autopsy-protocol`, `schema_validation`, `autopsy-storage`, `autopsy-git-engine`,
`autopsy-temporal`, `autopsy-catalog`, `autopsy-repo`, `autopsy-wasm-plugin`,
all 8 `autopsy-adapter-*` crates, `autopsy-cli`, `autopsy-daemon`,
`synevid-ui`, `synevid-lsp`, and the remaining core crates.

## 7. Files touched by this workstream

- Manifests: `Cargo.toml`, `crates/autopsy-daemon/Cargo.toml`,
  `crates/autopsy-envelope/Cargo.toml`, `crates/autopsy-protocol/Cargo.toml`,
  `crates/autopsy-adapter-{c,cpp,csharp,go,java,python,rust,typescript}/Cargo.toml`,
  `deny.toml`, `Cargo.lock`.
- Code: `crates/autopsy-envelope/src/lib.rs`,
  `tests/schema_validation/src/lib.rs`,
  `crates/autopsy-daemon/src/server.rs`,
  `crates/autopsy-git-engine/src/semantic.rs`,
  `crates/autopsy-mining/tests/coverage_gaps.rs`,
  `crates/autopsy-contracts-distributed/tests/coverage_gaps.rs`,
  `tests/{chaos,cli-e2e,integration,security,soap,unit}/src/lib.rs`,
  `tests/chaos/src/truncate_git_pack.rs`.
- Comments: `tests/fixtures_gen/src/generate.rs`,
  `tests/support/src/evidence.rs`, `tests/fixtures/golden/README.md`.
- Docs: `CHANGELOG.md`, `docs/evidence/137-rust-prod-dependency-upgrade.md`,
  `docs/evidence/README.md`.
