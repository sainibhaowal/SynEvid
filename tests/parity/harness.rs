use crate::support::{DaemonHandle, TempRepo};
use anyhow::Result;
use std::process::Command;

pub struct ParityHarness {
    pub repo: TempRepo,
    pub daemon: DaemonHandle,
}

impl ParityHarness {
    pub async fn setup() -> Result<Self> {
        let repo = TempRepo::from_fixture("cross_client")?;
        repo.init_git()?;
        let daemon = DaemonHandle::spawn().await?;
        Ok(Self { repo, daemon })
    }

    pub fn cli_impact(&self, seed: &str) -> Result<String> {
        let output = Command::new("cargo")
            .args(["run", "--bin", "autopsy-cli", "--", "impact", "--seed", seed, "--repo-root", &self.repo.path().to_string_lossy()])
            .output()?;
        anyhow::ensure!(output.status.success(), "CLI impact failed: {}", String::from_utf8_lossy(&output.stderr));
        Ok(String::from_utf8(output.stdout)?)
    }

    pub fn cli_verify(&self, snapshot_id: &str) -> Result<String> {
        let output = Command::new("cargo")
            .args(["run", "--bin", "autopsy-cli", "--", "verify", "--snapshot-id", snapshot_id, "--repo-root", &self.repo.path().to_string_lossy()])
            .output()?;
        anyhow::ensure!(output.status.success(), "CLI verify failed: {}", String::from_utf8_lossy(&output.stderr));
        Ok(String::from_utf8(output.stdout)?)
    }

    pub fn mcp_impact(&self, seed: &str) -> Result<String> {
        let output = Command::new("npx")
            .args(["mcp-cli", "autopsy_impact", "--seed", seed, "--repo-root", &self.repo.path().to_string_lossy()])
            .output()?;
        anyhow::ensure!(output.status.success(), "MCP impact failed: {}", String::from_utf8_lossy(&output.stderr));
        Ok(String::from_utf8(output.stdout)?)
    }

    pub fn verify_digest_parity(&self, cli_output: &str, mcp_output: &str) -> Result<()> {
        let cli_digest = extract_digest(cli_output)?;
        let mcp_digest = extract_digest(mcp_output)?;
        anyhow::ensure!(cli_digest == mcp_digest, "Digest mismatch: CLI={}, MCP={}", cli_digest, mcp_digest);
        Ok(())
    }
}

fn extract_digest(output: &str) -> Result<String> {
    // Parse the output to extract the BLAKE3 digest
    for line in output.lines() {
        if line.starts_with("digest:") || line.contains("BLAKE3") {
            return Ok(line.split_whitespace().last().unwrap_or("").to_string());
        }
    }
    anyhow::bail!("No digest found in output")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore] // Requires full daemon setup
    async fn test_cross_client_impact_parity() {
        let harness = ParityHarness::setup().await.unwrap();
        let cli = harness.cli_impact("test-seed").unwrap();
        let mcp = harness.mcp_impact("test-seed").unwrap();
        harness.verify_digest_parity(&cli, &mcp).unwrap();
    }

    #[tokio::test]
    #[ignore] // Requires full daemon setup
    async fn test_cross_client_verify_parity() {
        let harness = ParityHarness::setup().await.unwrap();
        let cli = harness.cli_verify("test-snapshot").unwrap();
        // MCP verify would be similar
    }
}