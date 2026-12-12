use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;
use std::process::Command;
use anyhow::Result;

pub fn generate_minimal_fixture() -> Result<()> {
    let tempdir = TempDir::new()?;
    let path = tempdir.path();

    fs::write(path.join("src/lib.rs"), "// Minimal library\npub fn hello() {}\n")?;

    let fixture_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/repos/minimal");
    fs::create_dir_all(&fixture_path)?;
    copy_dir_all(path, &fixture_path)?;

    generate_manifest(&fixture_path, "minimal", &["lib.rs"])?;
    Ok(())
}

pub fn generate_rust_lib_fixture() -> Result<()> {
    let tempdir = TempDir::new()?;
    let path = tempdir.path();

    fs::write(path.join("Cargo.toml"), r#"
[package]
name = "test_lib"
version = "0.1.0"
edition = "2021"
"#)?;

    fs::write(path.join("src/lib.rs"), r#"
pub mod models {
    pub struct User { pub id: u64, pub name: String }
    pub fn create_user(name: String) -> User { User { id: 1, name } }
}

pub mod services {
    use crate::models::User;
    pub fn get_user(id: u64) -> Option<User> { Some(User { id, name: "test".into() }) }
}
"#)?;

    let fixture_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/repos/rust_lib");
    fs::create_dir_all(&fixture_path)?;
    copy_dir_all(&tempdir.path(), &fixture_path)?;
    generate_manifest(&fixture_path, "rust_lib", &["src/lib.rs"])?;
    Ok(())
}

pub fn generate_ts_monorepo_fixture() -> Result<()> {
    let tempdir = TempDir::new()?;
    let path = tempdir.path();

    fs::write(path.join("package.json"), r#"
{
  "name": "ts-monorepo",
  "private": true,
  "workspaces": ["packages/*"]
}
"#)?;

    fs::create_dir_all(path.join("packages/core/src"))?;
    fs::write(path.join("packages/core/package.json"), r#"
{ "name": "@mono/core", "main": "src/index.ts" }
"#)?;
    fs::write(path.join("packages/core/src/index.ts"), r#"
export function coreFunction(): string { return "core"; }
export class CoreClass { method() { return "method"; } }
"#)?;

    fs::create_dir_all(path.join("packages/ui/src"))?;
    fs::write(path.join("packages/ui/package.json"), r#"
{ "name": "@mono/ui", "main": "src/index.tsx" }
"#)?;
    fs::write(path.join("packages/ui/src/index.tsx"), r#"
import { coreFunction } from "@mono/core";
export function uiFunction() { return coreFunction(); }
"#)?;

    let fixture_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/repos/ts_monorepo");
    fs::create_dir_all(&fixture_path)?;
    copy_dir_all(&tempdir.path(), &fixture_path)?;
    generate_manifest(&fixture_path, "ts_monorepo", &["packages/core/src/index.ts", "packages/ui/src/index.tsx"])?;
    Ok(())
}

fn generate_manifest(fixture_path: &PathBuf, name: &str, files: &[&str]) -> Result<()> {
    let manifest = serde_json::json!({
        "name": name,
        "files": files,
        "generated_at": chrono::Utc::now().to_rfc3339(),
    });
    fs::write(fixture_path.join("MANIFEST.json"), serde_json::to_string_pretty(&manifest)?)?;
    Ok(())
}

fn copy_dir_all(src: &std::path::Path, dst: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if src_path.is_dir() {
            std::fs::create_dir_all(&dst_path)?;
            copy_dir_all(&src_path, &dst_path)?;
        } else {
            std::fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

pub fn generate_all() -> Result<()> {
    generate_minimal_fixture()?;
    generate_rust_lib_fixture()?;
    generate_ts_monorepo_fixture()?;
    // Add more fixture generators as needed
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_minimal() {
        generate_minimal_fixture().unwrap();
    }

    #[test]
    fn test_generate_rust_lib() {
        generate_rust_lib_fixture().unwrap();
    }

    #[test]
    fn test_generate_ts_monorepo() {
        generate_ts_monorepo_fixture().unwrap();
    }
}