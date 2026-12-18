//! CLI/TUI/MCP E2E tests

// All modules are test code whose dependencies are dev-dependencies; the
// plain lib target must stay empty for `cargo check/clippy --all-targets`.
#![cfg(test)]

mod cli_cross_client;
mod cli_output_format;
mod mcp_protocol;
mod tui_interaction;
