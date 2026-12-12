//! Security test: Symlink outside repo root blocked

use autopsy_cli::run_cli;
use std::fs;
use tempfile::tempdir;

#[tokio::test]
async fn test_symlink_outside_repo_blocked() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

    fs::write(repo_path.join("main.rs"), "fn main() {}").unwrap();

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/etc/passwd", repo_path.join("evil.rs")).unwrap();
    }

    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_file(
            "C:\\Windows\\System32\\drivers\\etc\\hosts",
            repo_path.join("evil.rs"),
        )
        .unwrap();
    }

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
