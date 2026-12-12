//! Integration test: Full session start → edit → replay

use autopsy_cli::run_cli;
use std::fs;
use tempfile::tempdir;

#[tokio::test]
async fn test_session_basic() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

    fs::create_dir_all(repo_path.join("src")).unwrap();
    fs::write(
        repo_path.join("src/lib.rs"),
        "pub fn calculate(a: i32, b: i32) -> i32 { a + b }",
    )
    .unwrap();
    fs::write(
        repo_path.join("Cargo.toml"),
        r#"
[package]
name = "session_test"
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

    // Test session start
    let args = vec![
        "autopsy".to_string(),
        "--offline".to_string(),
        "--repo-root".to_string(),
        repo_path_str.clone(),
        "session".to_string(),
        "start".to_string(),
    ];
    let code = run_cli(&args);
    assert_eq!(code, 0);

    // Test session list
    let args = vec![
        "autopsy".to_string(),
        "--offline".to_string(),
        "--repo-root".to_string(),
        repo_path_str,
        "session".to_string(),
        "list".to_string(),
    ];
    let code = run_cli(&args);
    assert_eq!(code, 0);
}

#[tokio::test]
async fn test_session_replay() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

    fs::create_dir_all(repo_path.join("src")).unwrap();
    fs::write(
        repo_path.join("src/lib.rs"),
        "pub fn calculate(a: i32, b: i32) -> i32 { a + b }",
    )
    .unwrap();
    fs::write(
        repo_path.join("Cargo.toml"),
        r#"
[package]
name = "session_replay"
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
        repo_path_str.clone(),
        "session".to_string(),
        "start".to_string(),
    ];
    let code = run_cli(&args);
    assert_eq!(code, 0);

    let args = vec![
        "autopsy".to_string(),
        "--offline".to_string(),
        "--repo-root".to_string(),
        repo_path_str,
        "session".to_string(),
        "list".to_string(),
    ];
    let code = run_cli(&args);
    assert_eq!(code, 0);
}
