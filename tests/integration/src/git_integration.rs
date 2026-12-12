//! Integration test: Real Git operations

use autopsy_cli::run_cli;
use std::fs;
use std::process::Command;
use tempfile::tempdir;

#[tokio::test]
async fn test_git_commit_branch_merge() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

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

    Command::new("git")
        .args(["checkout", "-b", "feature"])
        .current_dir(repo_path)
        .status()
        .unwrap();
    fs::write(repo_path.join("feature.rs"), "pub fn feature() {}").unwrap();
    Command::new("git")
        .args(["add", "."])
        .current_dir(repo_path)
        .status()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "Add feature"])
        .current_dir(repo_path)
        .status()
        .unwrap();

    Command::new("git")
        .args(["checkout", "main"])
        .current_dir(repo_path)
        .status()
        .unwrap();
    Command::new("git")
        .args(["merge", "feature"])
        .current_dir(repo_path)
        .status()
        .unwrap();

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

#[tokio::test]
async fn test_git_rebase() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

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

    Command::new("git")
        .args(["checkout", "-b", "feature"])
        .current_dir(repo_path)
        .status()
        .unwrap();
    fs::write(repo_path.join("feature.rs"), "pub fn feature() {}").unwrap();
    Command::new("git")
        .args(["add", "."])
        .current_dir(repo_path)
        .status()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "Add feature"])
        .current_dir(repo_path)
        .status()
        .unwrap();

    Command::new("git")
        .args(["checkout", "main"])
        .current_dir(repo_path)
        .status()
        .unwrap();
    fs::write(
        repo_path.join("main.rs"),
        "fn main() { println!(\"updated\"); }",
    )
    .unwrap();
    Command::new("git")
        .args(["add", "."])
        .current_dir(repo_path)
        .status()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "Update main"])
        .current_dir(repo_path)
        .status()
        .unwrap();

    Command::new("git")
        .args(["checkout", "feature"])
        .current_dir(repo_path)
        .status()
        .unwrap();
    Command::new("git")
        .args(["rebase", "main"])
        .current_dir(repo_path)
        .status()
        .unwrap();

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
