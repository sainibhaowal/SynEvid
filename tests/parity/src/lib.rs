//! Cross-client parity harness (spec §3.5).
//!
//! Scope, honestly: this crate proves CLI (subprocess, `--offline`) digest
//! reproducibility across independent processes on an identical temp repo.
//! MCP-vs-CLI digest parity over the daemon is covered by the Node suite in
//! `apps/mcp-server` (toolspec/envelope determinism tests) and mapped in
//! `docs/tests/BEHAVIORAL_COVERAGE_MATRIX.md` — not re-implemented here
//! with invented flags.

pub mod harness;

pub use harness::{extract_digest, ParityHarness};
