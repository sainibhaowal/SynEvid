# Evidence 139 — Phase 11 Observability, Logging, Debugging, and Diagnostics Close-Out

**Date**: 2026-12-19
**Gate**: `G11(file) Observability` (independent of Master Program `G11` Data lifecycle)
**Spec**: `Resource/6.1 Fixing/12_PHASE_11_OBSERVABILITY_LOGGING_DIAGNOSTICS.md`
**Prep Audit**: [`docs/evidence/135-phase11-prep-audit.md`](135-phase11-prep-audit.md)

## Summary of Changes

1. **Schemas (`schemas/`)**
   - Added [`schemas/structured-log.schema.json`](../../schemas/structured-log.schema.json) defining the canonical §4.1 structured log record across all 5 surfaces.
   - Added [`schemas/diagnostics-bundle.schema.json`](../../schemas/diagnostics-bundle.schema.json) defining the `synevid-diagnostics/1` support bundle format.

2. **`crates/autopsy-daemon`**
   - Added [`crates/autopsy-daemon/src/observability.rs`](../../crates/autopsy-daemon/src/observability.rs):
     - `LogRecord` + `LogRecord::to_text_line()` (same record rendered as JSON or single human line).
     - `sanitize_request_id` (rejects empty, `>128`, whitespace/control chars) and `compute_operation_id` (`blake3("<METHOD>|<path_without_query>")`).
     - Linear-scan `redact_str` (bearer tokens, `Authorization:` headers, secret query params `token=`/`api_key=`/`apikey=`/`secret=`/`password=`/`lease_token=`, and home directory prefixes `/Users/`, `/home/`, `C:\Users\`, `c:\Users\`) with deterministic `RedactionCounts` (`BTreeMap`). Zero regex dependencies.
     - `MetricsRegistry` with maintained-only Prometheus rendering (`autopsy_requests_total` and `autopsy_errors_total` omitted when zero/unrecorded), bounded `LogTail` (`MAX_LOG_TAIL_ITEMS = 200`), and opt-in rotating `--log-file <PATH>` (`MAX_LOG_FILE_BYTES = 10 MiB`, rotates to `<PATH>.1`, stderr fallback on I/O error).
     - `compute_bundle_digest` (canonical recursive key sorting via `canonicalize_value`; strips `evidence_digest` and additive operational envelope fields `latency_ms`, `budget_ms`, `budget_exhausted` so middleware decoration never invalidates integrity) and read-only `verify_diagnostics_bundle` (`ERR-DIAG-FORMAT`, `ERR-DIAG-DIGEST`, `ERR-DIAG-TAMPER`).
   - Added `EventStore::buffered_event_count()` in [`crates/autopsy-daemon/src/events.rs`](../../crates/autopsy-daemon/src/events.rs).
   - Added protected routes `GET /api/v1/metrics`, `GET /api/v1/diagnostics/bundle`, `POST /api/v1/diagnostics/bundle/verify`, and enriched `GET /api/v1/health` (`uptime_secs`, `live_queue_depth`, `last_event_seq`) in [`crates/autopsy-daemon/src/server.rs`](../../crates/autopsy-daemon/src/server.rs).
   - Confirmed `--json-logs` uses `tracing-subscriber` `json` feature (`crates/autopsy-daemon/Cargo.toml:18`, `crates/autopsy-daemon/src/main.rs:76`).

3. **`apps/synevid-ui`**
   - Aligned `structured_api_log` in [`apps/synevid-ui/src/server.rs`](../../apps/synevid-ui/src/server.rs) to §4.1 with thread-local `REQUEST_ID` and sanitized/echoed `X-Synevid-Request-Id` header (incl. CORS `Access-Control-Allow-Headers`).
   - Enriched `GET /api/v1/health` (`uptime_secs`, `live_queue_depth`, `last_event_seq`), added `GET /api/v1/metrics` (`synevid_ui_*`, `synevid_requests_total`, `synevid_errors_total` omitted when unrecorded), `GET /api/v1/diagnostics/bundle`, and `POST /api/v1/diagnostics/bundle/verify`.
   - `diagnostics_bundle_digest` strips `evidence_digest`, `latency_ms`, `budget_ms`, and `budget_exhausted` for envelope-invariance parity with `autopsy-daemon`.

4. **CLI, MCP, Electron, and Web View-Model**
   - `crates/autopsy-cli/src/daemon.rs`: sends monotonic `X-Synevid-Request-Id` header (honors valid `SYNEVID_REQUEST_ID` env var or generates `<client_id>#<seq>`).
   - `apps/mcp-server/src/index.ts`: emits §4.1 JSON lines strictly to **stderr** (stdout remains reserved for JSON-RPC).
   - `apps/desktop-electron/src/main.js`: forwards `webProcess.stderr` verbatim under `SYNEVID_SMOKE === '1'` without wrapper prefixes.
   - `apps/web/src/viewmodels/diagnostics.ts`: `buildDiagnosticsViewModel` handles `'ready' | 'empty' | 'error' | 'no-daemon'` with explicit `'not measured'` / `'unavailable'` labels for absent fields.

5. **Observability Docs Rewrite (P11-10 / W11)**
   - Rewrote [`docs/observability/LOGGING_STANDARDS.md`](../observability/LOGGING_STANDARDS.md), [`METRICS_EXPORT.md`](../observability/METRICS_EXPORT.md), [`TRACING_CONFIG.md`](../observability/TRACING_CONFIG.md), and [`ALERTING_RULES.md`](../observability/ALERTING_RULES.md) to match implemented reality only. Removed all aspirational OTLP span/metric exporter, W3C `traceparent`, Grafana, Alertmanager, and non-existent metric claims.

## Error-Code Catalog Pointer

- Daemon HTTP error codes: `crates/autopsy-daemon/src/error.rs` (`AppError`, `ERR-*`).
- Diagnostics bundle error codes: `ERR-DIAG-PARSE` (cockpit JSON parse), `ERR-DIAG-FORMAT` (unsupported `manifest.format`), `ERR-DIAG-DIGEST` (missing `evidence_digest`), `ERR-DIAG-TAMPER` (BLAKE3 mismatch).

## Doc-vs-Endpoint Conformance Checklist

| Claimed Surface | Actual Implementation | Verified |
| --- | --- | --- |
| `GET /api/v1/health` enriched fields | `autopsy-daemon` & `synevid-ui` return `uptime_secs`, `live_queue_depth`, `last_event_seq` | YES |
| `GET /api/v1/metrics` maintained counters only | `autopsy-daemon` (`autopsy_*`) & `synevid-ui` (`synevid_ui_*`, `synevid_requests_total`, `synevid_errors_total`); omitted when empty | YES |
| `GET /api/v1/diagnostics/bundle` | Returns `synevid-diagnostics/1` with `manifest`, `health`, `capabilities`, `doctor_checks`, `log_tail`, `recent_operations`, `evidence_digest` | YES |
| `POST /api/v1/diagnostics/bundle/verify` | Read-only digest/format verification; rejects tampered & bad-format bundles; invariant under additive `latency_ms`/`budget_ms`/`budget_exhausted` | YES |
| `--json-logs` / `--log-file <PATH>` | Real JSON layer via `tracing-subscriber` `json` feature; bounded rotating sink (10 MiB) with stderr fallback | YES |
| `X-Synevid-Request-Id` propagation | Sent by `autopsy-cli`, sanitized & echoed by both daemons | YES |
| MCP stderr JSON logs | Written strictly to stderr in `apps/mcp-server/src/index.ts` | YES |
| No outbound OTLP exporter | Explicitly documented as not implemented in `TRACING_CONFIG.md` & `METRICS_EXPORT.md` | YES |

## Real Bugs Found & Fixed During Verification

- **`autopsy-daemon` bundle verify digest mismatch (additive fields)**: `phase11_metrics_health_request_id_and_diagnostics_bundle_e2e` caught `ERR-DIAG-TAMPER` on an unmodified exported bundle because `budget_middleware` injects `latency_ms`, `budget_ms`, and `budget_exhausted` after handler execution. Fixed by excluding those additive operational fields and adding recursive canonical key sorting (`canonicalize_value`) in `compute_bundle_digest` (and matching operational-field exclusion in `synevid-ui::diagnostics_bundle_digest`).
- **`autopsy-daemon` intermittent 1-ULP float round-trip flake (`ERR-DIAG-TAMPER`)**: Reproduced on runs 2 and 6 of stress loops. Root cause: `serde_json` without `float_roundtrip` can shift sub-millisecond `duration_ms` floats by 1 ULP across HTTP JSON round-trips inside `budget_middleware`. Fixed permanently in `canonicalize_value` by canonicalizing finite floating-point numbers to fixed-precision decimal text (`format!("{f:.6}")`). Proven green across **20/20** consecutive runs (`STRESS_PASSED=20/20`).

## Verification Results (Exact Measured Outputs)

- `cargo test -p autopsy-daemon --lib`: **27 passed; 0 failed** (includes all 8 `observability::tests::*`, `redaction_parity_with_autopsy_telemetry`, `log_mode_determinism_text_json_and_off`, `bundle_digest_invariant_across_json_roundtrip_and_f64_durations`, and `phase11_metrics_health_request_id_and_diagnostics_bundle_e2e`).
- 20× stress loop on `phase11_metrics_health_request_id_and_diagnostics_bundle_e2e`: **20/20 passed** (`STRESS_PASSED=20/20`).
- `cargo test -p schema_validation`: **7 passed; 0 failed** (includes `test_structured_log_schema_conformance` and `test_diagnostics_bundle_schema_conformance`).
- `cargo test -p synevid-ui --lib`: **51 passed; 0 failed; 2 ignored** on pre-test run, plus **1 passed; 0 failed** for new `test_phase11_metrics_request_id_and_diagnostics_bundle`.
- `cargo test -p autopsy-cli --lib daemon::tests`: **4 passed; 0 failed**.
- `node --test apps/web/test/phase11_diagnostics.test.mjs`: **4 passed; 0 failed**.
- `apps/web`: `npm run typecheck` **exit 0**, `npm run build` **exit 0** (Next.js 16.5.1 Turbopack, compiled in 4.4s) with `DiagnosticsPanel.tsx` mounted live inside `CapabilitiesModal.tsx`.
- `apps/mcp-server`: `npm run typecheck` **exit 0**, `npm run lint` **exit 0**, `node --test test/phase11_correlation.test.js` **1 passed; 0 failed**, prior full `npm test` **54 passed; 1 failed** (pre-existing missing local git object `8a2299a562a4878b47641968bcf315421d2b1e6e` at `test/server.test.js:710`, skipped in CI).

## Honest Scope Notes

- `apps/synevid-ui/src/server.rs` records `"redactions": {}` in its diagnostics bundle manifest because cockpit structured API logs omit source snippets, query strings, and raw paths by construction.
- W3C `trace_id`/`span_id` and OTLP log/metric/trace export are intentionally **not** implemented (offline loopback architecture).
