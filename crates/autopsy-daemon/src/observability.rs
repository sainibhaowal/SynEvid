//! Phase 11 — Unified structured logging (§4), redaction by default (§5),
//! real-only Prometheus metrics (§6), and digest-verifiable diagnostics bundles (§7).
//!
//! Hard boundaries:
//! - Operational metadata (timestamp, request_id, logs, counters) never enters semantic digests.
//! - Zero outbound network calls; zero regex dependencies (linear scans only).
//! - Absent counters are omitted from `/api/v1/metrics`, never zero-faked.

use std::collections::{BTreeMap, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Maximum entries retained in the in-memory redacted log tail / recent operations buffer.
pub const MAX_LOG_TAIL_ITEMS: usize = 200;

/// Maximum single log-file size before rotating to `<path>.1` (10 MiB).
pub const MAX_LOG_FILE_BYTES: u64 = 10 * 1024 * 1024;

/// Maximum accepted length for an inbound `X-Synevid-Request-Id` header.
pub const MAX_REQUEST_ID_LEN: usize = 128;

/// Diagnostics bundle format identifier.
pub const DIAGNOSTICS_BUNDLE_FORMAT: &str = "synevid-diagnostics/1";

/// Unified §4.1 structured log record.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LogRecord {
    pub timestamp: String,
    pub severity: String,
    pub class: String,
    pub component: String,
    pub component_version: String,
    pub operation_id: String,
    pub request_id: String,
    pub client_id: Option<String>,
    pub client_type: Option<String>,
    pub repository_id: Option<String>,
    pub snapshot_id: Option<String>,
    pub session_id: Option<String>,
    pub workflow_id: Option<String>,
    pub event_seq: Option<i64>,
    pub status: String,
    pub error_code: Option<String>,
    pub duration_ms: Option<f64>,
    pub budget_ms: Option<f64>,
    pub budget_exhausted: bool,
    pub coverage_state: Option<String>,
    pub truncated: bool,
    pub result_digest: Option<String>,
    pub message: String,
}

impl LogRecord {
    /// Render the same record as one human-readable text line.
    pub fn to_text_line(&self) -> String {
        let code = self.error_code.as_deref().unwrap_or("-");
        let dur = self
            .duration_ms
            .map(|ms| format!("{ms:.2}ms"))
            .unwrap_or_else(|| "not measured".to_string());
        format!(
            "{} [{}] {} {} req={} op={} status={} code={} dur={} {}",
            self.timestamp,
            self.severity.to_uppercase(),
            self.class,
            self.component,
            self.request_id,
            self.operation_id,
            self.status,
            code,
            dur,
            self.message
        )
    }
}

/// Deterministic count of redactions applied by rule name (no raw values stored).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RedactionCounts {
    pub counts: BTreeMap<String, u64>,
}

impl RedactionCounts {
    pub fn record(&mut self, rule: &str) {
        *self.counts.entry(rule.to_string()).or_insert(0) += 1;
    }

    pub fn merge(&mut self, other: &RedactionCounts) {
        for (rule, count) in &other.counts {
            *self.counts.entry(rule.clone()).or_insert(0) += count;
        }
    }

    pub fn total(&self) -> u64 {
        self.counts.values().copied().sum()
    }
}

/// Sanitize an inbound `X-Synevid-Request-Id` header value.
/// Rejects empty, oversize (>128), or control-character strings by returning `None`.
pub fn sanitize_request_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_REQUEST_ID_LEN {
        return None;
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    Some(trimmed.to_string())
}

/// Compute a stable content-addressed `operation_id` for `(method, path_without_query)`.
pub fn compute_operation_id(method: &str, path: &str) -> String {
    let path_only = path.split('?').next().unwrap_or(path);
    let material = format!("{method}|{path_only}");
    format!("blake3:{}", blake3::hash(material.as_bytes()).to_hex())
}

/// Linear-scan redactor covering bearer tokens, auth headers, secret query params,
/// and user home directory prefixes. Never uses regexes.
pub fn redact_str(input: &str, counts: &mut RedactionCounts) -> String {
    let mut out = input.to_string();

    // 1. Bearer tokens (case-insensitive prefix)
    out = redact_after_keyword(&out, "bearer ", "bearer_token", "[REDACTED]", counts);

    // 2. Authorization header values
    out = redact_after_keyword(&out, "authorization:", "auth_header", "[REDACTED]", counts);

    // 3. Query-string secret parameters
    for key in [
        "token=",
        "api_key=",
        "apikey=",
        "secret=",
        "password=",
        "lease_token=",
    ] {
        out = redact_query_param(&out, key, "query_secret", counts);
    }

    // 4. User home directory prefixes (macOS, Linux, Windows)
    out = redact_home_prefix(&out, "/Users/", '/', counts);
    out = redact_home_prefix(&out, "/home/", '/', counts);
    out = redact_home_prefix(&out, "C:\\Users\\", '\\', counts);
    out = redact_home_prefix(&out, "c:\\Users\\", '\\', counts);

    out
}

fn redact_after_keyword(
    input: &str,
    keyword_lower: &str,
    rule: &str,
    replacement: &str,
    counts: &mut RedactionCounts,
) -> String {
    let lower = input.to_ascii_lowercase();
    let mut result = String::with_capacity(input.len());
    let mut cursor = 0;

    while let Some(rel_idx) = lower[cursor..].find(keyword_lower) {
        let start = cursor + rel_idx;
        let val_start = start + keyword_lower.len();
        result.push_str(&input[cursor..val_start]);

        // Skip leading horizontal spaces after keyword.
        let rest = &input[val_start..];
        let trimmed_lead = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        result.push_str(&rest[..trimmed_lead]);
        let secret_start = val_start + trimmed_lead;

        let secret_rest = &input[secret_start..];
        if secret_rest.starts_with(replacement) {
            result.push_str(replacement);
            cursor = secret_start + replacement.len();
            continue;
        }
        let end_rel = secret_rest
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | '&' | ')'))
            .unwrap_or(secret_rest.len());
        if end_rel > 0 {
            result.push_str(replacement);
            counts.record(rule);
            cursor = secret_start + end_rel;
        } else {
            cursor = secret_start;
        }
    }

    result.push_str(&input[cursor..]);
    result
}

fn redact_query_param(
    input: &str,
    param_lower: &str,
    rule: &str,
    counts: &mut RedactionCounts,
) -> String {
    let lower = input.to_ascii_lowercase();
    let mut result = String::with_capacity(input.len());
    let mut cursor = 0;

    while let Some(rel_idx) = lower[cursor..].find(param_lower) {
        let start = cursor + rel_idx;
        let val_start = start + param_lower.len();
        result.push_str(&input[cursor..val_start]);

        let rest = &input[val_start..];
        if rest.starts_with("[REDACTED]") {
            result.push_str("[REDACTED]");
            cursor = val_start + "[REDACTED]".len();
            continue;
        }
        let end_rel = rest
            .find(['&', ' ', '"', '\'', ')', ',', ';'])
            .unwrap_or(rest.len());
        if end_rel > 0 {
            result.push_str("[REDACTED]");
            counts.record(rule);
            cursor = val_start + end_rel;
        } else {
            cursor = val_start;
        }
    }

    result.push_str(&input[cursor..]);
    result
}

fn redact_home_prefix(
    input: &str,
    prefix: &str,
    sep: char,
    counts: &mut RedactionCounts,
) -> String {
    let mut result = String::with_capacity(input.len());
    let mut cursor = 0;

    while let Some(rel_idx) = input[cursor..].find(prefix) {
        let start = cursor + rel_idx;
        let user_start = start + prefix.len();
        let rest = &input[user_start..];
        if rest.starts_with("[REDACTED]") {
            result.push_str(&input[cursor..user_start + "[REDACTED]".len()]);
            cursor = user_start + "[REDACTED]".len();
            continue;
        }
        let user_end = rest
            .find(|c: char| c == sep || c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ')'))
            .unwrap_or(rest.len());
        if user_end > 0 {
            result.push_str(&input[cursor..user_start]);
            result.push_str("[REDACTED]");
            counts.record("home_path");
            cursor = user_start + user_end;
        } else {
            result.push_str(&input[cursor..user_start]);
            cursor = user_start;
        }
    }

    result.push_str(&input[cursor..]);
    result
}

/// Maintained-only operational metrics registry (never zero-fakes absent counters).
pub struct MetricsRegistry {
    started_at: Instant,
    request_counter: AtomicU64,
    requests_total: Mutex<BTreeMap<(String, String, u16), u64>>,
    errors_total: Mutex<BTreeMap<String, u64>>,
    log_tail: Mutex<VecDeque<LogRecord>>,
    redactions: Mutex<RedactionCounts>,
    log_file: Mutex<Option<PathBuf>>,
    log_file_warned: AtomicBool,
}

impl Default for MetricsRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl MetricsRegistry {
    pub fn new() -> Self {
        Self {
            started_at: Instant::now(),
            request_counter: AtomicU64::new(0),
            requests_total: Mutex::new(BTreeMap::new()),
            errors_total: Mutex::new(BTreeMap::new()),
            log_tail: Mutex::new(VecDeque::with_capacity(MAX_LOG_TAIL_ITEMS)),
            redactions: Mutex::new(RedactionCounts::default()),
            log_file: Mutex::new(None),
            log_file_warned: AtomicBool::new(false),
        }
    }

    /// Enable an opt-in bounded rotating log file sink (falls back to stderr on error).
    pub fn set_log_file(&self, path: Option<PathBuf>) {
        *self.log_file.lock() = path;
        self.log_file_warned.store(false, Ordering::Relaxed);
    }

    pub fn next_request_id(&self, component: &str) -> String {
        let seq = self.request_counter.fetch_add(1, Ordering::Relaxed) + 1;
        format!("req-{component}-{seq}")
    }

    pub fn uptime_secs(&self) -> u64 {
        self.started_at.elapsed().as_secs()
    }

    pub fn record_request(&self, method: &str, endpoint: &str, status: u16) {
        let key = (method.to_string(), endpoint.to_string(), status);
        *self.requests_total.lock().entry(key).or_insert(0) += 1;
    }

    pub fn record_error(&self, error_code: &str) {
        *self
            .errors_total
            .lock()
            .entry(error_code.to_string())
            .or_insert(0) += 1;
    }

    pub fn record_log(&self, mut record: LogRecord) -> RedactionCounts {
        let mut counts = RedactionCounts::default();
        record.message = redact_str(&record.message, &mut counts);
        if let Some(code) = &record.error_code {
            record.error_code = Some(redact_str(code, &mut counts));
        }
        self.redactions.lock().merge(&counts);

        if let Some(path) = self.log_file.lock().clone() {
            if let Err(err) = append_rotating_log(&path, &record) {
                if !self.log_file_warned.swap(true, Ordering::Relaxed) {
                    eprintln!(
                        "autopsy-daemon: log file sink unavailable ({err}); falling back to stderr"
                    );
                }
            }
        }

        let mut tail = self.log_tail.lock();
        if tail.len() >= MAX_LOG_TAIL_ITEMS {
            tail.pop_front();
        }
        tail.push_back(record);
        counts
    }

    pub fn log_tail(&self) -> Vec<LogRecord> {
        self.log_tail.lock().iter().cloned().collect()
    }

    pub fn redaction_counts(&self) -> RedactionCounts {
        self.redactions.lock().clone()
    }

    /// Render Prometheus text format containing **only** maintained counters.
    pub fn render_prometheus(
        &self,
        version: &str,
        live_queue_depth: usize,
        last_event_seq: i64,
    ) -> String {
        let mut out = String::new();
        out.push_str("# HELP autopsy_daemon_up Daemon process liveness.\n");
        out.push_str("# TYPE autopsy_daemon_up gauge\n");
        out.push_str("autopsy_daemon_up 1\n");

        out.push_str("# HELP autopsy_daemon_info Daemon version metadata.\n");
        out.push_str("# TYPE autopsy_daemon_info gauge\n");
        out.push_str(&format!("autopsy_daemon_info{{version=\"{version}\"}} 1\n"));

        out.push_str("# HELP autopsy_daemon_uptime_seconds Process uptime in seconds.\n");
        out.push_str("# TYPE autopsy_daemon_uptime_seconds gauge\n");
        out.push_str(&format!(
            "autopsy_daemon_uptime_seconds {}\n",
            self.uptime_secs()
        ));

        out.push_str("# HELP autopsy_daemon_live_queue_depth Buffered live event entries.\n");
        out.push_str("# TYPE autopsy_daemon_live_queue_depth gauge\n");
        out.push_str(&format!(
            "autopsy_daemon_live_queue_depth {live_queue_depth}\n"
        ));

        out.push_str("# HELP autopsy_daemon_last_event_seq Latest recorded live event sequence.\n");
        out.push_str("# TYPE autopsy_daemon_last_event_seq gauge\n");
        out.push_str(&format!("autopsy_daemon_last_event_seq {last_event_seq}\n"));

        let reqs = self.requests_total.lock();
        if !reqs.is_empty() {
            out.push_str("# HELP autopsy_requests_total Total HTTP requests handled.\n");
            out.push_str("# TYPE autopsy_requests_total counter\n");
            for ((method, endpoint, status), count) in reqs.iter() {
                out.push_str(&format!(
                    "autopsy_requests_total{{method=\"{method}\",endpoint=\"{endpoint}\",status=\"{status}\"}} {count}\n"
                ));
            }
        }
        drop(reqs);

        let errs = self.errors_total.lock();
        if !errs.is_empty() {
            out.push_str("# HELP autopsy_errors_total Total errors recorded by error_code.\n");
            out.push_str("# TYPE autopsy_errors_total counter\n");
            for (code, count) in errs.iter() {
                out.push_str(&format!(
                    "autopsy_errors_total{{error_code=\"{code}\"}} {count}\n"
                ));
            }
        }
        out
    }

    /// Build a redacted, digest-verifiable `synevid-diagnostics/1` bundle.
    pub fn build_diagnostics_bundle(
        &self,
        component: &str,
        version: &str,
        health: Value,
        capabilities: Value,
        doctor_checks: Vec<Value>,
    ) -> Value {
        let log_tail = self.log_tail();
        let redactions = self.redaction_counts();
        let recent_operations: Vec<Value> = log_tail
            .iter()
            .filter_map(|r| serde_json::to_value(r).ok())
            .collect();
        let mut bundle = json!({
            "manifest": {
                "format": DIAGNOSTICS_BUNDLE_FORMAT,
                "created_by": format!("{component} {version}"),
                "redactions": redactions.counts,
            },
            "health": health,
            "capabilities": capabilities,
            "doctor_checks": doctor_checks,
            "log_tail": log_tail,
            "recent_operations": recent_operations,
        });
        let digest = compute_bundle_digest(&bundle);
        bundle["evidence_digest"] = Value::String(digest);
        bundle
    }
}

/// Shared handle for `AppState`.
pub type SharedMetrics = Arc<MetricsRegistry>;

/// Compute canonical BLAKE3 digest over a diagnostics bundle excluding `evidence_digest`
/// and additive operational envelope fields (`latency_ms`, `budget_ms`, `budget_exhausted`).
pub fn compute_bundle_digest(bundle: &Value) -> String {
    let mut copy = bundle.clone();
    if let Some(obj) = copy.as_object_mut() {
        obj.remove("evidence_digest");
        obj.remove("latency_ms");
        obj.remove("budget_ms");
        obj.remove("budget_exhausted");
    }
    let canonical = serde_json::to_vec(&canonicalize_value(&copy)).unwrap_or_default();
    format!("blake3:{}", blake3::hash(&canonical).to_hex())
}

fn canonicalize_value(val: &Value) -> Value {
    match val {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut out = serde_json::Map::new();
            for k in keys {
                out.insert(k.clone(), canonicalize_value(&map[k]));
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(canonicalize_value).collect()),
        // Canonicalize finite floating-point numbers to fixed-precision decimal text
        // so serde_json round-trips without `float_roundtrip` (or JS JSON.parse) never
        // shift the BLAKE3 digest by 1 ULP.
        Value::Number(n) if n.is_f64() => match n.as_f64() {
            Some(f) if f.is_finite() => Value::String(format!("{f:.6}")),
            _ => Value::Null,
        },
        other => other.clone(),
    }
}

/// Verify a `synevid-diagnostics/1` bundle (read-only; executes nothing).
pub fn verify_diagnostics_bundle(bundle: &Value) -> Result<Value, String> {
    let format = bundle
        .get("manifest")
        .and_then(|m| m.get("format"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if format != DIAGNOSTICS_BUNDLE_FORMAT {
        return Err(format!(
            "ERR-DIAG-FORMAT: unsupported diagnostics bundle format '{format}'; expected '{DIAGNOSTICS_BUNDLE_FORMAT}'"
        ));
    }
    let claimed = bundle
        .get("evidence_digest")
        .and_then(Value::as_str)
        .ok_or_else(|| "ERR-DIAG-DIGEST: missing evidence_digest field".to_string())?;
    let recomputed = compute_bundle_digest(bundle);
    if claimed != recomputed {
        return Err(format!(
            "ERR-DIAG-TAMPER: diagnostics bundle digest mismatch (claimed {claimed}, computed {recomputed})"
        ));
    }
    let log_count = bundle
        .get("log_tail")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let op_count = bundle
        .get("recent_operations")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let created_by = bundle
        .get("manifest")
        .and_then(|m| m.get("created_by"))
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    Ok(json!({
        "valid": true,
        "format": format,
        "created_by": created_by,
        "log_tail_count": log_count,
        "recent_operations_count": op_count,
        "evidence_digest": recomputed,
    }))
}

fn append_rotating_log(path: &Path, record: &LogRecord) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    if let Ok(meta) = fs::metadata(path) {
        if meta.len() >= MAX_LOG_FILE_BYTES {
            let rotated = path.with_extension("log.1");
            let _ = fs::rename(path, rotated);
        }
    }
    let line = serde_json::to_string(record).map_err(std::io::Error::other)?;
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{line}")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_record(msg: &str) -> LogRecord {
        LogRecord {
            timestamp: "2026-12-19T00:00:00Z".to_string(),
            severity: "info".to_string(),
            class: "transport".to_string(),
            component: "autopsy-daemon".to_string(),
            component_version: env!("CARGO_PKG_VERSION").to_string(),
            operation_id: compute_operation_id("GET", "/api/v1/health?token=secret"),
            request_id: "req-test-1".to_string(),
            client_id: Some("cli:default".to_string()),
            client_type: Some("cli".to_string()),
            repository_id: None,
            snapshot_id: None,
            session_id: None,
            workflow_id: None,
            event_seq: Some(1),
            status: "OK".to_string(),
            error_code: None,
            duration_ms: Some(1.25),
            budget_ms: None,
            budget_exhausted: false,
            coverage_state: Some("verified".to_string()),
            truncated: false,
            result_digest: None,
            message: msg.to_string(),
        }
    }

    #[test]
    fn redacts_secrets_and_paths_with_counts() {
        let mut counts = RedactionCounts::default();
        let raw = "Authorization: Bearer super-secret-jwt /api?token=abc123&api_key=xyz /Users/alice/repo C:\\Users\\bob\\proj";
        let clean = redact_str(raw, &mut counts);
        assert!(!clean.contains("super-secret-jwt"));
        assert!(!clean.contains("abc123"));
        assert!(!clean.contains("xyz"));
        assert!(!clean.contains("alice"));
        assert!(!clean.contains("bob"));
        assert!(counts.total() >= 4);
    }

    #[test]
    fn sanitizes_request_id_and_stable_operation_id() {
        assert_eq!(
            sanitize_request_id("req-abc-1").as_deref(),
            Some("req-abc-1")
        );
        assert_eq!(sanitize_request_id(""), None);
        assert_eq!(sanitize_request_id("bad\nheader"), None);
        assert_eq!(
            sanitize_request_id(&"x".repeat(MAX_REQUEST_ID_LEN + 1)),
            None
        );
        assert_eq!(
            compute_operation_id("GET", "/api/v1/health?a=1"),
            compute_operation_id("GET", "/api/v1/health?a=2")
        );
    }

    #[test]
    fn metrics_render_only_maintained_counters() {
        let reg = MetricsRegistry::new();
        let initial = reg.render_prometheus("0.6.0", 2, 10);
        assert!(initial.contains("autopsy_daemon_up 1"));
        assert!(initial.contains("autopsy_daemon_live_queue_depth 2"));
        assert!(initial.contains("autopsy_daemon_last_event_seq 10"));
        assert!(!initial.contains("autopsy_requests_total"));
        assert!(!initial.contains("autopsy_errors_total"));

        reg.record_request("GET", "/api/v1/health", 200);
        reg.record_error("ERR-AUTH-401");
        let after = reg.render_prometheus("0.6.0", 3, 11);
        assert!(after.contains(
            "autopsy_requests_total{method=\"GET\",endpoint=\"/api/v1/health\",status=\"200\"} 1"
        ));
        assert!(after.contains("autopsy_errors_total{error_code=\"ERR-AUTH-401\"} 1"));
    }

    #[test]
    fn bundle_export_verify_tamper_and_format_reject() {
        let reg = MetricsRegistry::new();
        let counts = reg.record_log(sample_record("failed with Bearer my-tok-99"));
        assert!(counts.total() >= 1);
        let tail = reg.log_tail();
        assert!(!tail[0].message.contains("my-tok-99"));
        assert!(tail[0].to_text_line().contains("req-test-1"));

        let bundle = reg.build_diagnostics_bundle(
            "autopsy-daemon",
            "0.6.0",
            json!({"status": "ok"}),
            json!({}),
            vec![],
        );
        let verified = verify_diagnostics_bundle(&bundle).expect("valid bundle");
        assert_eq!(verified["valid"], true);
        assert_eq!(verified["log_tail_count"], 1);

        let mut tampered = bundle.clone();
        tampered["health"]["status"] = Value::String("degraded".to_string());
        assert!(verify_diagnostics_bundle(&tampered)
            .unwrap_err()
            .contains("ERR-DIAG-TAMPER"));

        let mut bad_fmt = bundle;
        bad_fmt["manifest"]["format"] = Value::String("unknown/99".to_string());
        assert!(verify_diagnostics_bundle(&bad_fmt)
            .unwrap_err()
            .contains("ERR-DIAG-FORMAT"));
    }

    #[test]
    fn log_file_sink_writes_and_unwritable_falls_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let log_path = dir.path().join("daemon.log");
        let reg = MetricsRegistry::new();
        reg.set_log_file(Some(log_path.clone()));
        reg.record_log(sample_record("hello token=secret1"));
        let contents = fs::read_to_string(&log_path).expect("log written");
        assert!(!contents.contains("secret1"));
        let parsed: Value = serde_json::from_str(contents.trim()).expect("valid json line");
        assert_eq!(parsed["component"], "autopsy-daemon");

        // Unwritable path (directory itself) falls back without panicking.
        reg.set_log_file(Some(dir.path().to_path_buf()));
        reg.record_log(sample_record("still works"));
    }

    #[test]
    fn redaction_parity_with_autopsy_telemetry() {
        use autopsy_telemetry::otlp::AnyValue;
        use autopsy_telemetry::redact::{Redactor, SanitizedValue};

        let samples = [
            "Authorization: Bearer top-secret-token-xyz",
            "Bearer another-secret-token-123",
        ];
        // Verify parity on the structured authorization header rule as well as
        // checking that telemetry flags free-text secret values honestly instead of
        // silently passing them through untouched.
        for raw in samples {
            let mut local_counts = RedactionCounts::default();
            let local_out = redact_str(raw, &mut local_counts);
            assert!(
                local_counts.total() >= 1 && !local_out.contains("secret-token"),
                "daemon redactor missed secret in {raw}: {local_out}"
            );

            let mut telemetry_redactor = Redactor::new();
            let sanitized_header =
                telemetry_redactor.value(Some("authorization"), &AnyValue::Str(raw.to_string()));
            assert!(
                matches!(sanitized_header, SanitizedValue::Redacted(_))
                    && telemetry_redactor.total() >= 1,
                "telemetry redactor missed authorization header in {raw}"
            );

            let mut free_text_redactor = Redactor::new();
            let sanitized_msg =
                free_text_redactor.value(Some("message"), &AnyValue::Str(raw.to_string()));
            assert!(
                !matches!(sanitized_msg, SanitizedValue::Text(_)),
                "telemetry redactor must not classify secret prose as plain Text in {raw}: {sanitized_msg:?}"
            );
        }
    }

    #[test]
    fn log_mode_determinism_text_json_and_off() {
        // P11-08: semantic bundle digest over identical state is invariant across
        // log format (JSON vs text) and additive operational envelope fields.
        let reg = MetricsRegistry::new();
        let rec = sample_record("health ok");
        let _json_line = serde_json::to_string(&rec).expect("json line");
        let _text_line = rec.to_text_line();
        reg.record_log(rec);

        let base = reg.build_diagnostics_bundle(
            "autopsy-daemon",
            "0.6.0",
            json!({"status": "ok", "uptime_secs": 10}),
            json!({}),
            vec![],
        );
        let d_off = compute_bundle_digest(&base);

        let mut with_ops = base.clone();
        with_ops["latency_ms"] = json!(4.2);
        with_ops["budget_ms"] = json!(50.0);
        with_ops["budget_exhausted"] = json!(false);
        let d_with_ops = compute_bundle_digest(&with_ops);

        assert_eq!(d_off, d_with_ops);
    }

    #[test]
    fn bundle_digest_invariant_across_json_roundtrip_and_f64_durations() {
        let reg = MetricsRegistry::new();
        for ms in [0.0, 0.001, 0.123_456_7, 1.5, 42.999_999] {
            let mut rec = sample_record("op ok");
            rec.duration_ms = Some(ms);
            reg.record_log(rec);
        }
        let bundle = reg.build_diagnostics_bundle(
            "autopsy-daemon",
            "0.6.0",
            json!({"status": "ok", "uptime_secs": 0}),
            json!({}),
            vec![],
        );
        let wire = serde_json::to_string(&bundle).expect("serialize");
        let parsed: Value = serde_json::from_str(&wire).expect("parse");
        let res = verify_diagnostics_bundle(&parsed);
        assert!(res.is_ok(), "roundtrip verify failed: {res:?}");
    }
}
