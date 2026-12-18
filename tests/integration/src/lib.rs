//! Integration tests for the complete SynEvid system

// All modules are test code whose dependencies are dev-dependencies; the
// plain lib target must stay empty for `cargo check/clippy --all-targets`.
#![cfg(test)]

mod cross_client;
mod daemon_lifecycle;
mod evidence_receipts;
mod git_integration;
mod impact_analysis;
mod repo_lifecycle;
mod session_timeline;
mod storage_bounds;
mod verify_engine;
