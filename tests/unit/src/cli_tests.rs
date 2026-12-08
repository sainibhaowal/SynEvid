//! Unit tests for autopsy-cli crate

use autopsy_cli::{
    run_cli,
    EXIT_PASS,
};

#[test]
fn test_cli_help() {
    let args = vec!["autopsy".to_string(), "--help".to_string()];
    let code = run_cli(&args);
    assert_eq!(code, EXIT_PASS);
}

#[test]
fn test_cli_version() {
    let args = vec!["autopsy".to_string(), "--version".to_string()];
    let code = run_cli(&args);
    assert_eq!(code, EXIT_PASS);
}

#[test]
fn test_cli_invalid() {
    let args = vec!["autopsy".to_string(), "invalid-command".to_string()];
    let code = run_cli(&args);
    // ANALYSIS ERROR
    assert_eq!(code, 3);
}