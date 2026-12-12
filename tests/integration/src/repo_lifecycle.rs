//! Integration test: Repository lifecycle

use autopsy_cli::run_cli;
use std::fs;
use tempfile::tempdir;

#[tokio::test]
async fn test_repo_lifecycle_minimal() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

    fs::write(repo_path.join("main.rs"), "fn main() {}").unwrap();

    let args = vec![
        "autopsy".to_string(),
        "--offline".to_string(),
        "--repo-root".to_string(),
        repo_path_str.clone(),
        "init".to_string(),
    ];
    let code = run_cli(&args);
    assert_eq!(code, 0);

    let args = vec![
        "autopsy".to_string(),
        "--offline".to_string(),
        "--repo-root".to_string(),
        repo_path_str.clone(),
        "baseline".to_string(),
    ];
    let code = run_cli(&args);
    assert_eq!(code, 0);

    let args = vec![
        "autopsy".to_string(),
        "--offline".to_string(),
        "--repo-root".to_string(),
        repo_path_str,
        "verify".to_string(),
    ];
    let code = run_cli(&args);
    assert!(code == 0 || code == 2);
}

#[tokio::test]
async fn test_repo_lifecycle_rust_lib() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

    fs::create_dir_all(repo_path.join("src")).unwrap();
    fs::write(
        repo_path.join("src/lib.rs"),
        "pub fn add(a: i32, b: i32) -> i32 { a + b }",
    )
    .unwrap();
    fs::write(
        repo_path.join("Cargo.toml"),
        r#"
[package]
name = "test_lib"
version = "0.1.0"
edition = "2021"
"#,
    )
    .unwrap();

    let args = vec![
        "autopsy".to_string(),
        "--offline".to_string(),
        "--repo-root".to_string(),
        repo_path_str.clone(),
        "init".to_string(),
    ];
    let code = run_cli(&args);
    assert_eq!(code, 0);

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
async fn test_repo_lifecycle_ts_monorepo() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

    fs::create_dir_all(repo_path.join("src")).unwrap();
    fs::write(
        repo_path.join("src/index.ts"),
        "export function calculate(a: number, b: number): number { return a + b; }",
    )
    .unwrap();
    fs::write(
        repo_path.join("package.json"),
        r#"
{
  "name": "test-ts",
  "version": "1.0.0",
  "main": "src/index.ts"
}
"#,
    )
    .unwrap();

    let args = vec![
        "autopsy".to_string(),
        "--offline".to_string(),
        "--repo-root".to_string(),
        repo_path_str.clone(),
        "init".to_string(),
    ];
    let code = run_cli(&args);
    assert_eq!(code, 0);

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
