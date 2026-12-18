//! Stress test: Concurrent clients — 5 simultaneous baselines. Phase 10 records
//! the wall time of every client as a `concurrent: true` sample set, kept
//! strictly separate from isolated distributions (spec section 7.2).

use crate::resource_meter::sample_resources;
use crate::sample_record::SampleRecord;
use autopsy_cli::run_cli;
use std::fs;
use std::sync::Arc;
use std::time::Instant;
use tempfile::tempdir;
use tokio::task;

#[tokio::test]
async fn test_concurrent_clients() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

    fs::write(repo_path.join("main.rs"), "fn main() {}").unwrap();

    let repo_path_str = Arc::new(repo_path_str);
    let mut handles = vec![];

    for _ in 0..5 {
        let repo_path_str = repo_path_str.clone();
        let handle = task::spawn(async move {
            let args = vec![
                "autopsy".to_string(),
                "--offline".to_string(),
                "--repo-root".to_string(),
                repo_path_str.to_string(),
                "baseline".to_string(),
            ];
            let started = Instant::now();
            let code = run_cli(&args);
            (code, started.elapsed().as_secs_f64() * 1000.0)
        });
        handles.push(handle);
    }

    let resources_before = sample_resources();
    let mut samples_ms = Vec::new();
    for handle in handles {
        let (code, elapsed_ms) = handle.await.unwrap();
        samples_ms.push(elapsed_ms);
        assert_eq!(code, 0);
    }

    let fixture_digest = format!("blake3:{}", blake3::hash(b"concurrent_xs").to_hex());
    let record = SampleRecord::from_samples(
        "stress-concurrent-xs",
        &fixture_digest,
        None,
        "warm",
        true,
        "",
        &samples_ms,
    )
    .expect("sample record")
    .with_memory_high_water(sample_resources().memory_high_water_bytes)
    .with_cpu_ms(sample_resources().cpu_delta_ms(&resources_before));
    record.emit();
    assert!(record.concurrent);
    assert_eq!(record.sample_count, 5);
}
