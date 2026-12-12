//! CLI/TUI/MCP E2E: TUI keyboard navigation

use autopsy_cli::run_cli;
use std::fs;
use tempfile::tempdir;

#[tokio::test]
async fn test_tui_help() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let _repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

    fs::write(repo_path.join("main.rs"), "fn main() {}").unwrap();

    let args = vec![
        "autopsy".to_string(),
        "tui".to_string(),
        "--help".to_string(),
    ];
    let code = run_cli(&args);
    assert!(code == 0 || code == 3);
}
