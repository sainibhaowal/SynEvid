//! Chaos test: Delete referenced git objects

use autopsy_cli::run_cli;
use std::fs;
use std::process::Command;
use tempfile::tempdir;

#[tokio::test]
async fn test_delete_referenced_objects() {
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

    let git_objects = repo_path.join(".git").join("objects");
    if git_objects.exists() {
        for entry in fs::read_dir(&git_objects).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() && entry.file_name().len() == 2 {
                if let Some(sub_entry) = fs::read_dir(entry.path()).unwrap().next() {
                    let sub_entry = sub_entry.unwrap();
                    fs::remove_file(sub_entry.path()).unwrap();
                }
                break;
            }
        }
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
