use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;
use serde::{Serialize, Deserialize};
use anyhow::Result;

#[derive(Serialize, Deserialize, Debug)]
pub struct EvidenceBundle {
    pub test_name: String,
    pub timestamp: SystemTime,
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
            timestamp: SystemTime::now(),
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

    pub fn save(&self, base_dir: &PathBuf) -> Result<()> {
        let test_dir = base_dir.join(&self.test_name);
        fs::create_dir_all(&test_dir)?;

        let bundle_path = test_dir.join("evidence_bundle.json");
        let json = serde_json::to_string_pretty(self)?;
        fs::write(bundle_path, json)?;

        Ok(())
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
}

pub fn create_evidence_dir(base_dir: &PathBuf) -> Result<PathBuf> {
    let evidence_dir = base_dir.join("test-results").join("evidence");
    fs::create_dir_all(&evidence_dir)?;
    Ok(evidence_dir)
}

pub fn collect_test_evidence(
    test_name: &str,
    base_dir: &PathBuf,
) -> Result<EvidenceBundle> {
    let mut bundle = EvidenceBundle::new(test_name);
    let evidence_dir = create_evidence_dir(base_dir)?;

    // The actual collection would happen in the test
    // This is the structure for post-test collection
    bundle.save(&evidence_dir)?;

    Ok(bundle)
}