//! Stress and performance tests (Phase 9 scaffold; Phase 10 measured harness).
//!
//! Phase 10 (spec `11_PHASE_10_PERFORMANCE_RESOURCE_BUDGETS.md` section 7):
//! `percentile` + `sample_record` turn the former exit-code-only smokes into
//! recorded sample sets. Tests that assert a budget are `#[ignore]`d timing
//! gates and run release/isolated via the CI `performance-gate` job.

// All modules are test code: their deps (autopsy-cli, tempfile, tokio) are
// dev-dependencies, so the plain lib target must stay empty for
// `cargo clippy --all-targets` to pass. Gate everything on cfg(test).
#[cfg(test)]
pub mod concurrent_clients;
#[cfg(test)]
pub mod cpu_stress;
#[cfg(test)]
pub mod galaxy_perf;
#[cfg(test)]
pub mod large_repo;
#[cfg(test)]
pub mod memory_stress;
pub mod percentile;
pub mod resource_meter;
pub mod sample_record;
