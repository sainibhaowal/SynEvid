//! Temporary repository helpers (spec §9).
//!
//! Fixture path is relative to this crate (`tests/support`), so fixtures
//! resolve to `tests/fixtures/repos/<name>` regardless of the caller's
//! working directory.

use std::fs;
use std::path::PathBuf;

use anyhow::Result;
use tempfile::TempDir;

pub struct TempRepo {
    pub path: PathBuf,
    _tempdir: TempDir,
}

impl TempRepo {
    pub fn from_fixture(name: &str) -> Result<Self> {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("fixtures/repos")
            .join(name);
        anyhow::ensure!(
            fixture.is_dir(),
            "fixture not found: {} (resolved from CARGO_MANIFEST_DIR={})",
            fixture.display(),
            env!("CARGO_MANIFEST_DIR")
        );
        let tempdir = TempDir::new()?;
        let path = tempdir.path().to_path_buf();
        copy_dir_all(&fixture, &path)?;
        Ok(Self {
            path,
            _tempdir: tempdir,
        })
    }

    pub fn empty() -> Result<Self> {
        let tempdir = TempDir::new()?;
        Ok(Self {
            path: tempdir.path().to_path_buf(),
            _tempdir: tempdir,
        })
    }

    pub fn init_git(&self) -> Result<()> {
        // An empty repo cannot be committed; seed one file if needed.
        if fs::read_dir(&self.path)?.next().is_none() {
            fs::write(self.path.join("README.md"), "# temp repo\n")?;
        }
        run_git(&self.path, &["init"])?;
        run_git(&self.path, &["config", "user.name", "Test User"])?;
        run_git(&self.path, &["config", "user.email", "test@test.com"])?;
        run_git(&self.path, &["config", "commit.gpgsign", "false"])?;
        run_git(&self.path, &["add", "-A"])?;
        run_git(&self.path, &["commit", "-m", "Initial commit"])?;
        Ok(())
    }

    pub fn path(&self) -> &PathBuf {
        &self.path
    }
}

fn copy_dir_all(src: &std::path::Path, dst: &std::path::Path) -> Result<()> {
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

fn run_git(repo: &std::path::Path, args: &[&str]) -> Result<()> {
    let output = std::process::Command::new("git")
        .current_dir(repo)
        .args(args)
        .output()?;
    anyhow::ensure!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_fixture_minimal_copies_manifest() {
        let repo = TempRepo::from_fixture("minimal").expect("minimal fixture must exist");
        assert!(repo.path.join("MANIFEST.json").is_file());
        assert!(repo.path.join("src").is_dir());
    }

    #[test]
    fn from_fixture_missing_name_errors() {
        assert!(TempRepo::from_fixture("does_not_exist_xyz").is_err());
    }

    #[test]
    fn empty_repo_init_git_commits() {
        let repo = TempRepo::empty().unwrap();
        repo.init_git().unwrap();
        let out = std::process::Command::new("git")
            .args(["rev-list", "--count", "HEAD"])
            .current_dir(repo.path())
            .output()
            .unwrap();
        assert!(out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1");
    }
}
