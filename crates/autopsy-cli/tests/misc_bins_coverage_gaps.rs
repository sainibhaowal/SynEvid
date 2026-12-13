//! Coverage-gap tests for the small surfaces: `ui.rs` deprecation
//! wrapper (text + JSON branches), the `autopsy` binary entrypoint
//! (`main.rs` → `run_from_env`), and the `verify-receipt` binary
//! (usage/read/parse/match/mismatch — including the digest-format
//! bugfix that made its VERIFIED branch reachable), 2026-12-13.

use autopsy_cli::run_cli;
use autopsy_envelope::{CoverageState, EnvelopeBuilder, Verdict};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_SCRATCH: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT_SCRATCH.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-cli-miscbins-{}-{id}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch directory");
    dir
}

fn run(repo: &Path, tail: &[&str]) -> i32 {
    let mut args: Vec<String> = vec![
        "autopsy".to_string(),
        "--offline".to_string(),
        "--repo-root".to_string(),
        repo.to_string_lossy().replace('\\', "/"),
    ];
    args.extend(tail.iter().map(|s| s.to_string()));
    run_cli(&args)
}

fn bin_path(name: &str) -> PathBuf {
    // Cargo exposes built binaries to integration tests as
    // CARGO_BIN_EXE_<name> at compile time.
    match name {
        "autopsy" => PathBuf::from(env!("CARGO_BIN_EXE_autopsy")),
        "verify-receipt" => PathBuf::from(env!("CARGO_BIN_EXE_verify-receipt")),
        other => panic!("unknown bin {other}"),
    }
}

#[test]
fn ui_deprecation_text_and_json_branches() {
    let repo = scratch("ui");
    assert_eq!(run(&repo, &["ui"]), 0, "ui text deprecation notice");
    assert_eq!(
        run(
            &repo,
            &[
                "--format",
                "json",
                "ui",
                "--port",
                "9999",
                "--host",
                "127.0.0.1"
            ]
        ),
        0,
        "ui json deprecation document"
    );
}

#[test]
fn autopsy_binary_entrypoint_runs_version() {
    let bin = bin_path("autopsy");
    let out = Command::new(&bin)
        .args(["--offline", "--repo-root", ".", "version"])
        .output()
        .expect("autopsy binary runs");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("Synevid"),
        "stdout: {}",
        String::from_utf8_lossy(&out.stdout)
    );
}

fn sample_envelope() -> autopsy_envelope::EvidenceEnvelope {
    EnvelopeBuilder::new("test-op".to_string(), "0.6.0".to_string())
        .verdict(Verdict::Pass)
        .coverage_state(CoverageState::Verified)
        .payload(serde_json::json!({"answer": 42}))
        .build()
        .expect("envelope builds")
}

#[test]
fn verify_receipt_binary_all_paths() {
    let bin = bin_path("verify-receipt");
    let dir = scratch("verify-receipt");
    let run_bin = |args: &[&str]| {
        let out = Command::new(&bin)
            .args(args)
            .output()
            .expect("verify-receipt runs");
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };

    // Usage errors: zero args and two envelope args both exit 1.
    assert_eq!(run_bin(&[]).0, Some(1), "no args");
    let env_path = dir.join("envelope.bin");
    assert_eq!(
        run_bin(&[env_path.to_str().unwrap(), "extra.json"]).0,
        Some(1),
        "too many args"
    );

    // Missing envelope file.
    assert_eq!(
        run_bin(&[dir.join("missing.bin").to_str().unwrap()]).0,
        Some(1),
        "missing file"
    );

    // Unparseable envelope bytes.
    let garbage = dir.join("garbage.bin");
    fs::write(&garbage, [9u8, 9, 9, 9]).unwrap();
    assert_eq!(
        run_bin(&[garbage.to_str().unwrap()]).0,
        Some(1),
        "garbage envelope"
    );

    // Valid envelope (JSON form, as the daemon emits): digest matches.
    fs::write(&env_path, serde_json::to_vec(&sample_envelope()).unwrap()).unwrap();
    let (code, stdout, stderr) = run_bin(&[env_path.to_str().unwrap()]);
    assert_eq!(
        code,
        Some(0),
        "valid envelope must verify: {stdout} {stderr}"
    );
    assert!(stdout.contains("VERIFIED"), "{stdout}");

    // Tampered receipt digest: FAILED, exit 1.
    let mut tampered = sample_envelope();
    tampered.evidence_receipt.digest =
        "blake3:0000000000000000000000000000000000000000000000000000000000000000".to_string();
    let bad_path = dir.join("tampered.bin");
    fs::write(&bad_path, serde_json::to_vec(&tampered).unwrap()).unwrap();
    let (code, stdout, _) = run_bin(&[bad_path.to_str().unwrap()]);
    assert_eq!(code, Some(1), "tampered envelope must fail");
    assert!(stdout.contains("FAILED"), "{stdout}");
}
