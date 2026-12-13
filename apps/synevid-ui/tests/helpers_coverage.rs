//! Coverage-gap tests for `DashboardServer` construction/storage/path
//! helpers (llvm-cov all-targets clusters): constructor scan-failure
//! fallback record, `get_storage_for_active_repo` fallback chain,
//! `get_active_repo_dir` resolution arms, `url_decode` /
//! `parse_query_param` / `normalize_cross_platform_path` units, and the
//! repository watcher refresh loop driven by real filesystem/git events.

use autopsy_storage::RepoRecord;
use serde_json::{Value, json};
use std::fs;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use synevid_ui::server::DashboardServer;

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "synevid-ui-helpers-{}-{id}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch");
    dir
}

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn git(repo: &Path, args: &[&str]) {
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
}

fn git_out(repo: &Path, args: &[&str]) -> String {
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

fn record(repo_id: &str, root: &Path) -> RepoRecord {
    RepoRecord {
        repo_id: repo_id.to_string(),
        root_path: canonical(root),
        display_name: "fixture".to_string(),
        active_branch: Some("main".to_string()),
        head_commit_oid: None,
        latest_snap_id: None,
        languages_json: "[]".to_string(),
        monorepo_json: "{}".to_string(),
        last_indexed_seq: 0,
    }
}

#[test]
fn constructor_with_file_root_falls_back_and_storage_is_in_memory() {
    // A regular file as repo_root: storage cannot open under it and the
    // initial repository scan fails, exercising the fallback RepoRecord
    // and the in-memory storage tail of get_storage_for_active_repo.
    let dir = scratch("file-root");
    let file_root = dir.join("not-a-dir.txt");
    fs::write(&file_root, "plain file").unwrap();

    let server = DashboardServer::new(file_root.clone(), "127.0.0.1".to_string(), 0);
    let status = j(&server.handle_status());
    assert!(
        status.is_object(),
        "status works on fallback construction: {status}"
    );

    // get_storage_for_active_repo: no usable dir, no daemon storage ->
    // honest in-memory engine rather than None/panic.
    let storage = server.get_storage_for_active_repo();
    assert!(storage.is_some(), "in-memory fallback storage");

    // Live poll on a storage-less daemon degrades to the unavailable arm.
    let poll = j(&server.handle_live_poll("/api/v1/live/poll?since_seq=5"));
    assert_eq!(poll["coverage_state"], "unavailable", "{poll}");
    assert_eq!(poll["latest_seq"], 5, "{poll}");
    assert_eq!(poll["replay_complete"], false);

    // Active dir resolution bottoms out at the empty path for a file root.
    assert_eq!(server.get_active_repo_dir(), PathBuf::new());
}

#[test]
fn active_repo_dir_resolution_arms() {
    // Arm 1: active_repo_path is a real directory (targeted new()).
    let repo = scratch("arm-repo");
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.name", "Test User"]);
    git(&repo, &["config", "user.email", "test@test.com"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    write(&repo, "a.ts", "export const a = 1;\n");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c1"]);
    let targeted = DashboardServer::new(repo.clone(), "127.0.0.1".to_string(), 0);
    // Arm 1 returns the constructor's canonicalized root verbatim.
    assert_eq!(targeted.get_active_repo_dir(), repo.canonicalize().unwrap());
    // repository_storage arm of get_storage_for_active_repo.
    assert!(targeted.get_storage_for_active_repo().is_some());

    // Arm 2: active_repo_path stale/empty, connected_repos registry hit.
    let data2 = scratch("arm2-data");
    let server2 = DashboardServer::new_managed_runtime(data2, "127.0.0.1".to_string(), 0);
    {
        let mut repos = server2.connected_repos.lock().unwrap();
        repos.insert("repo-arm2".to_string(), record("repo-arm2", &repo));
    }
    *server2.active_repo_id.lock().unwrap() = "repo-arm2".to_string();
    assert_eq!(
        server2.get_active_repo_dir(),
        PathBuf::from(canonical(&repo))
    );

    // Arm 3: only the durable daemon storage knows the repo.
    let data3 = scratch("arm3-data");
    let server3 = DashboardServer::new_managed_runtime(data3, "127.0.0.1".to_string(), 0);
    {
        let guard = server3.storage.lock().unwrap();
        let st = guard.as_ref().expect("managed runtime storage");
        st.register_repository(&record("repo-arm3", &repo))
            .expect("register");
    }
    *server3.active_repo_id.lock().unwrap() = "repo-arm3".to_string();
    assert_eq!(
        server3.get_active_repo_dir(),
        PathBuf::from(canonical(&repo))
    );

    // Arm 4: repo_root fallback (managed runtime rooted at an existing dir).
    let data4 = scratch("arm4-data");
    let server4 = DashboardServer::new_managed_runtime(data4.clone(), "127.0.0.1".to_string(), 0);
    assert_eq!(server4.get_active_repo_dir(), data4);

    // Arm 5: repo_root named SynEvid never resolves as a user repository.
    let synevid_dir = scratch("SynEvid");
    let server5 = DashboardServer::new_managed_runtime(synevid_dir, "127.0.0.1".to_string(), 0);
    assert_eq!(server5.get_active_repo_dir(), PathBuf::new());
}

#[test]
fn path_helper_units() {
    // url_decode: percent sequences, plus-as-space, malformed escapes kept.
    assert_eq!(DashboardServer::url_decode("a%20b"), "a b");
    assert_eq!(DashboardServer::url_decode("a+b"), "a b");
    assert_eq!(DashboardServer::url_decode("%2Ftmp%2Fx"), "/tmp/x");
    assert_eq!(DashboardServer::url_decode("%zz"), "%zz");
    assert_eq!(DashboardServer::url_decode("100%"), "100%");
    assert_eq!(DashboardServer::url_decode("%4"), "%4");
    assert_eq!(DashboardServer::url_decode(""), "");

    // parse_query_param: first match wins, values decoded, missing -> None.
    assert_eq!(
        DashboardServer::parse_query_param("/x?a=1&b=two%20words&a=3", "a").as_deref(),
        Some("1")
    );
    assert_eq!(
        DashboardServer::parse_query_param("/x?a=1&b=two%20words", "b").as_deref(),
        Some("two words")
    );
    assert_eq!(
        DashboardServer::parse_query_param("/x?a=1", "missing"),
        None
    );
    assert_eq!(DashboardServer::parse_query_param("/no-query", "a"), None);
    assert_eq!(DashboardServer::parse_query_param("/x?flag", "flag"), None);

    // normalize_cross_platform_path: empties, quotes, extended prefix.
    assert_eq!(
        DashboardServer::normalize_cross_platform_path(""),
        PathBuf::from(".")
    );
    assert_eq!(
        DashboardServer::normalize_cross_platform_path("   "),
        PathBuf::from(".")
    );
    assert_eq!(
        DashboardServer::normalize_cross_platform_path("\"/definitely/missing-xyz\""),
        PathBuf::from("/definitely/missing-xyz")
    );
    let missing = DashboardServer::normalize_cross_platform_path("/definitely/missing-xyz/abc");
    assert_eq!(missing, PathBuf::from("/definitely/missing-xyz/abc"));

    // Existing paths round-trip through the normalized form (the `\\?\`
    // extended prefix is stripped by normalization).
    let dir = scratch("norm-existing");
    let canon = dir.canonicalize().unwrap();
    assert_eq!(
        DashboardServer::normalize_cross_platform_path(&canon.to_string_lossy()),
        PathBuf::from(canonical(&dir))
    );

    #[cfg(windows)]
    {
        // WSL UNC paths keep the distro component on Windows.
        let wsl =
            DashboardServer::normalize_cross_platform_path("//wsl.localhost/Ubuntu/home/ravi/proj");
        assert_eq!(
            wsl,
            PathBuf::from("\\\\wsl.localhost\\Ubuntu\\home\\ravi\\proj")
        );
        // /mnt/<drive>/ maps back to a Windows drive path.
        let mnt = DashboardServer::normalize_cross_platform_path("/mnt/c/Users/Ravin/proj");
        assert_eq!(mnt, PathBuf::from("C:/Users/Ravin/proj"));
    }

    // Tilde expansion through HOME (single env-owning test; restored after).
    let home = scratch("fake-home");
    write(&home, "proj/file.txt", "x");
    let prev_home = std::env::var("HOME").ok();
    // SAFETY: this test binary's env is only mutated here, in one test.
    unsafe {
        std::env::set_var("HOME", &home);
    }
    let expanded = DashboardServer::normalize_cross_platform_path("~/proj");
    unsafe {
        match &prev_home {
            Some(v) => std::env::set_var("HOME", v),
            None => std::env::remove_var("HOME"),
        }
    }
    assert!(
        expanded.ends_with("proj") && expanded.exists(),
        "tilde expands to an existing $HOME path: {expanded:?}"
    );
}

#[test]
fn repository_watcher_refreshes_index_and_head() {
    let repo = scratch("watcher-repo");
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.name", "Test User"]);
    git(&repo, &["config", "user.email", "test@test.com"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    write(&repo, "src/a.ts", "export const a: number = 1;\n");
    write(
        &repo,
        "package.json",
        "{\"name\":\"demo\",\"version\":\"1.0.0\"}",
    );
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c1"]);

    let data_root = scratch("watcher-data");
    let port = 26000 + ((std::process::id() % 2000) as u16);
    let server = DashboardServer::new_managed_runtime(data_root, "127.0.0.1".to_string(), port);
    let direct = server.clone();
    std::thread::spawn(move || {
        let _ = server.run();
    });
    // Wait for the listener (watcher starts inside run()).
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        assert!(Instant::now() < deadline, "watcher server never listened");
        std::thread::sleep(Duration::from_millis(50));
    }

    let connected =
        j(&direct.handle_connect_repo(&json!({"root_path": canonical(&repo)}).to_string()));
    assert!(connected["repo_id"].is_string(), "connected: {connected}");
    // Give the watcher poll (250ms) time to rebuild onto the repo root.
    std::thread::sleep(Duration::from_millis(800));

    // Filesystem change -> refresh_active_repository -> repo.indexed event.
    write(&repo, "src/a.ts", "export const a: number = 2;\n");
    let polls_indexed = wait_for_event(&direct, "repo.indexed", Duration::from_secs(15));
    assert!(polls_indexed, "watcher reindexed after file change");

    // New commit -> git.head_changed broadcast.
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c2"]);
    let polls_head = wait_for_event(&direct, "git.head_changed", Duration::from_secs(15));
    assert!(polls_head, "watcher noticed the new HEAD");
}

#[test]
fn storage_dup_open_and_empty_universe_arms() {
    // SynEvid-named managed root: active dir resolves empty, but the
    // constructor opened daemon storage — get_storage_for_active_repo
    // takes the duplicate-open branch over repo_root/.autopsy/storage.db.
    let synevid_dir = scratch("SynEvid");
    let server = DashboardServer::new_managed_runtime(synevid_dir, "127.0.0.1".to_string(), 0);
    assert_eq!(server.get_active_repo_dir(), PathBuf::new());
    assert!(
        server.get_storage_for_active_repo().is_some(),
        "dup-open storage branch yields an engine"
    );

    // No connected repository: graph universe is the honest empty frame.
    let universe = j(&server.handle_graph_universe(""));
    assert_eq!(universe["node_count"], 0, "{universe}");
    assert_eq!(universe["coverage_state"], "unknown", "{universe}");
    let universe_2d = j(&server.handle_graph_universe("?dim=2d"));
    assert_eq!(universe_2d["dimensions"], "2D", "{universe_2d}");
}

#[test]
fn git_head_resolution_shapes() {
    use synevid_ui::indexer::git_head;

    // Symbolic HEAD with only a packed ref (loose ref pruned by gc).
    let repo = scratch("githead-packed");
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.name", "Test User"]);
    git(&repo, &["config", "user.email", "test@test.com"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    write(&repo, "a.ts", "export const a = 1;\n");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c1"]);
    let head_oid = git_out(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["gc", "--quiet", "--prune=now"]);
    assert!(
        repo.join(".git/packed-refs").exists(),
        "gc wrote packed-refs"
    );
    let (branch, oid) = git_head(&repo);
    assert_eq!(branch.as_deref(), Some("main"), "packed branch resolves");
    assert_eq!(
        oid.as_deref(),
        Some(head_oid.as_str()),
        "packed oid resolves"
    );

    // Detached HEAD: raw oid in .git/HEAD.
    let repo2 = scratch("githead-detached");
    git(&repo2, &["init", "-b", "main"]);
    git(&repo2, &["config", "user.name", "Test User"]);
    git(&repo2, &["config", "user.email", "test@test.com"]);
    git(&repo2, &["config", "commit.gpgsign", "false"]);
    write(&repo2, "a.ts", "export const a = 1;\n");
    git(&repo2, &["add", "-A"]);
    git(&repo2, &["commit", "-m", "c1"]);
    let head2 = git_out(&repo2, &["rev-parse", "HEAD"]);
    git(&repo2, &["checkout", "--detach", "HEAD"]);
    let (branch2, oid2) = git_head(&repo2);
    assert_eq!(branch2, None, "detached has no branch");
    assert_eq!(oid2.as_deref(), Some(head2.as_str()));

    // Empty branch reference: (None, None) rather than a bogus branch.
    fs::write(repo2.join(".git/HEAD"), "ref: refs/heads/\n").unwrap();
    assert_eq!(git_head(&repo2), (None, None));

    // Garbage HEAD content: (None, None).
    fs::write(repo2.join(".git/HEAD"), "banana\n").unwrap();
    assert_eq!(git_head(&repo2), (None, None));

    // Oversize packed-refs (>4MiB) with no loose ref: unresolved, not read.
    let repo3 = scratch("githead-oversize-packed");
    git(&repo3, &["init", "-b", "main"]);
    git(&repo3, &["config", "user.name", "Test User"]);
    git(&repo3, &["config", "user.email", "test@test.com"]);
    git(&repo3, &["config", "commit.gpgsign", "false"]);
    write(&repo3, "a.ts", "export const a = 1;\n");
    git(&repo3, &["add", "-A"]);
    git(&repo3, &["commit", "-m", "c1"]);
    let head3 = git_out(&repo3, &["rev-parse", "HEAD"]);
    fs::remove_file(repo3.join(".git/refs/heads/main")).unwrap();
    let padding = "#".repeat(4 * 1024 * 1024 + 16);
    fs::write(
        repo3.join(".git/packed-refs"),
        format!("{padding}\n{head3} refs/heads/main\n"),
    )
    .unwrap();
    let (branch3, oid3) = git_head(&repo3);
    assert_eq!(branch3.as_deref(), Some("main"));
    assert_eq!(oid3, None, "oversize packed-refs must not be read");
}

fn wait_for_event(server: &DashboardServer, needle: &str, budget: Duration) -> bool {
    let deadline = Instant::now() + budget;
    loop {
        let poll = server.handle_live_poll("/api/v1/live/poll?since_seq=0");
        if poll.contains(needle) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}
