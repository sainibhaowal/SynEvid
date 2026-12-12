//! Chaos test: Uncommitted, untracked, stashed changes

use autopsy_cli::run_cli;
use std::fs;
use std::process::Command;
use tempfile::tempdir;

#[tokio::test]
async fn test_dirty_worktree() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();

    Command::new("git")
        .args(["init"])
        .current_dir(repo_path)
        .status()
        .unwrap();
    Command::new("git")
        .args(["config", "user.name", "Test User"])
        .current_dir(repo_path)
        .status()
        .unwrap();
    Command::new("git")
        .args(["config", "user.email", "test@test.com"])
        .current_dir(repo_path)
        .status()
        .unwrap();

    fs::write(repo_path.join("main.rs"), "fn main() {}").unwrap();
    Command::new("git")
        .args(["add", "."])
        .current_dir(repo_path)
        .status()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "Initial"])
        .current_dir(repo_path)
        .status()
        .unwrap();

    fs::write(
        repo_path.join("main.rs"),
        "fn main() { println!(\"modified\"); }",
    )
    .unwrap();
    fs::write(repo_path.join("untracked.rs"), "fn untracked() {}").unwrap();

    let args = vec![
        "autopsy".to_string(),
        "--offline".to_string(),
        "baseline".to_string(),
        repo_path.to_string_lossy().to_string(),
    ];
    let code = run_cli(&args);
    assert!(code == 0 || code == 3);
}
