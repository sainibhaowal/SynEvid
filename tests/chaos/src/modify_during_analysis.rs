//! Chaos test: File changes during scan

use autopsy_cli::run_cli;
use std::fs;
use std::thread;
use std::time::Duration;
use tempfile::tempdir;

#[tokio::test]
async fn test_modify_during_analysis() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();

    fs::create_dir_all(repo_path.join("src")).unwrap();
    fs::write(repo_path.join("src/lib.rs"), "pub fn test() {}").unwrap();
    fs::write(
        repo_path.join("Cargo.toml"),
        r#"
[package]
name = "modify_test"
version = "0.1.0"
edition = "2021"
"#,
    )
    .unwrap();

    let repo_path_clone = repo_path.to_path_buf();
    let handle = thread::spawn(move || {
        let args = vec![
            "autopsy".to_string(),
            "--offline".to_string(),
            "baseline".to_string(),
            repo_path_clone.to_string_lossy().to_string(),
        ];
        run_cli(&args)
    });

    thread::sleep(Duration::from_millis(100));
    fs::write(
        repo_path.join("src/lib.rs"),
        "pub fn test() { println!(\"modified\"); }",
    )
    .unwrap();

    let code = handle.join().unwrap();
    assert!(code == 0 || code == 3);
}
