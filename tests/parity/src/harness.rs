//! Real-process CLI parity harness.
//!
//! Uses the actual CLI grammar proven by `tests/integration`:
//! `autopsy --offline --repo-root <path> <baseline|impact --symbol S|verify> --format json`
//! Digests are read from the report JSON field `result_digest`
//! (measured from real CLI output; see `extract_digest`).

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use anyhow::Result;
use tests_support::TempRepo;

pub struct ParityHarness {
    pub repo: TempRepo,
}

fn autopsy_command() -> Vec<String> {
    // 1. Explicit override (CI can point at the release binary).
    if let Ok(p) = std::env::var("AUTOPSY_BIN") {
        if !p.is_empty() {
            return vec![p];
        }
    }
    // 2. Already-built workspace binary next to the test run.
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    for profile in ["debug", "release"] {
        for name in ["autopsy.exe", "autopsy"] {
            let cand = root.join("target").join(profile).join(name);
            if cand.is_file() {
                return vec![cand.to_string_lossy().into_owned()];
            }
        }
    }
    // 3. Fall back to `cargo run` (builds on demand; slower).
    vec![
        "cargo".to_string(),
        "run".to_string(),
        "-q".to_string(),
        "-p".to_string(),
        "autopsy-cli".to_string(),
        "--bin".to_string(),
        "autopsy".to_string(),
        "--".to_string(),
    ]
}

impl ParityHarness {
    pub fn setup() -> Result<Self> {
        let repo = TempRepo::from_fixture("cross_client")?;
        // Ensure a deterministic, self-contained fixture repo even if the
        // committed fixture evolves.
        fs::create_dir_all(repo.path().join("src"))?;
        fs::write(
            repo.path().join("src/lib.rs"),
            "pub fn calculate(a: i32, b: i32) -> i32 { a + b }\n",
        )?;
        fs::write(
            repo.path().join("Cargo.toml"),
            "[package]\nname = \"cross_client\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )?;
        Ok(Self { repo })
    }

    fn run_cli(&self, tail_args: &[&str]) -> Result<(i32, String, String)> {
        let mut cmd = autopsy_command();
        let bin = cmd.remove(0);
        let mut full: Vec<String> = vec![
            "--offline".to_string(),
            "--repo-root".to_string(),
            self.repo.path().to_string_lossy().replace('\\', "/"),
        ];
        full.extend(tail_args.iter().map(|s| s.to_string()));
        let out = Command::new(&bin).args(&cmd).args(&full).output()?;
        Ok((
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ))
    }

    fn run_json(&self, tail_args: &[&str]) -> Result<serde_json::Value> {
        let (code, stdout, stderr) = self.run_cli(tail_args)?;
        anyhow::ensure!(
            code == 0,
            "CLI {tail_args:?} exited {code}: stdout={stdout} stderr={stderr}"
        );
        parse_json(&stdout).ok_or_else(|| anyhow::anyhow!("no JSON object in CLI stdout: {stdout}"))
    }

    pub fn baseline(&self) -> Result<serde_json::Value> {
        self.run_json(&["baseline", "--format", "json"])
    }

    pub fn impact(&self, symbol: &str) -> Result<serde_json::Value> {
        self.run_json(&["impact", "--symbol", symbol, "--format", "json"])
    }

    pub fn verify(&self) -> Result<serde_json::Value> {
        self.run_json(&["verify", "--format", "json"])
    }

    pub fn verify_digest_parity(&self, a: &serde_json::Value, b: &serde_json::Value) -> Result<()> {
        let da = extract_digest(a)?;
        let db = extract_digest(b)?;
        anyhow::ensure!(da == db, "Digest mismatch: {da} != {db}");
        Ok(())
    }
}

fn parse_json(text: &str) -> Option<serde_json::Value> {
    let start = text.find('{')?;
    serde_json::from_str(&text[start..]).ok()
}

/// Extract the result digest from CLI JSON output.
///
/// Measured against the real CLI (2026-12-13): `--format json` reports
/// carry a top-level `result_digest` (bare lowercase hex, no `blake3:`
/// prefix — that prefix is only in `autopsy-envelope` receipts, not CLI
/// reports). Impact reports additionally carry `impact.summary.impact_digest`.
pub fn extract_digest(envelope: &serde_json::Value) -> Result<String> {
    // Impact-specific digest is the operation result; fall back to the
    // top-level result_digest shared by baseline/verify/impact reports.
    if let Some(d) = envelope
        .pointer("/impact/summary/impact_digest")
        .and_then(|v| v.as_str())
    {
        return Ok(d.to_string());
    }
    envelope
        .get("result_digest")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| anyhow::anyhow!("no result_digest field in report: {envelope}"))
}
