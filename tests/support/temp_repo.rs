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
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/repos").join(name);
        let tempdir = TempDir::new()?;
        let path = tempdir.path().to_path_buf();
        copy_dir_all(&fixture, &path)?;
        Ok(Self { path, _tempdir: tempdir })
    }

    pub fn empty() -> Result<Self> {
        let tempdir = TempDir::new()?;
        Ok(Self { path: tempdir.path().to_path_buf(), _tempdir: tempdir })
    }

    pub fn init_git(&self) -> Result<()> {
        run_git(&self.path, ["init"])?;
        run_git(&self.path, ["config", "user.name", "Test User"])?;
        run_git(&self.path, ["config", "user.email", "test@test.com"])?;
        run_git(&self.path, ["add", "-A"])?;
        run_git(&self.path, ["commit", "-m", "Initial commit"])?;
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
    let status = std::process::Command::new("git")
        .current_dir(repo)
        .args(args)
        .status()?;
    anyhow::ensure!(status.success(), "git {:?} failed", args);
    Ok(())
}