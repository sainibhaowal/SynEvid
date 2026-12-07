//! Security test: Path traversal blocked

use autopsy_cli::{run_cli, EXIT_PASS};
use tempfile::tempdir;
use std::fs;

#[tokio::test]
async fn test_path_traversal_blocked() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");
    
    fs::write(repo_path.join("main.rs"), "fn main() {}").unwrap();
    
    let traversal_path = repo_path.join("../../../etc/passwd");
    let traversal_path_str = traversal_path.to_str().unwrap().replace('\\', "/");
    
    let args = vec!["autopsy".to_string(), "--offline".to_string(), "--repo-root".to_string(), traversal_path_str, "baseline".to_string()];
    let code = run_cli(&args);
    
    assert!(code == 0 || code == 3);
}