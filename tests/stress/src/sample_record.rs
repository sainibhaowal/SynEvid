//! Phase 10 sample records: one JSON object per measured sample set.
//!
//! Declared by `schemas/performance-budget.schema.json`. Counters that do not exist
//! yet (memory high-water mark, CPU time, GPU) are recorded as explicit
//! `null` / `"not measured"` — fabricating a reading is worse than recording absence.

use crate::percentile::summarize;
use serde::Serialize;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize)]
pub struct SampleRecord {
    pub fixture_id: String,
    pub fixture_digest: String,
    pub hardware: String,
    pub os: String,
    pub power_mode: String,
    pub compiler: String,
    pub profile: String,
    pub cache_state: String,
    pub concurrent: bool,
    pub sample_count: usize,
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub p99_ms: Option<f64>,
    pub min_ms: Option<f64>,
    pub max_ms: Option<f64>,
    pub memory_high_water_bytes: Option<u64>,
    pub cpu_ms: Option<f64>,
    pub gpu: String,
    pub result_digest: String,
    pub budget_ms: Option<f64>,
    pub budget_exhausted: bool,
    pub recorded_at_commit: String,
}

fn env_or_not_recorded(key: &str) -> String {
    std::env::var(key)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "not recorded".to_string())
}

impl SampleRecord {
    /// Build a record from raw millisecond samples. Budget exhaustion uses the
    /// p95 of the set when available (distribution gate semantics, spec 7.1),
    /// falling back to the maximum sample for tiny sets.
    #[allow(clippy::too_many_arguments)]
    pub fn from_samples(
        fixture_id: &str,
        fixture_digest: &str,
        budget_ms: Option<f64>,
        cache_state: &str,
        concurrent: bool,
        result_digest: &str,
        samples_ms: &[f64],
    ) -> Option<Self> {
        let summary = summarize(samples_ms)?;
        let gate_value = summary.p95.or(summary.max);
        let budget_exhausted = matches!((budget_ms, gate_value), (Some(b), Some(v)) if v > b);
        Some(Self {
            fixture_id: fixture_id.to_string(),
            fixture_digest: fixture_digest.to_string(),
            hardware: env_or_not_recorded("SYNEVID_PERF_HOST"),
            os: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
            power_mode: env_or_not_recorded("SYNEVID_PERF_POWER"),
            compiler: env_or_not_recorded("SYNEVID_PERF_COMPILER"),
            profile: if cfg!(debug_assertions) {
                "debug".to_string()
            } else {
                "release".to_string()
            },
            cache_state: cache_state.to_string(),
            concurrent,
            sample_count: summary.n,
            p50_ms: summary.p50,
            p95_ms: summary.p95,
            p99_ms: summary.p99,
            min_ms: summary.min,
            max_ms: summary.max,
            memory_high_water_bytes: None,
            cpu_ms: None,
            gpu: "not measured".to_string(),
            result_digest: result_digest.to_string(),
            budget_ms,
            budget_exhausted,
            recorded_at_commit: env_or_not_recorded("SYNEVID_PERF_COMMIT"),
        })
    }

    pub fn with_memory_high_water(mut self, bytes: Option<u64>) -> Self {
        self.memory_high_water_bytes = bytes;
        self
    }

    pub fn with_cpu_ms(mut self, cpu_ms: Option<f64>) -> Self {
        self.cpu_ms = cpu_ms;
        self
    }

    /// Structural honesty checks. Cold/warm or isolated/concurrent mixing is
    /// prevented by construction (one record = one set = one cache state and one
    /// concurrency flag); here we check identity fields and percentile ordering.
    pub fn validate(&self) -> Result<(), String> {
        if self.fixture_id.trim().is_empty() {
            return Err("fixture_id must be non-empty".to_string());
        }
        if self.fixture_digest.trim().is_empty() {
            return Err("fixture_digest must be non-empty (spec 7.1)".to_string());
        }
        if self.sample_count == 0 {
            return Err("sample_count must be >= 1".to_string());
        }
        if !matches!(self.cache_state.as_str(), "cold" | "warm") {
            return Err(format!(
                "cache_state must be cold|warm, got {:?} (mixed sets must be split, spec 7.2)",
                self.cache_state
            ));
        }
        let ordered = [
            self.min_ms,
            self.p50_ms,
            self.p95_ms,
            self.p99_ms,
            self.max_ms,
        ];
        let present: Vec<f64> = ordered.into_iter().flatten().collect();
        if present.windows(2).any(|w| w[0] > w[1]) {
            return Err("percentiles must be ordered min<=p50<=p95<=p99<=max".to_string());
        }
        if self.sample_count < 100 && self.p99_ms.is_some() {
            return Err("p99 claimed with <100 samples (spec 7.2)".to_string());
        }
        if let (Some(budget), Some(p95)) = (self.budget_ms, self.p95_ms) {
            if self.budget_exhausted != (p95 > budget) {
                return Err("budget_exhausted inconsistent with p95/budget".to_string());
            }
        }
        Ok(())
    }

    /// Serialize, print a greppable `PERF_SAMPLE` line for CI logs, and — when
    /// `SYNEVID_PERF_SAMPLE_DIR` is set — write `<fixture>-<cache>.json` there.
    /// Returns the serialized JSON. Panics on invalid records or write failure:
    /// a sample that cannot be recorded must never silently vanish.
    pub fn emit(&self) -> String {
        self.validate().expect("sample record must validate");
        let serialized = serde_json::to_string(self).expect("sample record serializes");
        eprintln!("PERF_SAMPLE {serialized}");
        if let Ok(dir) = std::env::var("SYNEVID_PERF_SAMPLE_DIR") {
            if !dir.trim().is_empty() {
                let dir = PathBuf::from(&dir);
                fs::create_dir_all(&dir).expect("perf sample dir creatable");
                let safe_id: String = self
                    .fixture_id
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || c == '-' {
                            c
                        } else {
                            '_'
                        }
                    })
                    .collect();
                let path = dir.join(format!("{}-{}.json", safe_id, self.cache_state));
                fs::write(&path, &serialized).expect("perf sample file writable");
            }
        }
        serialized
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn sample_record() -> SampleRecord {
        SampleRecord::from_samples(
            "F-PACK5000",
            "blake3:deadbeef",
            Some(150.0),
            "warm",
            false,
            "blake3:cafe",
            &(1..=30).map(f64::from).collect::<Vec<_>>(),
        )
        .expect("record")
    }

    #[test]
    fn record_carries_percentiles_and_budget_state() {
        let r = sample_record();
        assert_eq!(r.sample_count, 30);
        assert_eq!(r.p95_ms, Some(29.0));
        assert_eq!(r.p99_ms, None);
        assert!(!r.budget_exhausted);
        assert_eq!(r.gpu, "not measured");
        assert_eq!(r.memory_high_water_bytes, None);
        r.validate().expect("valid");
    }

    #[test]
    fn budget_exhaustion_flips_state() {
        let r = SampleRecord::from_samples(
            "F-X",
            "blake3:x",
            Some(10.0),
            "warm",
            false,
            "",
            &[20.0, 30.0, 40.0],
        )
        .expect("record");
        assert!(r.budget_exhausted);
        r.validate().expect("valid");
    }

    #[test]
    fn mixed_cache_state_is_rejected() {
        let mut r = sample_record();
        r.cache_state = "cold+warm".to_string();
        assert!(r.validate().is_err());
    }

    #[test]
    fn serialized_record_satisfies_schema_required_fields() {
        let schema_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../schemas/performance-budget.schema.json");
        let schema: Value =
            serde_json::from_str(&fs::read_to_string(&schema_path).expect("schema readable"))
                .expect("schema is valid JSON");
        let required: Vec<&str> = schema["required"]
            .as_array()
            .expect("required array")
            .iter()
            .map(|v| v.as_str().expect("string field"))
            .collect();
        let value = serde_json::to_value(sample_record()).expect("serializes");
        for field in &required {
            assert!(value.get(field).is_some(), "record missing field {field}");
        }
        let declared = schema["properties"].as_object().expect("properties");
        for key in value.as_object().expect("object").keys() {
            assert!(declared.contains_key(key), "undeclared field {key}");
        }
    }

    #[test]
    fn emit_prints_marker_and_validates() {
        let out = sample_record().emit();
        let parsed: Value = serde_json::from_str(&out).expect("emitted JSON parses");
        assert_eq!(parsed["fixture_id"], "F-PACK5000");
    }
}
