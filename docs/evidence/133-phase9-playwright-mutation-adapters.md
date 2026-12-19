# Evidence 133 — Phase 9: Playwright a11y/states, Mutation ≥80%, C/C++ Adapters, Git Alternates/Shallow, Real Benches

> **Naming correction (2026-12-19):** renamed from `133-phase11-playwright-mutation-adapters.md`
> to `133-phase9-playwright-mutation-adapters.md`. This dossier covers **Phase 9**
> (Gate G9: Real Testing & Coverage, superseding `110-phase9-real-testing-coverage.md`),
> not Phase 11 (Observability, Logging, Diagnostics — see `135-phase11-prep-audit.md`).

Date: 2026-12-13. Host: Windows, Rust 1.100.1 (`~/.cargo/bin`), Node 24.
Companion: `docs/evidence/110-phase9-real-testing-coverage.md` (baselines this supersedes),
`docs/tests/BEHAVIORAL_COVERAGE_MATRIX.md` (row-level status), `docs/requirements/TRACEABILITY.md` G9-01/G9-02/G9-06/G9-09.

## 1. Playwright (item 2)

Baseline reproduced locally before changes: `npx playwright test --project=a11y`
→ **3 passed / 6 flaky / 9 failed** (18 tests). Failing: landmarks, live
regions, heading hierarchy, repository announcements, canvas name, impact
list, modal trap, tooltips, reduced motion — exactly the reported gaps.

### UI fixes (`apps/web/src`)
- **Landmarks/headings:** left rail `<aside>` → `<nav aria-label="Primary workspaces">` with `aria-label` + `aria-current="page"` per button; header brand → sole `<h1>`; inner `<h1>`s demoted (`AiCockpitSection`, `ForensicTrajectorySection`, `WorkspaceManualModal`, loading/empty canvas states); sr-only `<h2>` for Repositories workspace; modal titles are `<h2>` (dialog-labelled), Capability subheads `<h3>`; removed nested `<main>`/`<header>` landmarks inside the manual dialog; skip link → `<main id="main-content" tabIndex={-1}>`.
- **Live regions:** persistent polite `role="status"` region in `page.tsx`, announced on repository switch (`handleSelectRepo`), workspace switch (rail + shortcuts), and manual refresh. Header icon buttons gained real `aria-label`s; repository `<select>` gained `id`+`<label for>`+`name="repository"`.
- **Canvas:** WebGL canvas gets `role="img"`, `aria-label="Code universe graph canvas"`, `aria-describedby` → sr-only text-alternative description (`CodeUniverse3D.tsx` mount). Decorative `ThreeCanvas` marked `aria-hidden`.
- **Modals:** all three dialogs (`ConnectRepoModal`, `CapabilitiesModal`, `WorkspaceManualModal`) use the previously-dead `FocusTrap` primitive (hardened: Escape callback via ref to avoid focus theft on re-render, focusables recomputed per Tab, computed-style visibility) with `role="dialog"`/`aria-modal`/`aria-labelledby`, Escape close, focus restore. Form inputs labelled (`htmlFor`/`id`), modal error `role="alert"`.
- **Tooltips:** `TooltipLayer` dismisses on Escape.
- **Reduced motion / focus / contrast:** `--animation-duration` token (200ms → `0ms` under `prefers-reduced-motion: reduce`), global animation/transition kill-switch + `scroll-behavior:auto` under reduce, `body :focus-visible` 2px outline (removed conflicting `focus:outline-none`), `forced-colors` borders/Highlight outline, `scope="col"` on shipping tables.
- **Advertised shortcuts implemented:** Alt+1..8 workspace switching and Ctrl+[ drawer toggle existed only as `title` text; added `keydown` handler in `page.tsx` (form-field guarded, announces via live region).

### Spec/config fixes
- `e2e/a11y/accessibility.spec.ts`: rewritten triggers to real cockpit UI (rail buttons by exact accessible name, `refresh-button`/`open-capabilities-dialog` testids, workspace announcements) instead of nonexistent `/graph`/`/impact`/`/sessions` routes and "Scan"/"Settings" buttons. Same assertions. Canvas test skips honestly when no daemon-seeded graph exists (`test.skip` with reason), assertions unchanged when present. Added hydration marker wait (`data-synevid-hydrated`) — first-load clicks raced hydration under load.
- `e2e/states/ui-states.spec.ts` + `interactions.spec.ts`: complete rewrite (previously asserted a fictional scan/baseline wizard and fake `data-testid`s; 1/~70 passed, 22.6m). Now drive real shell states/flows: workspace switching, Alt/Ctrl shortcuts, drawer toggle, theme persistence, dialogs, Export Report download, refresh announcement, daemon-absent resilience.
- `playwright.config.ts`: 16 matrix projects generated from one table and given `testIgnore` for `a11y/soap/stress/chaos` dirs — specialized specs no longer run 17× on full runs. Project names unchanged.
- CI: per-PR job runs `--project=a11y --project=chromium e2e/a11y e2e/states`, `continue-on-error` **removed**. Weekly `playwright-full.yml` runs chromium + specialized projects and keeps `continue-on-error` because weekly-only `visual/soap/stress/chaos` specs still target the pre-cockpit UI (documented remaining gap, not hidden).

### Measured results (local, this host)
- a11y: **17 passed / 1 skipped** (canvas — no seeded graph locally), 0 failed.
- states+interactions (chromium): **37 passed / 1 skipped** (canvas pan/zoom smoke), 0 failed.
- `npm run typecheck` clean; lint on touched files: only pre-existing findings remain (repo-wide lint baseline is not clean).

## 2. Mutation ≥80% (item 3)

Tool: `cargo-mutants 0.27.1` (installed locally; CI installs `--locked` unpinned latest in `mutation.yml`).

| Run | Crates | Mutants | Caught | Missed | Unviable | Timeouts | Score |
|---|---|---|---|---|---|---|---|
| Baseline | envelope+repo | 157 | 69 | 46 | 40 | 2 | **58.97%** |
| After targeted tests | envelope+repo | 157 | 109 | 6 | 40 | 2 | **93.16%** |

Score = caught / (caught + missed + timeouts), unviable excluded.
Misses were concentrated in untested pure functions (`classify_language`,
`is_text_language`, `normalize_line_endings`, `is_generated_code`,
config load/validate/hash, `Verdict` helpers, `verify_envelope`, ts_types
writers, scan size/root boundaries). Added 19 tests (envelope 5→13,
repo 13→24) killing 40 mutants. Remaining 6 missed are equivalent mutants:
empty-if block in `EnvelopeBuilder::build` ×2, and downstream-redundant
guards in `scan_repository` ×4 (walker filter/symlink/containment checks
backed by later segment/containment checks). 2 timeouts are
`normalize_line_endings` loop-counter mutants (infinite loop under mutant).

Gate: `scripts/verify/check-mutation-score.py` parses the cargo-mutants
summary (no `--minimum-success-rate` exists in v27), wired into weekly
`mutation.yml` (fails below 80%; `continue-on-error` removed) and
`make mutation`. Full-workspace mutation remains unmeasured.

## 3. C/C++ adapters (item 4)

New crates `crates/autopsy-adapter-c` (`.c/.h`, `tree-sitter-c 0.23.4`) and
`crates/autopsy-adapter-cpp` (`.cpp/.cc/.cxx/.c++/.hpp/.hh/.hxx/.h++`,
`tree-sitter-cpp 0.23.4`), runtime `tree-sitter 0.25.10` uniform with other
adapters. Mirror the Go adapter: bridge resolvers (`#include` quoted/angle
with suffix fallback), functions/types/typedefs/globals (+ C++ namespaces,
classes, templates, inheritance), Contains/Imports/Calls/Inherits edges,
per-owner contracts, honest `DynamicConstruct`s (`dlopen`/`dlsym` →
DynamicImport, function-pointer/virtual → ReflectionOrProxy/UnknownDynamic,
asm, generated markers) with Go coverage rule (never `Verified` when dynamic).
Inline conformance tests via `verify_adapter_conformance`.

Wiring: workspace members; CLI deps + `lang.c`/`lang.cpp` registry plugins +
all six `match language` dispatch fallbacks (explicit `c`/`cpp` arms before
the TS wildcard) + `is_analyzed_language` + doctor list; git-engine
`semantic.rs`; `classify_language`/`is_text_language` in `autopsy-repo`
(`.h` → `c`, documented); synevid-ui indexer/server language lists; `init.rs`
detection/globs; `THIRD_PARTY_NOTICES.md`.

Verified: `cargo test -p autopsy-adapter-c` (4), `-p autopsy-adapter-cpp` (5),
`-p autopsy-cli --lib` (23), `-p autopsy-git-engine --lib` (7+1 ignored),
clippy `-D warnings` clean on both new crates, live CLI smoke
(`init` detects `["c","cpp"]`, `doctor` PASS, `baseline` verified coverage).

## 4. Git alternates + shallow (item 4)

`crates/autopsy-temporal/src/git.rs` (`GitObjectStore`):
- **Alternates supported** (was explicit `Unsupported`): `objects/info/alternates` parsed (absolute + relative-to-objects-dir, `#` comments), nested alternates followed DFS pre-order with visited-set cycle protection and depth cap 8; loose and packed lookups search primary → alternates in order; packs loaded from every object dir (primary precedence); `preload_loose_objects` scans all dirs (deduplicated). Missing alternate dirs are skipped (objects surface as `ObjectNotFound` at use site).
- **Shallow supported** (was `ObjectNotFound` mid-walk despite a comment promising tolerance): `.git/shallow` parsed into `BTreeSet<ObjectId>`; `is_shallow()`/`shallow_commits()` exposed; `walk_first_parent` stops at the boundary; `Timeline::build` does not queue parents of shallow commits.

Hermetic tests (byte-built fixtures, zero subprocess): `test_alternates_resolve_objects_from_alternate_store` (incl. cycle), `test_alternates_resolve_relative_paths`, `test_shallow_clone_treats_boundary_as_root` (parent object absent), inline `open_rejects_commondir_and_tolerates_missing_alternate` replaces the old rejection test. `cargo test -p autopsy-temporal`: all suites pass (41 lib + 34 git_store + 14 timeline/other).

## 5. Benches (item 4)

First Criterion targets in the workspace:
- `crates/autopsy-envelope/benches/envelope_canonical.rs`: builder build+digest, `canonical_bytes` (1k-symbol payload).
- `crates/autopsy-temporal/benches/git_walk.rs`: open+walk 200-commit loose chain, cached-store walk (~170µs locally), preload+walk.

`scripts/benchmarks/run-benchmarks.sh` rewritten: old guard (repo-root `benches/` + `#[bench]`) never matched Criterion and no-opped CI. New script discovers `crates/*/benches/*.rs`, derives package names, and runs each target explicitly with `--bench <name>` (`cargo bench --workspace`/`-p` passes Criterion flags to libtest binaries and fails — measured). Full script run locally: exit 0 with real Criterion sampling and saved `main` baseline. CI `benchmarks` job therefore measures for real; no `continue-on-error` was present.

### Deviation surfaced by the bench
`EvidenceEnvelope::to_bytes()` (bincode) fails on representative flattened
`serde_json::Value` payloads — already documented in evidence 110 §Deviations;
the bench documents it instead of hiding a round-trip bench, and the new
envelope test pins the typed-error contract either way.

## 6. Line coverage

Measured locally 2026-12-13 (`cargo llvm-cov --workspace --lib --summary-only`, this host):

- **Lines: 65.46%** (60527 total, 20903 missed) · Regions: 64.36% · Functions: 63.08% · Branches: no records (llvm-cov lcov emits no BRDA).
- Prior CI lib baseline (evidence 110): 63.65% lines. The ≥95% line / ≥90% branch target is **NOT met** — 100% workspace coverage was not achieved in this session and is not claimed. Largest uncovered masses remain `apps/synevid-ui/src/server.rs`, TUI surfaces, and `experimental/*` (0%, ~250 lines). Note the first coverage attempt also caught a real Gate G9 regression (new canvas `test.skip` sites not allowlisted) — fixed via the documented allowlist; `cargo test -p gate_g9 --lib` passes (5 passed, 1 ignored by design).

## Remaining gaps (honest)

- Weekly Playwright suites (`visual/soap/stress/chaos`) still aspirational vs pre-cockpit UI; per-PR scope is the gated subset only.
- Canvas a11y assertion executes only with a daemon-seeded graph (skipped locally; CI daemon present — first CI run will exercise or skip it).
- Full-workspace mutation unmeasured; 6 equivalent mutants + 2 timeouts remain by design.
- C++ `.h` headers classify as C; template instantiation/virtual-dispatch resolution is name-level only (declared unsupported).
