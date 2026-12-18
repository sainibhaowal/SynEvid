//! Stress test: CPU stress — 10 repeated baselines on a tiny repo, now recorded
//! as a Phase 10 sample set (formerly exit-code only).

use crate::resource_meter::sample_resources;
use crate::sample_record::SampleRecord;
use autopsy_cli::run_cli;
use std::fs;
use std::time::Instant;
use tempfile::tempdir;

#[tokio::test]
async fn test_cpu_stress() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

    fs::write(repo_path.join("main.rs"), "fn main() {}").unwrap();

    let resources_before = sample_resources();
    let mut samples_ms = Vec::new();
    for _ in 0..10 {
        let args = vec![
            "autopsy".to_string(),
            "--offline".to_string(),
            "--repo-root".to_string(),
            repo_path_str.clone(),
            "baseline".to_string(),
        ];
        let started = Instant::now();
        let code = run_cli(&args);
        samples_ms.push(started.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(code, 0);
    }

    let fixture_digest = format!("blake3:{}", blake3::hash(b"cpu_stress_xs").to_hex());
    let record = SampleRecord::from_samples(
        "stress-cpu-baseline-xs",
        &fixture_digest,
        None,
        "warm",
        false,
        "",
        &samples_ms,
    )
    .expect("sample record")
    .with_cpu_ms(sample_resources().cpu_delta_ms(&resources_before))
    .with_memory_high_water(sample_resources().memory_high_water_bytes);
    record.emit();
    assert_eq!(record.sample_count, 10);
    if let Some(hwm) = record.memory_high_water_bytes {
        assert!(
            hwm <= crate::resource_meter::CEILING_HWM_XS_BYTES,
            "XS memory ceiling exceeded: {hwm} bytes"
        );
    }
}
