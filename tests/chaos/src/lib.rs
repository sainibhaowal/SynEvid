//! Chaos and falsification tests

// All modules are test code whose dependencies are dev-dependencies; the
// plain lib target must stay empty for `cargo check/clippy --all-targets`.
#![cfg(test)]

mod corrupt_sqlite;
mod delete_referenced_objects;
mod dirty_worktree;
mod disconnect_during_replay;
mod dynamic_imports;
mod exceed_budget;
mod expire_auth;
mod kill_daemon_during_scan;
mod modify_during_analysis;
mod read_only_permissions;
mod truncate_git_pack;
