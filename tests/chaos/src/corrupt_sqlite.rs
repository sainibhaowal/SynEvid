//! Chaos test: Corrupt SQLite WAL

use autopsy_cli::run_cli;
use std::fs;
use tempfile::tempdir;

#[tokio::test]
async fn test_corrupt_sqlite_wal() {
    let repo = tempdir().unwrap();
    let repo_path = repo.path();
    let repo_path_str = repo_path.to_str().unwrap().replace('\\', "/");

    fs::write(repo_path.join("main.rs"), "fn main() {}").unwrap();

    let args = vec![
        "autopsy".to_string(),
        "--offline".to_string(),
        "--repo-root".to_string(),
        repo_path_str.clone(),
        "baseline".to_string(),
    ];
    let code = run_cli(&args);
    assert_eq!(code, 0);

    // Corrupt the SQLite WAL file if it exists
    let autopsy_dir = repo_path.join(".autopsy");
    if autopsy_dir.exists() {
        let wal_file = autopsy_dir.join("storage.db-wal");
        if wal_file.exists() {
            fs::write(&wal_file, b"corrupted").unwrap();
        }

        let args = vec![
            "autopsy".to_string(),
            "--offline".to_string(),
            "--repo-root".to_string(),
            repo_path_str.clone(),
            "baseline".to_string(),
        ];
        let code = run_cli(&args);
        assert!(code == 0 || code == 3);
    }
}
