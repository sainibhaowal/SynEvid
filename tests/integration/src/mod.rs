//! Integration tests for the complete SynEvid system
//!
//! These tests exercise real processes at every boundary.

pub mod repo_lifecycle;
pub mod git_integration;
pub mod daemon_lifecycle;
pub mod impact_analysis;
pub mod verify_engine;
pub mod session_timeline;
pub mod evidence_receipts;
pub mod storage_bounds;
pub mod cross_client;