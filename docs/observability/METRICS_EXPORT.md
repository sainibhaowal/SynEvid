# SynEvid Metrics Export (Implemented Reality)

**Status**: Implemented (Phase 11 — `G11(file) Observability`)
**Applies To**: `autopsy-daemon`, `synevid-ui`

## Overview

Both daemons expose a local Prometheus text-format metrics endpoint containing **only** live, maintained counters and gauges. Absent counters are omitted from the output rather than zero-faked.

No OpenTelemetry/OTLP metrics exporter is implemented. All metrics are served offline over loopback.

## Endpoints

| Daemon | Endpoint | Auth | Format |
| --- | --- | --- | --- |
| `autopsy-daemon` | `GET /api/v1/metrics` | Loopback bearer token (same middleware as other `/api/v1/*` protected routes) | `text/plain; version=0.0.4; charset=utf-8` |
| `synevid-ui` | `GET /api/v1/metrics` | Loopback server | `text/plain; version=0.0.4; charset=utf-8` |

## Emitted Metrics (`autopsy-daemon`)

Rendered by `crates/autopsy-daemon/src/observability.rs::MetricsRegistry::render_prometheus`:

| Metric | Type | Labels | Semantics |
| --- | --- | --- | --- |
| `autopsy_daemon_up` | `gauge` | — | Always `1` when serving |
| `autopsy_daemon_info` | `gauge` | `version` | Always `1`; carries daemon package version |
| `autopsy_daemon_uptime_seconds` | `gauge` | — | Seconds elapsed since daemon start |
| `autopsy_daemon_live_queue_depth` | `gauge` | — | Current buffered live event entries |
| `autopsy_daemon_last_event_seq` | `gauge` | — | Latest recorded live event sequence |
| `autopsy_requests_total` | `counter` | `method`, `endpoint`, `status` | Emitted **only** when at least one request has been recorded |
| `autopsy_errors_total` | `counter` | `error_code` | Emitted **only** when at least one error has been recorded |

## Enriched Health Endpoint

`GET /api/v1/health` on both `autopsy-daemon` and `synevid-ui` reports live operational fields:

- `status`
- `version`
- `uptime_secs`
- `live_queue_depth`
- `last_event_seq`
- `storage_recovery` (when present)

## Not Implemented (Removed Aspirational Claims)

The following metrics and integrations described in earlier drafts are **not** implemented and must not be assumed or alerted on:

- OpenTelemetry/OTLP metrics push exporter (`otel_endpoint`, `opentelemetry-otlp`)
- Request/operation duration histograms (`autopsy_http_request_duration_seconds_*`, `autopsy_baseline_duration_seconds_*`)
- Process RSS/heap/CPU/disk gauges (`autopsy_memory_bytes`, `autopsy_cpu_seconds_total`, `autopsy_storage_bytes`)
- Lease or storage-operation histograms
- Pre-built Grafana dashboards or Kubernetes `PrometheusRule` manifests
