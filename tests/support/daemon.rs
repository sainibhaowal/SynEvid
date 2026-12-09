//! Daemon process management for tests
//!
//! Spawns and manages the autopsy-daemon process for integration tests.

use std::process::{Child, Command, Stdio};
use std::time::Duration;
use anyhow::{anyhow, Result};
use reqwest::Client;
use std::sync::Arc;
use tokio::sync::Mutex;

/// Handle to a running daemon process
pub struct DaemonHandle {
    pub child: Child,
    pub url: String,
    pub token: String,
    client: Client,
    port: u16,
}

impl DaemonHandle {
    /// Spawn a new daemon instance on a random available port
    pub async fn spawn() -> Result<Self> {
        let token = "test-token-123";
        let port = portpicker::pick_unused_port()
            .ok_or_else(|| anyhow!("Failed to pick unused port"))?;
        let url = format!("http://127.0.0.1:{}", port);

        let child = Command::new("cargo")
            .args(["run", "--bin", "autopsy-daemon", "--", "--port", &port.to_string()])
            .env("SYNEVID_LOOPBACK_TOKEN", "test-token")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| anyhow!("Failed to spawn daemon: {}", e))?;

        let handle = Self {
            child,
            url,
            token: "test-token".to_string(),
            client: Client::builder()
                .timeout(Duration::from_secs(30))
                .build()?,
            port,
        };

        handle.wait_healthy().await?;
        Ok(handle)
    }

    /// Wait for daemon to become healthy
    async fn wait_healthy(&self) -> Result<()> {
        for _ in 0..60 {
            if let Ok(resp) = self.client
                .get(&format!("{}/api/v1/health", self.url))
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
        Err(anyhow!("Daemon failed to become healthy within 30 seconds"))
    }

    /// Get the daemon URL
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Get the auth token
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Get the port
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Get an authenticated reqwest client
    pub fn client(&self) -> &Client {
        &self.client
    }

    /// Kill the daemon process
    pub fn kill(&mut self) {
        let _ = self.child.kill();
    }
}

impl Drop for DaemonHandle {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Spawn a daemon and return a handle that auto-cleans on drop
pub async fn spawn_test_daemon() -> Result<DaemonHandle> {
    DaemonHandle::spawn().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore] // Requires compiled binary
    async fn test_daemon_spawn() {
        let daemon = DaemonHandle::spawn().await;
        assert!(daemon.is_ok());
        let mut daemon = daemon.unwrap();
        assert!(daemon.url().starts_with("http://127.0.0.1:"));
        daemon.kill();
    }
}