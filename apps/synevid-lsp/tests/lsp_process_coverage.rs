//! Subprocess coverage for the `synevid-lsp` binary entry point
//! (main.rs arg parsing + serve_loop wiring), which in-process
//! serve_loop tests cannot reach. Every case exits gracefully so
//! instrumented builds flush coverage.

use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn run_lsp(args: &[&str], stdin_data: &str) -> (i32, String) {
    let bin = env!("CARGO_BIN_EXE_synevid-lsp");
    let mut cmd = Command::new(bin)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("lsp binary spawns");
    if let Some(mut stdin) = cmd.stdin.take() {
        stdin.write_all(stdin_data.as_bytes()).unwrap();
    }
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(status) = cmd.try_wait().expect("try_wait") {
            let out = cmd.wait_with_output().expect("wait output");
            return (
                status.code().unwrap_or(-1),
                String::from_utf8_lossy(&out.stdout).to_string()
                    + &String::from_utf8_lossy(&out.stderr),
            );
        }
        assert!(Instant::now() < deadline, "lsp subprocess hung: {args:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn frame(body: &str) -> String {
    format!("Content-Length: {}\r\n\r\n{}", body.len(), body)
}

#[test]
fn lsp_main_help_version_and_arg_errors() {
    let (code, out) = run_lsp(&["--help"], "");
    assert_eq!(code, 0, "help exits success: {out}");
    assert!(out.contains("USAGE"), "{out}");

    let (code, out) = run_lsp(&["--version"], "");
    assert_eq!(code, 0, "version exits success: {out}");
    assert!(out.contains("synevid-lsp"), "{out}");

    let (code, out) = run_lsp(&["--bogus"], "");
    assert_eq!(code, 2, "unknown arg exits 2: {out}");
    assert!(out.contains("unknown argument"), "{out}");

    let (code, out) = run_lsp(&["--repo-root"], "");
    assert_eq!(code, 2, "missing repo-root value exits 2: {out}");
    assert!(out.contains("requires a path"), "{out}");
}

#[test]
fn lsp_main_serves_initialize_shutdown_exit() {
    let root = std::env::temp_dir().join(format!("synevid-lsp-proc-{}", std::process::id()));
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("src/lib.ts"),
        "export function f(): number { return 1; }\n",
    )
    .unwrap();

    let mut input = String::new();
    input.push_str(&frame(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
    ));
    input.push_str(&frame(
        r#"{"jsonrpc":"2.0","id":99,"method":"shutdown","params":null}"#,
    ));
    input.push_str(&frame(r#"{"jsonrpc":"2.0","method":"exit","params":null}"#));

    let (code, out) = run_lsp(
        &["--repo-root", &root.to_string_lossy().replace('\\', "/")],
        &input,
    );
    assert_eq!(code, 0, "clean shutdown+exit via binary: {out}");
    assert!(
        out.contains("\"id\":1") || out.contains("\"id\": 1"),
        "{out}"
    );
    let _ = std::fs::remove_dir_all(&root);
}
