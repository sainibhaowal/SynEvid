//! Shared test infrastructure for Phase 9 suites (spec §9).
//!
//! Real-process helpers only: daemon spawning, temp repos, evidence
//! verification and evidence-bundle collection. No mocks.

pub mod daemon;
pub mod evidence;
pub mod evidence_bundle;
pub mod temp_repo;

pub use daemon::{DaemonHandle, TEST_TOKEN};
pub use evidence::{compare_envelopes, load_golden, verify_receipt};
pub use evidence_bundle::{collect_test_evidence, create_evidence_dir, EvidenceBundle};
pub use temp_repo::TempRepo;
