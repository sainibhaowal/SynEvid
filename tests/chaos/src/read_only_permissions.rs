//! Chaos test: Read-only repo

use autopsy_cli::run_cli;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use tempfile::tempdir;

#[tokio::test]
async fn test_read_only_permissions() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();

    fs::write(repo_path.join("main.rs"), "fn main() {}").unwrap();

    #[cfg(unix)]
    {
        let mut perms = fs::metadata(repo_path).unwrap().permissions();
        perms.set_mode(0o555);
        fs::set_permissions(repo_path, perms).unwrap();
    }

    #[cfg(windows)]
    {
        let mut perms = fs::metadata(repo_path).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(repo_path, perms).unwrap();
    }

    let args = vec![
        "autopsy".to_string(),
        "--offline".to_string(),
        "baseline".to_string(),
        repo_path.to_string_lossy().to_string(),
    ];
    let code = run_cli(&args);
    assert!(code == 0 || code == 3);
}
