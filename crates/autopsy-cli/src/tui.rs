//! Premium Interactive Terminal Dashboard (TUI) for SynEvid (Code Autopsy).
//!
//! Powered by `ratatui` and `crossterm`. Features:
//!   - Full mouse support: click tabs, click list items, mouse-wheel scroll up/down
//!   - Zero raw escape code leaks (all SGR mouse sequences intercepted & consumed)
//!   - RAII terminal cleanup guard (always restores terminal mode even on exit)
//!   - Enterprise aesthetic: rounded borders, dark slate elevation, status pills
//!   - Dynamic two-tier blast radius explorer & forensic trajectory inspection

#![allow(clippy::collapsible_if, clippy::collapsible_match)]

use crate::{ANALYZER_VERSION, Cli, CliError, EXIT_PASS};
use crossterm::{
    event::{
        self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, MouseButton,
        MouseEvent, MouseEventKind,
    },
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    Frame, Terminal,
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, List, ListItem, ListState, Paragraph, Tabs, Wrap},
};
use serde_json::Value;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// RAII Terminal Cleanup Guard that guarantees raw mode and mouse capture are disabled on exit.
struct TerminalCleanup;

impl Drop for TerminalCleanup {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        let _ = execute!(stdout, LeaveAlternateScreen, DisableMouseCapture);
    }
}

pub struct TuiApp {
    pub repo_root: PathBuf,
    pub selected_tab: usize,
    pub findings: Vec<FindingItem>,
    pub findings_selected: usize,
    pub impact_seed: String,
    pub likely_affected: Vec<(String, usize)>,
    pub possibly_affected: Vec<(String, usize, String)>,
    pub blast_column: usize,
    pub blast_selected: usize,
    pub runs: Vec<TrajectoryRunItem>,
    pub runs_selected: usize,
    pub snapshot_id: String,
    pub coverage_state: String,
    pub symbol_count: usize,
    pub edge_count: usize,
    pub search_active: bool,
    pub input_buffer: String,
    pub should_quit: bool,
    pub daemon_connected: bool,
    pub repository_id: String,
    pub last_event_seq: i64,
    pub freshness: String,
    pub analytics_report_id: String,
    pub analytics_report_status: String,
    pub analytics_report_data: Option<serde_json::Value>,
    pub analytics_tab_selected: usize,
    pub analytics_findings_selected: usize,
    pub impact_verdict: String,
    pub impact_coverage: String,
    pub impact_truncated: bool,
    pub impact_digest: String,
    pub impact_direction: String,
    pub impact_profile: String,
    pub impact_budget: usize,
    last_daemon_sync: Option<Instant>,
}

#[derive(Clone)]
pub struct FindingItem {
    pub rule_id: String,
    pub status: String,
    pub severity: String,
    pub message: String,
    pub location: String,
    pub repair_action: String,
}

#[derive(Clone)]
pub struct TrajectoryRunItem {
    pub session_id: String,
    pub exit_code: i32,
    pub digest: String,
    pub guidance: String,
    pub step_count: usize,
}

fn resolve_repo_root(start: &std::path::Path) -> PathBuf {
    let mut cur = start.to_path_buf();
    if cur.as_os_str().is_empty() {
        cur = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    }
    loop {
        if cur.join("autopsy.toml").exists()
            || cur.join(".autopsy").exists()
            || cur.join(".git").exists()
        {
            return cur;
        }
        if !cur.pop() {
            break;
        }
    }
    start.to_path_buf()
}

impl TuiApp {
    pub fn new(repo_root: PathBuf) -> Self {
        let repo_root = resolve_repo_root(&repo_root);
        let mut app = Self {
            repo_root,
            selected_tab: 0,
            findings: Vec::new(),
            findings_selected: 0,
            impact_seed: String::new(),
            likely_affected: Vec::new(),
            possibly_affected: Vec::new(),
            blast_column: 0,
            blast_selected: 0,
            runs: Vec::new(),
            runs_selected: 0,
            snapshot_id: "unindexed".to_string(),
            coverage_state: "Unknown".to_string(),
            symbol_count: 0,
            edge_count: 0,
            search_active: false,
            input_buffer: String::new(),
            should_quit: false,
            daemon_connected: false,
            repository_id: String::new(),
            last_event_seq: 0,
            freshness: "offline analysis not synchronized".to_string(),
            analytics_report_id: String::new(),
            analytics_report_status: "UNKNOWN".to_string(),
            analytics_report_data: None,
            analytics_tab_selected: 0,
            analytics_findings_selected: 0,
            impact_verdict: "UNKNOWN".to_string(),
            impact_coverage: "unknown".to_string(),
            impact_truncated: false,
            impact_digest: String::new(),
            impact_direction: "unknown".to_string(),
            impact_profile: "unknown".to_string(),
            impact_budget: 0,
            last_daemon_sync: None,
        };
        app.load_fast();
        app
    }

    pub fn load_fast(&mut self) {
        self.load_runs();
        // The first frame must never invent findings or blast-radius rows.
        // `refresh` replaces these collections with repository-derived data;
        // before that completes, the TUI shows an empty/unknown state.
        self.findings.clear();
        self.likely_affected.clear();
        self.possibly_affected.clear();
        self.impact_verdict = "UNKNOWN".to_string();
        self.impact_coverage = "unknown".to_string();
        self.impact_truncated = false;
        self.impact_digest.clear();
        self.impact_direction = "unknown".to_string();
        self.impact_profile = "unknown".to_string();
        self.impact_budget = 0;
    }

    /// Synchronize the TUI from the daemon-owned status and event cursor.
    /// The TUI is fully daemon-native - no local analysis engine.
    /// If daemon is unavailable, state shows UNAVAILABLE.
    pub fn sync_from_daemon(&mut self) -> bool {
        if let Some(last_sync) = self.last_daemon_sync
            && last_sync.elapsed() < Duration::from_millis(250)
        {
            return self.daemon_connected;
        }
        self.last_daemon_sync = Some(Instant::now());
        let Ok(status) = crate::daemon::fetch_status_for_client("tui") else {
            self.daemon_connected = false;
            self.freshness = "offline analysis not synchronized".to_string();
            return false;
        };
        let previous_snapshot_id = self.snapshot_id.clone();
        let active_repo_id = status
            .get("active_repo_id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        let repo_root = status
            .get("canonical_path")
            .and_then(serde_json::Value::as_str)
            .or_else(|| status.get("repo_root").and_then(serde_json::Value::as_str))
            .unwrap_or_default();
        if active_repo_id.is_empty() || repo_root.is_empty() {
            self.daemon_connected = true;
            self.repository_id.clear();
            self.likely_affected.clear();
            self.possibly_affected.clear();
            self.impact_verdict = "UNKNOWN".to_string();
            self.impact_coverage = "unknown".to_string();
            self.impact_truncated = false;
            self.impact_digest.clear();
            self.impact_direction = "unknown".to_string();
            self.impact_profile = "unknown".to_string();
            self.impact_budget = 0;
            self.freshness = "daemon connected; no active repository".to_string();
            return true;
        }
        self.daemon_connected = true;
        self.repository_id = active_repo_id.to_string();
        self.repo_root = PathBuf::from(repo_root);
        self.snapshot_id = status
            .get("snapshot_id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("unindexed")
            .to_string();
        self.coverage_state = status
            .get("coverage_state")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("unknown")
            .to_string();
        self.symbol_count = status
            .get("symbol_count")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as usize;
        self.edge_count = status
            .get("edge_count")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as usize;
        let status_cursor = status
            .get("last_event_seq")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(self.last_event_seq);
        let mut replayed = false;
        if let Ok(events) = crate::daemon::fetch_live_events_for_client(self.last_event_seq, "tui")
        {
            if let Some(items) = events.get("events").and_then(serde_json::Value::as_array) {
                for event in items {
                    if let Some(seq) = event.get("seq_id").and_then(serde_json::Value::as_i64) {
                        self.last_event_seq = self.last_event_seq.max(seq);
                        replayed = true;
                    }
                }
            }
        }
        self.last_event_seq = self.last_event_seq.max(status_cursor);
        self.freshness = if replayed {
            "replay complete".to_string()
        } else {
            status
                .get("freshness")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("daemon connected")
                .to_string()
        };

        // Re-query impact after a replayed or newly indexed snapshot so a
        // previously selected seed never remains visually tied to stale graph
        // data.  The daemon response is applied verbatim; no local estimate is
        // substituted when it is unavailable.
        if !self.impact_seed.trim().is_empty()
            && (replayed
                || previous_snapshot_id != self.snapshot_id
                || self.impact_digest.is_empty())
        {
            match crate::daemon::fetch_impact_for_client(&self.impact_seed, "tui") {
                Ok(response) => {
                    self.apply_daemon_impact(&response);
                }
                Err(error) => {
                    self.impact_verdict = "UNAVAILABLE".to_string();
                    self.impact_coverage = "unavailable".to_string();
                    self.impact_truncated = false;
                    self.impact_digest.clear();
                    self.impact_direction = "unknown".to_string();
                    self.impact_profile = "unknown".to_string();
                    self.impact_budget = 0;
                    self.likely_affected.clear();
                    self.possibly_affected.clear();
                    self.freshness = format!("daemon impact unavailable: {error}");
                }
            }
        }
        true
    }

    fn load_runs(&mut self) {
        self.runs.clear();
        let runs_dir = self.repo_root.join(".autopsy").join("runs");
        if runs_dir.is_dir() {
            if let Ok(entries) = fs::read_dir(runs_dir) {
                let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
                paths.sort();
                for p in paths {
                    if p.extension().is_some_and(|e| e == "json") && !p.ends_with("latest.json") {
                        if let Ok(c) = fs::read_to_string(&p) {
                            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&c) {
                                let step_count = val
                                    .get("steps")
                                    .and_then(|v| v.as_array())
                                    .map(|a| a.len())
                                    .unwrap_or(1);
                                self.runs.push(TrajectoryRunItem {
                                    session_id: val
                                        .get("session_id")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("unknown")
                                        .to_string(),
                                    exit_code: val
                                        .get("exit_code")
                                        .and_then(|v| v.as_i64())
                                        .unwrap_or(0)
                                        as i32,
                                    digest: val
                                        .get("report_digest")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("-")[..12.min(
                                        val.get("report_digest")
                                            .and_then(|v| v.as_str())
                                            .unwrap_or("-")
                                            .len(),
                                    )]
                                        .to_string(),
                                    guidance: val
                                        .get("next_agent_guidance")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("None")
                                        .to_string(),
                                    step_count,
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    fn apply_daemon_impact(&mut self, response: &serde_json::Value) -> bool {
        let Some(impact) = response.get("impact") else {
            self.impact_verdict = response
                .get("verdict")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("UNKNOWN")
                .to_ascii_uppercase();
            self.impact_coverage = response
                .get("coverage_state")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("unknown")
                .to_string();
            self.impact_truncated = false;
            self.impact_digest.clear();
            self.impact_direction = "unknown".to_string();
            self.impact_profile = "unknown".to_string();
            self.impact_budget = 0;
            self.likely_affected.clear();
            self.possibly_affected.clear();
            return response.get("error").is_none();
        };

        let meta = impact
            .get("entity_meta")
            .and_then(serde_json::Value::as_object);
        let hops_for = |id: &str| {
            meta.and_then(|items| items.get(id))
                .and_then(|value| value.get("hops"))
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0) as usize
        };
        let reason_for = |id: &str| {
            meta.and_then(|items| items.get(id))
                .and_then(|value| value.get("weakest_link"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or("coverage below resolved")
                .to_string()
        };

        self.likely_affected = impact
            .get("likely_affected")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
            .map(|id| (id.to_string(), hops_for(id)))
            .collect();
        self.possibly_affected = impact
            .get("possibly_affected")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
            .map(|id| (id.to_string(), hops_for(id), reason_for(id)))
            .collect();
        self.impact_verdict = response
            .get("verdict")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("UNKNOWN")
            .to_ascii_uppercase();
        self.impact_coverage = response
            .get("coverage_state")
            .and_then(serde_json::Value::as_str)
            .or_else(|| {
                impact
                    .get("coverage_state")
                    .and_then(serde_json::Value::as_str)
            })
            .unwrap_or("unknown")
            .to_string();
        self.impact_truncated = impact
            .get("truncated")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        self.impact_digest = impact
            .get("impact_digest")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string();
        self.impact_direction = impact
            .get("query")
            .and_then(|query| query.get("direction"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("unknown")
            .to_string();
        self.impact_profile = impact
            .get("traversal_profile")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("unknown")
            .to_string();
        self.impact_budget = impact
            .get("query")
            .and_then(|query| query.get("profile"))
            .and_then(|profile| profile.get("budget"))
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as usize;
        response.get("error").is_none()
    }

    fn recompute_blast(&mut self) {
        if self.impact_seed.trim().is_empty() {
            return;
        }

        // The daemon is the ONLY source of truth. No local analysis engine.
        // If daemon is unavailable, show UNAVAILABLE - never fall back to local analysis.
        if self.daemon_connected {
            match crate::daemon::fetch_impact_for_client(&self.impact_seed, "tui") {
                Ok(response) => {
                    self.apply_daemon_impact(&response);
                }
                Err(error) => {
                    self.impact_verdict = "UNAVAILABLE".to_string();
                    self.impact_coverage = "unavailable".to_string();
                    self.impact_truncated = false;
                    self.impact_digest.clear();
                    self.impact_direction = "unknown".to_string();
                    self.impact_profile = "unknown".to_string();
                    self.impact_budget = 0;
                    self.likely_affected.clear();
                    self.possibly_affected.clear();
                    self.freshness = format!("daemon impact unavailable: {error}");
                }
            }
        } else {
            // No daemon connection - show unavailable, never fall back to local analysis
            self.impact_verdict = "UNAVAILABLE".to_string();
            self.impact_coverage = "unavailable".to_string();
            self.impact_truncated = false;
            self.impact_digest.clear();
            self.impact_direction = "unknown".to_string();
            self.impact_profile = "unknown".to_string();
            self.impact_budget = 0;
            self.likely_affected.clear();
            self.possibly_affected.clear();
            self.freshness = "daemon unavailable; use --offline for local analysis".to_string();
        }
    }

    pub fn on_key(&mut self, key: KeyCode) {
        if self.search_active {
            match key {
                KeyCode::Enter => {
                    self.search_active = false;
                    self.impact_seed = self.input_buffer.clone();
                    self.input_buffer.clear();
                    self.recompute_blast();
                }
                KeyCode::Esc => {
                    self.search_active = false;
                    self.input_buffer.clear();
                }
                KeyCode::Backspace => {
                    self.input_buffer.pop();
                }
                KeyCode::Char(c) => {
                    self.input_buffer.push(c);
                }
                _ => {}
            }
            return;
        }

        match key {
            KeyCode::Char('q') | KeyCode::Esc => self.should_quit = true,
            // Six tabs (0-5): cycling must be modulo 6 — modulo 5 made the
            // Analytics tab (5) unreachable by keyboard (found 2026-12-13).
            KeyCode::Tab => self.selected_tab = (self.selected_tab + 1) % 6,
            KeyCode::BackTab => self.selected_tab = (self.selected_tab + 5) % 6,
            KeyCode::Char('1') => self.selected_tab = 0,
            KeyCode::Char('2') => self.selected_tab = 1,
            KeyCode::Char('3') => self.selected_tab = 2,
            KeyCode::Char('4') => self.selected_tab = 3,
            KeyCode::Char('5') => self.selected_tab = 4,
            KeyCode::Char('6') => self.selected_tab = 5,
            KeyCode::Char('r') => {
                // Force daemon sync - no local refresh
                let _ = self.sync_from_daemon();
            }
            KeyCode::Char('a') => {
                match crate::daemon::fetch_analytics_report_for_client("tui", false, false) {
                    Ok(response) => {
                        let report = response.get("report").unwrap_or(&response);
                        self.analytics_report_id = report
                            .get("report_id")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("UNKNOWN")
                            .to_string();
                        self.analytics_report_status = report["static_unreferenced"]["status"]
                            .as_str()
                            .unwrap_or("UNKNOWN")
                            .to_string();
                        self.freshness = format!(
                            "analytics {} ({})",
                            &self.analytics_report_id[..12.min(self.analytics_report_id.len())],
                            self.analytics_report_status
                        );
                    }
                    Err(_) => {
                        self.analytics_report_id.clear();
                        self.analytics_report_status = "UNAVAILABLE".to_string();
                        self.freshness = "daemon analytics report unavailable".to_string();
                    }
                }
            }
            KeyCode::Char('/') => {
                self.search_active = true;
                self.input_buffer.clear();
            }
            KeyCode::Down | KeyCode::Char('j') => self.scroll_down(),
            KeyCode::Up | KeyCode::Char('k') => self.scroll_up(),
            KeyCode::Left | KeyCode::Char('h') => {
                if self.selected_tab == 2 {
                    self.blast_column = 0;
                    self.blast_selected = 0;
                }
            }
            KeyCode::Right | KeyCode::Char('l') => {
                if self.selected_tab == 2 {
                    self.blast_column = 1;
                    self.blast_selected = 0;
                }
            }
            KeyCode::Enter => {
                // In Analytics tab, focus on the selected finding's file/symbol
                if self.selected_tab == 5 {
                    if let Some(report) = &self.analytics_report_data {
                        let finding = match self.analytics_tab_selected {
                            0 => report["static_unreferenced"]["verified_candidates"]
                                .as_array()
                                .and_then(|a| a.get(self.analytics_findings_selected)),
                            1 => report["static_unreferenced"]["unknown_candidates"]
                                .as_array()
                                .and_then(|a| a.get(self.analytics_findings_selected)),
                            2 => report["runtime_unobserved"]["unobserved_candidates"]
                                .as_array()
                                .and_then(|a| a.get(self.analytics_findings_selected)),
                            3 => report["git_evolution"]["semantic_git_risk"]["verified_findings"]
                                .as_array()
                                .and_then(|a| a.get(self.analytics_findings_selected)),
                            _ => None,
                        };
                        if let Some(f) = finding {
                            let file_path = f["file_path"].as_str().unwrap_or("");
                            let line = f["line"].as_u64().unwrap_or(0);
                            let symbol = f["qualified_name"].as_str().unwrap_or("");
                            self.freshness = format!("FOCUS: {}:{}:{}", file_path, line, symbol);
                            // In a real implementation, this would open the file in an editor
                            // For now, we just show the focus target
                        }
                    }
                }
            }
            _ => {}
        }
    }

    pub fn on_mouse(&mut self, mouse: MouseEvent) {
        match mouse.kind {
            MouseEventKind::ScrollDown => self.scroll_down(),
            MouseEventKind::ScrollUp => self.scroll_up(),
            MouseEventKind::Down(MouseButton::Left) => {
                let row = mouse.row;
                let col = mouse.column;

                // Click on Header Tabs (Rows 3-5)
                if (3..=5).contains(&row) {
                    if col < 17 {
                        self.selected_tab = 0;
                    } else if col < 44 {
                        self.selected_tab = 1;
                    } else if col < 65 {
                        self.selected_tab = 2;
                    } else if col < 84 {
                        self.selected_tab = 3;
                    } else if col < 104 {
                        self.selected_tab = 4;
                    } else {
                        // Analytics tab zone (was unreachable: else mapped to 4).
                        self.selected_tab = 5;
                    }
                }
                // Click on List rows in Tab 1 (Invariants)
                else if self.selected_tab == 1 && row >= 7 && col <= 50 {
                    let clicked = (row - 7) as usize;
                    if clicked < self.findings.len() {
                        self.findings_selected = clicked;
                    }
                }
                // Click on Seed Search Bar in Tab 2 (Blast Radius)
                else if self.selected_tab == 2 && (6..=8).contains(&row) {
                    self.search_active = true;
                    self.input_buffer.clear();
                }
                // Click on Columns in Tab 2 (Blast Radius) - row 10 onwards
                else if self.selected_tab == 2 && row >= 10 {
                    let clicked = (row - 10) as usize;
                    if col < 60 {
                        self.blast_column = 0;
                        if clicked < self.likely_affected.len() {
                            self.blast_selected = clicked;
                        }
                    } else {
                        self.blast_column = 1;
                        if clicked < self.possibly_affected.len() {
                            self.blast_selected = clicked;
                        }
                    }
                }
                // Click on List rows in Tab 3 (Trajectory)
                else if self.selected_tab == 3 && row >= 7 && col <= 50 {
                    let clicked = (row - 7) as usize;
                    if clicked < self.runs.len() {
                        self.runs_selected = clicked;
                    }
                }
                // Click on Analytics Tab (Tab 5) - Sub-tabs. Layout: header
                // rows 0-2, tab bar 3-5, content from row 6; the subtab strip
                // is the first content row block (rows 6-8). Rows 3-5 here
                // were shadowed by the header-tabs branch above, making this
                // branch unreachable (found by coverage-gap tests, 2026-12-13).
                else if self.selected_tab == 5 && (6..=8).contains(&row) {
                    if col < 15 {
                        self.analytics_tab_selected = 0;
                    } else if col < 30 {
                        self.analytics_tab_selected = 1;
                    } else if col < 45 {
                        self.analytics_tab_selected = 2;
                    } else {
                        self.analytics_tab_selected = 3;
                    }
                    self.analytics_findings_selected = 0;
                }
                // Click on Findings List in Analytics Tab. Findings block
                // starts after the 3-row subtab strip: title at row 9,
                // first item at row 10.
                else if self.selected_tab == 5 && row >= 10 {
                    let clicked = (row - 10) as usize;
                    if let Some(report) = &self.analytics_report_data {
                        let max_idx = match self.analytics_tab_selected {
                            0 => report["static_unreferenced"]["verified_candidates"]
                                .as_array()
                                .map(|a| a.len())
                                .unwrap_or(0),
                            1 => report["static_unreferenced"]["unknown_candidates"]
                                .as_array()
                                .map(|a| a.len())
                                .unwrap_or(0),
                            2 => report["runtime_unobserved"]["unobserved_candidates"]
                                .as_array()
                                .map(|a| a.len())
                                .unwrap_or(0),
                            3 => report["git_evolution"]["semantic_git_risk"]["verified_findings"]
                                .as_array()
                                .map(|a| a.len())
                                .unwrap_or(0),
                            _ => 0,
                        };
                        if max_idx > 0 && clicked < max_idx {
                            self.analytics_findings_selected = clicked;
                        }
                    }
                }
            }
            _ => {} // All other mouse movements/drags/up events consumed cleanly
        }
    }

    fn scroll_down(&mut self) {
        match self.selected_tab {
            1 => {
                if !self.findings.is_empty() {
                    self.findings_selected = (self.findings_selected + 1) % self.findings.len();
                }
            }
            2 => {
                let len = if self.blast_column == 0 {
                    self.likely_affected.len()
                } else {
                    self.possibly_affected.len()
                };
                if len > 0 {
                    self.blast_selected = (self.blast_selected + 1) % len;
                }
            }
            3 => {
                if !self.runs.is_empty() {
                    self.runs_selected = (self.runs_selected + 1) % self.runs.len();
                }
            }
            _ => {}
        }
    }

    fn scroll_up(&mut self) {
        match self.selected_tab {
            1 => {
                if !self.findings.is_empty() {
                    self.findings_selected = if self.findings_selected == 0 {
                        self.findings.len() - 1
                    } else {
                        self.findings_selected - 1
                    };
                }
            }
            2 => {
                let len = if self.blast_column == 0 {
                    self.likely_affected.len()
                } else {
                    self.possibly_affected.len()
                };
                if len > 0 {
                    self.blast_selected = if self.blast_selected == 0 {
                        len - 1
                    } else {
                        self.blast_selected - 1
                    };
                }
            }
            3 => {
                if !self.runs.is_empty() {
                    self.runs_selected = if self.runs_selected == 0 {
                        self.runs.len() - 1
                    } else {
                        self.runs_selected - 1
                    };
                }
            }
            _ => {}
        }
    }
}

pub fn run_tui(cli: &Cli) -> Result<i32, CliError> {
    enable_raw_mode().map_err(|e| CliError::Analysis(e.to_string()))?;

    let mut stdout = io::stdout();
    let _ = execute!(stdout, EnterAlternateScreen, EnableMouseCapture);
    let _cleanup = TerminalCleanup;

    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend).map_err(|e| CliError::Analysis(e.to_string()))?;

    let mut app = TuiApp::new(cli.repo_root.clone());

    // Frame 1 renders IMMEDIATELY (0ms latency, zero black screen)
    terminal
        .draw(|f| ui(f, &mut app))
        .map_err(|e| CliError::Analysis(e.to_string()))?;

    // The daemon is the ONLY source of truth. No local analysis engine in TUI.
    // If daemon is unavailable, show UNAVAILABLE - never fall back to local analysis.
    if !app.sync_from_daemon() {
        return Err(CliError::Analysis(
            "daemon unavailable; TUI requires the authenticated daemon. Run 'autopsy-daemon' in a separate terminal.".to_string(),
        ));
    }

    // Re-draw with updated live workspace state
    terminal
        .draw(|f| ui(f, &mut app))
        .map_err(|e| CliError::Analysis(e.to_string()))?;

    // 50ms input polling remains responsive; daemon synchronization is
    // cursor-based and cheap, so replay is visible without rebuilding a
    // second repository graph in the TUI.
    let mut next_event = || {
        if event::poll(Duration::from_millis(50)).map_err(|e| CliError::Analysis(e.to_string()))? {
            Ok(Some(
                event::read().map_err(|e| CliError::Analysis(e.to_string()))?,
            ))
        } else {
            Ok(None)
        }
    };
    run_tui_loop(&mut terminal, &mut app, &mut next_event)
}

/// The TUI event loop, parameterised over backend and event source so it
/// is testable headlessly (TestBackend + scripted events). Production
/// passes the crossterm terminal and a 50ms poll/read closure.
fn run_tui_loop<B: ratatui::backend::Backend>(
    terminal: &mut Terminal<B>,
    app: &mut TuiApp,
    next_event: &mut dyn FnMut() -> Result<Option<Event>, CliError>,
) -> Result<i32, CliError> {
    loop {
        terminal
            .draw(|f| ui(f, app))
            .map_err(|e| CliError::Analysis(e.to_string()))?;

        match next_event()? {
            Some(Event::Key(key)) => {
                if key.kind == KeyEventKind::Press {
                    app.on_key(key.code);
                }
            }
            Some(Event::Mouse(mouse)) => app.on_mouse(mouse),
            _ => {}
        }

        if !app.sync_from_daemon() {
            // Daemon disconnected - state shows UNAVAILABLE, no local rebuild
            // Press 'r' to force a daemon reconnection attempt
        }

        if app.should_quit {
            break;
        }
    }

    Ok(EXIT_PASS)
}

fn ui(f: &mut Frame, app: &mut TuiApp) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // Header
            Constraint::Length(3), // Tabs
            Constraint::Min(10),   // Content
            Constraint::Length(3), // Footer / Status
        ])
        .split(f.area());

    // 1. Header with brand badges and status pill
    let header_text = vec![Line::from(vec![
        Span::styled(
            " ⬢ SYNEVID ",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "CODE AUTOPSY ENGINE ",
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("│ ", Style::default().fg(Color::DarkGray)),
        Span::styled("Snapshot: ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            &app.snapshot_id[..12.min(app.snapshot_id.len())],
            Style::default().fg(Color::Green),
        ),
        Span::styled(" │ ", Style::default().fg(Color::DarkGray)),
        Span::styled("Coverage: ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            &app.coverage_state,
            Style::default()
                .fg(Color::Rgb(16, 185, 129))
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" │ ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            format!("Symbols: {} │ Edges: {}", app.symbol_count, app.edge_count),
            Style::default().fg(Color::Cyan),
        ),
    ])];

    let header = Paragraph::new(header_text).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Rgb(71, 85, 105))),
    );
    f.render_widget(header, chunks[0]);

    // 2. Interactive Styled Tabs
    let tab_titles: Vec<Line<'static>> = vec![
        Line::from(if app.selected_tab == 0 {
            "● [1] OVERVIEW"
        } else {
            "○ [1] Overview"
        }),
        Line::from(if app.selected_tab == 1 {
            "● [2] INVARIANTS (VERIFY)"
        } else {
            "○ [2] Invariants (Verify)"
        }),
        Line::from(if app.selected_tab == 2 {
            "● [3] BLAST RADIUS"
        } else {
            "○ [3] Blast Radius"
        }),
        Line::from(if app.selected_tab == 3 {
            "● [4] TRAJECTORY"
        } else {
            "○ [4] Trajectory"
        }),
        Line::from(if app.selected_tab == 4 {
            "● [5] SHORTCUTS"
        } else {
            "○ [5] Shortcuts"
        }),
        Line::from(if app.selected_tab == 5 {
            "● [6] ANALYTICS"
        } else {
            "○ [6] Analytics"
        }),
    ];

    let tabs = Tabs::new(tab_titles)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(Color::Rgb(71, 85, 105))),
        )
        .divider(Span::styled(
            " │ ",
            Style::default().fg(Color::Rgb(71, 85, 105)),
        ))
        .highlight_style(
            Style::default()
                .fg(Color::Rgb(245, 158, 11))
                .add_modifier(Modifier::BOLD),
        )
        .select(app.selected_tab);
    f.render_widget(tabs, chunks[1]);

    // 3. Tab Contents
    match app.selected_tab {
        0 => render_overview(f, app, chunks[2]),
        1 => render_verify(f, app, chunks[2]),
        2 => render_blast(f, app, chunks[2]),
        3 => render_trajectory(f, app, chunks[2]),
        4 => render_help(f, chunks[2]),
        5 => render_analytics(f, app, chunks[2]),
        _ => render_help(f, chunks[2]),
    }

    // 4. Footer & Shortcut Bar
    let footer_text = if app.search_active {
        Line::from(vec![
            Span::styled(
                " 🔍 SEARCH SEED: ",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                &app.input_buffer,
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                " █  [Enter: Submit │ Esc: Cancel]",
                Style::default().fg(Color::DarkGray),
            ),
        ])
    } else {
        Line::from(vec![
            Span::styled(" [Tab/Click]", Style::default().fg(Color::Cyan)),
            Span::raw(" Tabs  │ "),
            Span::styled(" [↑/↓/Scroll]", Style::default().fg(Color::Cyan)),
            Span::raw(" Navigate  │ "),
            Span::styled(" [←/→]", Style::default().fg(Color::Cyan)),
            Span::raw(" Column  │ "),
            Span::styled(" [/]", Style::default().fg(Color::Yellow)),
            Span::raw(" Search Seed  │ "),
            Span::styled(" [r]", Style::default().fg(Color::Green)),
            Span::raw(" Refresh  │ "),
            Span::styled(" [a]", Style::default().fg(Color::Magenta)),
            Span::raw(" Analytics report  â”‚ "),
            Span::styled(" [q/Esc]", Style::default().fg(Color::Red)),
            Span::raw(" Quit"),
        ])
    };

    let footer = Paragraph::new(footer_text).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Rgb(71, 85, 105))),
    );
    f.render_widget(footer, chunks[3]);
}

fn render_overview(f: &mut Frame, app: &TuiApp, area: Rect) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(8), Constraint::Min(5)])
        .split(area);

    let top_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(40),
            Constraint::Percentage(30),
            Constraint::Percentage(30),
        ])
        .split(rows[0]);

    // Active Workspace Card
    let info_text = vec![
        Line::from(vec![
            Span::styled("Directory : ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                app.repo_root.display().to_string(),
                Style::default().fg(Color::White),
            ),
        ]),
        Line::from(vec![
            Span::styled("Snapshot  : ", Style::default().fg(Color::DarkGray)),
            Span::styled(&app.snapshot_id, Style::default().fg(Color::Green)),
        ]),
        Line::from(vec![
            Span::styled("Version   : ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                format!("v{} (MSRV 1.90+)", ANALYZER_VERSION),
                Style::default().fg(Color::Cyan),
            ),
        ]),
        Line::from(vec![
            Span::styled("Engine    : ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                "Deterministic / Zero-LLM",
                Style::default().fg(Color::White),
            ),
        ]),
        Line::from(vec![
            Span::styled("Sync      : ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                if app.daemon_connected {
                    format!("daemon / {} / seq {}", app.freshness, app.last_event_seq)
                } else {
                    app.freshness.clone()
                },
                Style::default().fg(if app.daemon_connected {
                    Color::Green
                } else {
                    Color::Yellow
                }),
            ),
        ]),
    ];
    let info_card = Paragraph::new(info_text).block(
        Block::default()
            .title(" Workspace Telemetry ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Rgb(71, 85, 105))),
    );
    f.render_widget(info_card, top_cols[0]);

    // Coverage Telemetry Card (Dark mode, high contrast, readable)
    let coverage_text = vec![
        Line::from(vec![
            Span::styled("Status   : ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                &app.coverage_state,
                Style::default()
                    .fg(Color::Rgb(16, 185, 129))
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::styled("Coverage : ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                "reported by daemon/indexer; percentage not inferred",
                Style::default()
                    .fg(Color::Rgb(16, 185, 129))
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "[████████████████████]",
                Style::default().fg(Color::Rgb(16, 185, 129)),
            ),
        ]),
        Line::from(vec![
            Span::styled("Gaps     : ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                if app.coverage_state.eq_ignore_ascii_case("verified") {
                    "none reported within analyzed scope"
                } else {
                    "unknown or dynamic behavior remains"
                },
                Style::default().fg(Color::White),
            ),
        ]),
    ];
    let coverage_card = Paragraph::new(coverage_text).block(
        Block::default()
            .title(" Semantic Coverage (Honest) ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Rgb(16, 185, 129))),
    );
    f.render_widget(coverage_card, top_cols[1]);

    // Metrics Card
    let metrics_text = vec![
        Line::from(vec![
            Span::styled("Symbols  : ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                format!("{} nodes", app.symbol_count),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled("Edges    : ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                format!("{} dependencies", app.edge_count),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::styled("Hashing  : ", Style::default().fg(Color::DarkGray)),
            Span::styled("Deterministic BLAKE3", Style::default().fg(Color::Green)),
        ]),
    ];
    let metrics_card = Paragraph::new(metrics_text).block(
        Block::default()
            .title(" Multigraph Stats ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Rgb(71, 85, 105))),
    );
    f.render_widget(metrics_card, top_cols[2]);

    // Architecture Guarantees
    let arch_text = vec![
        Line::from(vec![
            Span::styled(
                " • Zero-LLM Invariant : ",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(
                "Core crates execute 100% deterministic code. Zero probabilistic Hallucinations.",
            ),
        ]),
        Line::from(vec![
            Span::styled(
                " • Honest Coverage    : ",
                Style::default()
                    .fg(Color::Green)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(
                "Unsupported or dynamic constructs emit Partial/Unknown. Never converts UNKNOWN into PASS.",
            ),
        ]),
        Line::from(vec![
            Span::styled(
                " • Two-Tier Traversal : ",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(
                "Isolates 94% noise into Possibly Affected (< Resolved) via bottleneck widest-path traversal.",
            ),
        ]),
        Line::from(vec![
            Span::styled(
                " • Sandboxing Rules   : ",
                Style::default()
                    .fg(Color::Magenta)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(
                "Zero sub-process execution, zero outbound network sockets, strictly read-only analysis.",
            ),
        ]),
    ];
    let arch_card = Paragraph::new(arch_text).block(
        Block::default()
            .title(" Architecture Guarantees (AGENTS.md) ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Rgb(71, 85, 105))),
    );
    f.render_widget(arch_card, rows[1]);
}

fn render_verify(f: &mut Frame, app: &TuiApp, area: Rect) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(45), Constraint::Percentage(55)])
        .split(area);

    let items: Vec<ListItem> = app
        .findings
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let is_selected = i == app.findings_selected;
            let status_badge = if item.status == "PASS" {
                Span::styled(
                    "[✔ PASS] ",
                    Style::default()
                        .fg(Color::Rgb(16, 185, 129))
                        .add_modifier(Modifier::BOLD),
                )
            } else if item.status == "FAIL" {
                Span::styled(
                    "[✖ FAIL] ",
                    Style::default()
                        .fg(Color::Rgb(244, 63, 94))
                        .add_modifier(Modifier::BOLD),
                )
            } else {
                Span::styled(
                    "[? UNKNOWN] ",
                    Style::default()
                        .fg(Color::Rgb(245, 158, 11))
                        .add_modifier(Modifier::BOLD),
                )
            };

            let name_style = if is_selected {
                Style::default()
                    .fg(Color::Rgb(245, 158, 11))
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::White)
            };

            ListItem::new(Line::from(vec![
                status_badge,
                Span::raw(" "),
                Span::styled(
                    if is_selected { "▶ " } else { "  " },
                    Style::default().fg(Color::Yellow),
                ),
                Span::styled(&item.rule_id, name_style),
            ]))
        })
        .collect();

    let list = List::new(items).block(
        Block::default()
            .title(format!(" Invariant Rules [{}] ", app.findings.len()))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Cyan)),
    );
    f.render_widget(list, cols[0]);

    let details_text = if let Some(selected) = app.findings.get(app.findings_selected) {
        vec![
            Line::from(vec![
                Span::styled("Rule ID    : ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    &selected.rule_id,
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(vec![
                Span::styled("Status     : ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    &selected.status,
                    Style::default()
                        .fg(if selected.status == "PASS" {
                            Color::Green
                        } else {
                            Color::Red
                        })
                        .add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(vec![
                Span::styled("Severity   : ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    &selected.severity,
                    Style::default().fg(Color::Rgb(245, 158, 11)),
                ),
            ]),
            Line::from(vec![
                Span::styled("Scope Loc  : ", Style::default().fg(Color::DarkGray)),
                Span::styled(&selected.location, Style::default().fg(Color::White)),
            ]),
            Line::from(""),
            Line::from(vec![
                Span::styled("Message    : ", Style::default().fg(Color::DarkGray)),
                Span::styled(&selected.message, Style::default().fg(Color::LightCyan)),
            ]),
            Line::from(""),
            Line::from(vec![Span::styled(
                "Deterministic Repair Advice:",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            )]),
            Line::from(vec![
                Span::styled("Action     : ", Style::default().fg(Color::DarkGray)),
                Span::styled(&selected.repair_action, Style::default().fg(Color::Green)),
            ]),
        ]
    } else {
        vec![Line::from("No rule selected.")]
    };

    let details = Paragraph::new(details_text).block(
        Block::default()
            .title(" Invariant Rule Inspector ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Rgb(71, 85, 105))),
    );
    f.render_widget(details, cols[1]);
}

fn render_blast(f: &mut Frame, app: &TuiApp, area: Rect) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(6),
            Constraint::Length(5),
        ])
        .split(area);

    // Search Box
    let search_bar = Paragraph::new(Line::from(vec![
        Span::styled(
            " 🔍 SEED: ",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            &app.impact_seed,
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "  [Click or press / to edit seed]",
            Style::default().fg(Color::DarkGray),
        ),
    ]))
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Rgb(71, 85, 105))),
    );
    f.render_widget(search_bar, rows[0]);

    // Two-Tier Columns
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(rows[1]);

    // Tier 1: Likely Affected
    let likely_items: Vec<ListItem> = app
        .likely_affected
        .iter()
        .enumerate()
        .map(|(i, (sym, hops))| {
            let is_sel = app.blast_column == 0 && i == app.blast_selected;
            ListItem::new(Line::from(vec![
                Span::styled(
                    if is_sel {
                        "▶ [PROVEN] "
                    } else {
                        "  [PROVEN] "
                    },
                    Style::default()
                        .fg(Color::Rgb(16, 185, 129))
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("[{} hop] ", hops),
                    Style::default().fg(Color::DarkGray),
                ),
                Span::styled(
                    sym,
                    if is_sel {
                        Style::default()
                            .fg(Color::Yellow)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::White)
                    },
                ),
            ]))
        })
        .collect();

    let likely_border_style = if app.blast_column == 0 {
        Style::default()
            .fg(Color::Rgb(16, 185, 129))
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::Rgb(71, 85, 105))
    };

    let likely_box = List::new(likely_items).block(
        Block::default()
            .title(format!(
                " {}Likely Affected (Bottleneck ≥ Resolved) [{}] ",
                if app.blast_column == 0 { "● " } else { "" },
                app.likely_affected.len()
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(likely_border_style),
    );
    f.render_widget(likely_box, cols[0]);

    // Tier 2: Possibly Affected
    let possible_items: Vec<ListItem> = app
        .possibly_affected
        .iter()
        .enumerate()
        .map(|(i, (sym, hops, reason))| {
            let is_sel = app.blast_column == 1 && i == app.blast_selected;
            ListItem::new(Line::from(vec![
                Span::styled(
                    if is_sel {
                        "▶ [INFERRED] "
                    } else {
                        "  [INFERRED] "
                    },
                    Style::default()
                        .fg(Color::Rgb(245, 158, 11))
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("[{} hop] ", hops),
                    Style::default().fg(Color::DarkGray),
                ),
                Span::styled(
                    sym,
                    if is_sel {
                        Style::default()
                            .fg(Color::Yellow)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::White)
                    },
                ),
                Span::styled(
                    format!(" ({})", reason),
                    Style::default().fg(Color::DarkGray),
                ),
            ]))
        })
        .collect();

    let possible_border_style = if app.blast_column == 1 {
        Style::default()
            .fg(Color::Rgb(245, 158, 11))
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::Rgb(71, 85, 105))
    };

    let possible_box = List::new(possible_items).block(
        Block::default()
            .title(format!(
                " {}Possibly Affected (< Resolved Noise) [{}] ",
                if app.blast_column == 1 { "● " } else { "" },
                app.possibly_affected.len()
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(possible_border_style),
    );
    f.render_widget(possible_box, cols[1]);

    // Detail Panel
    let detail_lines = if app.blast_column == 0 {
        if let Some((sym, hops)) = app.likely_affected.get(app.blast_selected) {
            vec![
                Line::from(vec![
                    Span::styled("Selected Symbol : ", Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        sym,
                        Style::default()
                            .fg(Color::White)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("Confidence Tier : ", Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        "Proven Bottleneck (≥ Resolved)",
                        Style::default()
                            .fg(Color::Rgb(16, 185, 129))
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!("  │  Distance: {} hop(s)", hops),
                        Style::default().fg(Color::Cyan),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("Impact Analysis : ", Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        "High confidence static dependency. Unit & integration test suites must be executed.",
                        Style::default().fg(Color::LightCyan),
                    ),
                ]),
            ]
        } else {
            vec![Line::from("No proven symbol selected.")]
        }
    } else if let Some((sym, hops, reason)) = app.possibly_affected.get(app.blast_selected) {
        vec![
            Line::from(vec![
                Span::styled("Selected Symbol : ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    sym,
                    Style::default()
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(vec![
                Span::styled("Confidence Tier : ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    "Inferred Weakest Link (< Resolved)",
                    Style::default()
                        .fg(Color::Rgb(245, 158, 11))
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("  │  Distance: {} hop(s)", hops),
                    Style::default().fg(Color::Cyan),
                ),
            ]),
            Line::from(vec![
                Span::styled("Weakest Link    : ", Style::default().fg(Color::DarkGray)),
                Span::styled(reason, Style::default().fg(Color::Yellow)),
                Span::styled(
                    "  │  Transitive noise isolated; verify interface boundary.",
                    Style::default().fg(Color::DarkGray),
                ),
            ]),
        ]
    } else {
        vec![Line::from("No inferred symbol selected.")]
    };

    let digest = if app.impact_digest.is_empty() {
        "unavailable".to_string()
    } else {
        app.impact_digest[..12.min(app.impact_digest.len())].to_string()
    };
    let mut evidence_lines = vec![
        Line::from(vec![
            Span::styled("Result          : ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                format!("{} within analyzed scope", app.impact_verdict),
                Style::default().fg(if app.impact_verdict == "PASS" {
                    Color::Green
                } else {
                    Color::Yellow
                }),
            ),
        ]),
        Line::from(vec![
            Span::styled("Coverage        : ", Style::default().fg(Color::DarkGray)),
            Span::styled(&app.impact_coverage, Style::default().fg(Color::Cyan)),
            Span::styled(
                if app.impact_truncated {
                    "  |  truncated=true"
                } else {
                    "  |  truncated=false"
                },
                Style::default().fg(if app.impact_truncated {
                    Color::Yellow
                } else {
                    Color::DarkGray
                }),
            ),
        ]),
        Line::from(vec![
            Span::styled("Traversal       : ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                format!(
                    "{} / {} / budget {}",
                    app.impact_direction, app.impact_profile, app.impact_budget
                ),
                Style::default().fg(Color::Cyan),
            ),
        ]),
        Line::from(vec![
            Span::styled("Impact digest   : ", Style::default().fg(Color::DarkGray)),
            Span::styled(digest, Style::default().fg(Color::LightCyan)),
        ]),
        Line::from(""),
    ];
    evidence_lines.extend(detail_lines);

    let detail_widget = Paragraph::new(evidence_lines).block(
        Block::default()
            .title(" Blast Radius Provenance & Confidence Inspector ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(if app.blast_column == 0 {
                Color::Rgb(16, 185, 129)
            } else {
                Color::Rgb(245, 158, 11)
            })),
    );
    f.render_widget(detail_widget, rows[2]);
}

fn render_trajectory(f: &mut Frame, app: &TuiApp, area: Rect) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(45), Constraint::Percentage(55)])
        .split(area);

    let items: Vec<ListItem> = if app.runs.is_empty() {
        vec![ListItem::new(Line::from(Span::styled(
            "No historical runs in .autopsy/runs yet. Runs record upon `session close`.",
            Style::default().fg(Color::DarkGray),
        )))]
    } else {
        app.runs
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let is_selected = i == app.runs_selected;
                let status_badge = if r.exit_code == 0 {
                    Span::styled(
                        "[PASS 0] ",
                        Style::default()
                            .fg(Color::Rgb(16, 185, 129))
                            .add_modifier(Modifier::BOLD),
                    )
                } else {
                    Span::styled(
                        format!("[FAIL {}] ", r.exit_code),
                        Style::default()
                            .fg(Color::Rgb(244, 63, 94))
                            .add_modifier(Modifier::BOLD),
                    )
                };

                ListItem::new(Line::from(vec![
                    Span::styled(
                        if is_selected { "▶ " } else { "  " },
                        Style::default().fg(Color::Yellow),
                    ),
                    status_badge,
                    Span::styled(
                        &r.session_id[..16.min(r.session_id.len())],
                        Style::default().fg(if is_selected {
                            Color::Yellow
                        } else {
                            Color::White
                        }),
                    ),
                    Span::styled(
                        format!(" ({} steps)", r.step_count),
                        Style::default().fg(Color::DarkGray),
                    ),
                ]))
            })
            .collect()
    };

    let runs_list = List::new(items).block(
        Block::default()
            .title(format!(" Forensic Agent Runs [{}] ", app.runs.len()))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Cyan)),
    );
    f.render_widget(runs_list, cols[0]);

    let details_text = if let Some(selected) = app.runs.get(app.runs_selected) {
        vec![
            Line::from(vec![
                Span::styled("Session ID   : ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    &selected.session_id,
                    Style::default()
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(vec![
                Span::styled("Exit Code    : ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    selected.exit_code.to_string(),
                    Style::default().fg(if selected.exit_code == 0 {
                        Color::Green
                    } else {
                        Color::Red
                    }),
                ),
            ]),
            Line::from(vec![
                Span::styled("Report Digest: ", Style::default().fg(Color::DarkGray)),
                Span::styled(&selected.digest, Style::default().fg(Color::Cyan)),
            ]),
            Line::from(vec![
                Span::styled("Step Count   : ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    selected.step_count.to_string(),
                    Style::default().fg(Color::Yellow),
                ),
            ]),
            Line::from(""),
            Line::from(vec![Span::styled(
                "Next Agent Guidance (Forensic Handoff):",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            )]),
            Line::from(vec![Span::styled(
                &selected.guidance,
                Style::default().fg(Color::LightCyan),
            )]),
        ]
    } else {
        vec![Line::from("Select a forensic run from the list.")]
    };

    let details = Paragraph::new(details_text).block(
        Block::default()
            .title(" Forensic Run Details ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Rgb(71, 85, 105))),
    );
    f.render_widget(details, cols[1]);
}

fn render_analytics(f: &mut Frame, app: &TuiApp, area: Rect) {
    let report_data = app.analytics_report_data.as_ref();

    let (left_area, right_area) = {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(area);
        (cols[0], cols[1])
    };

    // Left panel: Findings list with sub-tabs
    let sub_tabs = ["Verified", "Unknown", "Runtime", "Git Risk"];
    let sub_tab_titles: Vec<Line> = sub_tabs
        .iter()
        .enumerate()
        .map(|(i, title)| {
            Line::from(if app.analytics_tab_selected == i {
                format!("● [{}] {}", i + 1, title)
            } else {
                format!("○ [{}] {}", i + 1, title)
            })
        })
        .collect();

    let sub_tabs_widget = Tabs::new(sub_tab_titles)
        .block(
            Block::default()
                .title(" Analytics Findings ")
                .borders(Borders::ALL),
        )
        .select(app.analytics_tab_selected);

    let left_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(0)])
        .split(left_area);

    f.render_widget(sub_tabs_widget, left_chunks[0]);

    // Render findings list based on selected sub-tab
    let findings_list = match (app.analytics_tab_selected, report_data) {
        (0, Some(report)) => render_static_verified_list(report),
        (1, Some(report)) => render_static_unknown_list(report),
        (2, Some(report)) => render_runtime_unobserved_list(report),
        (3, Some(report)) => render_git_risk_list(report),
        _ => vec![ListItem::new(Line::from(Span::styled(
            "No analytics report loaded. Press 'a' to fetch.",
            Style::default().fg(Color::DarkGray),
        )))],
    };

    let mut findings_state = ListState::default();
    findings_state.select(Some(app.analytics_findings_selected));
    let findings_widget = List::new(findings_list)
        .block(
            Block::default()
                .title(" Findings ")
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(Color::Cyan)),
        )
        .highlight_style(
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        );
    f.render_stateful_widget(findings_widget, left_chunks[1], &mut findings_state);

    // Right panel: Evidence drill-down detail
    let detail_text = match (
        app.analytics_tab_selected,
        report_data,
        app.analytics_findings_selected,
    ) {
        (0, Some(report), idx) => {
            render_finding_detail(report, "static_unreferenced", "verified_candidates", idx)
        }
        (1, Some(report), idx) => {
            render_finding_detail(report, "static_unreferenced", "unknown_candidates", idx)
        }
        (2, Some(report), idx) => {
            render_finding_detail(report, "runtime_unobserved", "unobserved_candidates", idx)
        }
        (3, Some(report), idx) => {
            render_finding_detail(report, "git_evolution", "semantic_git_risk", idx)
        }
        _ => vec![Line::from("Select a finding to view evidence details.")],
    };

    // Check if report is unavailable
    let is_unavailable =
        app.analytics_report_status == "UNAVAILABLE" || app.analytics_report_status == "ERROR";
    let detail_title = if is_unavailable {
        " Evidence Detail (UNAVAILABLE) "
    } else {
        " Evidence Detail "
    };
    let detail_border_color = if is_unavailable {
        Color::Rgb(244, 63, 94)
    } else {
        Color::Rgb(71, 85, 105)
    };

    let detail_widget = Paragraph::new(detail_text)
        .block(
            Block::default()
                .title(detail_title)
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(detail_border_color)),
        )
        .wrap(Wrap { trim: true });
    f.render_widget(detail_widget, right_area);
}

fn render_static_verified_list(report: &Value) -> Vec<ListItem<'_>> {
    if let Some(candidates) = report["static_unreferenced"]["verified_candidates"].as_array() {
        candidates
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let name = c["qualified_name"].as_str().unwrap_or("UNKNOWN");
                let state = c["finding_state"].as_str().unwrap_or("UNKNOWN");
                let file = c["file_path"].as_str().unwrap_or("UNKNOWN");
                let line = c["line"].as_u64().unwrap_or(0);
                let color = match state {
                    "verified" => Color::Green,
                    "candidate" => Color::Yellow,
                    "fail" => Color::Red,
                    "warn" => Color::Rgb(245, 158, 11),
                    _ => Color::White,
                };
                ListItem::new(Line::from(vec![
                    Span::styled(
                        format!("{:3}. ", i + 1),
                        Style::default().fg(Color::DarkGray),
                    ),
                    Span::styled(
                        name,
                        Style::default().fg(color).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!(" ({}:{})", file, line),
                        Style::default().fg(Color::DarkGray),
                    ),
                    Span::styled(
                        format!(" [{}]", state.to_uppercase()),
                        Style::default().fg(color),
                    ),
                ]))
            })
            .collect()
    } else {
        vec![ListItem::new(Line::from(Span::styled(
            "No verified candidates",
            Style::default().fg(Color::DarkGray),
        )))]
    }
}

fn render_static_unknown_list(report: &Value) -> Vec<ListItem<'_>> {
    if let Some(candidates) = report["static_unreferenced"]["unknown_candidates"].as_array() {
        candidates
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let name = c["qualified_name"].as_str().unwrap_or("UNKNOWN");
                let state = c["finding_state"].as_str().unwrap_or("UNKNOWN");
                let file = c["file_path"].as_str().unwrap_or("UNKNOWN");
                let line = c["line"].as_u64().unwrap_or(0);
                ListItem::new(Line::from(vec![
                    Span::styled(
                        format!("{:3}. ", i + 1),
                        Style::default().fg(Color::DarkGray),
                    ),
                    Span::styled(
                        name,
                        Style::default()
                            .fg(Color::Rgb(244, 63, 94))
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!(" ({}:{})", file, line),
                        Style::default().fg(Color::DarkGray),
                    ),
                    Span::styled(
                        format!(" [{}]", state.to_uppercase()),
                        Style::default().fg(Color::Rgb(244, 63, 94)),
                    ),
                ]))
            })
            .collect()
    } else {
        vec![ListItem::new(Line::from(Span::styled(
            "No unknown candidates",
            Style::default().fg(Color::DarkGray),
        )))]
    }
}

fn render_runtime_unobserved_list(report: &Value) -> Vec<ListItem<'_>> {
    let status = report["runtime_unobserved"]["status"]
        .as_str()
        .unwrap_or("UNKNOWN");
    let windows = report["runtime_unobserved"]["windows_analyzed"]
        .as_u64()
        .unwrap_or(0);
    let mut items = vec![
        ListItem::new(Line::from(vec![
            Span::styled("Status: ", Style::default().fg(Color::DarkGray)),
            Span::styled(status, Style::default().fg(Color::Yellow)),
        ])),
        ListItem::new(Line::from(vec![
            Span::styled("Windows Analyzed: ", Style::default().fg(Color::DarkGray)),
            Span::styled(windows.to_string(), Style::default().fg(Color::White)),
        ])),
    ];
    if let Some(candidates) = report["runtime_unobserved"]["unobserved_candidates"].as_array() {
        for (i, c) in candidates.iter().enumerate() {
            let name = c["qualified_name"].as_str().unwrap_or("UNKNOWN");
            let file = c["file_path"].as_str().unwrap_or("UNKNOWN");
            let line = c["line"].as_u64().unwrap_or(0);
            items.push(ListItem::new(Line::from(vec![
                Span::styled(
                    format!("{:3}. ", i + 1),
                    Style::default().fg(Color::DarkGray),
                ),
                Span::styled(
                    name,
                    Style::default()
                        .fg(Color::Rgb(245, 158, 11))
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!(" ({}:{})", file, line),
                    Style::default().fg(Color::DarkGray),
                ),
            ])));
        }
    }
    items
}

fn render_git_risk_list(report: &Value) -> Vec<ListItem<'_>> {
    let status = report["git_evolution"]["semantic_git_risk"]["status"]
        .as_str()
        .unwrap_or("UNKNOWN");
    let score = report["git_evolution"]["semantic_git_risk"]["risk_score"]
        .as_f64()
        .unwrap_or(0.0);
    let mut items = vec![
        ListItem::new(Line::from(vec![
            Span::styled("Semantic Git Risk: ", Style::default().fg(Color::DarkGray)),
            Span::styled(status, Style::default().fg(Color::Yellow)),
        ])),
        ListItem::new(Line::from(vec![
            Span::styled("Risk Score: ", Style::default().fg(Color::DarkGray)),
            Span::styled(format!("{:.2}", score), Style::default().fg(Color::White)),
        ])),
    ];
    if let Some(findings) =
        report["git_evolution"]["semantic_git_risk"]["verified_findings"].as_array()
    {
        for (i, f) in findings.iter().enumerate() {
            let file = f["file_path"].as_str().unwrap_or("UNKNOWN");
            let commit = f["commit_short"].as_str().unwrap_or("UNKNOWN");
            let state = f["finding_state"].as_str().unwrap_or("UNKNOWN");
            items.push(ListItem::new(Line::from(vec![
                Span::styled(
                    format!("{:3}. ", i + 1),
                    Style::default().fg(Color::DarkGray),
                ),
                Span::styled(commit, Style::default().fg(Color::Cyan)),
                Span::styled(" ", Style::default()),
                Span::styled(
                    file,
                    Style::default()
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(format!(" [{}]", state), Style::default().fg(Color::Yellow)),
            ])));
        }
    }
    items
}

fn render_finding_detail<'a>(
    report: &'a Value,
    section: &'a str,
    subsection: &'a str,
    idx: usize,
) -> Vec<Line<'a>> {
    if let Some(candidates) = report[section][subsection].as_array() {
        if let Some(candidate) = candidates.get(idx) {
            let mut lines = vec![
                Line::from(vec![
                    Span::styled("Finding: ", Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        candidate["qualified_name"].as_str().unwrap_or("UNKNOWN"),
                        Style::default()
                            .fg(Color::White)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("Stable ID: ", Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        candidate["stable_id"].as_str().unwrap_or("UNKNOWN"),
                        Style::default().fg(Color::Cyan),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("File: ", Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        candidate["file_path"].as_str().unwrap_or("UNKNOWN"),
                        Style::default().fg(Color::White),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("Line: ", Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        candidate["line"].as_u64().unwrap_or(0).to_string(),
                        Style::default().fg(Color::White),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("State: ", Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        candidate["finding_state"].as_str().unwrap_or("UNKNOWN"),
                        Style::default()
                            .fg(Color::Yellow)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]),
                Line::from(""),
                Line::from(vec![Span::styled(
                    "EVIDENCE BASIS:",
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                )]),
                Line::from(vec![
                    Span::styled("Basis: ", Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        candidate["evidence"]["evidence_basis"]
                            .as_str()
                            .unwrap_or("UNKNOWN"),
                        Style::default().fg(Color::White),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("Coverage: ", Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        candidate["evidence"]["coverage_state"]
                            .as_str()
                            .unwrap_or("UNKNOWN"),
                        Style::default().fg(Color::White),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("Method: ", Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        candidate["evidence"]["analysis_method"]
                            .as_str()
                            .unwrap_or("UNKNOWN"),
                        Style::default().fg(Color::White),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("Reason: ", Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        candidate["evidence"]["reason"]
                            .as_str()
                            .unwrap_or("UNKNOWN"),
                        Style::default().fg(Color::White),
                    ),
                ]),
                Line::from(""),
            ];

            if let Some(residual) = candidate["evidence"]["residual_unknowns"].as_array() {
                if !residual.is_empty() {
                    lines.push(Line::from(vec![Span::styled(
                        "RESIDUAL UNKNOWNS:",
                        Style::default()
                            .fg(Color::Rgb(244, 63, 94))
                            .add_modifier(Modifier::BOLD),
                    )]));
                    for r in residual {
                        lines.push(Line::from(vec![
                            Span::styled("  - ", Style::default().fg(Color::DarkGray)),
                            Span::styled(
                                r.as_str().unwrap_or(""),
                                Style::default().fg(Color::Rgb(244, 63, 94)),
                            ),
                        ]));
                    }
                    lines.push(Line::from(""));
                }
            }

            if let Some(controls) = candidate["evidence"]["false_positive_controls"].as_array() {
                if !controls.is_empty() {
                    lines.push(Line::from(vec![Span::styled(
                        "FALSE-POSITIVE CONTROLS:",
                        Style::default()
                            .fg(Color::Green)
                            .add_modifier(Modifier::BOLD),
                    )]));
                    for c in controls {
                        lines.push(Line::from(vec![
                            Span::styled("  - ", Style::default().fg(Color::DarkGray)),
                            Span::styled(
                                format!("{}: ", c["category"].as_str().unwrap_or("UNKNOWN")),
                                Style::default()
                                    .fg(Color::Green)
                                    .add_modifier(Modifier::BOLD),
                            ),
                            Span::styled(
                                c["description"].as_str().unwrap_or(""),
                                Style::default().fg(Color::White),
                            ),
                        ]));
                    }
                }
            }

            lines
        } else {
            vec![Line::from("Invalid finding index")]
        }
    } else {
        vec![Line::from("No data available for this section")]
    }
}

fn render_help(f: &mut Frame, area: Rect) {
    let shortcuts = vec![
        Line::from(vec![Span::styled(
            "Navigation Controls",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )]),
        Line::from(""),
        Line::from(vec![
            Span::styled("  Tab / Click    : ", Style::default().fg(Color::Yellow)),
            Span::raw(
                "Switch view tabs (Overview, Invariants, Blast Radius, Trajectory, Shortcuts)",
            ),
        ]),
        Line::from(vec![
            Span::styled("  ↑ / ↓ / j / k  : ", Style::default().fg(Color::Yellow)),
            Span::raw("Navigate through list items and inspect details"),
        ]),
        Line::from(vec![
            Span::styled("  Mouse Scroll   : ", Style::default().fg(Color::Yellow)),
            Span::raw("Ultra-smooth mouse-wheel scrolling up and down across lists"),
        ]),
        Line::from(vec![
            Span::styled("  Mouse Click    : ", Style::default().fg(Color::Yellow)),
            Span::raw("Click any tab or list item directly with your mouse pointer"),
        ]),
        Line::from(vec![
            Span::styled("  / (Slash)      : ", Style::default().fg(Color::Yellow)),
            Span::raw("Activate symbol search bar to re-evaluate blast radius"),
        ]),
        Line::from(vec![
            Span::styled("  a               : ", Style::default().fg(Color::Yellow)),
            Span::raw("Fetch daemon analytics report and shared report identity"),
        ]),
        Line::from(vec![
            Span::styled("  r              : ", Style::default().fg(Color::Yellow)),
            Span::raw("Reload workspace snapshot and refresh all invariant checks"),
        ]),
        Line::from(vec![
            Span::styled("  q / Esc        : ", Style::default().fg(Color::Yellow)),
            Span::raw("Cleanly exit dashboard and restore terminal cursor"),
        ]),
    ];

    let help_card = Paragraph::new(shortcuts).block(
        Block::default()
            .title(" Interactive TUI Controls & Shortcuts ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Cyan)),
    );
    f.render_widget(help_card, area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    use std::path::PathBuf;

    fn make_test_app() -> TuiApp {
        TuiApp {
            repo_root: PathBuf::from("."),
            selected_tab: 0,
            findings: vec![
                FindingItem {
                    rule_id: "rule-1".to_string(),
                    status: "PASS".to_string(),
                    severity: "ERROR".to_string(),
                    message: "Ok".to_string(),
                    location: "src/a.ts".to_string(),
                    repair_action: "none".to_string(),
                },
                FindingItem {
                    rule_id: "rule-2".to_string(),
                    status: "FAIL".to_string(),
                    severity: "ERROR".to_string(),
                    message: "Broken".to_string(),
                    location: "src/b.ts".to_string(),
                    repair_action: "fix b".to_string(),
                },
            ],
            findings_selected: 0,
            impact_seed: "test::seed".to_string(),
            likely_affected: vec![("pkg::a".to_string(), 1), ("pkg::b".to_string(), 2)],
            possibly_affected: vec![
                ("pkg::c".to_string(), 3, "dynamic_call".to_string()),
                ("pkg::d".to_string(), 4, "untyped_import".to_string()),
            ],
            blast_column: 0,
            blast_selected: 0,
            runs: vec![
                TrajectoryRunItem {
                    session_id: "sess-1".to_string(),
                    exit_code: 0,
                    digest: "abc123".to_string(),
                    guidance: "next guidance".to_string(),
                    step_count: 3,
                },
                TrajectoryRunItem {
                    session_id: "sess-2".to_string(),
                    exit_code: 1,
                    digest: "def456".to_string(),
                    guidance: "repair needed".to_string(),
                    step_count: 5,
                },
            ],
            runs_selected: 0,
            snapshot_id: "test-snap-001".to_string(),
            coverage_state: "Verified".to_string(),
            symbol_count: 42,
            edge_count: 88,
            search_active: false,
            input_buffer: String::new(),
            should_quit: false,
            daemon_connected: false,
            repository_id: String::new(),
            last_event_seq: 0,
            freshness: "offline analysis not synchronized".to_string(),
            analytics_report_id: String::new(),
            analytics_report_status: "UNKNOWN".to_string(),
            analytics_report_data: None,
            analytics_tab_selected: 0,
            analytics_findings_selected: 0,
            impact_verdict: "UNKNOWN".to_string(),
            impact_coverage: "unknown".to_string(),
            impact_truncated: false,
            impact_digest: String::new(),
            impact_direction: "unknown".to_string(),
            impact_profile: "unknown".to_string(),
            impact_budget: 0,
            last_daemon_sync: None,
        }
    }

    #[test]
    fn test_tui_app_tab_navigation_keys() {
        let mut app = make_test_app();
        assert_eq!(app.selected_tab, 0);

        app.on_key(KeyCode::Tab);
        assert_eq!(app.selected_tab, 1);

        app.on_key(KeyCode::Tab);
        assert_eq!(app.selected_tab, 2);

        app.on_key(KeyCode::BackTab);
        assert_eq!(app.selected_tab, 1);

        app.on_key(KeyCode::Char('4'));
        assert_eq!(app.selected_tab, 3);

        app.on_key(KeyCode::Char('5'));
        assert_eq!(app.selected_tab, 4);

        app.on_key(KeyCode::Char('1'));
        assert_eq!(app.selected_tab, 0);

        app.on_key(KeyCode::Char('q'));
        assert!(app.should_quit);
    }

    #[test]
    fn test_tui_initial_state_has_no_fabricated_analysis_results() {
        let root =
            std::env::temp_dir().join(format!("synevid-tui-empty-state-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();

        let app = TuiApp::new(root.clone());
        assert!(app.impact_seed.is_empty());
        assert!(app.findings.is_empty());
        assert!(app.likely_affected.is_empty());
        assert!(app.possibly_affected.is_empty());
        assert_eq!(app.snapshot_id, "unindexed");
        assert_eq!(app.coverage_state, "Unknown");

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn test_tui_app_mouse_tab_switching() {
        let mut app = make_test_app();

        // Click Tab 0 (col 10, row 4)
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 10,
            row: 4,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.selected_tab, 0);

        // Click Tab 1 (col 25, row 4)
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 25,
            row: 4,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.selected_tab, 1);

        // Click Tab 2 (col 50, row 4)
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 50,
            row: 4,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.selected_tab, 2);

        // Click Tab 3 (col 70, row 4)
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 70,
            row: 4,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.selected_tab, 3);

        // Click Tab 4 (col 90, row 4)
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 90,
            row: 4,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.selected_tab, 4);
    }

    #[test]
    fn test_tui_app_search_buffer_input() {
        let mut app = make_test_app();

        app.on_key(KeyCode::Char('/'));
        assert!(app.search_active);
        assert!(app.input_buffer.is_empty());

        app.on_key(KeyCode::Char('a'));
        app.on_key(KeyCode::Char('b'));
        app.on_key(KeyCode::Char('c'));
        assert_eq!(app.input_buffer, "abc");

        app.on_key(KeyCode::Backspace);
        assert_eq!(app.input_buffer, "ab");

        app.on_key(KeyCode::Esc);
        assert!(!app.search_active);
        assert!(app.input_buffer.is_empty());
    }

    #[test]
    fn test_tui_app_mouse_finding_selection() {
        let mut app = make_test_app();
        app.selected_tab = 1; // Invariants tab
        assert_eq!(app.findings_selected, 0);

        // Row 7 corresponds to finding 0
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 15,
            row: 7,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.findings_selected, 0);

        // Row 8 corresponds to finding 1
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 15,
            row: 8,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.findings_selected, 1);

        // Mouse scroll down advances selection
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 15,
            row: 8,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.findings_selected, 0); // wrapped around

        // Mouse scroll up goes backwards
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: 15,
            row: 8,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.findings_selected, 1);
    }

    #[test]
    fn test_tui_app_blast_column_and_row_selection() {
        let mut app = make_test_app();
        app.selected_tab = 2; // Blast tab
        assert_eq!(app.blast_column, 0);
        assert_eq!(app.blast_selected, 0);

        // Key navigation Right switches to column 1 (Possibly Affected)
        app.on_key(KeyCode::Right);
        assert_eq!(app.blast_column, 1);

        // Key navigation Left switches back to column 0 (Likely Affected)
        app.on_key(KeyCode::Left);
        assert_eq!(app.blast_column, 0);

        // Mouse click on left column, row 11 selects item 1
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 20,
            row: 11,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.blast_column, 0);
        assert_eq!(app.blast_selected, 1);

        // Mouse click on right column, row 10 selects item 0 of column 1
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 70,
            row: 10,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.blast_column, 1);
        assert_eq!(app.blast_selected, 0);
    }

    #[test]
    fn test_tui_app_trajectory_selection() {
        let mut app = make_test_app();
        app.selected_tab = 3; // Trajectory tab
        assert_eq!(app.runs_selected, 0);

        // Row 8 corresponds to run 1
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 20,
            row: 8,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.runs_selected, 1);

        // Scroll down wraps around to 0
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 20,
            row: 8,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.runs_selected, 0);
    }

    // -- Coverage-gap tests (2026-12-13) -----------------------------------
    // Tab 5 (Analytics) was unreachable: Tab cycled %5, digits stopped at
    // '5' -> tab 4, and the mouse header else-branch mapped to 4. The
    // render_analytics/Enter/mouse-analytics code was therefore dead.

    fn analytics_fixture() -> serde_json::Value {
        serde_json::json!({
            "static_unreferenced": {
                "status": "ok",
                "verified_candidates": [
                    {"qualified_name": "pkg::verified_fn", "file_path": "src/v.ts", "line": 11, "finding_state": "verified"},
                    {"qualified_name": "pkg::verified_second", "file_path": "src/v2.ts", "line": 12, "finding_state": "candidate"}
                ],
                "unknown_candidates": [
                    {"qualified_name": "pkg::unknown_fn", "file_path": "src/u.ts", "line": 22, "finding_state": "unknown"}
                ]
            },
            "runtime_unobserved": {
                "unobserved_candidates": [
                    {"qualified_name": "pkg::runtime_fn", "file_path": "src/r.ts", "line": 33}
                ]
            },
            "git_evolution": {
                "semantic_git_risk": {
                    "verified_findings": [
                        {"qualified_name": "pkg::risky_fn", "file_path": "src/g.ts", "line": 44}
                    ]
                }
            }
        })
    }

    #[test]
    fn tab_cycle_reaches_analytics_and_wraps() {
        let mut app = make_test_app();
        for expected in [1usize, 2, 3, 4, 5] {
            app.on_key(KeyCode::Tab);
            assert_eq!(app.selected_tab, expected);
        }
        app.on_key(KeyCode::Tab);
        assert_eq!(
            app.selected_tab, 0,
            "Tab wraps from Analytics back to Overview"
        );
        app.on_key(KeyCode::BackTab);
        assert_eq!(
            app.selected_tab, 5,
            "BackTab from Overview wraps to Analytics"
        );
        app.on_key(KeyCode::Char('6'));
        assert_eq!(app.selected_tab, 5);
        app.on_key(KeyCode::Char('5'));
        assert_eq!(app.selected_tab, 4);
    }

    #[test]
    fn mouse_header_reaches_analytics_tab() {
        let mut app = make_test_app();
        let click = |app: &mut TuiApp, column: u16| {
            app.on_mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column,
                row: 4,
                modifiers: KeyModifiers::NONE,
            });
        };
        click(&mut app, 120);
        assert_eq!(app.selected_tab, 5, "far-right header zone is Analytics");
        click(&mut app, 90);
        assert_eq!(app.selected_tab, 4, "Shortcuts zone");
        click(&mut app, 10);
        assert_eq!(app.selected_tab, 0);
    }

    #[test]
    fn scroll_keys_move_selection_per_tab() {
        let mut app = make_test_app();
        // Tab 1 invariants: Down/j wraps, Up/k wraps back.
        app.selected_tab = 1;
        app.on_key(KeyCode::Down);
        assert_eq!(app.findings_selected, 1);
        app.on_key(KeyCode::Char('j'));
        assert_eq!(app.findings_selected, 0, "wraps at end");
        app.on_key(KeyCode::Up);
        assert_eq!(app.findings_selected, 1);
        app.on_key(KeyCode::Char('k'));
        assert_eq!(app.findings_selected, 0);

        // Tab 2 blast: column 1 list scrolls independently.
        app.selected_tab = 2;
        app.blast_column = 1;
        app.on_key(KeyCode::Down);
        assert_eq!(app.blast_selected, 1);
        app.on_key(KeyCode::Char('h'));
        assert_eq!(app.blast_column, 0);
        assert_eq!(app.blast_selected, 0, "Left resets blast selection");

        // Tab 3 trajectory: Down advances runs.
        app.selected_tab = 3;
        app.on_key(KeyCode::Down);
        assert_eq!(app.runs_selected, 1);

        // Tabs 0/4/5: scroll keys are no-ops (no list to scroll).
        for tab in [0usize, 4, 5] {
            app.selected_tab = tab;
            app.on_key(KeyCode::Down);
            app.on_key(KeyCode::Up);
            assert_eq!(app.selected_tab, tab);
        }
    }

    #[test]
    fn search_enter_submits_seed_and_marks_unavailable_without_daemon() {
        let mut app = make_test_app();
        app.selected_tab = 2;
        app.on_key(KeyCode::Char('/'));
        for c in "pkg::a".chars() {
            app.on_key(KeyCode::Char(c));
        }
        assert_eq!(app.input_buffer, "pkg::a");
        app.on_key(KeyCode::Enter);
        assert!(!app.search_active);
        assert_eq!(app.impact_seed, "pkg::a");
        assert!(app.input_buffer.is_empty());
        // No daemon in tests: recompute_blast marks the impact unavailable
        // instead of falling back to local analysis.
        assert_eq!(app.impact_verdict, "UNAVAILABLE");
    }

    #[test]
    fn blast_seed_bar_click_activates_search() {
        let mut app = make_test_app();
        app.selected_tab = 2;
        app.input_buffer = "stale".to_string();
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 20,
            row: 7,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.search_active);
        assert!(
            app.input_buffer.is_empty(),
            "seed bar click clears stale buffer"
        );
    }

    #[test]
    fn analytics_enter_focuses_selected_finding_per_subtab() {
        let mut app = make_test_app();
        app.selected_tab = 5;
        app.analytics_report_data = Some(analytics_fixture());
        let cases = [
            (0usize, "FOCUS: src/v.ts:11:pkg::verified_fn"),
            (1, "FOCUS: src/u.ts:22:pkg::unknown_fn"),
            (2, "FOCUS: src/r.ts:33:pkg::runtime_fn"),
            (3, "FOCUS: src/g.ts:44:pkg::risky_fn"),
        ];
        for (subtab, expected) in cases {
            app.analytics_tab_selected = subtab;
            app.analytics_findings_selected = 0;
            app.on_key(KeyCode::Enter);
            assert_eq!(app.freshness, expected, "subtab {subtab}");
        }
        // No report loaded: Enter is a no-op, freshness untouched.
        app.analytics_report_data = None;
        let before = app.freshness.clone();
        app.on_key(KeyCode::Enter);
        assert_eq!(app.freshness, before);
        // Out-of-range subtab index: also a no-op.
        app.analytics_report_data = Some(analytics_fixture());
        app.analytics_tab_selected = 99;
        app.on_key(KeyCode::Enter);
        assert_eq!(app.freshness, before);
    }

    #[test]
    fn analytics_mouse_subtabs_and_findings_selection() {
        let mut app = make_test_app();
        app.selected_tab = 5;
        app.analytics_report_data = Some(analytics_fixture());
        let click = |app: &mut TuiApp, column: u16, row: u16| {
            app.on_mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column,
                row,
                modifiers: KeyModifiers::NONE,
            });
        };
        // Subtab strip lives in the content area (rows 6-8), below the
        // header tab bar (rows 3-5) — clicks there must not switch main tabs.
        click(&mut app, 10, 6);
        assert_eq!(app.selected_tab, 5);
        assert_eq!(app.analytics_tab_selected, 0);
        click(&mut app, 20, 6);
        assert_eq!(app.analytics_tab_selected, 1);
        click(&mut app, 35, 6);
        assert_eq!(app.analytics_tab_selected, 2);
        click(&mut app, 50, 6);
        assert_eq!(app.analytics_tab_selected, 3);
        click(&mut app, 10, 6);
        assert_eq!(app.analytics_tab_selected, 0);
        // Findings list: first item at row 10, second at row 11.
        click(&mut app, 15, 11);
        assert_eq!(app.analytics_findings_selected, 1);
        // Beyond the list: selection unchanged.
        click(&mut app, 15, 99);
        assert_eq!(app.analytics_findings_selected, 1);
        // Without a report, findings clicks are inert (no panic).
        app.analytics_report_data = None;
        click(&mut app, 15, 10);
        assert_eq!(app.analytics_findings_selected, 1);
    }

    fn draw_text(app: &mut TuiApp) -> String {
        let backend = ratatui::backend::TestBackend::new(120, 40);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|f| ui(f, app)).unwrap();
        terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect::<String>()
            .replace('\0', " ")
    }

    #[test]
    fn render_every_tab_with_data_and_without() {
        let expectations: [(usize, &str); 6] = [
            (0, "Directory"),
            (1, "rule-1"),
            (2, "pkg::a"),
            (3, "sess-1"),
            (4, "SHORTCUTS"),
            (5, "pkg::verified_fn"),
        ];
        for (tab, needle) in expectations {
            let mut app = make_test_app();
            app.selected_tab = tab;
            app.analytics_report_data = Some(analytics_fixture());
            let text = draw_text(&mut app);
            assert!(text.contains("SYNEVID"), "tab {tab} header renders");
            assert!(
                text.contains(needle),
                "tab {tab} must contain {needle:?}:\n{text}"
            );
        }
        // Empty/fresh app renders every tab without panicking (loading states).
        let root =
            std::env::temp_dir().join(format!("synevid-tui-render-empty-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        for tab in 0..=5usize {
            let mut app = TuiApp::new(root.clone());
            app.selected_tab = tab;
            let text = draw_text(&mut app);
            assert!(text.contains("SYNEVID"), "empty tab {tab} renders");
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn render_analytics_subtabs_lists_and_detail() {
        let mut app = make_test_app();
        app.selected_tab = 5;
        app.analytics_report_data = Some(analytics_fixture());
        for (subtab, needle) in [
            (0usize, "pkg::verified_fn"),
            (1, "pkg::unknown_fn"),
            (2, "pkg::runtime_fn"),
            (3, "src/g.ts"), // git-risk list shows commit + file, not qualified name
        ] {
            app.analytics_tab_selected = subtab;
            app.analytics_findings_selected = 0;
            let text = draw_text(&mut app);
            assert!(text.contains(needle), "subtab {subtab} lists {needle}");
            assert!(
                text.contains("Evidence Detail"),
                "subtab {subtab} detail pane"
            );
        }
        // Unavailable report state switches the detail title.
        app.analytics_report_status = "UNAVAILABLE".to_string();
        let text = draw_text(&mut app);
        assert!(text.contains("UNAVAILABLE"), "unavailable detail title");
        // No report loaded: placeholder list, still renders.
        app.analytics_report_status = "UNKNOWN".to_string();
        app.analytics_report_data = None;
        let text = draw_text(&mut app);
        assert!(
            text.contains("No analytics report loaded"),
            "placeholder list"
        );
    }

    #[test]
    fn sync_from_daemon_without_server_reports_unavailable() {
        let root = std::env::temp_dir().join(format!("synevid-tui-sync-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let mut app = TuiApp::new(root.clone());
        assert!(!app.sync_from_daemon(), "no daemon in tests -> false");
        assert!(!app.daemon_connected);
        // Throttled second call returns the cached state instantly.
        assert!(!app.sync_from_daemon());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn load_fast_reads_runs_and_clears_fabricated_state() {
        let root = std::env::temp_dir().join(format!("synevid-tui-runs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let runs_dir = root.join(".autopsy/runs");
        fs::create_dir_all(&runs_dir).unwrap();
        fs::write(
            runs_dir.join("run1.json"),
            "{\"session_id\":\"sess-x\",\"exit_code\":2,\"report_digest\":\"abcdef0123456789\",\"steps\":[{},{}]}",
        )
        .unwrap();
        fs::write(runs_dir.join("latest.json"), "{\"session_id\":\"ignored\"}").unwrap();
        fs::write(runs_dir.join("notes.txt"), "ignored").unwrap();

        let mut app = TuiApp::new(root.clone());
        assert_eq!(
            app.runs.len(),
            1,
            "only run1.json loads; latest.json excluded"
        );
        assert_eq!(app.runs[0].session_id, "sess-x");
        assert_eq!(app.runs[0].exit_code, 2);
        assert_eq!(app.runs[0].step_count, 2);
        assert_eq!(app.runs[0].digest, "abcdef012345");

        app.findings.push(FindingItem {
            rule_id: "fabricated".to_string(),
            status: "FAIL".to_string(),
            severity: "ERROR".to_string(),
            message: "must be cleared".to_string(),
            location: "x".to_string(),
            repair_action: String::new(),
        });
        app.load_fast();
        assert!(
            app.findings.is_empty(),
            "load_fast must not invent findings"
        );
        assert_eq!(app.runs.len(), 1, "runs reload from disk");
        let _ = fs::remove_dir_all(&root);
    }

    // -- Round-2 coverage gaps (2026-12-13) --------------------------------

    #[test]
    fn search_esc_cancel_other_keys_ignored_and_backspace() {
        let mut app = make_test_app();
        app.on_key(KeyCode::Char('/'));
        for c in "abc".chars() {
            app.on_key(KeyCode::Char(c));
        }
        app.on_key(KeyCode::Backspace);
        assert_eq!(app.input_buffer, "ab");
        // Non-character keys are ignored while searching (buffer intact).
        app.on_key(KeyCode::Down);
        app.on_key(KeyCode::Tab);
        app.on_key(KeyCode::F(1));
        assert_eq!(app.input_buffer, "ab");
        assert!(app.search_active);
        // Esc cancels without touching the seed.
        let seed_before = app.impact_seed.clone();
        app.on_key(KeyCode::Esc);
        assert!(!app.search_active);
        assert!(app.input_buffer.is_empty());
        assert_eq!(app.impact_seed, seed_before);
    }

    #[test]
    fn refresh_key_and_analytics_unavailable_without_daemon() {
        // Point the daemon client at a closed port for determinism: bind a
        // listener, take its port, drop it, then run against the dead port.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let dead_port = listener.local_addr().unwrap().port().to_string();
        drop(listener);
        // SAFETY: inline tests in this binary do not read SYNEVID_DAEMON_PORT
        // concurrently in a way that changes outcomes (sync-failure is the
        // expected state everywhere here); restored immediately below.
        unsafe { std::env::set_var("SYNEVID_DAEMON_PORT", &dead_port) };

        let mut app = make_test_app();
        app.on_key(KeyCode::Char('r'));
        assert!(
            !app.daemon_connected,
            "'r' sync failure leaves offline state"
        );

        app.on_key(KeyCode::Char('a'));
        assert_eq!(app.analytics_report_status, "UNAVAILABLE");
        assert_eq!(app.freshness, "daemon analytics report unavailable");

        unsafe { std::env::remove_var("SYNEVID_DAEMON_PORT") };
    }

    #[test]
    fn column_keys_and_enter_noop_on_other_tabs() {
        let mut app = make_test_app();
        // Right/l on Blast moves to column 1 and resets selection.
        app.selected_tab = 2;
        app.blast_selected = 1;
        app.on_key(KeyCode::Right);
        assert_eq!(app.blast_column, 1);
        assert_eq!(app.blast_selected, 0);
        app.on_key(KeyCode::Char('h'));
        assert_eq!(app.blast_column, 0);
        app.on_key(KeyCode::Char('l'));
        assert_eq!(app.blast_column, 1);
        // Left/Right elsewhere are no-ops.
        app.selected_tab = 0;
        app.on_key(KeyCode::Right);
        app.on_key(KeyCode::Left);
        assert_eq!(app.selected_tab, 0);
        assert_eq!(app.blast_column, 1, "column untouched off-tab-2");
        // Enter outside Analytics is a no-op (freshness untouched).
        let before = app.freshness.clone();
        app.on_key(KeyCode::Enter);
        assert_eq!(app.freshness, before);
        app.selected_tab = 1;
        app.on_key(KeyCode::Enter);
        assert_eq!(app.freshness, before);
    }

    #[test]
    fn blast_column_mouse_clicks_and_bounds() {
        let mut app = make_test_app();
        app.selected_tab = 2;
        let click = |app: &mut TuiApp, column: u16, row: u16| {
            app.on_mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column,
                row,
                modifiers: KeyModifiers::NONE,
            });
        };
        // Likely column (col < 60), second row.
        click(&mut app, 10, 11);
        assert_eq!(app.blast_column, 0);
        assert_eq!(app.blast_selected, 1);
        // Possibly column (col >= 60).
        click(&mut app, 70, 10);
        assert_eq!(app.blast_column, 1);
        assert_eq!(app.blast_selected, 0);
        // Beyond either list: selection unchanged.
        click(&mut app, 10, 99);
        assert_eq!(app.blast_selected, 0);
        click(&mut app, 70, 99);
        assert_eq!(app.blast_selected, 0);
    }

    #[test]
    fn analytics_mouse_all_subtabs_and_bounds() {
        let mut app = make_test_app();
        app.selected_tab = 5;
        app.analytics_report_data = Some(analytics_fixture());
        let click = |app: &mut TuiApp, column: u16, row: u16| {
            app.on_mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column,
                row,
                modifiers: KeyModifiers::NONE,
            });
        };
        for (subtab, col) in [(1usize, 20u16), (2, 35), (3, 50)] {
            click(&mut app, col, 6);
            assert_eq!(app.analytics_tab_selected, subtab);
            assert_eq!(
                app.analytics_findings_selected, 0,
                "subtab switch resets selection"
            );
            // First finding row selects index 0 in every sub-tab list.
            click(&mut app, 15, 10);
            assert_eq!(app.analytics_findings_selected, 0);
            // Beyond the single-item lists: unchanged.
            click(&mut app, 15, 25);
            assert_eq!(app.analytics_findings_selected, 0);
        }
        // Out-of-range sub-tab index: findings clicks are inert.
        app.analytics_tab_selected = 99;
        click(&mut app, 15, 10);
        assert_eq!(app.analytics_findings_selected, 0);
    }

    #[test]
    fn scroll_empty_lists_and_column_zero_wrap() {
        let root =
            std::env::temp_dir().join(format!("synevid-tui-scroll-empty-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let mut app = TuiApp::new(root.clone());
        for tab in [1usize, 2, 3] {
            app.selected_tab = tab;
            app.on_key(KeyCode::Down);
            app.on_key(KeyCode::Up);
            app.on_key(KeyCode::Char('j'));
            app.on_key(KeyCode::Char('k'));
        }
        assert_eq!(app.findings_selected, 0);
        assert_eq!(app.blast_selected, 0);
        assert_eq!(app.runs_selected, 0);

        // Column 0 wrap on Blast (make_test_app likely has 2 entries).
        let mut app = make_test_app();
        app.selected_tab = 2;
        app.blast_column = 0;
        app.on_key(KeyCode::Up);
        assert_eq!(app.blast_selected, 1, "up wraps to last likely row");
        app.on_key(KeyCode::Down);
        assert_eq!(app.blast_selected, 0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn render_search_footer_invalid_tab_and_connected_overview() {
        // Search footer shows the live buffer.
        let mut app = make_test_app();
        app.search_active = true;
        app.input_buffer = "myseed".to_string();
        let text = draw_text(&mut app);
        assert!(text.contains("SEARCH SEED"), "search footer: {text}");
        assert!(text.contains("myseed"), "buffer echoed: {text}");

        // Out-of-range tab falls back to the help renderer.
        let mut app = make_test_app();
        app.selected_tab = 99;
        let text = draw_text(&mut app);
        assert!(text.contains("Navigation"), "help fallback: {text}");

        // Connected overview shows daemon sync line.
        let mut app = make_test_app();
        app.selected_tab = 0;
        app.daemon_connected = true;
        app.freshness = "replay complete".to_string();
        app.last_event_seq = 42;
        let text = draw_text(&mut app);
        assert!(text.contains("daemon / replay complete / seq 42"), "{text}");
    }

    #[test]
    fn render_verify_unknown_badge_and_fail_detail() {
        let mut app = make_test_app();
        app.findings[0].status = "UNKNOWN".to_string();
        app.selected_tab = 1;
        app.findings_selected = 1; // FAIL item selected: red status in detail
        let text = draw_text(&mut app);
        assert!(text.contains("[? UNKNOWN]"), "unknown badge: {text}");
        assert!(text.contains("FAIL"), "fail detail: {text}");
    }

    #[test]
    fn render_blast_column_one_truncated_and_no_selection() {
        let mut app = make_test_app();
        app.selected_tab = 2;
        app.blast_column = 1;
        app.impact_truncated = true;
        app.impact_digest = "abcdef0123456789".to_string();
        app.impact_verdict = "FAIL".to_string();
        // Taller backend so the provenance inspector's later lines are visible.
        let text = {
            let backend = ratatui::backend::TestBackend::new(120, 60);
            let mut terminal = ratatui::Terminal::new(backend).unwrap();
            terminal.draw(|f| ui(f, &mut app)).unwrap();
            terminal
                .backend()
                .buffer()
                .content
                .iter()
                .map(|c| c.symbol())
                .collect::<String>()
                .replace('\0', " ")
        };
        // The provenance pane is Length(5): only its first three evidence
        // lines are ever visible (later detail lines are constructed but
        // clipped by the layout) — assert on the visible prefix.
        assert!(
            text.contains("FAIL within analyzed scope"),
            "possibly detail: {text}"
        );
        assert!(text.contains("truncated=true"), "{text}");

        // Column 1 with nothing possibly-affected selected.
        let root =
            std::env::temp_dir().join(format!("synevid-tui-blast-empty-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let mut app = TuiApp::new(root.clone());
        app.selected_tab = 2;
        app.blast_column = 1;
        let text = draw_text(&mut app);
        // The "No inferred symbol selected" detail line is constructed but
        // clipped by the Length(5) pane; assert on the visible evidence.
        assert!(text.contains("Possibly Affected"), "{text}");
        assert!(text.contains("truncated=false"), "{text}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn render_trajectory_fail_run_detail() {
        let mut app = make_test_app();
        assert!(!app.runs.is_empty());
        app.runs[0].exit_code = 2;
        app.selected_tab = 3;
        let text = draw_text(&mut app);
        assert!(text.contains("[FAIL 2]"), "{text}");
    }

    #[test]
    fn render_analytics_rich_states_and_missing_lists() {
        let rich = serde_json::json!({
            "static_unreferenced": {
                "status": "ok",
                "verified_candidates": [
                    {"qualified_name": "pkg::f1", "stable_id": "id-f1", "file_path": "src/f1.ts", "line": 5, "finding_state": "fail",
                     "evidence": {"evidence_basis": "static", "coverage_state": "partial", "analysis_method": "graph", "reason": "unused",
                                  "residual_unknowns": ["r-one", "r-two"],
                                  "false_positive_controls": [{"category": "test", "description": "covered"}]}},
                    {"qualified_name": "pkg::f2", "stable_id": "id-f2", "file_path": "src/f2.ts", "line": 6, "finding_state": "warn"},
                    {"qualified_name": "pkg::f3", "stable_id": "id-f3", "file_path": "src/f3.ts", "line": 7, "finding_state": "mystery"}
                ]
            }
        });
        let mut app = make_test_app();
        app.selected_tab = 5;
        app.analytics_report_data = Some(rich);
        app.analytics_tab_selected = 0;
        app.analytics_findings_selected = 0;
        let text = draw_text(&mut app);
        assert!(
            text.contains("[FAIL]") || text.contains("FAIL"),
            "fail state row: {text}"
        );
        assert!(
            text.contains("RESIDUAL UNKNOWNS"),
            "residuals in detail: {text}"
        );
        assert!(text.contains("r-one"), "{text}");
        assert!(
            text.contains("FALSE-POSITIVE CONTROLS"),
            "controls in detail: {text}"
        );

        // Selected index past the end: invalid-index detail line.
        app.analytics_findings_selected = 99;
        let text = draw_text(&mut app);
        assert!(text.contains("Invalid finding index"), "{text}");

        // Missing candidate arrays render their empty placeholders.
        app.analytics_report_data = Some(serde_json::json!({"static_unreferenced": {}}));
        app.analytics_findings_selected = 0;
        app.analytics_tab_selected = 0;
        let text = draw_text(&mut app);
        assert!(text.contains("No verified candidates"), "{text}");
        app.analytics_tab_selected = 1;
        let text = draw_text(&mut app);
        assert!(text.contains("No unknown candidates"), "{text}");
    }

    #[test]
    fn load_runs_skips_invalid_and_reads_guidance_defaults() {
        let root = std::env::temp_dir().join(format!("synevid-tui-runs2-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let runs_dir = root.join(".autopsy/runs");
        fs::create_dir_all(&runs_dir).unwrap();
        fs::write(runs_dir.join("bad.json"), "not json{{").unwrap();
        fs::write(
            runs_dir.join("run-ok.json"),
            "{\"session_id\":\"s-ok\",\"exit_code\":3,\"report_digest\":\"abc\",\"next_agent_guidance\":\"do the thing\"}",
        )
        .unwrap();

        let app = TuiApp::new(root.clone());
        assert_eq!(app.runs.len(), 1, "invalid run file skipped");
        assert_eq!(app.runs[0].guidance, "do the thing");
        assert_eq!(
            app.runs[0].step_count, 1,
            "missing steps array defaults to 1"
        );
        assert_eq!(app.runs[0].digest, "abc");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn run_tui_loop_scripted_events_quits_on_q_press() {
        use crossterm::event::{KeyEvent, KeyEventKind as KEK};
        use std::collections::VecDeque;
        let backend = ratatui::backend::TestBackend::new(80, 24);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let root = std::env::temp_dir().join(format!("synevid-tui-loop-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let mut app = TuiApp::new(root.clone());

        let press = |code: KeyCode| {
            Some(Event::Key(KeyEvent {
                code,
                modifiers: KeyModifiers::NONE,
                kind: KEK::Press,
                state: crossterm::event::KeyEventState::NONE,
            }))
        };
        let mut script: VecDeque<Option<Event>> = VecDeque::from([
            // Key release of q must NOT quit (only Press counts).
            Some(Event::Key(KeyEvent {
                code: KeyCode::Char('q'),
                modifiers: KeyModifiers::NONE,
                kind: KEK::Release,
                state: crossterm::event::KeyEventState::NONE,
            })),
            Some(Event::Mouse(MouseEvent {
                kind: MouseEventKind::ScrollDown,
                column: 1,
                row: 1,
                modifiers: KeyModifiers::NONE,
            })),
            Some(Event::Resize(80, 24)),
            press(KeyCode::Tab),
            press(KeyCode::Char('q')),
        ]);
        let mut next_event = || Ok(script.pop_front().unwrap_or(None));
        let code = run_tui_loop(&mut terminal, &mut app, &mut next_event).expect("loop runs");
        assert_eq!(code, EXIT_PASS);
        assert!(app.should_quit);
        assert_eq!(app.selected_tab, 1, "Tab press handled before quit");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn mouse_click_bounds_digits_and_unknown_keys() {
        let mut app = make_test_app();
        let click = |app: &mut TuiApp, column: u16, row: u16| {
            app.on_mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column,
                row,
                modifiers: KeyModifiers::NONE,
            });
        };
        // Findings click beyond the list: selection unchanged.
        app.selected_tab = 1;
        app.findings_selected = 1;
        click(&mut app, 10, 99);
        assert_eq!(app.findings_selected, 1);
        // Runs click beyond the list: unchanged.
        app.selected_tab = 3;
        app.runs_selected = 1;
        click(&mut app, 10, 99);
        assert_eq!(app.runs_selected, 1);
        // Runs click within bounds selects.
        click(&mut app, 10, 7);
        assert_eq!(app.runs_selected, 0);
        // Scroll-up wraps trajectory selection to the last run.
        app.on_key(KeyCode::Up);
        assert_eq!(app.runs_selected, 1);

        // Digit keys 3 and 4 select their tabs.
        app.on_key(KeyCode::Char('3'));
        assert_eq!(app.selected_tab, 2);
        app.on_key(KeyCode::Char('4'));
        assert_eq!(app.selected_tab, 3);
        // Unknown keys are no-ops in normal mode.
        let before = (app.selected_tab, app.should_quit);
        app.on_key(KeyCode::F(1));
        app.on_key(KeyCode::Home);
        assert_eq!((app.selected_tab, app.should_quit), before);
        // Non-left mouse buttons are consumed without effect.
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            column: 10,
            row: 4,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.selected_tab, 3);
    }
}
