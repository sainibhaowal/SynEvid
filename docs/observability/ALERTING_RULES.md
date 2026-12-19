# SynEvid Alerting Rules (Implemented Scope)

**Status**: Implemented reference (Phase 11 — `G11(file) Observability`)

SynEvid does not ship a Prometheus/Alertmanager stack, SMTP pager config, or Kubernetes `PrometheusRule` CRDs (local-first desktop/CLI architecture).

If you scrape `GET /api/v1/metrics` from `autopsy-daemon` or `synevid-ui` into your own monitoring stack, only the following metrics actually exist:

## Alerts Grounded in Implemented Metrics

| Alert | Expression | Meaning |
| --- | --- | --- |
| Daemon unreachable | `up == 0` or `absent(autopsy_daemon_up)` | Scrape target is not responding on loopback |
| Error counter incremented | `increase(autopsy_errors_total[5m]) > 0` | One or more typed `ERR-*` errors recorded (only emitted once at least one error occurs) |
| HTTP 5xx responses | `increase(autopsy_requests_total{status=~"5.."}[5m]) > 0` | One or more 5xx responses recorded (only emitted once at least one matching request occurs) |
| Event backlog growth | `autopsy_daemon_live_queue_depth > 1000` | Buffered live event queue is growing without consumer drain |

## Removed Aspirational Alerts

Earlier drafts referenced metrics that do **not** exist in SynEvid:
- `autopsy_storage_corrupted` (use `GET /api/v1/health` `storage_recovery` field instead)
- `autopsy_http_request_duration_seconds_bucket`, `autopsy_baseline_duration_seconds_bucket`, `autopsy_impact_duration_seconds_bucket`, `autopsy_verify_duration_seconds_bucket`
- `autopsy_memory_bytes`, `autopsy_cpu_percent`, `autopsy_disk_io_wait_percent`, `autopsy_storage_bytes`
- `autopsy_active_leases`, `autopsy_lease_created_total`, `autopsy_repo_registered_total`
- External runbook URLs (`docs.synevid.dev`) and Alertmanager email/Slack configs
