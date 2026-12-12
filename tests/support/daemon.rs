use std::process::{Child, Command, Stdio};
use std::time::Duration;
use reqwest::Client;
use anyhow::Result;

pub struct DaemonHandle {
    pub child: Child,
    pub url: String,
    pub token: String,
    client: Client,
}

impl DaemonHandle {
    pub async fn spawn() -> Result<Self> {
        let token = "test-token-123";
        let port = portpicker::pick_unused_port()?;
        let url = format!("http://127.0.0.1:{port}");

        let child = Command::new("cargo")
            .args(["run", "--bin", "autopsy-daemon", "--", "--port", &port.to_string()])
            .env("SYNEVID_LOOPBACK_TOKEN", "test-token")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;

        let handle = Self {
            child,
            url,
            token: token.to_string(),
            client: Client::builder()
                .timeout(Duration::from_secs(30))
                .build()?,
        };
        handle.wait_healthy().await?;
        Ok(handle)
    }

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
        anyhow::bail!("Daemon failed to become healthy")
    }

    pub fn kill(&mut self) {
        let _ = self.child.kill();
    }
}

impl Drop for DaemonHandle {
    fn drop(&mut self) {
        self.kill();
    }
}