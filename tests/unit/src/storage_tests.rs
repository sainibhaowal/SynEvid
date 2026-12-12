//! Unit tests for autopsy-storage crate

#[test]
fn test_storage_crate_compiles() {
    use autopsy_storage::{StorageEngine, StorageOptions};
    use tempfile::tempdir;
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("test.db");
    let options = StorageOptions {
        use_wal: true,
        cache_dir: Some(dir.path().to_path_buf()),
    };
    let _engine = StorageEngine::open(&db_path, options).unwrap();
    // This test ensures the storage crate compiles and is linkable
    // Actual storage tests are in integration tests
}
