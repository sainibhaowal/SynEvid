//! Subprocess coverage for `run_watch` terminal setup (watch.rs
//! 399-437): the in-process seam tests cannot reach raw-mode/banner/
//! cleanup lines. Unix-only: crossterm reads key bytes from a piped
//! stdin there; on Windows console input comes from the console API,
//! so a piped 'q' is not delivered.

#![cfg(unix)]

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("autopsy-cli-watchproc-{id}-{name}",));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("src/lib.rs"),
        "pub fn calculate(a: i32, b: i32) -> i32 { a + b }\n",
    )
    .unwrap();
    dir
}

#[test]
fn watch_subprocess_starts_verifies_and_quits_on_q() {
    let root = scratch("watchproc");
    let bin = env!("CARGO_BIN_EXE_autopsy");
    let mut child = Command::new(bin)
        .args([
            "--offline",
            "--repo-root",
            &root.to_string_lossy().replace('\\', "/"),
            "watch",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("watch binary spawns");

    let mut stdin = child.stdin.take().expect("child stdin");
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut exited = None;
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait().expect("try_wait") {
            exited = Some(status);
            break;
        }
        // Repeated 'q' is harmless once the loop is polling keys.
        let _ = stdin.write_all(b"q");
        let _ = stdin.flush();
        std::thread::sleep(Duration::from_millis(250));
    }
    let status = match exited {
        Some(status) => status,
        None => {
            let _ = child.kill();
            panic!("watch subprocess did not quit on q within 20s");
        }
    };
    assert!(
        status.success() || status.code() == Some(0),
        "watch exits cleanly on q: {status}"
    );
    let _ = fs::remove_dir_all(&root);
}
