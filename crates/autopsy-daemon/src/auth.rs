//! Loopback authentication for daemon

use parking_lot::RwLock;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tracing::{info, warn};

/// Loopback authentication manager
#[derive(Clone)]
pub struct LoopbackAuth {
    token: Arc<RwLock<Option<String>>>,
    token_file: PathBuf,
    disabled: bool,
}

impl LoopbackAuth {
    pub fn new(data_dir: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        let token_file = data_dir.join("loopback-token");
        let environment_token = std::env::var("SYNEVID_LOOPBACK_TOKEN")
            .ok()
            .map(|token| token.trim().to_string())
            .filter(|token| !token.is_empty());
        let token = if let Some(token) = environment_token {
            Some(token)
        } else if token_file.exists() {
            let token = fs::read_to_string(&token_file)?.trim().to_string();
            if !token.is_empty() {
                info!(
                    "Loaded existing loopback token from {}",
                    token_file.display()
                );
                Some(token)
            } else {
                None
            }
        } else {
            None
        };

        Ok(Self {
            token: Arc::new(RwLock::new(token)),
            token_file,
            disabled: false,
        })
    }

    pub fn disabled() -> Self {
        Self {
            token: Arc::new(RwLock::new(None)),
            token_file: PathBuf::new(),
            disabled: true,
        }
    }

    pub fn get_token(&self) -> Option<String> {
        if self.disabled {
            return None;
        }
        self.token.read().clone()
    }

    pub fn ensure_token(&self) -> String {
        if self.disabled {
            return String::new();
        }

        let mut token_guard = self.token.write();
        if let Some(token) = token_guard.as_ref() {
            return token.clone();
        }

        // Generate new token
        let token = generate_loopback_token();

        // Persist token
        if let Some(parent) = self.token_file.parent() {
            fs::create_dir_all(parent).ok();
        }
        if fs::write(&self.token_file, &token).is_ok() {
            info!(
                "Generated and persisted new loopback token to {}",
                self.token_file.display()
            );
        } else {
            warn!(
                "Failed to persist loopback token to {}",
                self.token_file.display()
            );
        }

        *token_guard = Some(token.clone());
        token
    }

    pub fn validate(&self, provided: &str) -> bool {
        if self.disabled {
            return true; // Auth disabled
        }

        self.token
            .read()
            .as_ref()
            .map(|t| t == provided)
            .unwrap_or(false)
    }

    pub fn extract_from_headers(&self, headers: &axum::http::HeaderMap) -> Option<String> {
        // Check Authorization header
        headers
            .get("Authorization")
            .and_then(|h| h.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(|s| s.to_string())
    }

    pub fn is_disabled(&self) -> bool {
        self.disabled
    }
}

fn generate_loopback_token() -> String {
    let input = format!(
        "synevid-loopback-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    blake3::hash(input.as_bytes()).to_hex().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderMap, HeaderValue};
    use serial_test::serial;

    #[test]
    fn disabled_auth_lifecycle() {
        let auth = LoopbackAuth::disabled();
        assert!(auth.is_disabled());
        assert_eq!(auth.get_token(), None);
        assert_eq!(auth.ensure_token(), "");
        assert!(auth.validate("anything"));
    }

    #[test]
    #[serial]
    fn env_file_empty_and_write_fail_auth_lifecycle() {
        let dir = tempfile::tempdir().expect("tempdir");

        // 1. Env token takes precedence
        unsafe { std::env::set_var("SYNEVID_LOOPBACK_TOKEN", "  env-tok-123  ") };
        let env_auth = LoopbackAuth::new(dir.path()).expect("env auth");
        unsafe { std::env::remove_var("SYNEVID_LOOPBACK_TOKEN") };
        assert!(!env_auth.is_disabled());
        assert_eq!(env_auth.get_token().as_deref(), Some("env-tok-123"));
        assert!(env_auth.validate("env-tok-123"));
        assert!(!env_auth.validate("wrong"));

        // 2. Empty token file falls back to None until ensure_token()
        let token_path = dir.path().join("loopback-token");
        fs::write(&token_path, "   \n").expect("empty token file");
        let empty_auth = LoopbackAuth::new(dir.path()).expect("empty auth");
        assert_eq!(empty_auth.get_token(), None);
        assert!(!empty_auth.validate("anything"));

        let generated = empty_auth.ensure_token();
        assert!(!generated.is_empty());
        assert_eq!(empty_auth.ensure_token(), generated);
        assert!(empty_auth.validate(&generated));

        // 3. Reloading existing token file
        let reloaded = LoopbackAuth::new(dir.path()).expect("reloaded");
        assert_eq!(reloaded.get_token().as_deref(), Some(generated.as_str()));

        // 4. Write failure when token_file path is a directory
        let bad_dir = tempfile::tempdir().expect("bad_dir");
        fs::create_dir_all(bad_dir.path().join("loopback-token")).expect("dir as token file");
        let write_fail = LoopbackAuth {
            token: Arc::new(RwLock::new(None)),
            token_file: bad_dir.path().join("loopback-token"),
            disabled: false,
        };
        let fallback_tok = write_fail.ensure_token();
        assert!(!fallback_tok.is_empty());
        assert!(write_fail.validate(&fallback_tok));

        // 5. Header extraction
        let mut headers = HeaderMap::new();
        assert_eq!(reloaded.extract_from_headers(&headers), None);
        headers.insert("Authorization", HeaderValue::from_static("Basic abc"));
        assert_eq!(reloaded.extract_from_headers(&headers), None);
        headers.insert("Authorization", HeaderValue::from_static("Bearer my-tok"));
        assert_eq!(
            reloaded.extract_from_headers(&headers).as_deref(),
            Some("my-tok")
        );
    }
}
