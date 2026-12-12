//! Integration test: Budget enforcement, truncation

use autopsy_cli::run_cli;
use std::fs;
use tempfile::tempdir;

#[tokio::test]
async fn test_memory_budget() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

    fs::write(repo_path.join("main.rs"), "fn main() {}").unwrap();

    let args = vec![
        "autopsy".to_string(),
        "--offline".to_string(),
        "--repo-root".to_string(),
        repo_path_str,
        "baseline".to_string(),
    ];
    let code = run_cli(&args);
    assert_eq!(code, 0);
}

#[tokio::test]
async fn test_large_project() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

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
        "--repo-root".to_string(),
        repo_path_str,
        "baseline".to_string(),
    ];
    let code = run_cli(&args);
    assert_eq!(code, 0);
}
