//! Subprocess coverage for the `autopsy-daemon` binary entry point
//! (main.rs startup wiring), which handler tests cannot reach. Each
//! case occupies the target port first, so the daemon exits via the
//! bind-error return path — a graceful process exit that flushes
//! instrumented coverage (a killed long-running server would not).

use std::fs;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("autopsy-daemon-proc-{id}-{name}",));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch");
    dir
}

/// Spawn the daemon against an occupied port and expect a fast,
/// non-success exit (bind error propagated with `?`).
fn spawn_bind_failure(args: &[String]) -> (i32, String) {
    let bin = env!("CARGO_BIN_EXE_autopsy-daemon");
    let mut cmd = Command::new(bin)
        .args(args)
        .env_remove("SYNEVID_LOOPBACK_TOKEN")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("daemon binary spawns");
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = cmd.try_wait().expect("try_wait") {
            let out = cmd.wait_with_output().expect("wait output");
            return (
                status.code().unwrap_or(-1),
                String::from_utf8_lossy(&out.stderr).to_string(),
            );
        }
        if Instant::now() >= deadline {
            let _ = cmd.kill();
            panic!("daemon subprocess did not exit on bind failure: {args:?}");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn daemon_main_startup_branches_exit_on_bind_failure() {
    // Occupy a port so every spawn below fails at bind (main.rs:170)
    // after exercising its startup configuration branches.
    let occupied = TcpListener::bind("127.0.0.1:0").expect("occupy port");
    let port = occupied.local_addr().unwrap().port().to_string();
    let data_dir = scratch("data");
    let repo = scratch("repo");
    fs::write(repo.join("a.txt"), "x\n").unwrap();

    // Managed runtime + JSON logs + loopback auth enabled.
    let args = vec![
        "--port".to_string(),
        port.clone(),
        "--data-dir".to_string(),
        data_dir.to_string_lossy().replace('\\', "/"),
        "--managed-runtime".to_string(),
        "--json-logs".to_string(),
    ];
    let (code, err) = spawn_bind_failure(&args);
    assert_ne!(code, 0, "bind failure is a non-success exit: {err}");

    // Explicit repo_root (non-managed) + auth disabled.
    let args = vec![
        "--port".to_string(),
        port.clone(),
        "--data-dir".to_string(),
        data_dir.to_string_lossy().replace('\\', "/"),
        "--repo-root".to_string(),
        repo.to_string_lossy().replace('\\', "/"),
        "--no-auth".to_string(),
    ];
    let (code, err) = spawn_bind_failure(&args);
    assert_ne!(code, 0, "bind failure is a non-success exit: {err}");

    // Default data dir (no --data-dir): resolved from the platform
    // data dir (APPDATA on Windows) and repo root from the process
    // working directory (no --repo-root, not managed).
    let appdata = scratch("appdata");
    let bin = env!("CARGO_BIN_EXE_autopsy-daemon");
    let mut cmd = Command::new(bin)
        .args(["--port", &port])
        .env("APPDATA", &appdata)
        .env_remove("SYNEVID_LOOPBACK_TOKEN")
        .current_dir(&repo)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("daemon spawns with defaults");
    let deadline = Instant::now() + Duration::from_secs(20);
    let code = loop {
        if let Some(status) = cmd.try_wait().expect("try_wait") {
            break status.code().unwrap_or(-1);
        }
        if Instant::now() >= deadline {
            let _ = cmd.kill();
            panic!("default-dir daemon did not exit on bind failure");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_ne!(code, 0, "bind failure with default data dir");

    drop(occupied);
    let _ = fs::remove_dir_all(&data_dir);
    let _ = fs::remove_dir_all(&repo);
}
