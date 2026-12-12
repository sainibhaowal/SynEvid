//! Chaos test: Budget exceeded at every level

use autopsy_cli::run_cli;
use std::fs;
use tempfile::tempdir;

#[tokio::test]
async fn test_exceed_budget() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();

    fs::create_dir_all(repo_path.join("src")).unwrap();
    for i in 0..100 {
        fs::write(
            repo_path.join(format!("src/file_{}.rs", i)),
            format!("pub fn func_{i}() -> i32 {{ {i} }}"),
        )
        .unwrap();
    }
    fs::write(
        repo_path.join("Cargo.toml"),
        r#"
[package]
name = "budget_test"
version = "0.1.0"
edition = "2021"
"#,
    )
    .unwrap();

    let args = vec![
        "autopsy".to_string(),
        "--offline".to_string(),
        "baseline".to_string(),
        repo_path.to_string_lossy().to_string(),
    ];
    let code = run_cli(&args);
    assert!(code == 0 || code == 3);
}
