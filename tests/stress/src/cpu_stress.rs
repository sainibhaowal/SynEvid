//! Stress test: CPU stress

use autopsy_cli::{run_cli, EXIT_PASS};
use tempfile::tempdir;
use std::fs;

#[tokio::test]
async fn test_cpu_stress() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");
    
    fs::write(repo_path.join("main.rs"), "fn main() {}").unwrap();
    
    for _ in 0..10 {
        let args = vec!["autopsy".to_string(), "--offline".to_string(), "--repo-root".to_string(), repo_path_str.clone(), "baseline".to_string()];
        let code = run_cli(&args);
        assert_eq!(code, 0);
    }
}