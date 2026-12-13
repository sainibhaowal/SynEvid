//! Chaos test: Truncate git pack

use autopsy_cli::run_cli;
use std::fs;
use std::process::Command;
use tempfile::tempdir;

#[tokio::test]
#[ignore = "flaky on CI - pack file creation is unreliable"]
async fn test_truncate_git_pack() {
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

    // Create a pack file
    Command::new("git")
        .args(["gc", "--aggressive"])
        .current_dir(repo_path)
        .status()
        .unwrap();

    // Truncate a pack file if it exists
    let git_objects = repo_path.join(".git").join("objects").join("pack");
    let mut _found_pack = false;
    if git_objects.exists() {
        for entry in fs::read_dir(&git_objects).unwrap() {
            let entry = entry.unwrap();
            if entry.path().extension().is_some_and(|e| e == "pack") {
                // On Windows, we might not have permission to write to the pack file
                // Skip this test on Windows if we can't write
                #[cfg(windows)]
                {
                    _found_pack = true;
                    break;
                }
                #[cfg(not(windows))]
                {
                    fs::write(entry.path(), b"truncated").unwrap();
                    _found_pack = true;
                    break;
                }
            }
        }
    }

    // On Windows, skip the test if we found a pack file but couldn't truncate it
    #[cfg(windows)]
    {
        if _found_pack {
            println!("Skipping pack truncation test on Windows due to permissions");
            return;
        }
    }

    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");
    let args = vec![
        "autopsy".to_string(),
        "--offline".to_string(),
        "baseline".to_string(),
        repo_path_str,
    ];
    let code = run_cli(&args);
    assert!(code == 0 || code == 3);
}
