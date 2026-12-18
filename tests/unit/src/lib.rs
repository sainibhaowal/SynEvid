//! Unit tests for all Rust crates

#![allow(unused_imports)]
#![allow(dead_code)]
#![allow(unused_crate_dependencies)]
// All modules are test code whose dependencies are dev-dependencies; the
// plain lib target must stay empty for `cargo check/clippy --all-targets`.
#![cfg(test)]

//! Unit tests for all Rust crates

mod catalog_tests;
mod cli_tests;
mod contract_tests;
mod daemon_tests;
mod diff_tests;
mod envelope_tests;
mod git_tests;
mod graph_tests;
mod storage_tests;
mod symbol_tests;
mod temporal_tests;
mod verify_tests;
