# SynEvid Tracing & Diagnostics Configuration (Implemented Reality)

**Status**: Implemented (Phase 11 — `G11(file) Observability`)
**Applies To**: `autopsy-daemon`, `synevid-ui`, `autopsy-cli`, `apps/mcp-server`, `apps/desktop-electron`

## What Actually Exists

SynEvid is an offline, deterministic, loopback-only tool. There is **no** outbound OTLP span exporter, **no** W3C `traceparent`/`tracestate` propagation, and **no** Jaeger/Tempo/Zipkin backend integration.

Two separate concepts exist in this repository — do not conflate them:

1. **External trace ingestion (`crates/autopsy-telemetry`)**: SynEvid can *ingest* external OTLP trace payloads from the user's application under analysis (with PII/auth redaction in `crates/autopsy-telemetry/src/redact.rs`). It does **not** export SynEvid's own spans.
2. **SynEvid's own request correlation & diagnostics (Phase 11)**:
   - Per-request `X-Synevid-Request-Id` header propagated from `autopsy-cli` to `autopsy-daemon` / `synevid-ui`, sanitized, and echoed on responses.
   - Stable `operation_id` (`blake3("<METHOD>|<path_without_query>")`).
   - Structured JSON/text logs via `tracing` + `tracing-subscriber` (`--json-logs`, `--log-level`, opt-in `--log-file <PATH>`).
   - Digest-verifiable `synevid-diagnostics/1` support bundle.

## Diagnostics Bundle Endpoints

Defined by [`schemas/diagnostics-bundle.schema.json`](../../schemas/diagnostics-bundle.schema.json):

| Endpoint | Method | Purpose |
| --- | --- | --- |
| `/api/v1/diagnostics/bundle` | `GET` | Returns a redacted `synevid-diagnostics/1` bundle containing `manifest` (format, `created_by`, `redactions` counts), `health`, `capabilities`, `doctor_checks`, `log_tail` (capped at 200 entries), `recent_operations`, and `evidence_digest` (`blake3:...`). |
| `/api/v1/diagnostics/bundle/verify` | `POST` | Read-only integrity verification. Rejects unsupported formats (`ERR-DIAG-FORMAT`), missing digests (`ERR-DIAG-DIGEST`), or tampered payloads (`ERR-DIAG-TAMPER`). |

## Daemon CLI Flags

- `--log-level <level>`: configures `tracing_subscriber::EnvFilter` (`RUST_LOG`-style).
- `--json-logs`: enables real JSON lines via `tracing_subscriber::fmt().json().with_ansi(false)`.
- `--log-file <path>`: opt-in rotating file sink (10 MiB max, rotates to `<path>.1`; falls back to stderr on I/O error).

## Not Implemented (Removed Aspirational Claims)

- `opentelemetry` / `opentelemetry-otlp` / `tracing-opentelemetry` exporter crates
- W3C `traceparent` / `tracestate` HTTP or WebSocket headers
- `OTEL_EXPORTER_OTLP_ENDPOINT` / `TRACEPARENT` env var export in `autopsy-daemon` or `autopsy-cli`
- `crates/autopsy-daemon/src/tracing.rs` or `crates/autopsy-cli/src/tracing.rs`
