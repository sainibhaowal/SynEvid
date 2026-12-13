//! Stress test: Memory bounds — 200-file baseline recorded as a Phase 10
//! sample set with real CPU-time delta and memory high-water mark from
//! `resource_meter` (explicit `null` only on platforms without a counter).

use crate::resource_meter::sample_resources;
use crate::sample_record::SampleRecord;
use autopsy_cli::run_cli;
use std::fs;
use std::time::Instant;
use tempfile::tempdir;

#[tokio::test]
async fn test_memory_bounds() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

    fs::create_dir_all(repo_path.join("src")).unwrap();
    for i in 0..200 {
        fs::write(
            repo_path.join(format!("src/file_{}.rs", i)),
            format!("pub fn func_{i}() -> i32 {{ {i} }}"),
        )
        .unwrap();
    }
    fs::write(
        repo_path.join("Cargo.toml"),
        r#"
[package]
name = "memory_stress"
version = "0.1.0"
edition = "2021"
"#,
    )
    .unwrap();

    let args = vec![
        "autopsy".to_string(),
        "--offline".to_string(),
        "--repo-root".to_string(),
        repo_path_str,
        "baseline".to_string(),
    ];
    let resources_before = sample_resources();
    let started = Instant::now();
    let code = run_cli(&args);
    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    let resources_after = sample_resources();
    assert_eq!(code, 0);

    let fixture_digest = format!("blake3:{}", blake3::hash(b"memory_stress_200").to_hex());
    let record = SampleRecord::from_samples(
        "stress-memory-200",
        &fixture_digest,
        None,
        "warm",
        false,
        "",
        &[elapsed_ms],
    )
    .expect("sample record")
    .with_memory_high_water(resources_after.memory_high_water_bytes)
    .with_cpu_ms(resources_after.cpu_delta_ms(&resources_before));
    record.emit();
    if cfg!(any(target_os = "windows", target_os = "linux")) {
        assert!(
            record.memory_high_water_bytes.is_some_and(|hwm| hwm > 0),
            "memory high-water mark must be measured on this platform"
        );
    }
    if let Some(hwm) = record.memory_high_water_bytes {
        assert!(
            hwm <= crate::resource_meter::CEILING_HWM_S_BYTES,
            "S memory ceiling exceeded: {hwm} bytes"
        );
    }
}
