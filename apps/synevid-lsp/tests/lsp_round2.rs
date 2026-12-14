//! Round-2 coverage gaps for `synevid-lsp`: didChange overlay
//! insert/remove arms (full vs range-bearing changes), duplicate-symbol
//! hover candidate sorting, protocol framing errors, and `log_message`.

use serde_json::{Value, json};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use synevid_lsp::protocol::read_message;
use synevid_lsp::{ServeOptions, log_message, serve_loop};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir =
        std::env::temp_dir().join(format!("synevid-lsp-r2-{}-{id}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).expect("scratch");
    dir
}

fn frame(body: &str) -> String {
    format!("Content-Length: {}\r\n\r\n{}", body.len(), body)
}

fn run_session(root: &Path, messages: &[String]) -> Vec<Value> {
    let mut input = String::new();
    for body in messages {
        input.push_str(&frame(body));
    }
    let mut output: Vec<u8> = Vec::new();
    let outcome = serve_loop(
        Cursor::new(input.into_bytes()),
        &mut output,
        ServeOptions {
            repo_root: Some(root.to_path_buf()),
        },
    )
    .expect("serve loop runs");
    assert_eq!(outcome.exit_code, 0, "clean shutdown+exit");
    let text = String::from_utf8(output).expect("utf8 output");
    let mut frames = Vec::new();
    let mut rest = text.as_str();
    while let Some(idx) = rest.find("\r\n\r\n") {
        let headers = &rest[..idx];
        let length: usize = headers
            .lines()
            .find_map(|l| l.strip_prefix("Content-Length: "))
            .expect("length header")
            .parse()
            .expect("length");
        let body_start = idx + 4;
        let body = &rest[body_start..body_start + length];
        frames.push(serde_json::from_str(body).expect("frame json"));
        rest = &rest[body_start + length..];
    }
    frames
}

#[test]
fn hover_on_shadowed_declaration_sorts_candidates() {
    // Inner `f` shadows outer `f`: hovering the inner declaration name
    // matches BOTH symbols by range+name, exercising the span-length
    // sort (shortest range = inner declaration wins).
    let root = scratch("hover-shadow");
    let text =
        "export function f(): number {\n  function f(): number { return 1; }\n  return f();\n}\n";
    fs::write(root.join("src/nested.ts"), text).unwrap();
    let uri = format!("file://{}", root.join("src/nested.ts").display());
    let inner_line = text.lines().nth(1).unwrap();
    let col = (inner_line
        .rfind("f()")
        .unwrap_or(inner_line.find(" f").unwrap())) as u32;

    let messages = vec![
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#.to_string(),
        json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": &uri, "languageId": "typescript", "version": 1, "text": text } }
        })
        .to_string(),
        hover_msg(7, &uri, 1, col),
        r#"{"jsonrpc":"2.0","id":99,"method":"shutdown","params":null}"#.to_string(),
        r#"{"jsonrpc":"2.0","method":"exit","params":null}"#.to_string(),
    ];
    let frames = run_session(&root, &messages);
    let result = &response_for(&frames, 7)["result"];
    assert!(
        !result.is_null(),
        "shadowed declaration hover resolves via candidate sort: {result}"
    );
}

fn response_for(frames: &[Value], id: i64) -> &Value {
    frames
        .iter()
        .find(|f| f.get("id") == Some(&json!(id)))
        .unwrap_or_else(|| panic!("response with id {id} in {frames:?}"))
}

fn services_text() -> &'static str {
    "export class UserService {\n  create(payload: string): string {\n    return helper(payload);\n  }\n}\n\nexport function helper(x: string): string {\n  return x;\n}\n"
}

fn write_fixture(root: &Path) {
    fs::write(root.join("src/services.ts"), services_text()).unwrap();
}

fn hover_msg(id: i64, uri: &str, line: u32, character: u32) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "textDocument/hover",
        "params": {
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character }
        }
    })
    .to_string()
}

#[test]
fn didchange_full_inserts_and_range_drops_overlay() {
    let root = scratch("didchange");
    write_fixture(&root);
    let uri = format!("file://{}", root.join("src/services.ts").display());
    let disk_text = services_text();
    // Call site of helper() is on line index 2; hover inside the word.
    let line2 = disk_text.lines().nth(2).unwrap();
    let col = (line2.find("helper").unwrap() + 3) as u32;

    let renamed_text = disk_text.replace("return helper(payload);", "return renamed(payload);");
    assert_ne!(renamed_text, disk_text);

    let messages = vec![
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#.to_string(),
        json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": &uri, "languageId": "typescript", "version": 1, "text": disk_text } }
        })
        .to_string(),
        hover_msg(7, &uri, 2, col),
        // Full-sync change: whole document without a range -> overlay stored.
        json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": &uri, "version": 2 },
                "contentChanges": [{ "text": renamed_text }]
            }
        })
        .to_string(),
        hover_msg(8, &uri, 2, col),
        // Range-bearing change: overlay dropped, disk text wins again.
        json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": &uri, "version": 3 },
                "contentChanges": [{
                    "range": { "start": { "line": 2, "character": 4 }, "end": { "line": 2, "character": 10 } },
                    "text": "renamed"
                }]
            }
        })
        .to_string(),
        hover_msg(9, &uri, 2, col),
        // Change with no text at all: also drops the overlay (remove arm).
        json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": &uri, "version": 4 },
                "contentChanges": [{}]
            }
        })
        .to_string(),
        hover_msg(10, &uri, 2, col),
        r#"{"jsonrpc":"2.0","id":99,"method":"shutdown","params":null}"#.to_string(),
        r#"{"jsonrpc":"2.0","method":"exit","params":null}"#.to_string(),
    ];
    let frames = run_session(&root, &messages);

    let before = &response_for(&frames, 7)["result"];
    assert!(!before.is_null(), "hover on disk word resolves: {before}");
    // Overlay renames the call: the word under the cursor no longer
    // resolves against the (disk) graph.
    let with_overlay = &response_for(&frames, 8)["result"];
    assert!(
        with_overlay.is_null(),
        "renamed word unresolved under overlay: {with_overlay}"
    );
    // Range change dropped the overlay: disk word resolves again.
    let after_drop = &response_for(&frames, 9)["result"];
    assert!(
        !after_drop.is_null(),
        "hover resolves again after overlay dropped: {after_drop}"
    );
    let after_textless = &response_for(&frames, 10)["result"];
    assert!(
        !after_textless.is_null(),
        "still disk-backed: {after_textless}"
    );
}

#[test]
fn hover_with_duplicate_declarations_sorts_candidates() {
    let root = scratch("dup-hover");
    // Two declarations of the same name in one file: resolution collects
    // both and orders them (span, then stable id).
    let text = "export function helper(x: string): string {\n  return x;\n}\n\nexport function helper(y: number): number {\n  return y;\n}\n";
    fs::write(root.join("src/services.ts"), text).unwrap();
    let uri = format!("file://{}", root.join("src/services.ts").display());
    // Hover on the second declaration's name (line index 4).
    let line4 = text.lines().nth(4).unwrap();
    let col = (line4.find("helper").unwrap() + 2) as u32;

    let messages = vec![
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#.to_string(),
        json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": &uri, "languageId": "typescript", "version": 1, "text": text } }
        })
        .to_string(),
        hover_msg(7, &uri, 4, col),
        r#"{"jsonrpc":"2.0","id":99,"method":"shutdown","params":null}"#.to_string(),
        r#"{"jsonrpc":"2.0","method":"exit","params":null}"#.to_string(),
    ];
    let frames = run_session(&root, &messages);
    let result = &response_for(&frames, 7)["result"];
    assert!(
        !result.is_null(),
        "duplicate-name hover still resolves: {result}"
    );
}

#[test]
fn protocol_rejects_non_json_and_non_utf8_bodies() {
    // Syntactically invalid JSON body with a correct frame length.
    let bad_json = "Content-Length: 8\r\n\r\nnot json".to_string();
    let mut cursor = Cursor::new(bad_json.into_bytes());
    let err = read_message(&mut cursor).expect_err("invalid JSON rejected");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    assert!(err.to_string().contains("not JSON"), "{err}");

    // Invalid UTF-8 body bytes.
    let mut framed = b"Content-Length: 2\r\n\r\n".to_vec();
    framed.extend_from_slice(&[0xff, 0xfe]);
    let mut cursor = Cursor::new(framed);
    let err = read_message(&mut cursor).expect_err("invalid UTF-8 rejected");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    assert!(err.to_string().contains("not UTF-8"), "{err}");

    // Clean EOF up front is None, not an error.
    let mut cursor = Cursor::new(Vec::new());
    assert!(read_message(&mut cursor).expect("eof").is_none());
}

#[test]
fn log_message_shape() {
    let value = log_message(2, "analysis failed");
    assert_eq!(value["method"], "window/logMessage");
    assert_eq!(value["params"]["type"], 2);
    assert_eq!(value["params"]["message"], "analysis failed");
    assert!(value.get("id").is_none(), "notification has no id: {value}");
}
