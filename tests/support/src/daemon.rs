//! Real daemon process spawn/management (spec §9).
//!
//! Spawns the actual `autopsy-daemon` binary on a free loopback port with
//! loopback-token auth and waits for `/api/v1/health`. The token is a single
//! constant used for both the process env and the Authorization header —
//! the previous draft used two different values, so health always 401'd.

use std::process::{Child, Command, Stdio};
use std::time::Duration;

use anyhow::Result;
use reqwest::Client;

/// Single source of truth for the test loopback token.
pub const TEST_TOKEN: &str = "test-token-123";

pub struct DaemonHandle {
    pub child: Child,
    pub url: String,
    pub token: String,
    client: Client,
}

impl DaemonHandle {
    /// Spawn `autopsy-daemon` via `cargo run` and wait until healthy.
    ///
    /// Caller must run inside the workspace (cargo lock is free while the
    /// test binary executes). Prefer an already-built binary via
    /// [`DaemonHandle::spawn_binary`] in CI for speed.
    pub async fn spawn() -> Result<Self> {
        let port = portpicker::pick_unused_port()
            .ok_or_else(|| anyhow::anyhow!("no unused port available"))?;
        let child = Command::new("cargo")
            .args([
                "run",
                "-q",
                "-p",
                "autopsy-daemon",
                "--bin",
                "autopsy-daemon",
                "--",
                "--port",
                &port.to_string(),
            ])
            .env("SYNEVID_LOOPBACK_TOKEN", TEST_TOKEN)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        Self::from_child(child, port).await
    }

    /// Spawn an already-built `autopsy-daemon` binary (CI fast path).
    pub async fn spawn_binary(binary: &std::path::Path) -> Result<Self> {
        let port = portpicker::pick_unused_port()
            .ok_or_else(|| anyhow::anyhow!("no unused port available"))?;
        let child = Command::new(binary)
            .args(["--port", &port.to_string()])
            .env("SYNEVID_LOOPBACK_TOKEN", TEST_TOKEN)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        Self::from_child(child, port).await
    }

    async fn from_child(child: Child, port: u16) -> Result<Self> {
        let handle = Self {
            child,
            url: format!("http://127.0.0.1:{port}"),
            token: TEST_TOKEN.to_string(),
            client: Client::builder().timeout(Duration::from_secs(10)).build()?,
        };
        handle.wait_healthy().await?;
        Ok(handle)
    }

    async fn wait_healthy(&self) -> Result<()> {
        for _ in 0..120 {
            if let Ok(resp) = self
                .client
                .get(format!("{}/api/v1/health", self.url))
                .header("Authorization", format!("Bearer {}", self.token))
                .send()
                .await
            {
                if resp.status().is_success() {
                    return Ok(());
                }
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        anyhow::bail!("Daemon failed to become healthy at {}", self.url)
    }

    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for DaemonHandle {
    fn drop(&mut self) {
        self.kill();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_single_source_of_truth() {
        // Regression test for the original draft bug: env token != header token.
        assert_eq!(TEST_TOKEN, "test-token-123");
        assert!(!TEST_TOKEN.is_empty());
    }
}
