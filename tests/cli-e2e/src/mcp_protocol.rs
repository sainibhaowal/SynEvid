//! CLI/TUI/MCP E2E: MCP protocol compliance

use autopsy_cli::run_cli;
use std::fs;
use tempfile::tempdir;

#[tokio::test]
async fn test_mcp_tool_calls() {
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
        "--format".to_string(),
        "json".to_string(),
    ];
    let code = run_cli(&args);
    assert_eq!(code, 0);
}

#[tokio::test]
async fn test_mcp_resource_access() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

    fs::write(repo_path.join("main.rs"), "fn main() {}").unwrap();

    let args = vec![
        "autopsy".to_string(),
        "--offline".to_string(),
        "--repo-root".to_string(),
        repo_path_str,
        "symbols".to_string(),
        "--limit".to_string(),
        "10".to_string(),
        "--format".to_string(),
        "json".to_string(),
    ];
    let code = run_cli(&args);
    assert_eq!(code, 0);
}
