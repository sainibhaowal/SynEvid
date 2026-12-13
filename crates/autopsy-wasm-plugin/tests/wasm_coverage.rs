//! Coverage-gap tests for `autopsy-wasm-plugin` (llvm-cov all-targets:
//! lib.rs 71.34% before this batch): module validation failures (size,
//! imports, memory bounds, ABI signatures), loader directory handling,
//! and execution-stage failures (alloc/evaluate/output contract).

use autopsy_domain::{FileUnit, RepoSnapshot, SnapshotId};
use autopsy_plugin_api::{PluginRegistry, VerificationGatePlugin};
use autopsy_wasm_plugin::register_wasm_policy_plugins;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-wasm-cov-{}-{id}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch");
    dir
}

fn candidate() -> RepoSnapshot {
    RepoSnapshot {
        snapshot_id: SnapshotId::new("candidate"),
        revision: "worktree".to_string(),
        config_hash: "config".to_string(),
        file_set_digest: "files".to_string(),
        files: BTreeMap::from([(
            "src/lib.ts".to_string(),
            FileUnit {
                path: "src/lib.ts".to_string(),
                language: "typescript".to_string(),
                content_hash: "content".to_string(),
                is_generated: false,
            },
        )]),
        skipped_oversize_files: Vec::new(),
        traversal_limit_reached: false,
    }
}

/// Builds a WAT module with the standard ABI; `memory_decl`, `alloc_body`
/// and `eval_body` are raw WAT fragments swapped per scenario.
fn module(memory_decl: &str, alloc_body: &str, eval_body: &str, data: &str) -> Vec<u8> {
    let packed = data.len() as u64;
    let escaped = data.replace('\\', "\\\\").replace('"', "\\\"");
    let wat = format!(
        r#"(module
            {memory_decl}
            (func (export "alloc") (param i32) (result i32) {alloc_body})
            (func (export "evaluate") (param i32 i32) (result i64) {eval_body})
            (data (i32.const 0) "{escaped}")
        )"#
    );
    wat::parse_str(wat.replace("{packed}", &packed.to_string())).expect("wat parses")
}

const STD_MEMORY: &str = r#"(memory (export "memory") 1 1)"#;
const EVAL_PACKED: &str = "(i64.const {packed})";
const ALLOC_OK: &str = "(i32.const 1024)";

fn register_one(
    dir: &Path,
    file_name: &str,
    bytes: &[u8],
) -> (PluginRegistry, autopsy_wasm_plugin::WasmPluginLoadReport) {
    let plugin_dir = dir.join(".autopsy/plugins");
    fs::create_dir_all(&plugin_dir).unwrap();
    fs::write(plugin_dir.join(file_name), bytes).unwrap();
    let registry = PluginRegistry::new();
    let report = register_wasm_policy_plugins(&registry, dir);
    (registry, report)
}

const GOOD_OUTPUT: &str = r#"{"gate_id":"wasm.policy","verdict":"PASS","violations_count":0,"summary":"ok","details_json":"{}"}"#;

#[test]
fn loader_validation_rejections() {
    // Oversize module bytes are rejected before parsing.
    let dir = scratch("oversize");
    let huge = vec![0u8; 2 * 1024 * 1024 + 1];
    let (_reg, report) = register_one(&dir, "huge.wasm", &huge);
    assert!(
        report
            .rejected_plugins
            .iter()
            .any(|r| r.contains("exceeds")),
        "{:?}",
        report.rejected_plugins
    );
    assert!(report.loaded_plugin_ids.is_empty());

    // Garbage bytes are rejected as an invalid module.
    let dir = scratch("junk");
    let (_reg, report) = register_one(&dir, "junk.wasm", b"not a wasm module");
    assert_eq!(report.rejected_plugins.len(), 1, "{report:?}");

    // Memory-bound violations.
    for (label, memory_decl) in [
        ("i64", r#"(memory (export "memory") i64 1 1)"#),
        ("min-too-big", r#"(memory (export "memory") 17 17)"#),
        ("no-max", r#"(memory (export "memory") 1)"#),
        ("max-too-big", r#"(memory (export "memory") 1 17)"#),
    ] {
        let dir = scratch(&format!("mem-{label}"));
        let bytes = module(memory_decl, ALLOC_OK, EVAL_PACKED, GOOD_OUTPUT);
        let (_reg, report) = register_one(&dir, "policy.wasm", &bytes);
        assert!(
            report.rejected_plugins.iter().any(|r| r.contains("memory")),
            "{label}: {:?}",
            report.rejected_plugins
        );
    }

    // Memory defined but NOT exported: validation reaches the ABI check.
    let dir = scratch("mem-missing");
    let wat = format!(
        r#"(module
            (memory 1 1)
            (func (export "alloc") (param i32) (result i32) (i32.const 0))
            (func (export "evaluate") (param i32 i32) (result i64) (i64.const {packed}))
        )"#,
        packed = GOOD_OUTPUT.len()
    );
    let (_reg, report) = register_one(&dir, "policy.wasm", &wat::parse_str(&wat).unwrap());
    assert!(
        report
            .rejected_plugins
            .iter()
            .any(|r| r.contains("missing memory")),
        "{:?}",
        report.rejected_plugins
    );
}

#[test]
fn loader_abi_signature_rejections() {
    // Wrong alloc signature (i64 param).
    let dir = scratch("abi-alloc");
    let escaped = GOOD_OUTPUT.replace('\\', "\\\\").replace('"', "\\\"");
    let wat = format!(
        r#"(module
            {STD_MEMORY}
            (func (export "alloc") (param i64) (result i32) (i32.const 0))
            (func (export "evaluate") (param i32 i32) (result i64) {EVAL_PACKED})
            (data (i32.const 0) "{escaped}")
        )"#
    );
    let wat = wat.replace("{packed}", &GOOD_OUTPUT.len().to_string());
    let (_reg, report) = register_one(&dir, "policy.wasm", &wat::parse_str(&wat).unwrap());
    assert!(
        report
            .rejected_plugins
            .iter()
            .any(|r| r.contains("wrong signature")),
        "{:?}",
        report.rejected_plugins
    );

    // Missing evaluate export.
    let dir = scratch("abi-no-eval");
    let wat = format!(
        r#"(module
            {STD_MEMORY}
            (func (export "alloc") (param i32) (result i32) (i32.const 0))
        )"#
    );
    let (_reg, report) = register_one(&dir, "policy.wasm", &wat::parse_str(&wat).unwrap());
    assert!(
        report
            .rejected_plugins
            .iter()
            .any(|r| r.contains("evaluate")),
        "{:?}",
        report.rejected_plugins
    );

    // Wrong evaluate result type (declared i32 result, body matches its own
    // declaration so WAT validates, but the ABI check rejects it).
    let dir = scratch("abi-eval-sig");
    let wat = format!(
        r#"(module
            {STD_MEMORY}
            (func (export "alloc") (param i32) (result i32) (i32.const 0))
            (func (export "evaluate") (param i32 i32) (result i32) (i32.const 0))
        )"#
    );
    let (_reg, report) = register_one(&dir, "policy.wasm", &wat::parse_str(&wat).unwrap());
    assert!(
        report
            .rejected_plugins
            .iter()
            .any(|r| r.contains("wrong signature")),
        "{:?}",
        report.rejected_plugins
    );
}

#[test]
fn loader_directory_edge_cases() {
    // plugins path is a regular file: read_dir error is a rejection, not a panic.
    let dir = scratch("plugins-is-file");
    fs::create_dir_all(dir.join(".autopsy")).unwrap();
    fs::write(dir.join(".autopsy/plugins"), "i am a file").unwrap();
    let registry = PluginRegistry::new();
    let report = register_wasm_policy_plugins(&registry, &dir);
    assert_eq!(report.rejected_plugins.len(), 1, "{report:?}");
    assert!(
        report.rejected_plugins[0].contains("plugins"),
        "{:?}",
        report.rejected_plugins
    );

    // Non-.wasm files and .wasm directories are ignored entirely.
    let dir = scratch("loader-ignores");
    let plugin_dir = dir.join(".autopsy/plugins");
    fs::create_dir_all(&plugin_dir).unwrap();
    fs::write(plugin_dir.join("notes.txt"), "hello").unwrap();
    fs::create_dir_all(plugin_dir.join("nested.wasm")).unwrap();
    let registry = PluginRegistry::new();
    let report = register_wasm_policy_plugins(&registry, &dir);
    assert!(
        report.loaded_plugin_ids.is_empty() && report.rejected_plugins.is_empty(),
        "{report:?}"
    );
}

fn loaded_gate(
    dir: &Path,
    file_name: &str,
    bytes: &[u8],
) -> (PluginRegistry, std::sync::Arc<dyn VerificationGatePlugin>) {
    let (registry, report) = register_one(dir, file_name, bytes);
    assert_eq!(report.loaded_plugin_ids.len(), 1, "{report:?}");
    let gate = registry
        .get_gate("gate.wasm.policy")
        .expect("gate registered");
    (registry, gate)
}

#[test]
fn execution_output_contract_failures() {
    // alloc returns a negative pointer.
    let dir = scratch("exec-neg-alloc");
    let bytes = module(STD_MEMORY, "(i32.const -1)", EVAL_PACKED, GOOD_OUTPUT);
    let (_reg, gate) = loaded_gate(&dir, "policy.wasm", &bytes);
    let err = gate
        .evaluate(None, &candidate())
        .expect_err("negative alloc");
    assert!(err.to_string().contains("negative"), "{err}");

    // alloc returns a pointer beyond the 1-page memory.
    let dir = scratch("exec-far-alloc");
    let bytes = module(STD_MEMORY, "(i32.const 70000)", EVAL_PACKED, GOOD_OUTPUT);
    let (_reg, gate) = loaded_gate(&dir, "policy.wasm", &bytes);
    let err = gate.evaluate(None, &candidate()).expect_err("far alloc");
    assert!(err.to_string().contains("outside linear memory"), "{err}");

    // Output length beyond the cap.
    let dir = scratch("exec-big-output");
    let bytes = module(STD_MEMORY, ALLOC_OK, "(i64.const 600000)", GOOD_OUTPUT);
    let (_reg, gate) = loaded_gate(&dir, "policy.wasm", &bytes);
    let err = gate
        .evaluate(None, &candidate())
        .expect_err("oversized output");
    assert!(err.to_string().contains("output exceeds limit"), "{err}");

    // Output bytes are not JSON.
    let dir = scratch("exec-bad-json");
    let bytes = module(STD_MEMORY, ALLOC_OK, EVAL_PACKED, "not json");
    let (_reg, gate) = loaded_gate(&dir, "policy.wasm", &bytes);
    let err = gate
        .evaluate(None, &candidate())
        .expect_err("invalid json output");
    assert!(
        err.to_string().contains("Output") || err.to_string().contains("invalid"),
        "{err}"
    );

    // Gate id mismatch.
    let mismatch_output = r#"{"gate_id":"wasm.other","verdict":"PASS","violations_count":0,"summary":"ok","details_json":"{}"}"#;
    let dir = scratch("exec-gate-mismatch");
    let bytes = module(STD_MEMORY, ALLOC_OK, EVAL_PACKED, mismatch_output);
    let (_reg, gate) = loaded_gate(&dir, "policy.wasm", &bytes);
    let err = gate
        .evaluate(None, &candidate())
        .expect_err("gate mismatch");
    assert!(err.to_string().contains("does not match"), "{err}");

    // Unsupported verdict string.
    let bad_verdict = r#"{"gate_id":"wasm.policy","verdict":"MAYBE","violations_count":0,"summary":"ok","details_json":"{}"}"#;
    let dir = scratch("exec-bad-verdict");
    let bytes = module(STD_MEMORY, ALLOC_OK, EVAL_PACKED, bad_verdict);
    let (_reg, gate) = loaded_gate(&dir, "policy.wasm", &bytes);
    let err = gate
        .evaluate(None, &candidate())
        .expect_err("unsupported verdict");
    assert!(err.to_string().contains("unsupported verdict"), "{err}");

    // Empty gate_id is filled with the expected one and accepted.
    let empty_gate = r#"{"gate_id":"","verdict":"WARN","violations_count":1,"summary":"careful","details_json":"{}"}"#;
    let dir = scratch("exec-empty-gate");
    let bytes = module(STD_MEMORY, ALLOC_OK, EVAL_PACKED, empty_gate);
    let (_reg, gate) = loaded_gate(&dir, "policy.wasm", &bytes);
    let result = gate
        .evaluate(None, &candidate())
        .expect("empty gate id filled");
    assert_eq!(result.gate_id, "wasm.policy");
    assert_eq!(result.verdict, "WARN");
}

#[test]
fn execution_input_limit() {
    // Oversized snapshot JSON input is refused before alloc.
    // (A fuel-exhaustion loop case is deliberately not exercised: wasmi's
    // interpreter recurses on `loop` bodies and overflows the host stack
    // before fuel traps — measured crash, see evidence notes.)
    let dir = scratch("exec-big-input");
    let bytes = module(STD_MEMORY, ALLOC_OK, EVAL_PACKED, GOOD_OUTPUT);
    let (_reg, gate) = loaded_gate(&dir, "policy.wasm", &bytes);
    let mut huge_candidate = candidate();
    huge_candidate.files.insert(
        "big.txt".to_string(),
        FileUnit {
            path: "big.txt".to_string(),
            language: "typescript".to_string(),
            content_hash: "x".repeat(2_200_000),
            is_generated: false,
        },
    );
    let err = gate
        .evaluate(None, &huge_candidate)
        .expect_err("oversized input");
    assert!(err.to_string().contains("input exceeds limit"), "{err}");
}

#[test]
fn plugin_descriptor_and_capability_fields() {
    let dir = scratch("descriptor");
    let bytes = module(STD_MEMORY, ALLOC_OK, EVAL_PACKED, GOOD_OUTPUT);
    let (registry, gate) = loaded_gate(&dir, "policy.wasm", &bytes);

    // VerificationGatePlugin::gate_id accessor.
    assert_eq!(gate.gate_id(), "wasm.policy");

    // PluginDescriptor surface via the registry capability listing
    // (plugin_id/version/display_name/description are read from it).
    let caps = registry.list_capabilities();
    let entry = caps
        .iter()
        .find(|c| c.plugin_id == "gate.wasm.policy")
        .expect("wasm plugin listed in capabilities");
    assert_eq!(entry.version, "0.2.0", "{entry:?}");
    assert!(entry.display_name.contains("policy"), "{entry:?}");
    assert!(entry.description.contains("WebAssembly"), "{entry:?}");
}

#[test]
fn execution_traps_and_bad_output_pointer() {
    // alloc traps.
    let dir = scratch("exec-alloc-trap");
    let bytes = module(STD_MEMORY, "(unreachable)", EVAL_PACKED, GOOD_OUTPUT);
    let (_reg, gate) = loaded_gate(&dir, "policy.wasm", &bytes);
    let err = gate.evaluate(None, &candidate()).expect_err("alloc trap");
    assert!(err.to_string().contains("execution"), "{err}");

    // evaluate traps.
    let dir = scratch("exec-eval-trap");
    let bytes = module(STD_MEMORY, ALLOC_OK, "(unreachable)", GOOD_OUTPUT);
    let (_reg, gate) = loaded_gate(&dir, "policy.wasm", &bytes);
    let err = gate
        .evaluate(None, &candidate())
        .expect_err("evaluate trap");
    assert!(err.to_string().contains("execution"), "{err}");

    // Packed output pointer far outside linear memory.
    let dir = scratch("exec-output-far");
    let far_packed = format!("{}", (0xFFFF_FFFFu64) << 32 | 4);
    let bytes = module(
        STD_MEMORY,
        ALLOC_OK,
        &format!("(i64.const {far_packed})"),
        GOOD_OUTPUT,
    );
    let (_reg, gate) = loaded_gate(&dir, "policy.wasm", &bytes);
    let err = gate
        .evaluate(None, &candidate())
        .expect_err("output pointer outside memory");
    assert!(err.to_string().contains("outside linear memory"), "{err}");

    // Module whose start section traps: instantiation itself fails at
    // evaluate time (wasmi does not auto-run a "_start" export).
    let dir = scratch("exec-start-trap");
    let wat = format!(
        r#"(module
            {STD_MEMORY}
            (func $boom unreachable)
            (start $boom)
            (func (export "alloc") (param i32) (result i32) (i32.const 1024))
            (func (export "evaluate") (param i32 i32) (result i64) (i64.const {packed}))
            (data (i32.const 0) "{GOOD_OUTPUT}")
        )"#,
        packed = GOOD_OUTPUT.len()
    );
    let escaped = GOOD_OUTPUT.replace('\\', "\\\\").replace('"', "\\\"");
    let wat = wat.replace(&format!("\"{GOOD_OUTPUT}\""), &format!("\"{escaped}\""));
    let bytes = wat::parse_str(&wat).expect("start-trap wat parses");
    let (_reg, gate) = loaded_gate(&dir, "policy.wasm", &bytes);
    let err = gate.evaluate(None, &candidate()).expect_err("start trap");
    assert!(err.to_string().contains("execution"), "{err}");
}
