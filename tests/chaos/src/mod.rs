//! Chaos and falsification tests

pub mod corrupt_sqlite;
pub mod truncate_git_pack;
pub mod delete_referenced_objects;
pub mod kill_daemon_during_scan;
pub mod disconnect_during_replay;
pub mod expire_auth;
pub mod modify_during_analysis;
pub mod dynamic_imports;
pub mod exceed_budget;
pub mod dirty_worktree;
pub mod read_only_permissions;