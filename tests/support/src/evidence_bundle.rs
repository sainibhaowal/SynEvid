//! Evidence bundle collection (spec §12).
//!
//! `save()` creates `<base>/<test_name>/`, copies every registered artifact
//! (trace/screenshot/video/logs/envelope/receipt) into it, and writes
//! `evidence_bundle.json` manifest referencing the copied files. Artifact
//! paths in the manifest are bundle-relative file names, not source paths,
//! so a bundle is inspectable standalone after a CI run.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct EvidenceBundle {
    pub test_name: String,
    /// Operational metadata only (not part of any canonical digest).
    pub timestamp: DateTime<Utc>,
    pub trace_path: Option<PathBuf>,
    pub screenshots: Vec<PathBuf>,
    pub video_path: Option<PathBuf>,
    pub network_log: Option<PathBuf>,
    pub console_log: Option<PathBuf>,
    pub daemon_log: Option<PathBuf>,
    pub envelope_path: Option<PathBuf>,
    pub receipt_path: Option<PathBuf>,
    pub envelope_json_path: Option<PathBuf>,
}

impl EvidenceBundle {
    pub fn new(test_name: &str) -> Self {
        Self {
            test_name: test_name.to_string(),
            timestamp: Utc::now(),
            trace_path: None,
            screenshots: Vec::new(),
            video_path: None,
            network_log: None,
            console_log: None,
            daemon_log: None,
            envelope_path: None,
            receipt_path: None,
            envelope_json_path: None,
        }
    }

    pub fn add_trace(&mut self, path: PathBuf) {
        self.trace_path = Some(path);
    }
    pub fn add_screenshot(&mut self, path: PathBuf) {
        self.screenshots.push(path);
    }
    pub fn add_video(&mut self, path: PathBuf) {
        self.video_path = Some(path);
    }
    pub fn add_network_log(&mut self, path: PathBuf) {
        self.network_log = Some(path);
    }
    pub fn add_console_log(&mut self, path: PathBuf) {
        self.console_log = Some(path);
    }
    pub fn add_daemon_log(&mut self, path: PathBuf) {
        self.daemon_log = Some(path);
    }
    pub fn add_envelope(&mut self, path: PathBuf) {
        self.envelope_path = Some(path);
    }
    pub fn add_receipt(&mut self, path: PathBuf) {
        self.receipt_path = Some(path);
    }
    pub fn add_envelope_json(&mut self, path: PathBuf) {
        self.envelope_json_path = Some(path);
    }

    /// Copy all registered artifacts into `<base>/<test_name>/` and write
    /// `evidence_bundle.json` with bundle-relative paths. Returns the
    /// bundle directory.
    pub fn save(&self, base_dir: &Path) -> Result<PathBuf> {
        let test_dir = base_dir.join(&self.test_name);
        fs::create_dir_all(&test_dir)?;

        let mut manifest = self.clone();
        let copy_one = |dst: &mut Option<PathBuf>, test_dir: &Path| -> Result<()> {
            if let Some(src) = dst.clone() {
                if src.is_file() {
                    let name = src
                        .file_name()
                        .ok_or_else(|| anyhow::anyhow!("artifact has no file name"))?;
                    let dest = test_dir.join(name);
                    fs::copy(&src, &dest)?;
                    *dst = Some(PathBuf::from(name));
                }
            }
            Ok(())
        };
        copy_one(&mut manifest.trace_path, &test_dir)?;
        copy_one(&mut manifest.video_path, &test_dir)?;
        copy_one(&mut manifest.network_log, &test_dir)?;
        copy_one(&mut manifest.console_log, &test_dir)?;
        copy_one(&mut manifest.daemon_log, &test_dir)?;
        copy_one(&mut manifest.envelope_path, &test_dir)?;
        copy_one(&mut manifest.receipt_path, &test_dir)?;
        copy_one(&mut manifest.envelope_json_path, &test_dir)?;
        let mut shots = Vec::new();
        for src in &self.screenshots {
            if src.is_file() {
                let name = src.file_name().expect("screenshot file name");
                fs::copy(src, test_dir.join(name))?;
                shots.push(PathBuf::from(name));
            }
        }
        manifest.screenshots = shots;

        let bundle_path = test_dir.join("evidence_bundle.json");
        fs::write(&bundle_path, serde_json::to_string_pretty(&manifest)?)?;
        Ok(test_dir)
    }
}

pub fn create_evidence_dir(base_dir: &Path) -> Result<PathBuf> {
    let evidence_dir = base_dir.join("test-results").join("evidence");
    fs::create_dir_all(&evidence_dir)?;
    Ok(evidence_dir)
}

/// Collect a bundle for a finished (typically failed) test: registers every
/// existing artifact under `source_dir` by conventional name, copies them
/// into `test-results/evidence/<test_name>/`, returns the bundle.
pub fn collect_test_evidence(
    test_name: &str,
    base_dir: &Path,
    source_dir: &Path,
) -> Result<EvidenceBundle> {
    let mut bundle = EvidenceBundle::new(test_name);
    let pick = |names: &[&str]| -> Option<PathBuf> {
        names
            .iter()
            .map(|n| source_dir.join(n))
            .find(|p| p.is_file())
    };
    if let Some(p) = pick(&["trace.zip"]) {
        bundle.add_trace(p);
    }
    if let Some(p) = pick(&["video.webm"]) {
        bundle.add_video(p);
    }
    if let Some(p) = pick(&["network.log"]) {
        bundle.add_network_log(p);
    }
    if let Some(p) = pick(&["console.log"]) {
        bundle.add_console_log(p);
    }
    if let Some(p) = pick(&["daemon.log"]) {
        bundle.add_daemon_log(p);
    }
    if let Some(p) = pick(&["envelope.bin"]) {
        bundle.add_envelope(p);
    }
    if let Some(p) = pick(&["receipt.json"]) {
        bundle.add_receipt(p);
    }
    if let Some(p) = pick(&["envelope.json"]) {
        bundle.add_envelope_json(p);
    }
    if source_dir.is_dir() {
        for entry in fs::read_dir(source_dir)? {
            let path = entry?.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if path.is_file() && name.starts_with("screenshot-") && name.ends_with(".png") {
                bundle.add_screenshot(path);
            }
        }
    }
    let evidence_dir = create_evidence_dir(base_dir)?;
    bundle.save(&evidence_dir)?;
    Ok(bundle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_copies_artifacts_and_writes_manifest() {
        let base = tempfile::tempdir().unwrap();
        let src = tempfile::tempdir().unwrap();
        fs::write(src.path().join("daemon.log"), "log-line\n").unwrap();
        fs::write(src.path().join("screenshot-1.png"), b"png").unwrap();
        fs::write(src.path().join("envelope.bin"), b"env").unwrap();

        let bundle = collect_test_evidence("my_test", base.path(), src.path()).unwrap();
        assert_eq!(bundle.test_name, "my_test");

        let dir = base.path().join("test-results/evidence/my_test");
        assert!(dir.join("evidence_bundle.json").is_file());
        assert!(dir.join("daemon.log").is_file());
        assert!(dir.join("screenshot-1.png").is_file());
        assert!(dir.join("envelope.bin").is_file());
        let manifest: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(dir.join("evidence_bundle.json")).unwrap())
                .unwrap();
        assert_eq!(manifest["daemon_log"], "daemon.log");
        assert_eq!(manifest["screenshots"][0], "screenshot-1.png");
    }
}
