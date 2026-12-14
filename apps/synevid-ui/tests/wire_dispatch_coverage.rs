//! Wire-level dispatch coverage for `DashboardServer::dispatch`/`run`
//! (llvm-cov all-targets: server.rs route arms 1450-2180 never executed
//! in-process — the phase process tests spawn the binary, whose coverage
//! does not flush on Windows). One real server thread on a loopback port,
//! driven by raw HTTP/WebSocket clients.

use serde_json::json;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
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
        "synevid-ui-wire-{}-{id}-{name}",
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

fn project_repo(name: &str) -> PathBuf {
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
    repo
}

fn canonical(p: &Path) -> String {
    let c = p
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/");
    c.strip_prefix("//?/").unwrap_or(&c).to_string()
}

fn pick_port() -> u16 {
    let id = NEXT.fetch_add(1, Ordering::SeqCst) as u16;
    24000 + ((std::process::id() % 3000) as u16).saturating_add(id.wrapping_mul(37) % 2000)
}

fn start_server(server: DashboardServer, port: u16) {
    std::thread::spawn(move || {
        let _ = server.run();
    });
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "server on port {port} never listened"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

struct HttpResponse {
    status: u16,
    body: String,
}

fn http(port: u16, method: &str, path: &str, body: &str, extra_headers: &str) -> HttpResponse {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(25)))
        .unwrap();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{extra_headers}\r\n{body}",
        body.len()
    );
    stream.write_all(req.as_bytes()).unwrap();
    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader.read_line(&mut status_line).expect("status line");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let mut content_length: Option<usize> = None;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).expect("header line");
        if line == "\r\n" || line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            content_length = value.trim().parse().ok();
        }
    }
    let mut bytes = Vec::new();
    match content_length {
        Some(len) => {
            let mut limited = reader.take(len as u64);
            let _ = limited.read_to_end(&mut bytes);
        }
        None => {
            let _ = reader.read_to_end(&mut bytes);
        }
    }
    HttpResponse {
        status,
        body: String::from_utf8_lossy(&bytes).to_string(),
    }
}

#[test]
fn dispatch_routes_end_to_end_over_http() {
    let project = project_repo("wire-project");
    let project_path = canonical(&project);
    let data_root = scratch("wire-data");
    let port = pick_port();
    let server = DashboardServer::new_managed_runtime(data_root, "127.0.0.1".to_string(), port);
    start_server(server, port);

    // Discovery / health / static shells.
    let r = http(port, "GET", "/api/v1/health", "", "");
    assert_eq!(r.status, 200, "health: {}", r.body);
    assert!(r.body.contains("\"ok\""), "{}", r.body);
    let r = http(port, "GET", "/", "", "");
    assert_eq!(r.status, 200, "root discovery: {}", r.body);
    let r = http(port, "GET", "/dashboard", "", "");
    assert_eq!(r.status, 200, "dashboard html");
    assert!(r.body.contains('<'), "dashboard is html: {:.80}", r.body);
    let r = http(port, "GET", "/api/v1/capabilities", "", "");
    assert_eq!(r.status, 200, "capabilities: {}", r.body);

    // Client-context extraction: headers win, query params are the fallback,
    // both feed REQUEST_CLIENT_CONTEXT (dispatch head).
    let r = http(
        port,
        "GET",
        "/api/v1/health?client_id=q1&client_type=qt&lease_id=ql-1",
        "",
        "X-Synevid-Client-Id: h1\r\nX-Synevid-Client-Type: ht\r\nX-Synevid-Lease-Id: hl-1\r\n",
    );
    assert_eq!(r.status, 200, "context headers: {}", r.body);
    let r = http(
        port,
        "GET",
        "/api/v1/health?client_id=q1&client_type=qt&lease_id=ql-1",
        "",
        "",
    );
    assert_eq!(r.status, 200, "context query: {}", r.body);

    // Repo lifecycle over the wire.
    let connect_body = json!({"root_path": project_path, "display_name": "wire-proj"}).to_string();
    let r = http(port, "POST", "/api/v1/repos/connect", &connect_body, "");
    assert_eq!(r.status, 200, "connect: {}", r.body);
    let r = http(port, "GET", "/api/v1/repos/list", "", "");
    assert_eq!(r.status, 200, "list: {}", r.body);
    let r = http(port, "POST", "/api/v1/repos/switch", "{}", "");
    assert_eq!(r.status, 200, "switch: {}", r.body);
    let r = http(port, "GET", "/api/v1/repos/export", "", "");
    assert_eq!(r.status, 200, "export: {}", r.body);

    // Analytics surface.
    for (method, path, body) in [
        ("GET", "/api/v1/analytics/report", ""),
        ("POST", "/api/v1/analytics/runtime-window", "{}"),
        ("POST", "/api/v1/analytics/otlp-ingest", "{}"),
        ("GET", "/api/v1/analytics/report-history", ""),
        ("GET", "/api/v1/analytics/report-history/some-report-id", ""),
    ] {
        let r = http(port, method, path, body, "");
        assert_eq!(r.status, 200, "{method} {path}: {}", r.body);
    }

    // Filesystem + graph surface.
    for path in [
        "/api/v1/fs/browse",
        "/api/v1/files",
        "/api/files",
        "/api/v1/files/content?path=src/main.ts",
        "/api/v1/graph/universe",
        "/api/v1/graph/ego",
        "/api/v1/graph/ego/src%2Fmain.ts",
    ] {
        let r = http(port, "GET", path, "", "");
        assert_eq!(r.status, 200, "GET {path}: {}", r.body);
    }
    let r = http(port, "POST", "/api/v1/simulate/edit", "{}", "");
    assert_eq!(r.status, 200, "simulate: {}", r.body);

    // Live: broadcast first so SSE and WebSocket have an event to replay.
    let r = http(
        port,
        "POST",
        "/api/v1/live",
        "{\"event\":\"wire.test\",\"data\":{\"x\":1}}",
        "",
    );
    assert_eq!(r.status, 200, "live broadcast: {}", r.body);
    assert!(r.body.contains("success"), "broadcast accepted: {}", r.body);
    let r = http(port, "GET", "/api/v1/live/poll?since_seq=0", "", "");
    assert_eq!(r.status, 200, "poll after broadcast: {}", r.body);
    assert!(
        r.body.contains("wire.test"),
        "poll sees broadcast: {}",
        r.body
    );
    let r = http(port, "GET", "/api/v1/live?since=0", "", "");
    assert_eq!(r.status, 200, "live sse status: {}", r.body);
    assert!(
        r.body.contains("wire.test"),
        "sse replays broadcast: {:.200}",
        r.body
    );
    let r = http(
        port,
        "POST",
        "/api/v1/live/broadcast",
        "{\"event\":\"wire.test2\",\"data\":{}}",
        "",
    );
    assert_eq!(r.status, 200, "live/broadcast route: {}", r.body);
    let r = http(
        port,
        "GET",
        "/api/v1/live/poll?since=0&timeout_ms=10",
        "",
        "",
    );
    assert_eq!(r.status, 200, "live/poll route: {}", r.body);

    // Git surface (read + write arms; write arms are exercised with empty
    // bodies and must degrade to structured errors, not panics).
    for path in [
        "/api/v1/git/galaxy",
        "/api/v1/git/time-travel",
        "/api/v1/git/blame?path=src/main.ts",
        "/api/v1/git/diff-file?path=src/main.ts",
        "/api/v1/git/diff",
        "/api/v1/git/status",
    ] {
        let r = http(port, "GET", path, "", "");
        assert_eq!(r.status, 200, "GET {path}: {}", r.body);
    }
    for path in [
        "/api/v1/git/stage",
        "/api/v1/git/commit",
        "/api/v1/git/branch",
        "/api/v1/git/undo",
        "/api/v1/git/unstage",
        "/api/v1/git/tag",
        "/api/v1/git/merge",
        "/api/v1/git/checkout",
        "/api/v1/git/revert",
        "/api/v1/git/bisect",
        "/api/v1/terminal/exec",
    ] {
        let r = http(port, "POST", path, "{}", "");
        assert_eq!(r.status, 200, "POST {path}: {}", r.body);
    }

    // Forensics + AI + runtime + legacy surfaces.
    for (method, path, body) in [
        ("GET", "/api/v1/forensics/sessions", ""),
        ("POST", "/api/v1/forensics/sessions/start", "{}"),
        ("POST", "/api/v1/forensics/event", "{}"),
        ("GET", "/api/v1/forensics/timeline", ""),
        ("GET", "/api/v1/forensics/event", ""),
        ("POST", "/api/v1/forensics/revert", "{}"),
        ("GET", "/api/v1/forensics/export", ""),
        ("POST", "/api/v1/forensics/import", "{}"),
        ("GET", "/api/v1/ai/ledger", ""),
        ("POST", "/api/v1/ai/cache/query", "{}"),
        ("GET", "/api/v1/ai/config-snippet", ""),
        ("GET", "/api/v1/status", ""),
        ("POST", "/api/v1/runtime/connect", "{}"),
        ("POST", "/api/v1/runtime/heartbeat", "{}"),
        ("POST", "/api/v1/runtime/disconnect", "{}"),
        ("GET", "/api/v1/runtime/status", ""),
        ("GET", "/api/status", ""),
        ("GET", "/api/verify", ""),
        ("GET", "/api/impact", ""),
        ("GET", "/api/trajectory", ""),
    ] {
        let r = http(port, method, path, body, "");
        assert_eq!(r.status, 200, "{method} {path}: {}", r.body);
    }
    let r = http(port, "POST", "/api/v1/repos/remove", "{}", "");
    assert_eq!(r.status, 200, "remove arm: {}", r.body);

    // CORS preflight + unknown route.
    let r = http(port, "OPTIONS", "/api/v1/health", "", "");
    assert_eq!(r.status, 204, "options arm: {}", r.body);
    let r = http(port, "GET", "/definitely-not-a-route", "", "");
    assert_eq!(r.status, 404, "unknown route: {}", r.body);
}

#[test]
fn dispatch_loopback_token_auth_arms() {
    let data_root = scratch("wire-auth-data");
    let port = pick_port();
    let server = DashboardServer::new_with_loopback_token(
        data_root,
        "127.0.0.1".to_string(),
        port,
        Some("tok-secret-1".to_string()),
    );
    start_server(server, port);

    // No credentials: 401 envelope.
    let r = http(port, "GET", "/api/v1/health", "", "");
    assert_eq!(r.status, 401, "unauthorized: {}", r.body);
    assert!(r.body.contains("ERR-AUTH-401"), "{}", r.body);

    // Query-token credential.
    let r = http(port, "GET", "/api/v1/health?token=tok-secret-1", "", "");
    assert_eq!(r.status, 200, "query token: {}", r.body);

    // Bearer-header credential.
    let r = http(
        port,
        "GET",
        "/api/v1/health",
        "",
        "Authorization: Bearer tok-secret-1\r\n",
    );
    assert_eq!(r.status, 200, "bearer token: {}", r.body);

    // Wrong token still 401; preflight stays exempt.
    let r = http(port, "GET", "/api/v1/health?token=wrong", "", "");
    assert_eq!(r.status, 401, "wrong token: {}", r.body);
    let r = http(port, "OPTIONS", "/api/v1/health", "", "");
    assert_eq!(r.status, 204, "preflight exempt: {}", r.body);
}

#[test]
fn sse_wait_wakes_on_broadcast_and_chunked_body_fallback() {
    let data_root = scratch("wire-sse-wake-data");
    let port = pick_port();
    let server = DashboardServer::new_managed_runtime(data_root, "127.0.0.1".to_string(), port);
    start_server(server, port);

    // SSE client connects BEFORE any event exists: the handler blocks in
    // wait_for_live_events (condvar wait). A later broadcast must wake it.
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("sse connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    stream
        .write_all(
            b"GET /api/v1/live?since=0 HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        )
        .unwrap();
    std::thread::sleep(Duration::from_millis(400));
    let r = http(
        port,
        "POST",
        "/api/v1/live",
        "{\"event\":\"wake.test\",\"data\":{\"woken\":true}}",
        "",
    );
    assert_eq!(r.status, 200, "broadcast: {}", r.body);

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader.read_line(&mut status_line).expect("sse status");
    assert!(status_line.contains("200"), "{status_line}");
    let mut length: Option<usize> = None;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).expect("sse header");
        if line == "\r\n" || line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().ok();
        }
    }
    let mut bytes = Vec::new();
    match length {
        Some(n) => {
            let _ = reader.take(n as u64).read_to_end(&mut bytes);
        }
        None => {
            let _ = reader.read_to_end(&mut bytes);
        }
    }
    let body = String::from_utf8_lossy(&bytes).to_string();
    assert!(
        body.contains("wake.test"),
        "woken SSE carries the broadcast: {body}"
    );
    assert!(
        !body.contains("keep-alive"),
        "no keep-alive: waited events arrived: {body}"
    );

    // Chunked request body: no Content-Length, so read_body takes its
    // read_to_string fallback. tiny_http does not decode chunked request
    // bodies, so the handler sees framing bytes and answers an error
    // envelope (200) instead of connecting — either way the fallback ran.
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("chunked connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let payload = "{\"root_path\":\"/definitely/missing\"}";
    let chunked = format!(
        "POST /api/v1/repos/connect HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
        payload.len(),
        payload
    );
    stream.write_all(chunked.as_bytes()).unwrap();
    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader.read_line(&mut status_line).expect("chunked status");
    assert!(
        status_line.contains("200"),
        "chunked answered: {status_line}"
    );
    let mut body = String::new();
    let _ = reader.read_to_string(&mut body);
    assert!(!body.is_empty(), "chunked response envelope present");
}

fn ws_connect(port: u16, with_key: bool) -> (BufReader<TcpStream>, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("ws connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let key_line = if with_key {
        "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"
    } else {
        ""
    };
    let req = format!(
        "GET /api/v1/live HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n{key_line}\r\n"
    );
    stream.write_all(req.as_bytes()).unwrap();
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    head.push_str(&line);
    loop {
        let mut l = String::new();
        reader.read_line(&mut l).unwrap();
        if l == "\r\n" || l.is_empty() {
            break;
        }
        head.push_str(&l);
    }
    (reader, head)
}

fn ws_send(reader: &mut BufReader<TcpStream>, opcode: u8, payload: &[u8]) {
    let mask = [0x12u8, 0x34, 0x56, 0x78];
    let mut frame = vec![0x80 | opcode];
    if payload.len() < 126 {
        frame.push(0x80 | payload.len() as u8);
    } else {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    }
    frame.extend_from_slice(&mask);
    frame.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    reader.get_mut().write_all(&frame).unwrap();
    reader.get_mut().flush().unwrap();
}

fn ws_read_frame(reader: &mut BufReader<TcpStream>) -> (u8, Vec<u8>) {
    let mut head = [0u8; 2];
    reader.read_exact(&mut head).expect("frame head");
    let opcode = head[0] & 0x0f;
    let mut len = (head[1] & 0x7f) as u64;
    if len == 126 {
        let mut b = [0u8; 2];
        reader.read_exact(&mut b).unwrap();
        len = u16::from_be_bytes(b) as u64;
    } else if len == 127 {
        let mut b = [0u8; 8];
        reader.read_exact(&mut b).unwrap();
        len = u64::from_be_bytes(b);
    }
    let mut payload = vec![0u8; len as usize];
    if len > 0 {
        reader.read_exact(&mut payload).unwrap();
    }
    (opcode, payload)
}

#[test]
fn websocket_upgrade_and_frame_protocol() {
    let data_root = scratch("wire-ws-data");
    let port = pick_port();
    let server = DashboardServer::new_managed_runtime(data_root, "127.0.0.1".to_string(), port);
    start_server(server, port);

    // Missing Sec-WebSocket-Key: structured 400.
    let (_reader, head) = ws_connect(port, false);
    assert!(head.contains("400"), "missing key rejected: {head}");
    assert!(
        head.to_lowercase().contains("content-length") || head.contains("400"),
        "{head}"
    );

    // Proper handshake: 101 + accept key.
    let (mut reader, head) = ws_connect(port, true);
    assert!(head.contains("101"), "upgrade accepted: {head}");
    assert!(
        head.contains("Sec-WebSocket-Accept"),
        "accept header: {head}"
    );

    // Seed one stored event via a well-formed text command; the server
    // echoes the broadcast frame.
    ws_send(&mut reader, 0x1, br#"{"event":"ws.echo","data":{"n":7}}"#);
    let (opcode, payload) = ws_read_frame(&mut reader);
    assert_eq!(opcode, 0x1, "echo reply is a text frame");
    let echoed = String::from_utf8_lossy(&payload).to_string();
    assert!(echoed.contains("ws.echo"), "echo frame: {echoed}");

    // live.poll command replays events newer than the connection cursor.
    // The echo above advanced this connection's cursor to its own seq, so
    // publish a NEWER event over REST first, then poll from the echo seq.
    let r = http(
        port,
        "POST",
        "/api/v1/live",
        "{\"event\":\"ws.rest\",\"data\":{\"via\":\"rest\"}}",
        "",
    );
    assert_eq!(r.status, 200, "rest broadcast: {}", r.body);
    ws_send(
        &mut reader,
        0x1,
        br#"{"event":"live.poll","data":{"since_seq":0}}"#,
    );
    let (opcode, payload) = ws_read_frame(&mut reader);
    assert_eq!(opcode, 0x1, "poll reply is a text frame");
    assert!(
        String::from_utf8_lossy(&payload).contains("ws.rest"),
        "poll replays stored event: {}",
        String::from_utf8_lossy(&payload)
    );

    // Invalid JSON command -> structured error frame.
    ws_send(&mut reader, 0x1, b"not json at all");
    let (opcode, payload) = ws_read_frame(&mut reader);
    assert_eq!(opcode, 0x1);
    assert!(
        String::from_utf8_lossy(&payload).contains("invalid live command"),
        "{}",
        String::from_utf8_lossy(&payload)
    );

    // Illegal event name -> structured error frame.
    ws_send(&mut reader, 0x1, br#"{"event":"bad name!","data":{}}"#);
    let (opcode, payload) = ws_read_frame(&mut reader);
    assert_eq!(opcode, 0x1);
    assert!(
        String::from_utf8_lossy(&payload).contains("invalid event name"),
        "{}",
        String::from_utf8_lossy(&payload)
    );

    // Ping -> pong with the same payload.
    ws_send(&mut reader, 0x9, b"hi");
    let (opcode, payload) = ws_read_frame(&mut reader);
    assert_eq!(opcode, 0xA, "pong opcode");
    assert_eq!(payload, b"hi");

    // Close -> close echo, then the handler returns.
    ws_send(&mut reader, 0x8, b"");
    let (opcode, _payload) = ws_read_frame(&mut reader);
    assert_eq!(opcode, 0x8, "close echo opcode");
}

#[test]
fn sse_without_storage_returns_503() {
    // A daemon whose storage never opened (repo root is a regular file):
    // live_event_storage errors and SSE must answer 503, not hang.
    let dir = scratch("sse-503-root");
    let file_root = dir.join("not-a-dir.txt");
    fs::write(&file_root, "plain file").unwrap();
    let port = pick_port();
    let server = DashboardServer::new(file_root, "127.0.0.1".to_string(), port);
    start_server(server, port);

    let r = http(port, "GET", "/api/v1/live?since=0", "", "");
    assert_eq!(r.status, 503, "SSE storage-unavailable: {}", r.body);
    assert!(r.body.contains("error"), "{}", r.body);
}

#[test]
fn websocket_oversize_frame_header_closes_connection() {
    // A masked text frame declaring 512KiB+1 payload bytes (one over the
    // server limit) must be rejected from the header alone: the handler
    // errors and closes the connection without reading a payload.
    let repo = project_repo("ws-oversize");
    let data_root = scratch("ws-oversize-data");
    let port = pick_port();
    let server = DashboardServer::new_managed_runtime(data_root, "127.0.0.1".to_string(), port);
    start_server(server, port);
    let _ = http(
        port,
        "POST",
        "/api/v1/repos/connect",
        &format!("{{\"root_path\":\"{}\"}}", canonical(&repo)),
        "",
    );

    let (mut reader, head) = ws_connect(port, true);
    assert!(head.contains("101"), "ws upgrade: {head}");

    use std::io::{Read, Write};
    let mut header = vec![0x81u8, 0xFF]; // FIN+text, masked, 127-form length
    header.extend_from_slice(&(512 * 1024u64 + 1).to_be_bytes());
    reader.get_mut().write_all(&header).unwrap();
    reader.get_mut().flush().unwrap();

    // Server closes: after draining anything already buffered (e.g. a
    // close frame), reads reach EOF instead of hanging open.
    reader
        .get_mut()
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let mut buf = [0u8; 1024];
    let mut saw_eof = false;
    for _ in 0..32 {
        match reader.read(&mut buf) {
            Ok(0) => {
                saw_eof = true;
                break;
            }
            Ok(_) => continue,
            Err(_) => break,
        }
    }
    assert!(saw_eof, "server closed the oversize-frame connection (EOF)");
}
