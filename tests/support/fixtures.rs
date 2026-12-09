//! Test utilities for fixture loading and path handling

use std::path::PathBuf;

/// Get a Windows-safe path string with forward slashes for CLI arguments
pub fn cli_safe_path(path: &std::path::Path) -> String {
    path.to_str()
        .unwrap_or_default()
        .replace('\\', "/")
}

/// Get a Windows-safe path string for a temp directory
pub fn cli_safe_temp_path(temp_dir: &tempfile::TempDir) -> String {
    cli_safe_path(temp_dir.path())
}