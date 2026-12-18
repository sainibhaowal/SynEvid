//! Security and sandboxing tests

// All modules are test code whose dependencies are dev-dependencies; the
// plain lib target must stay empty for `cargo check/clippy --all-targets`.
#![cfg(test)]

mod network_socket;
mod path_traversal;
mod resource_bounds;
mod subprocess_execution;
mod symlink_escape;
