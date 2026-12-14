//! Coverage for `LoopbackAuth` token lifecycle arms (auth.rs):
//! disabled mode, env token, persisted file token, empty-file
//! generation, write-failure warning branch, and header extraction.
//! One sequential test owns SYNEVID_LOOPBACK_TOKEN mutation.

use autopsy_daemon::auth::LoopbackAuth;
use axum::http::{HeaderMap, HeaderValue};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-daemon-auth-{}-{id}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch");
    dir
}

#[test]
fn loopback_auth_lifecycle() {
    // SAFETY: this is the only test in this binary touching
    // SYNEVID_LOOPBACK_TOKEN; restored before returning.
    let prev = std::env::var("SYNEVID_LOOPBACK_TOKEN").ok();
    unsafe {
        std::env::remove_var("SYNEVID_LOOPBACK_TOKEN");
    }

    // Disabled mode: everything is permissive/empty.
    let disabled = LoopbackAuth::disabled();
    assert!(disabled.is_disabled());
    assert_eq!(disabled.get_token(), None);
    assert_eq!(disabled.ensure_token(), "");
    assert!(disabled.validate("anything"));

    // Persisted file token is loaded (info branch) and validates.
    let dir = scratch("file-token");
    fs::write(dir.join("loopback-token"), "file-token-123\n").unwrap();
    let auth = LoopbackAuth::new(&dir).expect("auth from file token");
    assert!(!auth.is_disabled());
    assert_eq!(auth.get_token().as_deref(), Some("file-token-123"));
    assert!(auth.validate("file-token-123"));
    assert!(!auth.validate("wrong"));
    assert_eq!(
        auth.ensure_token(),
        "file-token-123",
        "cached token returned"
    );

    // Empty token file: treated as no token; ensure generates+persists.
    let dir = scratch("empty-token");
    fs::write(dir.join("loopback-token"), "").unwrap();
    let auth = LoopbackAuth::new(&dir).expect("auth with empty token file");
    assert_eq!(auth.get_token(), None);
    let generated = auth.ensure_token();
    assert_eq!(generated.len(), 64, "blake3 hex token generated");
    assert_eq!(auth.get_token().as_deref(), Some(generated.as_str()));
    let persisted = fs::read_to_string(dir.join("loopback-token")).unwrap();
    assert_eq!(persisted, generated, "generated token persisted");
    assert_eq!(auth.ensure_token(), generated, "second ensure is cached");

    // Write failure (token_file replaced by a directory after open):
    // ensure_token warns but still returns the generated token.
    let dir = scratch("write-fails");
    let auth = LoopbackAuth::new(&dir).expect("auth without token file");
    fs::create_dir_all(dir.join("loopback-token")).unwrap();
    let generated = auth.ensure_token();
    assert_eq!(
        generated.len(),
        64,
        "token returned despite persist failure"
    );
    assert_eq!(auth.get_token().as_deref(), Some(generated.as_str()));

    // Env token wins over any file state.
    unsafe {
        std::env::set_var("SYNEVID_LOOPBACK_TOKEN", "  env-token-9  ");
    }
    let dir = scratch("env-token");
    fs::write(dir.join("loopback-token"), "file-token-123\n").unwrap();
    let auth = LoopbackAuth::new(&dir).expect("auth from env token");
    assert_eq!(auth.get_token().as_deref(), Some("env-token-9"));
    assert!(auth.validate("env-token-9"));

    // Header extraction: Bearer present, absent, and non-Bearer.
    let mut headers = HeaderMap::new();
    headers.insert("Authorization", HeaderValue::from_static("Bearer abc123"));
    assert_eq!(
        auth.extract_from_headers(&headers).as_deref(),
        Some("abc123")
    );
    let mut headers = HeaderMap::new();
    headers.insert("Authorization", HeaderValue::from_static("Basic abc123"));
    assert_eq!(auth.extract_from_headers(&headers), None);
    assert_eq!(auth.extract_from_headers(&HeaderMap::new()), None);

    unsafe {
        match &prev {
            Some(v) => std::env::set_var("SYNEVID_LOOPBACK_TOKEN", v),
            None => std::env::remove_var("SYNEVID_LOOPBACK_TOKEN"),
        }
    }
}
