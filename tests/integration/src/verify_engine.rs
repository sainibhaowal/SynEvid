//! Integration test: Real invariants on real code

use autopsy_cli::run_cli;
use std::fs;
use tempfile::tempdir;

#[tokio::test]
async fn test_verify_passes() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

    fs::create_dir_all(repo_path.join("src")).unwrap();
    fs::write(repo_path.join("src/lib.rs"), "pub fn clean() -> i32 { 42 }").unwrap();
    fs::write(
        repo_path.join("Cargo.toml"),
        r#"
[package]
name = "verify_pass"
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
    assert_eq!(code, 0);
}

#[tokio::test]
async fn test_verify_partial() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

    fs::create_dir_all(repo_path.join("src")).unwrap();
    fs::write(
        repo_path.join("src/lib.rs"),
        "pub fn normal() -> i32 { 42 }",
    )
    .unwrap();
    fs::write(
        repo_path.join("Cargo.toml"),
        r#"
[package]
name = "verify_partial"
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
    assert!(code == 0 || code == 2 || code == 4);
}
