//! Stress test: Concurrent clients

use autopsy_cli::run_cli;
use std::fs;
use std::sync::Arc;
use tempfile::tempdir;
use tokio::task;

#[tokio::test]
async fn test_concurrent_clients() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

    fs::write(repo_path.join("main.rs"), "fn main() {}").unwrap();

    let repo_path_str = Arc::new(repo_path_str);
    let mut handles = vec![];

    for _ in 0..5 {
        let repo_path_str = repo_path_str.clone();
        let handle = task::spawn(async move {
            let args = vec![
                "autopsy".to_string(),
                "--offline".to_string(),
                "--repo-root".to_string(),
                repo_path_str.to_string(),
                "baseline".to_string(),
            ];
            run_cli(&args)
        });
        handles.push(handle);
    }

    for handle in handles {
        let code = handle.await.unwrap();
        assert_eq!(code, 0);
    }
}
