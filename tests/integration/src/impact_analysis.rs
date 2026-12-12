//! Integration test: Real blast radius on real code

use autopsy_cli::run_cli;
use std::fs;
use tempfile::tempdir;

#[tokio::test]
async fn test_impact_analysis() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

    fs::create_dir_all(repo_path.join("src")).unwrap();
    fs::write(
        repo_path.join("src/lib.rs"),
        r#"
pub fn helper() -> i32 { 42 }
pub fn calculate() -> i32 { helper() + 1 }
"#,
    )
    .unwrap();
    fs::write(
        repo_path.join("Cargo.toml"),
        r#"
[package]
name = "impact_test"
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
        "impact".to_string(),
        "--symbol".to_string(),
        "helper".to_string(),
    ];
    let code = run_cli(&args);
    assert_eq!(code, 0);
}
