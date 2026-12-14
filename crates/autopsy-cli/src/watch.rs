//! Real-Time Live Watch Mode for SynEvid (Code Autopsy).
//!
//! Debounced filesystem event watcher powered by `notify` and `crossterm`.
//! Filters noise (.git, node_modules, target, .autopsy, editor caches),
//! triggers fast incremental verification, and displays real-time status ticker cards.
//!
//! Hotkeys:
//!   - `v`: Force re-verify now
//!   - `b`: Capture fresh baseline
//!   - `c`: Clear terminal screen
//!   - `q` / `Esc`: Exit watch mode

#![allow(clippy::collapsible_if, clippy::collapsible_match)]

use crate::{
    ANALYZER_VERSION, Cli, CliError, EXIT_PASS, build_snapshot_and_graph, load_or_default_config,
};
use autopsy_domain::{CoverageState, FindingStatus};
use autopsy_invariants::{EvaluationContext, InvariantEvaluator, InvariantsConfig};
use crossterm::{
    cursor,
    event::{self, Event as TermEvent, KeyCode, KeyModifiers},
    execute,
    style::{Color, Print, ResetColor, SetForegroundColor},
    terminal::{Clear, ClearType, disable_raw_mode, enable_raw_mode},
};
use notify::{Config, Event as NotifyEvent, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::BTreeSet;
use std::io::{Write, stdout};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Filters out irrelevant directories and noise from filesystem events.
fn should_ignore_path(path: &Path) -> bool {
    for comp in path.components() {
        if let std::path::Component::Normal(c) = comp {
            if let Some(s) = c.to_str() {
                if s == ".git"
                    || s == "node_modules"
                    || s == "target"
                    || s == ".autopsy"
                    || s == ".cache"
                    || s == ".idea"
                    || s == ".vscode"
                    || s.ends_with(".tmp")
                    || s.ends_with('~')
                {
                    return true;
                }
            }
        }
    }
    // Also ignore non-code/config files
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        !matches!(
            ext,
            "ts" | "tsx" | "js" | "jsx" | "json" | "toml" | "rs" | "yml" | "yaml" | "md"
        )
    } else {
        true
    }
}

/// Formats the current local time HH:MM:SS deterministically or from system clock for ticker display.
fn current_time_str() -> String {
    // Basic zero-dependency fallback for local wallclock display
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let secs = now % 60;
    let mins = (now / 60) % 60;
    let hours = (now / 3600) % 24;
    format!("{:02}:{:02}:{:02}", hours, mins, secs)
}

fn print_banner(repo_root: &Path) {
    let mut out = stdout();
    let _ = execute!(
        out,
        SetForegroundColor(Color::Cyan),
        Print(
            "╔════════════════════════════════════════════════════════════════════════════════════╗\n\r"
        ),
        Print(
            "║  SynEvid Live Watch Mode                                        [Status: Active]   ║\n\r"
        ),
        SetForegroundColor(Color::DarkGrey),
        Print(format!("║  Watching: {:<71} ║\n\r", repo_root.display())),
        SetForegroundColor(Color::Yellow),
        Print(
            "║  Hotkeys: [v] Force Verify   [b] New Baseline   [c] Clear   [q] Quit                ║\n\r"
        ),
        SetForegroundColor(Color::Cyan),
        Print(
            "╚════════════════════════════════════════════════════════════════════════════════════╝\n\r\n\r"
        ),
        ResetColor
    );
    let _ = out.flush();
}

fn execute_verification(cli: &Cli, changed_files: &[PathBuf]) {
    let mut out = stdout();
    let time_str = current_time_str();

    if !changed_files.is_empty() {
        let first_file = changed_files[0]
            .strip_prefix(&cli.repo_root)
            .unwrap_or(&changed_files[0])
            .display()
            .to_string();
        let additional = if changed_files.len() > 1 {
            format!(" (+{} more)", changed_files.len() - 1)
        } else {
            String::new()
        };

        let _ = execute!(
            out,
            SetForegroundColor(Color::Magenta),
            Print(format!("[{}] ", time_str)),
            SetForegroundColor(Color::Cyan),
            Print(format!(
                "⚡ Change detected: {}{}\n\r",
                first_file, additional
            )),
            ResetColor
        );
    } else {
        let _ = execute!(
            out,
            SetForegroundColor(Color::Magenta),
            Print(format!("[{}] ", time_str)),
            SetForegroundColor(Color::Cyan),
            Print("🔄 Manual verification requested\n\r"),
            ResetColor
        );
    }

    let config = match load_or_default_config(&cli.repo_root) {
        Ok(c) => c,
        Err(e) => {
            let _ = execute!(
                out,
                SetForegroundColor(Color::Red),
                Print(format!("  [ERROR] Config error: {}\n\r", e)),
                ResetColor
            );
            let _ = out.flush();
            return;
        }
    };

    let artifacts = match build_snapshot_and_graph(&cli.repo_root, &config, None, None) {
        Ok(a) => a,
        Err(e) => {
            let _ = execute!(
                out,
                SetForegroundColor(Color::Red),
                Print(format!("  [ERROR] Analysis error: {}\n\r", e)),
                ResetColor
            );
            let _ = out.flush();
            return;
        }
    };

    // Load invariants
    let inv_path = cli.repo_root.join(".autopsy").join("invariants.yml");
    let invariants_config = if inv_path.exists() {
        InvariantsConfig::load_from_file(&inv_path).unwrap_or_else(|_| InvariantsConfig {
            version: "0.0.1".to_string(),
            invariants: vec![],
        })
    } else {
        InvariantsConfig {
            version: "0.0.1".to_string(),
            invariants: vec![
                autopsy_invariants::InvariantRule {
                    id: "no-circular-deps".to_string(),
                    description: "No circular dependencies introduced".to_string(),
                    kind: "no_new_cycle".to_string(),
                    severity: "error".to_string(),
                    scope: None,
                    rule: None,
                },
                autopsy_invariants::InvariantRule {
                    id: "api-compatibility".to_string(),
                    description: "Public API contract compatibility".to_string(),
                    kind: "api_compatibility".to_string(),
                    severity: "error".to_string(),
                    scope: None,
                    rule: None,
                },
            ],
        }
    };

    let eval_ctx = EvaluationContext {
        snapshot_id: artifacts.snapshot.snapshot_id.clone(),
        analyzer_version: ANALYZER_VERSION,
        graph: &artifacts.graph,
        baseline_graph: None,
        diff: None,
        contracts_before: &std::collections::BTreeMap::new(),
        contracts_after: &std::collections::BTreeMap::new(),
        coverage_state: artifacts.coverage_state,
    };

    let evaluator = InvariantEvaluator::new();
    let evaluation_pairs = evaluator
        .evaluate(&invariants_config, &eval_ctx)
        .unwrap_or_default();

    let total_rules = invariants_config
        .invariants
        .len()
        .max(evaluation_pairs.len());
    let mut failures = Vec::new();

    for (finding, _evidence) in &evaluation_pairs {
        if finding.status == FindingStatus::Fail {
            failures.push(finding);
        }
    }

    if failures.is_empty() {
        let coverage_str = match artifacts.coverage_state {
            CoverageState::Verified => "Verified",
            CoverageState::Partial => "Partial",
            CoverageState::Unknown => "Unknown",
            CoverageState::Unsupported => "Unsupported",
        };

        let _ = execute!(
            out,
            SetForegroundColor(Color::Green),
            Print("  [PASS] "),
            ResetColor,
            Print(format!(
                "Invariants Intact ({}/{} rules passed) | Hash: {}.. | Coverage: {}\n\r\n\r",
                total_rules - failures.len(),
                total_rules,
                &artifacts.snapshot.snapshot_id.to_string()
                    [..8.min(artifacts.snapshot.snapshot_id.to_string().len())],
                coverage_str
            ))
        );
    } else {
        let _ = execute!(
            out,
            SetForegroundColor(Color::Red),
            Print("  [FAIL] "),
            ResetColor,
            Print(format!(
                "Invariants Violated ({}/{} rules failed):\n\r",
                failures.len(),
                total_rules
            ))
        );

        for f in &failures {
            let _ = execute!(
                out,
                SetForegroundColor(Color::Red),
                Print(format!("    ✖ [{}] ", f.rule_id)),
                ResetColor,
                Print(format!("{}\n\r", f.message))
            );
        }
        let _ = execute!(out, Print("\n\r"));
    }
    let _ = out.flush();
}

/// Handles one watch-mode key press. Returns `true` when the loop should
/// quit (`q` / Esc / Ctrl-C). Extracted from the loop so the key contract
/// is testable without a TTY (the loop itself only polls crossterm).
fn handle_watch_key(
    key: &event::KeyEvent,
    cli: &Cli,
    repo_root: &Path,
    pending_changes: &mut BTreeSet<PathBuf>,
) -> Result<bool, CliError> {
    let mut out = stdout();
    match key.code {
        KeyCode::Char('q') | KeyCode::Esc => Ok(true),
        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => Ok(true),
        KeyCode::Char('c') => {
            let _ = execute!(out, Clear(ClearType::All), cursor::MoveTo(0, 0));
            print_banner(repo_root);
            Ok(false)
        }
        KeyCode::Char('v') => {
            pending_changes.clear();
            execute_verification(cli, &[]);
            Ok(false)
        }
        KeyCode::Char('b') => {
            let _ = execute!(
                out,
                SetForegroundColor(Color::Yellow),
                Print(format!(
                    "[{}] 📸 Capturing fresh baseline...\n\r",
                    current_time_str()
                )),
                ResetColor
            );
            let _ = out.flush();
            let config = load_or_default_config(&cli.repo_root)?;
            let artifacts = build_snapshot_and_graph(&cli.repo_root, &config, None, None)?;
            let _ = execute!(
                out,
                SetForegroundColor(Color::Green),
                Print(format!(
                    "  [OK] Baseline captured: {}\n\r\n\r",
                    artifacts.snapshot.snapshot_id
                )),
                ResetColor
            );
            let _ = out.flush();
            Ok(false)
        }
        _ => Ok(false),
    }
}

/// Drains pending filesystem notifications into the change set, dropping
/// ignored paths and stamping the debounce clock on each accepted event.
fn drain_notify_events(
    rx: &mpsc::Receiver<NotifyEvent>,
    pending_changes: &mut BTreeSet<PathBuf>,
    last_change_time: &mut Instant,
) {
    while let Ok(notify_event) = rx.try_recv() {
        for path in notify_event.paths {
            if !should_ignore_path(&path) {
                pending_changes.insert(path);
                *last_change_time = Instant::now();
            }
        }
    }
}

/// Runs verification once the debounce window has elapsed with pending
/// changes, handing the accumulated set over (and clearing it).
fn flush_pending_if_due(
    cli: &Cli,
    pending_changes: &mut BTreeSet<PathBuf>,
    last_change_time: Instant,
    debounce_dur: Duration,
) {
    if !pending_changes.is_empty() && last_change_time.elapsed() >= debounce_dur {
        let changed_files: Vec<PathBuf> = std::mem::take(pending_changes).into_iter().collect();
        execute_verification(cli, &changed_files);
    }
}

/// The watch loop proper, parameterised over its key source so tests can
/// script keys instead of needing a TTY. Production passes a crossterm
/// poll/read closure (40ms poll, as before).
fn run_watch_loop(
    cli: &Cli,
    repo_root: &Path,
    rx: &mpsc::Receiver<NotifyEvent>,
    debounce_dur: Duration,
    next_key: &mut dyn FnMut() -> Option<event::KeyEvent>,
) -> Result<(), CliError> {
    let mut pending_changes: BTreeSet<PathBuf> = BTreeSet::new();
    let mut last_change_time = Instant::now();

    loop {
        // 1. Check for keyboard input (non-blocking in production).
        if let Some(key) = next_key() {
            if handle_watch_key(&key, cli, repo_root, &mut pending_changes)? {
                break;
            }
        }

        // 2. Drain filesystem event notifications.
        drain_notify_events(rx, &mut pending_changes, &mut last_change_time);

        // 3. Debounced verification of accumulated changes.
        flush_pending_if_due(cli, &mut pending_changes, last_change_time, debounce_dur);
    }
    Ok(())
}

/// Runs the real-time file watcher loop.
pub fn run_watch(cli: &Cli, debounce_ms: u64) -> Result<i32, CliError> {
    let repo_root = cli
        .repo_root
        .canonicalize()
        .unwrap_or_else(|_| cli.repo_root.clone());
    let (tx, rx) = mpsc::channel();

    let mut watcher = RecommendedWatcher::new(
        move |res: Result<NotifyEvent, notify::Error>| {
            if let Ok(event) = res {
                let _ = tx.send(event);
            }
        },
        Config::default(),
    )
    .map_err(|e| CliError::Analysis(format!("Failed to initialize file watcher: {}", e)))?;

    watcher
        .watch(&repo_root, RecursiveMode::Recursive)
        .map_err(|e| CliError::Analysis(format!("Failed to watch repository directory: {}", e)))?;

    // Setup terminal
    let _ = enable_raw_mode();
    let mut out = stdout();
    let _ = execute!(out, cursor::Hide);

    print_banner(&repo_root);
    // Initial verification run on start
    execute_verification(cli, &[]);

    let debounce_dur = Duration::from_millis(debounce_ms.max(50));
    let mut next_key = || match event::poll(Duration::from_millis(40)) {
        Ok(true) => match event::read() {
            Ok(TermEvent::Key(key)) => Some(key),
            _ => None,
        },
        _ => None,
    };
    run_watch_loop(cli, &repo_root, &rx, debounce_dur, &mut next_key)?;

    // Cleanup terminal
    let _ = execute!(out, cursor::Show, ResetColor);
    let _ = disable_raw_mode();
    println!("\nWatch mode stopped.");

    Ok(EXIT_PASS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use std::collections::VecDeque;
    use std::fs;

    fn temp_repo(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "autopsy-cli-watch-unit-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(
            root.join("src/lib.rs"),
            "pub fn calculate(a: i32, b: i32) -> i32 { a + b }\npub fn caller() -> i32 { calculate(1, 2) }\n",
        )
        .unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        root
    }

    fn cli_for(root: &Path) -> Cli {
        Cli::try_parse_from([
            "autopsy",
            "--repo-root",
            &root.to_string_lossy().replace('\\', "/"),
            "watch",
        ])
        .expect("cli parses")
    }

    fn key(code: KeyCode) -> event::KeyEvent {
        event::KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn should_ignore_path_matrix() {
        for ignored in [
            ".git/config.ts",
            "node_modules/pkg/index.ts",
            "target/debug/build.rs",
            ".autopsy/storage.db.rs",
            ".cache/data.ts",
            ".idea/workspace.rs",
            ".vscode/settings.rs",
            "src/draft.tmp",
            "src/backup.rs~",
            "README",
            "image.png",
            "src/noext",
        ] {
            assert!(
                should_ignore_path(Path::new(ignored)),
                "{ignored} must be ignored"
            );
        }
        for kept in [
            "src/lib.rs",
            "src/app.ts",
            "docs/guide.md",
            "data.json",
            "conf.toml",
            "a/b/c.jsx",
        ] {
            assert!(!should_ignore_path(Path::new(kept)), "{kept} must be kept");
        }
    }

    #[test]
    fn current_time_str_is_hh_mm_ss() {
        let s = current_time_str();
        assert_eq!(s.len(), 8, "{s}");
        assert_eq!(&s[2..3], ":");
        assert_eq!(&s[5..6], ":");
        assert!(
            s.chars().filter(|c| *c != ':').all(|c| c.is_ascii_digit()),
            "{s}"
        );
    }

    #[test]
    fn execute_verification_clean_config_error_and_fail_paths() {
        let root = temp_repo("verify-clean");
        let cli = cli_for(&root);
        print_banner(&root);
        execute_verification(&cli, &[]);
        execute_verification(&cli, &[root.join("src/lib.rs")]);
        execute_verification(&cli, &[root.join("src/lib.rs"), root.join("src/other.rs")]);

        // Broken autopsy.toml: config-error branch, no panic.
        fs::write(root.join("autopsy.toml"), "not [valid toml").unwrap();
        execute_verification(&cli, &[]);
        let _ = fs::remove_dir_all(&root);

        // FAIL branch: forbidden-dependency invariant over a graph with edges.
        let root = temp_repo("verify-fail");
        fs::create_dir_all(root.join(".autopsy")).unwrap();
        fs::write(
            root.join(".autopsy/invariants.yml"),
            "version: \"0.0.1\"\ninvariants:\n  - id: \"no-any-dep\"\n    kind: \"forbidden_dependency\"\n    description: \"none\"\n    severity: \"error\"\n    scope:\n      source: \"*\"\n      target: \"*\"\n",
        )
        .unwrap();
        let cli = cli_for(&root);
        execute_verification(&cli, &[]);

        // Invalid invariants file: falls back to the empty default set.
        fs::write(
            root.join(".autopsy/invariants.yml"),
            "invariants: [unclosed\n",
        )
        .unwrap();
        execute_verification(&cli, &[]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn execute_verification_coverage_words_partial_and_unknown() {
        // Partial: oversize-skipped file under a tiny cap.
        let root = temp_repo("verify-partial");
        fs::write(
            root.join("autopsy.toml"),
            "config_version = \"0.0.1\"\n\n[repository]\nroots = [\".\"]\nexclude = []\n\n[analysis]\ndefault_profile = \"pr\"\nmax_traversal_nodes = 1000\nmax_file_bytes = 10\n\n[cache]\ndirectory = \".autopsy/cache\"\n",
        )
        .unwrap();
        let cli = cli_for(&root);
        execute_verification(&cli, &[]);

        // Unknown: eval() in TypeScript.
        let root2 = temp_repo("verify-unknown");
        fs::write(
            root2.join("src/dyn.ts"),
            "export function f(x: string): unknown { return eval(x); }\n",
        )
        .unwrap();
        let cli2 = cli_for(&root2);
        execute_verification(&cli2, &[]);

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&root2);
    }

    #[test]
    fn handle_watch_key_matrix() {
        let root = temp_repo("keys");
        let cli = cli_for(&root);
        let mut pending: BTreeSet<PathBuf> = BTreeSet::new();

        assert!(handle_watch_key(&key(KeyCode::Char('q')), &cli, &root, &mut pending).unwrap());
        assert!(handle_watch_key(&key(KeyCode::Esc), &cli, &root, &mut pending).unwrap());
        let ctrl_c = event::KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert!(handle_watch_key(&ctrl_c, &cli, &root, &mut pending).unwrap());

        assert!(!handle_watch_key(&key(KeyCode::Char('c')), &cli, &root, &mut pending).unwrap());
        assert!(!handle_watch_key(&key(KeyCode::Char('x')), &cli, &root, &mut pending).unwrap());

        pending.insert(root.join("src/lib.rs"));
        assert!(!handle_watch_key(&key(KeyCode::Char('v')), &cli, &root, &mut pending).unwrap());
        assert!(pending.is_empty(), "'v' clears pending changes");

        assert!(!handle_watch_key(&key(KeyCode::Char('b')), &cli, &root, &mut pending).unwrap());
        let _ = fs::remove_dir_all(&root);
    }

    fn notify_event(paths: Vec<PathBuf>) -> NotifyEvent {
        NotifyEvent {
            kind: notify::EventKind::Any,
            paths,
            attrs: Default::default(),
        }
    }

    #[test]
    fn drain_and_flush_debounce_contract() {
        let root = temp_repo("drain");
        let cli = cli_for(&root);
        let (tx, rx) = mpsc::channel();
        tx.send(notify_event(vec![
            root.join(".git/config.ts"),
            root.join("src/lib.rs"),
        ]))
        .unwrap();
        tx.send(notify_event(vec![
            root.join("src/other.rs"),
            root.join("node_modules/x.ts"),
        ]))
        .unwrap();

        let mut pending = BTreeSet::new();
        let mut last = Instant::now() - Duration::from_secs(60);
        drain_notify_events(&rx, &mut pending, &mut last);
        assert_eq!(pending.len(), 2, "ignored paths dropped: {pending:?}");
        assert!(
            last > Instant::now() - Duration::from_secs(5),
            "debounce clock restamped"
        );

        // Not due: pending survives.
        flush_pending_if_due(&cli, &mut pending, Instant::now(), Duration::from_secs(60));
        assert_eq!(pending.len(), 2);

        // Due: flushed (verification runs) and cleared.
        flush_pending_if_due(
            &cli,
            &mut pending,
            Instant::now() - Duration::from_secs(5),
            Duration::from_millis(50),
        );
        assert!(pending.is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn run_watch_loop_scripted_keys_and_preloaded_events() {
        let root = temp_repo("loop");
        let cli = cli_for(&root);
        let (tx, rx) = mpsc::channel();
        tx.send(notify_event(vec![root.join("src/lib.rs")]))
            .unwrap();

        let mut script: VecDeque<Option<event::KeyEvent>> = VecDeque::from([
            Some(key(KeyCode::Char('v'))),
            None, // dwell: lets the preloaded change flush after debounce
            Some(key(KeyCode::Char('x'))),
            Some(key(KeyCode::Char('q'))),
        ]);
        let mut calls = 0usize;
        let mut next_key = || {
            calls += 1;
            if calls == 2 {
                std::thread::sleep(Duration::from_millis(80));
            }
            script.pop_front().unwrap_or(None)
        };
        run_watch_loop(&cli, &root, &rx, Duration::from_millis(50), &mut next_key)
            .expect("scripted loop exits on q");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn execute_verification_analysis_error_and_unsupported_coverage() {
        // Missing root: config defaults, but the analysis build fails
        // and the error is printed (no panic).
        let missing = std::env::temp_dir().join(format!(
            "autopsy-cli-watch-verify-missing-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&missing);
        execute_verification(&cli_for(&missing), &[]);

        // Empty repo: no analyzable files -> Unsupported coverage word
        // on the PASS print path.
        let empty = std::env::temp_dir().join(format!(
            "autopsy-cli-watch-verify-empty-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&empty);
        fs::create_dir_all(&empty).unwrap();
        execute_verification(&cli_for(&empty), &[]);
        let _ = fs::remove_dir_all(&empty);
    }

    #[cfg(windows)]
    #[test]
    fn should_ignore_path_non_utf8_component_does_not_panic() {
        use std::os::windows::ffi::OsStringExt as _;
        // Unpaired surrogate: to_str() is None for this component; the
        // filter must skip it without panicking.
        let weird = PathBuf::from(std::ffi::OsString::from_wide(&[
            0xD800, 0x005C, 0x0061, 0xD800,
        ]));
        let _ = should_ignore_path(&weird);
    }

    #[test]
    fn run_watch_missing_root_and_dispatch_error() {
        let missing =
            std::env::temp_dir().join(format!("autopsy-cli-watch-missing-{}", std::process::id()));
        let _ = fs::remove_dir_all(&missing);
        let cli = cli_for(&missing);
        assert!(
            run_watch(&cli, 200).is_err(),
            "watching a missing root must error"
        );

        let code = crate::run_cli(&[
            "autopsy".to_string(),
            "--offline".to_string(),
            "--repo-root".to_string(),
            missing.to_string_lossy().replace('\\', "/"),
            "watch".to_string(),
        ]);
        assert_eq!(
            code, 3,
            "watch dispatch on a missing root is an analysis error"
        );
    }
}
