# SynEvid Logging Standards (Implemented Reality)

**Status**: Implemented (Phase 11 — `G11(file) Observability`)
**Schema**: [`schemas/structured-log.schema.json`](../../schemas/structured-log.schema.json)
**Applies To**: `autopsy-daemon`, `synevid-ui`, `autopsy-cli`, `apps/mcp-server`, `apps/desktop-electron`

## Principles

1. **Same record, JSON or text**: Every structured log emitter formats the same canonical §4.1 fields.
   - `autopsy-daemon` supports `--json-logs` (uses `tracing-subscriber` `json` feature; emits real JSON lines to stderr) and human text mode (default).
   - `apps/mcp-server` writes §4.1 JSON lines strictly to **stderr** (stdout is reserved for JSON-RPC).
   - `apps/desktop-electron` forwards child stderr verbatim under `SYNEVID_SMOKE=1` without adding wrapper prefixes.
2. **Redaction by default**: No tokens, `Authorization` headers, query-string secrets (`token=`, `api_key=`, `apikey=`, `secret=`, `password=`, `lease_token=`), source snippets, or user home directory prefixes (`/Users/<name>`, `/home/<name>`, `C:\Users\<name>`) are stored or emitted.
3. **Never affects semantic digests**: Operational fields (`timestamp`, `request_id`, `duration_ms`, log records, counters) are strictly excluded from `SnapshotId`, `result_digest`, and evidence receipts.
4. **No outbound network calls**: All logging is local-only (stderr and opt-in bounded rotating `--log-file`).

## Canonical Structured Log Record (v1)

Defined in [`schemas/structured-log.schema.json`](../../schemas/structured-log.schema.json) and `crates/autopsy-daemon/src/observability.rs::LogRecord`:

```json
{
  "timestamp": "2026-12-19T12:00:00Z",
  "severity": "info",
  "class": "http",
  "component": "autopsy-daemon",
  "component_version": "0.7.3",
  "operation_id": "blake3:...",
  "request_id": "req-autopsy-daemon-1",
  "client_id": "cli:default",
  "client_type": "cli",
  "repository_id": null,
  "snapshot_id": null,
  "session_id": null,
  "workflow_id": null,
  "event_seq": null,
  "status": "OK",
  "error_code": null,
  "duration_ms": 1.42,
  "budget_ms": null,
  "budget_exhausted": false,
  "coverage_state": null,
  "truncated": false,
  "result_digest": null,
  "message": "GET /api/v1/health -> 200"
}
```

### Text Rendering

`LogRecord::to_text_line()` renders the exact same record as one line:

```text
<timestamp> [<SEVERITY>] <class> <component> req=<request_id> op=<operation_id> status=<status> code=<error_code|-> dur=<ms|not measured> <message>
```

## Correlation IDs

- `operation_id`: Stable content-addressed identifier `blake3("<METHOD>|<path_without_query>")`.
- `request_id`: Unique per request via `X-Synevid-Request-Id` header.
  - Inbound values are validated by `sanitize_request_id`: trimmed, non-empty, `<= 128` chars, no control characters or whitespace. Invalid values are discarded and regenerated (`req-<component>-<seq>`).
  - `crates/autopsy-cli/src/daemon.rs` sends a monotonic `X-Synevid-Request-Id` header (honoring a valid `SYNEVID_REQUEST_ID` env var if set).
  - Both `autopsy-daemon` and `synevid-ui` echo the active `X-Synevid-Request-Id` on responses.

## Bounded Persistence & Log Tail

- Both `autopsy-daemon` and `synevid-ui` keep an in-memory bounded ring buffer (`MAX_LOG_TAIL_ITEMS = 200`) exposed via `GET /api/v1/diagnostics/bundle`.
- `autopsy-daemon` supports an opt-in `--log-file <PATH>` flag:
  - Rotates at `MAX_LOG_FILE_BYTES = 10 MiB` to `<PATH>.1`.
  - On any filesystem error, prints one warning to stderr and falls back to stderr without failing requests.

## Non-Implemented Items (Explicit Scope)

- W3C `trace_id` / `span_id` fields are **not** emitted in SynEvid's own logs.
- No OTLP log exporter is implemented; all observability is offline/loopback.
- No external logrotate daemon or remote log shipping is bundled.
