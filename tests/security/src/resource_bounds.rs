//! Security test: Resource bounds

use autopsy_cli::run_cli;
use std::fs;
use tempfile::tempdir;

#[tokio::test]
async fn test_max_traversal_nodes() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

    fs::create_dir_all(repo_path.join("src")).unwrap();
    for i in 0..1000 {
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
name = "resource_test"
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
    assert!(code == 0 || code == 3);
}

#[tokio::test]
async fn test_max_file_bytes() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

    fs::write(repo_path.join("small.rs"), "fn small() {}").unwrap();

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
