//! Chaos and falsification tests

mod corrupt_sqlite;
mod truncate_git_pack;
mod delete_referenced_objects;
mod kill_daemon_during_scan;
mod disconnect_during_replay;
mod expire_auth;
mod modify_during_analysis;
mod dynamic_imports;
mod exceed_budget;
mod dirty_worktree;
mod read_only_permissions;