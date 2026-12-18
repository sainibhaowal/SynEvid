//! Nearest-rank percentile summaries for Phase 10 sample sets.
//!
//! The estimator is frozen by the existing timing gates (30 samples, `latencies[28]`
//! = nearest-rank p95). Changing the estimator changes the target, so it is tested
//! here with golden arrays and must not be swapped silently (spec section 4.1/7.2).

/// Summary of one recorded sample set. `p99` is `None` below 100 samples: a p99
/// claim from a small set would be fabricated precision (spec section 7.2).
#[derive(Debug, Clone, PartialEq)]
pub struct PercentileSummary {
    pub n: usize,
    pub p50: Option<f64>,
    pub p95: Option<f64>,
    pub p99: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

/// Nearest-rank percentile over an already-sorted slice.
/// Returns `None` for an empty set or a percentile outside `0..=100`.
pub fn percentile_sorted(sorted: &[f64], p: f64) -> Option<f64> {
    if sorted.is_empty() || !(0.0..=100.0).contains(&p) {
        return None;
    }
    if p == 0.0 {
        return Some(sorted[0]);
    }
    // rank = ceil(p/100 * n), 1-based, clamped into the set.
    let rank = ((p / 100.0) * sorted.len() as f64).ceil() as usize;
    let idx = rank.clamp(1, sorted.len()) - 1;
    Some(sorted[idx])
}

/// Summarize raw samples (any order). Negative/non-finite samples are rejected by
/// returning `None` for the whole summary rather than silently dropping them.
pub fn summarize(samples: &[f64]) -> Option<PercentileSummary> {
    if samples.is_empty() || samples.iter().any(|v| !v.is_finite() || *v < 0.0) {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).expect("finite samples"));
    let n = sorted.len();
    Some(PercentileSummary {
        n,
        p50: percentile_sorted(&sorted, 50.0),
        p95: percentile_sorted(&sorted, 95.0),
        p99: if n >= 100 {
            percentile_sorted(&sorted, 99.0)
        } else {
            None
        },
        min: Some(sorted[0]),
        max: Some(sorted[n - 1]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_rank_golden_100() {
        let samples: Vec<f64> = (1..=100).map(f64::from).collect();
        let s = summarize(&samples).expect("summary");
        assert_eq!(s.n, 100);
        assert_eq!(s.p50, Some(50.0));
        assert_eq!(s.p95, Some(95.0));
        assert_eq!(s.p99, Some(99.0));
        assert_eq!(s.min, Some(1.0));
        assert_eq!(s.max, Some(100.0));
    }

    #[test]
    fn nearest_rank_golden_30_matches_existing_gate_index() {
        // Existing gates use latencies[28] over 30 sorted samples; ceil(0.95*30)=29.
        let samples: Vec<f64> = (1..=30).map(f64::from).collect();
        let s = summarize(&samples).expect("summary");
        assert_eq!(s.p95, Some(29.0));
        assert_eq!(s.p50, Some(15.0));
        assert_eq!(s.p99, None, "p99 must not be claimed below 100 samples");
    }

    #[test]
    fn single_sample_and_empty() {
        let s = summarize(&[42.5]).expect("summary");
        assert_eq!(s.p50, Some(42.5));
        assert_eq!(s.p95, Some(42.5));
        assert_eq!(s.p99, None);
        assert!(summarize(&[]).is_none());
    }

    #[test]
    fn rejects_negative_and_non_finite() {
        assert!(summarize(&[1.0, -1.0]).is_none());
        assert!(summarize(&[1.0, f64::NAN]).is_none());
        assert!(summarize(&[1.0, f64::INFINITY]).is_none());
    }

    #[test]
    fn unsorted_input_is_sorted_internally() {
        let s = summarize(&[30.0, 10.0, 20.0]).expect("summary");
        assert_eq!(s.min, Some(10.0));
        assert_eq!(s.max, Some(30.0));
        assert_eq!(s.p50, Some(20.0));
    }
}
