//! Temporary repository management for tests
//!
//! Creates temporary repositories from fixtures or empty repos.

use std::fs;
use std::path::{Path, PathBuf};
use anyhow::{anyhow, Result};
use tempfile::TempDir;

/// A temporary repository that cleans up on drop
pub struct TempRepo {
    pub path: PathBuf,
    _tempdir: TempDir,
}

impl TempRepo {
    /// Create a temp repo from a fixture
    pub fn from_fixture(name: &str) -> Result<Self> {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/repos")
            .join(name);

        if !fixture.exists() {
            return Err(anyhow!("Fixture not found: {}", fixture.display()));
        }

        let tempdir = TempDir::new()?;
        let path = tempdir.path().to_path_buf();
        copy_dir_all(&fixture, &path)?;
        Ok(Self { path, _tempdir: tempdir })
    }

    /// Create an empty temp repo
    pub fn empty() -> Result<Self> {
        let tempdir = TempDir::new()?;
        Ok(Self {
            path: tempdir.path().to_path_buf(),
            _tempdir: tempdir,
        })
    }

    /// Initialize git in the repo
    pub fn init_git(&self) -> Result<()> {
        run_git(&self.path, &["init"])?;
        run_git(&self.path, &["config", "user.name", "Test User"])?;
        run_git(&self.path, &["config", "user.email", "test@test.com"])?;
        run_git(&self.path, &["add", "-A"])?;
        run_git(&self.path, &["commit", "-m", "Initial commit"])?;
        Ok(())
    }

    /// Get the repo path
    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    /// Get the path as string
    pub fn path_str(&self) -> String {
        self.path.to_string_lossy().to_string()
    }
}

impl AsRef<Path> for TempRepo {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

fn copy_dir_all(src: &Path, dst: &Path) -> anyhow::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if src_path.is_dir() {
            copy_dir_all(&src_path, &dst_path)?;
        } else {
            fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

fn run_git(repo: &Path, args: &[&str]) -> anyhow::Result<()> {
    let status = std::process::Command::new("git")
        .current_dir(repo)
        .args(args)
        .status()?;
    anyhow::ensure!(status.success(), "git {:?} failed", args);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_empty_repo() {
        let repo = TempRepo::empty().unwrap();
        assert!(repo.path().exists());
    }

    #[test]
    fn test_repo_init_git() {
        let repo = TempRepo::empty().unwrap();
        repo.init_git().unwrap();
        assert!(repo.path().join(".git").exists());
    }
}