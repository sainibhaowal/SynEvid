//! Round-2 singles for `autopsy-cli` TUI: empty-root resolution,
//! digit-key tab selection, and blast/runs scroll-up arms.

use autopsy_cli::tui::{TrajectoryRunItem, TuiApp};
use crossterm::event::KeyCode;
use std::path::PathBuf;

#[test]
fn empty_root_resolves_to_current_dir() {
    // Empty start path falls back to the process CWD (resolve_repo_root).
    let app = TuiApp::new(PathBuf::new());
    assert!(
        !app.repo_root.as_os_str().is_empty(),
        "empty root resolved: {:?}",
        app.repo_root
    );
}

#[test]
fn digit_keys_select_tabs() {
    let mut app = TuiApp::new(PathBuf::from("."));
    app.on_key(KeyCode::Char('2'));
    assert_eq!(app.selected_tab, 1);
    app.on_key(KeyCode::Char('3'));
    assert_eq!(app.selected_tab, 2);
    app.on_key(KeyCode::Char('6'));
    assert_eq!(app.selected_tab, 5);
    app.on_key(KeyCode::Char('1'));
    assert_eq!(app.selected_tab, 0);
}

#[test]
fn scroll_up_wraps_blast_and_runs_selection() {
    let mut app = TuiApp::new(PathBuf::from("."));

    // Blast tab (2), possibly-affected column (1): Up wraps to the last.
    app.selected_tab = 2;
    app.blast_column = 1;
    app.possibly_affected = vec![
        ("a.rs".to_string(), 1, "entry a".to_string()),
        ("b.rs".to_string(), 2, "entry b".to_string()),
    ];
    app.blast_selected = 0;
    app.on_key(KeyCode::Up);
    assert_eq!(app.blast_selected, 1, "wraps to last possibly-affected");
    app.on_key(KeyCode::Up);
    assert_eq!(app.blast_selected, 0, "then decrements");

    // Runs tab (3): Up wraps/decrements over trajectory runs.
    app.selected_tab = 3;
    app.runs = vec![
        TrajectoryRunItem {
            session_id: "s1".to_string(),
            exit_code: 0,
            digest: "d1".to_string(),
            guidance: "g".to_string(),
            step_count: 1,
        },
        TrajectoryRunItem {
            session_id: "s2".to_string(),
            exit_code: 0,
            digest: "d2".to_string(),
            guidance: "g".to_string(),
            step_count: 2,
        },
    ];
    app.runs_selected = 1;
    app.on_key(KeyCode::Up);
    assert_eq!(app.runs_selected, 0);
}
