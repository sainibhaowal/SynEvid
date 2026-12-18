# Evidence 135 — Phase 11 Prep Audit (Observability, Logging, Diagnostics)

**Date:** 2026-12-13
**Spec:** `Resource/6.1 Fixing/12_PHASE_11_OBSERVABILITY_LOGGING_DIAGNOSTICS.md` (rewritten production-grade)
**Type:** documentation prep only — no code changed in this audit.
**Tree:** local `ef41c85` + uncommitted parallel work (line numbers drift; Slice 0 re-verifies).

---

## 1. What the current spec claimed vs reality

The pre-audit Phase 11 file (121 lines) said: "Structured logs and evidence concepts
exist, but cross-process correlation and failure-bundle replay need an explicit
production gate." Audit sharpened this into eight measured gaps (spec §2.2):

| # | Gap | Key proof |
|---|---|---|
| G-1 | `--json-logs` does not emit JSON (only disables ANSI; `json` feature not enabled) | `crates/autopsy-daemon/src/main.rs:75-79`, `Cargo.toml` features |
| G-2 | No `/metrics` endpoint despite `docs/observability/METRICS_EXPORT.md` documenting one | no route in either daemon's route table |
| G-3 | `docs/observability/*` aspirational (JSON-everywhere, trace/span IDs, OTLP exporter) vs code reality (fmt text, 2 dialects, ingest-only OTLP) | docs vs `autopsy-telemetry/src/lib.rs:3`, greps |
| G-4 | `operation_id` in cockpit log = `blake3(method\|url)` — identical for every repeat call | `server.rs` `structured_api_log` |
| G-5 | Five log dialects (daemon fmt text, cockpit JSON, CLI text, MCP console.error ×2, Electron forwarding), no shared schema/correlation | emit-site greps |
| G-6 | No log persistence anywhere — stderr only, lost on restart | no file sink/rotation in tree |
| G-7 | No diagnostics/support bundle (forensic trace bundle exists, different purpose) | route/schema grep |
| G-8 | Health payload minimal (status + recovery only) | `server.rs:1505-1512` |

## 2. What already works (reuse, don't rebuild)

- Daemon tracing with EnvFilter (`autopsy-daemon/src/main.rs:63-79`) — needs real JSON layer, not replacement.
- Cockpit structured log + leakage test (`server.rs:2142,2174`) — needs schema alignment + request_id.
- Typed error codes (`autopsy-daemon/src/error.rs:74-138`), storage recovery contract.
- Doctor (`autopsy-cli/src/lib.rs:4635`) — careful no-state-creation invariant to preserve.
- Forensic trace bundle export/digest pattern (`server.rs:1767,7585`) — template for diagnostics bundle.
- OTLP ingest redaction (`autopsy-telemetry/src/redact.rs`) — policy source for §5.
- Envelope decoration discipline (`server.rs:2006`): operational fields additive, digest pre-decoration — the pattern that keeps P11-08 (log/digest independence) achievable.

## 3. Decisions encoded in the rewritten spec

1. **One schema (§4)**, text mode = rendering of the same record (no parallel formats).
2. **Two IDs, two jobs:** `operation_id` (stable, content-addressed) + new `request_id` (unique per invocation, client-propagated). Operational counters never enter digests.
3. **Metrics only from maintained counters**; absent ⇒ omitted. `docs/observability/*` rewritten to match endpoints (P11-10) instead of aspirational claims.
4. **Diagnostics bundle** reuses forensic-bundle mechanics; schemas under `schemas/` conformance-tested.
5. **No OTLP export** in scope by default (ingest-only stays); no cloud dependency.

## 4. Verification of this prep

- All citations above were grepped/read in this session (no fabricated line refs);
  Slice 0 of the spec re-verifies them before implementation edits.
- No code, tests, or schemas were changed by this prep. Docs changed: the Phase 11
  spec file, this evidence, `docs/requirements/TRACEABILITY.md` (P11 rows),
  `Resource/.../19_CURRENT_FINDINGS_REGISTER.md` (F-013..F-015), evidence index row.

## 5. Findings handed to implementation

- F-013 (P1): `--json-logs` flag no-ops to ANSI-off — misleading operator contract.
- F-014 (P1): `/metrics` documented but absent — docs claim a nonexistent endpoint.
- F-015 (P1): observability docs describe exporter/trace propagation that does not exist — truth-up required before any external reliance.
