//! Git-engine + terminal handler variant coverage for `DashboardServer`
//! (llvm-cov all-targets clusters in handle_git_* / handle_terminal_exec):
//! repository-unavailable/not-a-repo galaxy arms, time-travel oid/cache
//! paths, diff parameter forms, blame/diff-file/status error envelopes,
//! mutation trajectory recording under a forensic session, bisect error
//! arms, and every terminal command surface.

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use synevid_ui::server::DashboardServer;

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir =
        std::env::temp_dir().join(format!("synevid-ui-git-{}-{id}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch");
    dir
}

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn git(repo: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .expect("git runnable");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn j(s: &str) -> Value {
    serde_json::from_str(s).unwrap_or_else(|e| panic!("handler returned non-JSON ({e}): {s}"))
}

fn canonical(p: &Path) -> String {
    let c = p
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/");
    c.strip_prefix("//?/").unwrap_or(&c).to_string()
}

fn project_repo(name: &str) -> (PathBuf, String, String) {
    let repo = scratch(name);
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.name", "Test User"]);
    git(&repo, &["config", "user.email", "test@test.com"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    write(
        &repo,
        "src/main.ts",
        "import { helper } from './util';\nexport function entryPoint(): number { return helper() + 1; }\n",
    );
    write(
        &repo,
        "src/util.ts",
        "export function helper(): number { return 41; }\n",
    );
    write(
        &repo,
        "package.json",
        "{\"name\":\"demo\",\"version\":\"1.0.0\"}",
    );
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c1"]);
    let head1 = git(&repo, &["rev-parse", "HEAD"]);
    write(
        &repo,
        "src/main.ts",
        "import { helper } from './util';\nexport function entryPoint(): number { return helper() + 2; }\n",
    );
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c2"]);
    let head2 = git(&repo, &["rev-parse", "HEAD"]);
    (repo, head1, head2)
}

fn fresh_server(name: &str) -> DashboardServer {
    let data_root = scratch(name);
    DashboardServer::new_managed_runtime(data_root, "127.0.0.1".to_string(), 0)
}

fn connected_server(repo: &Path) -> (DashboardServer, String) {
    let server = fresh_server("git-data");
    let connected =
        j(&server.handle_connect_repo(&json!({"root_path": canonical(repo)}).to_string()));
    let repo_id = connected["repo_id"].as_str().expect("repo_id").to_string();
    (server, repo_id)
}

fn term(server: &DashboardServer, command: &str) -> Value {
    j(&server.handle_terminal_exec(&json!({"command": command}).to_string()))
}

#[test]
fn git_read_handlers_error_and_variant_arms() {
    let (repo, head1, head2) = project_repo("git-read");
    let (server, _repo_id) = connected_server(&repo);

    // Galaxy: happy path + limit parsing.
    let galaxy = j(&server.handle_git_galaxy("?limit=10"));
    assert!(
        galaxy.get("commits").is_some(),
        "galaxy: {:.120}",
        galaxy.to_string()
    );

    // Time travel: oid query, oid path segment, 2d dim, cache hit, bad oid.
    let by_query = j(&server.handle_git_time_travel(&format!("?oid={head1}")));
    assert!(
        by_query.get("error_code").is_none(),
        "time travel by query: {:.120}",
        by_query.to_string()
    );
    let by_path = j(&server.handle_git_time_travel(&format!("/api/v1/git/time-travel/{head2}")));
    assert!(
        by_path.get("error_code").is_none(),
        "time travel by path: {:.120}",
        by_path.to_string()
    );
    let cached = j(&server.handle_git_time_travel(&format!("/api/v1/git/time-travel/{head2}")));
    assert_eq!(cached, by_path, "second call serves the cached frame");
    let two_d = j(&server.handle_git_time_travel(&format!("?oid={head1}&dim=2d")));
    assert!(
        two_d.get("error_code").is_none(),
        "2d frame: {:.120}",
        two_d.to_string()
    );
    let bad_oid = j(&server.handle_git_time_travel("?oid=bogus-oid"));
    assert_eq!(bad_oid["error_code"], "ERR-GIT-TIME-TRAVEL", "{bad_oid}");

    // Diff: query params, path segments, missing params, bad oids.
    let missing = j(&server.handle_git_diff("/api/v1/git/diff"));
    assert_eq!(missing["error_code"], "ERR-GIT-DIFF-REQUEST", "{missing}");
    let by_query = j(&server.handle_git_diff(&format!("?base={head1}&head={head2}")));
    assert!(
        by_query.get("error_code").is_none(),
        "diff by query: {:.120}",
        by_query.to_string()
    );
    let by_path = j(&server.handle_git_diff(&format!("/api/v1/git/diff/{head1}/{head2}")));
    assert!(
        by_path.get("error_code").is_none(),
        "diff by path: {:.120}",
        by_path.to_string()
    );
    let bad_diff = j(&server.handle_git_diff("?base=bogus&head=alsobogus"));
    assert_eq!(bad_diff["error_code"], "ERR-GIT-DIFF", "{bad_diff}");

    // Blame: valid file, missing path error envelope.
    let blame = j(&server.handle_git_blame("?path=src/main.ts"));
    assert!(
        blame.get("lines").is_some(),
        "blame lines: {:.120}",
        blame.to_string()
    );
    // Missing path blames leniently (empty lines, verified digest).
    let blame_missing = j(&server.handle_git_blame("?path=src/nope.ts"));
    assert!(blame_missing.get("error_code").is_none(), "{blame_missing}");
    assert_eq!(blame_missing["lines"], json!([]));
    // A bogus revision is the genuine error envelope.
    let blame_err = j(&server.handle_git_blame("?path=src/main.ts&oid=bogus-rev"));
    assert_eq!(blame_err["error_code"], "ERR-GIT-BLAME", "{blame_err}");
    assert_eq!(blame_err["lines"], json!([]));

    // Diff-file: modified tracked file and missing file envelopes.
    write(
        &repo,
        "src/util.ts",
        "export function helper(): number { return 42; }\n",
    );
    let diff_file = j(&server.handle_git_diff_file("?path=src/util.ts"));
    assert!(
        diff_file.get("error").is_none(),
        "diff-file ok: {:.120}",
        diff_file.to_string()
    );
    // Missing path on a real repo is a lenient Ok envelope.
    let diff_missing = j(&server.handle_git_diff_file("?path=src/nope.ts"));
    assert!(diff_missing.get("error").is_none(), "{diff_missing}");
    // A non-repository root produces the honest error envelope.
    let plain = scratch("diff-file-plain");
    let plain_server = DashboardServer::new(plain, "127.0.0.1".to_string(), 0);
    let diff_err = j(&plain_server.handle_git_diff_file("?path=src/main.ts"));
    assert_eq!(diff_err["status"], "error", "{diff_err}");

    // Status on the dirty tree lists the modification.
    let status = j(&server.handle_git_status());
    assert!(
        status.get("error").is_none(),
        "status ok: {:.160}",
        status.to_string()
    );

    // Bisect: invalid body vs well-shaped bogus oids.
    let bad_body = j(&server.handle_git_bisect("not json"));
    assert_eq!(
        bad_body["error_code"], "ERR-GIT-BISECT-REQUEST",
        "{bad_body}"
    );
    let bogus = j(&server.handle_git_bisect(
        &json!({
            "start_oid": "0000000000000000000000000000000000000000",
            "end_oid": "1111111111111111111111111111111111111111"
        })
        .to_string(),
    ));
    assert_eq!(bogus["error_code"], "ERR-GIT-BISECT", "{bogus}");

    // Invalid JSON bodies for the mutation handlers degrade honestly.
    for (label, response) in [
        ("stage", server.handle_git_stage("not json")),
        ("commit", server.handle_git_commit("not json")),
        ("branch", server.handle_git_branch("not json")),
        ("tag", server.handle_git_tag("not json")),
        ("merge", server.handle_git_merge("not json")),
        ("checkout", server.handle_git_checkout("not json")),
        ("revert", server.handle_git_revert("not json")),
    ] {
        let v = j(&response);
        assert_eq!(v["success"], false, "{label}: {v}");
    }

    // Unstage with an unparseable body falls back to unstage-all.
    let unstage_all = j(&server.handle_git_unstage("not json"));
    assert!(
        unstage_all.get("success").is_some(),
        "unstage-all arm: {unstage_all}"
    );
}

#[test]
fn git_unavailable_arms_without_repository() {
    // Managed runtime rooted at a SynEvid-named dir: no active repo dir.
    let synevid_dir = scratch("SynEvid");
    let server = DashboardServer::new_managed_runtime(synevid_dir, "127.0.0.1".to_string(), 0);

    let galaxy = j(&server.handle_git_galaxy(""));
    assert_eq!(
        galaxy["error_code"], "ERR-GIT-REPOSITORY-UNAVAILABLE",
        "{galaxy}"
    );

    // Plain (non-git) directory as targeted repo: not-a-repository arms.
    let plain = scratch("plain-dir");
    let targeted = DashboardServer::new(plain.clone(), "127.0.0.1".to_string(), 0);
    let not_repo = j(&targeted.handle_git_galaxy(""));
    assert_eq!(
        not_repo["error_code"], "ERR-GIT-NOT-REPOSITORY",
        "{not_repo}"
    );
    let status = j(&targeted.handle_git_status());
    assert!(
        status["error"].is_string(),
        "status error envelope: {status}"
    );
    assert_eq!(status["branch"], "unknown");

    // Empty .git directory: galaxy reads leniently as zero commits.
    let empty_git = scratch("empty-git");
    fs::create_dir_all(empty_git.join(".git")).unwrap();
    let empty_server = DashboardServer::new(empty_git, "127.0.0.1".to_string(), 0);
    let empty_galaxy = j(&empty_server.handle_git_galaxy(""));
    assert_eq!(empty_galaxy["total_commits"], 0, "{empty_galaxy}");

    // A .git *file* with garbage (broken gitfile link): read fails honestly.
    let corrupt = scratch("corrupt-git");
    fs::write(corrupt.join(".git"), "garbage-not-a-gitfile").unwrap();
    let corrupt_server = DashboardServer::new(corrupt, "127.0.0.1".to_string(), 0);
    let read_err = j(&corrupt_server.handle_git_galaxy(""));
    assert_eq!(read_err["error_code"], "ERR-GIT-GALAXY-READ", "{read_err}");
}

#[test]
fn git_mutation_trajectory_recording_under_session() {
    let (repo, _h1, _h2) = project_repo("git-mutation");
    let (server, _repo_id) = connected_server(&repo);

    // Start a forensic session so mutations record trajectory steps.
    let started = j(&server.handle_forensic_sessions_start("{}"));
    assert_eq!(started["status"], "ACTIVE", "{started}");

    // Stage + commit through the handlers.
    write(
        &repo,
        "src/util.ts",
        "export function helper(): number { return 43; }\n",
    );
    let staged =
        j(&server.handle_git_stage(&json!({"paths": ["src/util.ts"], "hunks": {}}).to_string()));
    assert_eq!(staged["success"], true, "stage: {staged}");
    let committed = j(&server.handle_git_commit(&json!({"message": "bump helper"}).to_string()));
    assert_eq!(committed["success"], true, "commit: {committed}");

    let poll = server.handle_live_poll("/api/v1/live/poll?since_seq=0");
    assert!(
        poll.contains("git.stage"),
        "stage trajectory recorded: {poll}"
    );
    assert!(
        poll.contains("git.commit"),
        "commit trajectory recorded: {poll}"
    );

    // Hunk staging path (non-empty hunks map).
    write(
        &repo,
        "src/util.ts",
        "export function helper(): number { return 44; }\n",
    );
    let hunks = j(&server.handle_git_stage(&json!({
        "paths": [],
        "hunks": {
            "src/util.ts": [{
                "old_start": 1,
                "old_lines": 1,
                "new_start": 1,
                "new_lines": 1,
                "lines": ["-export function helper(): number { return 43; }", "+export function helper(): number { return 44; }"]
            }]
        }
    }).to_string()));
    assert!(
        hunks.get("success").is_some(),
        "hunk stage outcome: {hunks}"
    );

    // Undo through the handler rolls back the last manager commit.
    let undone = j(&server.handle_git_undo());
    assert!(undone.get("success").is_some(), "undo outcome: {undone}");
}

#[test]
fn terminal_command_surfaces() {
    let (repo, _h1, _h2) = project_repo("terminal");
    git(&repo, &["tag", "v1.0.0"]);
    let (server, _repo_id) = connected_server(&repo);

    // help / clear / echo / whoami / uname / pwd / unknown / empty.
    let help = term(&server, "help");
    assert!(
        help["stdout"]
            .as_str()
            .is_some_and(|s| s.contains("Available Offline")),
        "{help}"
    );
    assert_eq!(term(&server, "clear")["stdout"], "__CLEAR__");
    assert_eq!(term(&server, "echo hello world")["stdout"], "hello world\n");
    assert!(
        !term(&server, "whoami")["stdout"]
            .as_str()
            .unwrap()
            .trim()
            .is_empty()
    );
    assert!(
        term(&server, "uname")["stdout"]
            .as_str()
            .unwrap()
            .contains("Linux")
    );
    assert!(
        term(&server, "uname -a")["stdout"]
            .as_str()
            .unwrap()
            .contains("synevid-engine")
    );
    assert!(
        term(&server, "pwd")["stdout"]
            .as_str()
            .unwrap()
            .contains("terminal")
            || term(&server, "pwd")["stdout"]
                .as_str()
                .unwrap()
                .contains("synevid-ui")
    );
    assert_eq!(term(&server, "frobnicate")["exit_code"], 127);
    assert_eq!(term(&server, "")["exit_code"], 0);
    assert_eq!(term(&server, "git frobnicate")["exit_code"], 1);
    assert_eq!(term(&server, "autopsy frobnicate")["exit_code"], 1);

    // git status sections: dirty tree shows staged + unstaged + untracked.
    write(
        &repo,
        "src/util.ts",
        "export function helper(): number { return 43; }\n",
    );
    git(&repo, &["add", "src/util.ts"]);
    write(
        &repo,
        "src/main.ts",
        "import { helper } from './util';\nexport function entryPoint(): number { return helper() + 3; }\n",
    );
    write(&repo, "untracked.txt", "new\n");
    let status = term(&server, "git status");
    let out = status["stdout"].as_str().unwrap();
    assert!(
        out.contains("Changes to be committed"),
        "staged section: {out}"
    );
    assert!(
        out.contains("Changes not staged"),
        "unstaged section: {out}"
    );
    assert!(out.contains("Untracked files"), "untracked section: {out}");

    // log / log --oneline / branch / tag.
    let log = term(&server, "git log");
    assert!(
        log["stdout"].as_str().unwrap().contains("commit"),
        "log: {:.120}",
        log["stdout"]
    );
    let oneline = term(&server, "git log --oneline");
    assert!(
        oneline["stdout"].as_str().unwrap().contains("c2"),
        "oneline: {oneline}"
    );
    let branch = term(&server, "git branch");
    assert!(
        branch["stdout"].as_str().unwrap().contains("*"),
        "branch marker: {branch}"
    );
    let tag = term(&server, "git tag");
    assert!(
        tag["stdout"].as_str().unwrap().contains("v1.0.0"),
        "tag listed: {tag}"
    );

    // autopsy verify / impact parse errors / ls.
    let verify = term(&server, "autopsy verify");
    assert!(
        !verify["stdout"].as_str().unwrap().trim().is_empty(),
        "verify output: {verify}"
    );
    let impact_missing = term(&server, "autopsy impact");
    assert_eq!(impact_missing["exit_code"], 2, "{impact_missing}");
    let impact_ok = term(&server, "autopsy impact -s src/util.ts::helper");
    assert!(
        impact_ok.get("stdout").is_some(),
        "impact runs: {impact_ok}"
    );
    let ls = term(&server, "ls");
    assert!(ls["stdout"].as_str().unwrap().contains("src"), "ls: {ls}");
    let ls_a = term(&server, "ls -a");
    assert!(
        ls_a["stdout"].as_str().unwrap().contains(".git"),
        "ls -a shows dotfiles: {ls_a}"
    );

    // Terminal commit + undo round-trip.
    let commit = term(&server, "git commit -m \"terminal commit\"");
    assert!(
        commit["stdout"]
            .as_str()
            .unwrap()
            .contains("terminal commit"),
        "commit: {commit}"
    );
    let undo = term(&server, "git undo");
    assert!(
        undo["stdout"].as_str().unwrap().contains("Undo successful"),
        "undo: {undo}"
    );

    // Empty-root terminal arms on a SynEvid-rooted daemon.
    let synevid_dir = scratch("SynEvid");
    let bare = DashboardServer::new_managed_runtime(synevid_dir, "127.0.0.1".to_string(), 0);
    let pwd = term(&bare, "pwd");
    assert!(
        pwd["stdout"]
            .as_str()
            .unwrap()
            .contains("No repository connected"),
        "{pwd}"
    );
    let ls_none = term(&bare, "ls");
    assert_eq!(ls_none["stdout"], "No active repository attached.\n");
    let git_status = term(&bare, "git status");
    assert_eq!(git_status["exit_code"], 128, "{git_status}");
    let git_log = term(&bare, "git log");
    assert_eq!(git_log["exit_code"], 1, "{git_log}");
}
