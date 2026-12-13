//! Daemon configuration and CLI argument parsing

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use clap::Parser;
use figment::{
    providers::{Env, Format, Serialized, Toml},
    Figment,
};
use serde::{Deserialize, Serialize};

/// Daemon configuration loaded from CLI args, env vars, and config file
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DaemonConfig {
    /// Host interface to bind to
    pub host: String,
    /// Port to listen on
    pub port: u16,
    /// Daemon-owned application data directory
    pub data_dir: PathBuf,
    /// Repository root for managed runtime mode
    pub repo_root: Option<PathBuf>,
    /// Run in managed runtime mode (restore from registry only)
    pub managed_runtime: bool,
    /// Disable loopback authentication (NOT for production)
    pub no_auth: bool,
    /// Log level
    pub log_level: String,
    /// Enable structured JSON logging
    pub json_logs: bool,
    /// Read timeout for requests (seconds)
    pub read_timeout_secs: u64,
    /// Write timeout for responses (seconds)
    pub write_timeout_secs: u64,
    /// Idle timeout for keep-alive connections (seconds)
    pub idle_timeout_secs: u64,
    /// Max request body size (bytes)
    pub max_body_size: usize,
    /// Enable WebSocket support
    pub enable_websocket: bool,
    /// Max WebSocket frame size
    pub max_ws_frame_size: usize,
    /// Max concurrent connections
    pub max_connections: usize,
    /// Request timeout (seconds)
    pub request_timeout_secs: u64,
    /// Enable request/response compression
    pub compression: bool,
    /// Trusted proxy headers
    pub trusted_proxies: Vec<String>,
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 3333,
            data_dir: default_data_dir(),
            repo_root: None,
            managed_runtime: false,
            no_auth: false,
            log_level: "info".to_string(),
            json_logs: false,
            read_timeout_secs: 30,
            write_timeout_secs: 30,
            idle_timeout_secs: 60,
            max_body_size: 1024 * 1024 * 10, // 10 MB
            enable_websocket: true,
            max_ws_frame_size: 1024 * 1024, // 1 MB
            max_connections: 1000,
            request_timeout_secs: 60,
            compression: true,
            trusted_proxies: vec![],
        }
    }
}

fn default_data_dir() -> PathBuf {
    if cfg!(target_os = "windows") {
        dirs::data_dir()
            .map(|p| p.join("SynEvid"))
            .unwrap_or_else(|| PathBuf::from(".autopsy"))
    } else {
        dirs::home_dir()
            .map(|p| p.join(".autopsy"))
            .unwrap_or_else(|| PathBuf::from(".autopsy"))
    }
}

impl DaemonConfig {
    /// Load configuration from CLI args, environment variables, and config file
    pub fn load() -> anyhow::Result<Self> {
        let args = Args::parse();
        Self::resolve(&args)
    }

    /// Merge defaults, `SYNEVID_*` environment, the optional TOML file, and
    /// already-parsed CLI args, then validate. Split from [`Self::load`] so
    /// the merge/validation logic is testable without parsing test-harness
    /// process arguments.
    fn resolve(args: &Args) -> anyhow::Result<Self> {
        // NOTE: no `.split("_")` on the env provider — splitting would map
        // SYNEVID_MAX_BODY_SIZE to the nested key `max.body.size`, so
        // underscored fields (max_body_size, no_auth, ...) could never be
        // set from the environment. Found by config unit tests.
        let mut figment = Figment::new()
            .merge(Serialized::defaults(Self::default()))
            .merge(Env::prefixed("SYNEVID_"))
            .merge(Toml::file("autopsy-daemon.toml").nested());

        // Apply CLI args
        if args.port != 3333 {
            figment = figment.merge(("port", args.port));
        }
        if args.host != "127.0.0.1" {
            figment = figment.merge(("host", args.host.clone()));
        }
        if let Some(data_dir) = &args.data_dir {
            figment = figment.merge(("data_dir", data_dir.clone()));
        }
        if let Some(repo_root) = &args.repo_root {
            figment = figment.merge(("repo_root", repo_root.clone()));
        }
        if args.managed_runtime {
            figment = figment.merge(("managed_runtime", true));
        }
        if args.no_auth {
            figment = figment.merge(("no_auth", true));
        }
        if args.log_level != "info" {
            figment = figment.merge(("log_level", args.log_level.clone()));
        }
        if args.json_logs {
            figment = figment.merge(("json_logs", true));
        }

        let config: DaemonConfig = figment.extract()?;

        // Validate
        if config.port == 0 {
            anyhow::bail!("Port cannot be 0");
        }
        if config.max_body_size == 0 {
            anyhow::bail!("Max body size cannot be 0");
        }
        if config.max_connections == 0 {
            anyhow::bail!("Max connections cannot be 0");
        }

        Ok(config)
    }

    pub fn read_timeout(&self) -> Duration {
        Duration::from_secs(self.read_timeout_secs)
    }

    pub fn write_timeout(&self) -> Duration {
        Duration::from_secs(self.write_timeout_secs)
    }

    pub fn idle_timeout(&self) -> Duration {
        Duration::from_secs(self.idle_timeout_secs)
    }

    pub fn request_timeout(&self) -> Duration {
        Duration::from_secs(self.request_timeout_secs)
    }

    pub fn socket_addr(&self) -> SocketAddr {
        format!("{}:{}", self.host, self.port)
            .parse()
            .expect("Invalid socket address")
    }

    pub fn base_url(&self) -> String {
        format!("http://{}:{}", self.host, self.port)
    }
}

/// CLI arguments (parsed by clap)
#[derive(Parser, Debug)]
#[command(
    name = "autopsy-daemon",
    author = "Synevid Core Team",
    version = env!("CARGO_PKG_VERSION"),
    about = "SynEvid Authenticated Local Daemon — Single Source of Truth for Repository, Session, Snapshot, Event Cursor, and Lease Management"
)]
struct Args {
    /// Port to listen on (default: 3333)
    #[arg(long, default_value_t = 3333)]
    port: u16,

    /// Host interface to bind to (default: 127.0.0.1)
    #[arg(long, default_value = "127.0.0.1")]
    host: String,

    /// Daemon-owned application data directory
    #[arg(long)]
    data_dir: Option<PathBuf>,

    /// Repository root for managed runtime mode
    #[arg(long)]
    repo_root: Option<PathBuf>,

    /// Run in managed runtime mode: do not auto-register repo_root, only restore from registry
    #[arg(long)]
    managed_runtime: bool,

    /// Disable loopback authentication (NOT for production)
    #[arg(long)]
    no_auth: bool,

    /// Log level (trace, debug, info, warn, error)
    #[arg(long, default_value = "info")]
    log_level: String,

    /// Enable structured JSON logging
    #[arg(long)]
    json_logs: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args() -> Args {
        Args {
            port: 3333,
            host: "127.0.0.1".to_string(),
            data_dir: None,
            repo_root: None,
            managed_runtime: false,
            no_auth: false,
            log_level: "info".to_string(),
            json_logs: false,
        }
    }

    #[test]
    fn test_default_config() {
        let config = DaemonConfig::default();
        assert_eq!(config.host, "127.0.0.1");
        assert_eq!(config.port, 3333);
        assert!(!config.no_auth);
    }

    #[test]
    #[serial_test::serial]
    fn resolve_defaults_match_daemon_config_default() {
        let config = DaemonConfig::resolve(&args()).expect("resolve defaults");
        assert_eq!(config.host, "127.0.0.1");
        assert_eq!(config.port, 3333);
        assert!(!config.managed_runtime);
        assert!(!config.no_auth);
        assert!(!config.json_logs);
        assert_eq!(config.log_level, "info");
        assert_eq!(config.data_dir, default_data_dir());
    }

    #[test]
    #[serial_test::serial]
    fn resolve_applies_cli_overrides() {
        let mut a = args();
        a.port = 4444;
        a.host = "0.0.0.0".to_string();
        a.data_dir = Some(PathBuf::from("/tmp/synevid-data"));
        a.repo_root = Some(PathBuf::from("/tmp/synevid-repo"));
        a.managed_runtime = true;
        a.no_auth = true;
        a.log_level = "debug".to_string();
        a.json_logs = true;
        let config = DaemonConfig::resolve(&a).expect("resolve overrides");
        assert_eq!(config.port, 4444);
        assert_eq!(config.host, "0.0.0.0");
        assert_eq!(config.data_dir, PathBuf::from("/tmp/synevid-data"));
        assert_eq!(config.repo_root, Some(PathBuf::from("/tmp/synevid-repo")));
        assert!(config.managed_runtime);
        assert!(config.no_auth);
        assert_eq!(config.log_level, "debug");
        assert!(config.json_logs);
    }

    #[test]
    #[serial_test::serial]
    fn resolve_rejects_zero_port() {
        let mut a = args();
        a.port = 0;
        let err = DaemonConfig::resolve(&a).expect_err("port 0 must bail");
        assert!(err.to_string().contains("Port cannot be 0"), "{err}");
    }

    #[test]
    #[serial_test::serial]
    fn resolve_rejects_zero_max_body_size_from_env() {
        // SAFETY: this is the only test in this binary that mutates
        // SYNEVID_* env vars; the variable is restored before returning.
        let prev = std::env::var("SYNEVID_MAX_BODY_SIZE").ok();
        unsafe {
            std::env::set_var("SYNEVID_MAX_BODY_SIZE", "0");
        }
        let result = DaemonConfig::resolve(&args());
        unsafe {
            match &prev {
                Some(v) => std::env::set_var("SYNEVID_MAX_BODY_SIZE", v),
                None => std::env::remove_var("SYNEVID_MAX_BODY_SIZE"),
            }
        }
        let err = result.expect_err("max_body_size 0 must bail");
        assert!(
            err.to_string().contains("Max body size cannot be 0"),
            "{err}"
        );
    }

    #[test]
    #[serial_test::serial]
    fn resolve_rejects_zero_max_connections_from_env() {
        // SAFETY: see resolve_rejects_zero_max_body_size_from_env.
        let prev = std::env::var("SYNEVID_MAX_CONNECTIONS").ok();
        unsafe {
            std::env::set_var("SYNEVID_MAX_CONNECTIONS", "0");
        }
        let result = DaemonConfig::resolve(&args());
        unsafe {
            match &prev {
                Some(v) => std::env::set_var("SYNEVID_MAX_CONNECTIONS", v),
                None => std::env::remove_var("SYNEVID_MAX_CONNECTIONS"),
            }
        }
        let err = result.expect_err("max_connections 0 must bail");
        assert!(
            err.to_string().contains("Max connections cannot be 0"),
            "{err}"
        );
    }

    #[test]
    fn timeout_and_socket_helpers() {
        let config = DaemonConfig::default();
        assert_eq!(config.read_timeout(), Duration::from_secs(30));
        assert_eq!(config.write_timeout(), Duration::from_secs(30));
        assert_eq!(config.idle_timeout(), Duration::from_secs(60));
        assert_eq!(config.request_timeout(), Duration::from_secs(60));
        assert_eq!(config.socket_addr().port(), 3333);
        assert_eq!(config.base_url(), "http://127.0.0.1:3333");
    }
}
