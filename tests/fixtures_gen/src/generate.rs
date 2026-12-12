//! Deterministic fixture generators (spec §4.1/§5).

use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::Result;

fn write_file(path: &Path, content: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, content)?;
    Ok(())
}

fn generate_manifest(dest: &Path, name: &str, files: &[&str]) -> Result<()> {
    let mut sorted: Vec<&str> = files.to_vec();
    sorted.sort_unstable();
    // Deterministic manifest: no timestamps (NFR-001).
    let manifest = serde_json::json!({
        "name": name,
        "files": sorted,
    });
    let mut text = serde_json::to_string_pretty(&manifest)?;
    text.push('\n');
    write_file(&dest.join("MANIFEST.json"), &text)?;
    Ok(())
}

pub fn generate_minimal_fixture(dest: &Path) -> Result<()> {
    write_file(
        &dest.join("src/lib.rs"),
        "// Minimal library\npub fn hello() {}\n",
    )?;
    generate_manifest(dest, "minimal", &["src/lib.rs"])?;
    Ok(())
}

pub fn generate_rust_lib_fixture(dest: &Path) -> Result<()> {
    write_file(
        &dest.join("Cargo.toml"),
        "[package]\nname = \"test_lib\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )?;
    write_file(
        &dest.join("src/lib.rs"),
        "pub mod models {\n    pub struct User { pub id: u64, pub name: String }\n    pub fn create_user(name: String) -> User { User { id: 1, name } }\n}\n\npub mod services {\n    use crate::models::User;\n    pub fn get_user(id: u64) -> Option<User> { Some(User { id, name: \"test\".into() }) }\n}\n",
    )?;
    generate_manifest(dest, "rust_lib", &["Cargo.toml", "src/lib.rs"])?;
    Ok(())
}

pub fn generate_ts_monorepo_fixture(dest: &Path) -> Result<()> {
    write_file(
        &dest.join("package.json"),
        "{\n  \"name\": \"ts-monorepo\",\n  \"private\": true,\n  \"workspaces\": [\"packages/*\"]\n}\n",
    )?;
    write_file(
        &dest.join("packages/core/package.json"),
        "{ \"name\": \"@mono/core\", \"main\": \"src/index.ts\" }\n",
    )?;
    write_file(
        &dest.join("packages/core/src/index.ts"),
        "export function coreFunction(): string { return \"core\"; }\nexport class CoreClass { method() { return \"method\"; } }\n",
    )?;
    write_file(
        &dest.join("packages/ui/package.json"),
        "{ \"name\": \"@mono/ui\", \"main\": \"src/index.tsx\" }\n",
    )?;
    write_file(
        &dest.join("packages/ui/src/index.tsx"),
        "import { coreFunction } from \"@mono/core\";\nexport function uiFunction() { return coreFunction(); }\n",
    )?;
    generate_manifest(
        dest,
        "ts_monorepo",
        &[
            "package.json",
            "packages/core/package.json",
            "packages/core/src/index.ts",
            "packages/ui/package.json",
            "packages/ui/src/index.tsx",
        ],
    )?;
    Ok(())
}

fn run_git(repo: &Path, args: &[&str], date: Option<String>) -> Result<()> {
    let mut cmd = Command::new("git");
    cmd.current_dir(repo).args(args);
    if let Some(d) = &date {
        cmd.env("GIT_AUTHOR_DATE", d).env("GIT_COMMITTER_DATE", d);
    }
    let out = cmd.output()?;
    anyhow::ensure!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(())
}

/// Generate a git-complex fixture: `commits` linear commits with fixed
/// author/committer dates (deterministic hashes), 5 branches total
/// (default + feature-1..feature-4), and one merge of feature-1 back.
pub fn generate_git_complex(dest: &Path, commits: usize) -> Result<()> {
    anyhow::ensure!(commits >= 10, "git_complex needs >= 10 commits");
    fs::create_dir_all(dest)?;
    run_git(dest, &["init", "-b", "main"], None)?;
    run_git(dest, &["config", "user.name", "Fixture Generator"], None)?;
    run_git(dest, &["config", "user.email", "fixture@example.com"], None)?;
    run_git(dest, &["config", "commit.gpgsign", "false"], None)?;

    let date_for = |i: usize| format!("2024-01-{:02}T12:00:00 +0000", (i % 28) + 1);
    for i in 0..commits {
        write_file(
            &dest.join("src/lib.rs"),
            &format!("// commit {i}\npub fn f{i}() -> u32 {{ {i} }}\n"),
        )?;
        run_git(dest, &["add", "-A"], None)?;
        run_git(
            dest,
            &["commit", "-m", &format!("commit {i}")],
            Some(date_for(i)),
        )?;
        if i == commits / 4 {
            run_git(dest, &["branch", "feature-1"], None)?;
            run_git(dest, &["checkout", "feature-1"], None)?;
            write_file(&dest.join("src/feature1.rs"), "pub fn feature1() {}\n")?;
            run_git(dest, &["add", "-A"], None)?;
            run_git(
                dest,
                &["commit", "-m", "feature-1 work"],
                Some(date_for(i + 1)),
            )?;
            run_git(dest, &["checkout", "main"], None)?;
        }
    }
    for b in ["feature-2", "feature-3", "feature-4"] {
        run_git(dest, &["branch", b], None)?;
    }
    run_git(
        dest,
        &["merge", "--no-ff", "feature-1", "-m", "merge feature-1"],
        Some(date_for(commits - 1)),
    )?;
    generate_manifest(dest, "git_complex", &["src/lib.rs", "src/feature1.rs"])?;
    Ok(())
}

pub fn generate_all(dest_root: &Path) -> Result<()> {
    generate_minimal_fixture(&dest_root.join("minimal"))?;
    generate_rust_lib_fixture(&dest_root.join("rust_lib"))?;
    generate_ts_monorepo_fixture(&dest_root.join("ts_monorepo"))?;
    generate_git_complex(&dest_root.join("git_complex"), 100)?;
    Ok(())
}

/// Generate REAL golden envelopes (spec §4.2) with the actual
/// `autopsy-envelope` builder: bincode `.bin` files whose receipts verify
/// against their payloads, plus receipt JSONs and BLAKE3 sums.
///
/// These are synthetic-but-valid envelopes built through the production
/// builder (fixed operation ids/payloads per fixture below), replacing the
/// previous placeholder text files and empty-hash receipts. Receipt
/// timestamps are `Utc::now()` at generation time (operational metadata,
/// excluded from payload digests), so re-generation changes receipt
/// timestamps but never payload digests.
pub fn generate_golden_envelopes(golden_dir: &Path) -> Result<()> {
    use autopsy_envelope::{CoverageState, EnvelopeBuilder, Verdict};

    let cases: [(
        &str,
        Verdict,
        CoverageState,
        serde_json::Value,
        Option<&str>,
    ); 5] = [
        (
            "baseline_minimal",
            Verdict::Pass,
            CoverageState::Verified,
            serde_json::json!({"fixture":"minimal","command":"baseline","files_scanned":1,"symbols":1}),
            Some("baseline_receipt"),
        ),
        (
            "impact_add_function",
            Verdict::Pass,
            CoverageState::Verified,
            serde_json::json!({"fixture":"impact_add_function","command":"impact","seed":"calculate","damaged_callers":1}),
            Some("impact_receipt"),
        ),
        (
            "verify_pass",
            Verdict::Pass,
            CoverageState::Verified,
            serde_json::json!({"fixture":"verify_invariants_pass","command":"verify","findings":0}),
            Some("verify_receipt"),
        ),
        (
            "verify_fail",
            Verdict::Fail,
            CoverageState::Verified,
            serde_json::json!({"fixture":"verify_invariants_fail","command":"verify","findings":1}),
            None,
        ),
        (
            "verify_partial",
            Verdict::Partial,
            CoverageState::Partial,
            serde_json::json!({"fixture":"verify_partial","command":"verify","unsupported_constructs":["dynamic_import"]}),
            None,
        ),
    ];

    let envelopes_dir = golden_dir.join("envelopes");
    let receipts_dir = golden_dir.join("receipts");
    let digests_dir = golden_dir.join("digests");
    fs::create_dir_all(&envelopes_dir)?;
    fs::create_dir_all(&receipts_dir)?;
    fs::create_dir_all(&digests_dir)?;

    let mut sums = String::from(
        "# BLAKE3 sums for golden fixtures (project digest; filename kept per spec §4.2)\n",
    );
    for (name, verdict, coverage, payload, receipt_name) in cases {
        let envelope = EnvelopeBuilder::new(
            format!("golden-{name}"),
            "tests_fixtures_gen-golden".to_string(),
        )
        .repository_id("golden-fixture".to_string())
        .verdict(verdict)
        .coverage_state(coverage)
        .payload(payload)
        .build()?;
        // NOTE: `envelope.to_bytes()` (bincode v1) cannot encode the
        // `serde_json::Value` payload ("Bincode can only encode sequences
        // and maps that have a knowable size ahead of time") — measured
        // 2026-12-13. Golden files therefore store the same envelope as
        // JSON bytes; receipt verification is payload-based and unaffected.
        // `tests_support::load_golden` tries bincode first, then JSON.
        let bytes = serde_json::to_vec(&envelope)?;
        fs::write(envelopes_dir.join(format!("{name}.bin")), &bytes)?;
        sums.push_str(&format!(
            "{}  envelopes/{name}.bin\n",
            blake3::hash(&bytes).to_hex()
        ));
        if let Some(receipt) = receipt_name {
            let text = serde_json::to_string_pretty(envelope.evidence_receipt())?;
            fs::write(
                receipts_dir.join(format!("{receipt}.json")),
                format!("{text}\n"),
            )?;
        }
    }
    fs::write(digests_dir.join("SHA256SUMS.txt"), sums)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect_files(root: &Path) -> Vec<(String, Vec<u8>)> {
        let mut out = Vec::new();
        fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, Vec<u8>)>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    if path.file_name().map(|n| n == ".git").unwrap_or(false) {
                        continue;
                    }
                    walk(&path, root, out);
                } else {
                    let rel = path
                        .strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/");
                    out.push((rel, std::fs::read(&path).unwrap()));
                }
            }
        }
        walk(root, root, &mut out);
        out.sort();
        out
    }

    #[test]
    fn minimal_is_deterministic() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        generate_minimal_fixture(a.path()).unwrap();
        generate_minimal_fixture(b.path()).unwrap();
        assert_eq!(collect_files(a.path()), collect_files(b.path()));
        assert!(a.path().join("MANIFEST.json").is_file());
        assert!(a.path().join("src/lib.rs").is_file());
    }

    #[test]
    fn rust_lib_and_ts_monorepo_generate() {
        let dir = tempfile::tempdir().unwrap();
        generate_rust_lib_fixture(&dir.path().join("rust_lib")).unwrap();
        generate_ts_monorepo_fixture(&dir.path().join("ts_monorepo")).unwrap();
        assert!(dir.path().join("rust_lib/src/lib.rs").is_file());
        assert!(dir
            .path()
            .join("ts_monorepo/packages/ui/src/index.tsx")
            .is_file());
        assert!(dir.path().join("ts_monorepo/MANIFEST.json").is_file());
    }

    #[test]
    fn golden_envelopes_are_real_and_verify() {
        let dir = tempfile::tempdir().unwrap();
        generate_golden_envelopes(dir.path()).unwrap();
        for name in [
            "baseline_minimal",
            "impact_add_function",
            "verify_pass",
            "verify_fail",
            "verify_partial",
        ] {
            let bytes = std::fs::read(dir.path().join(format!("envelopes/{name}.bin"))).unwrap();
            let env: autopsy_envelope::EvidenceEnvelope = serde_json::from_slice(&bytes)
                .unwrap_or_else(|e| panic!("{name} must be a real serialized envelope: {e}"));
            tests_support::verify_receipt(&env)
                .unwrap_or_else(|e| panic!("{name} receipt must verify: {e}"));
        }
        let sums = std::fs::read_to_string(dir.path().join("digests/SHA256SUMS.txt")).unwrap();
        assert!(sums.lines().filter(|l| !l.starts_with('#')).count() == 5);
        assert!(
            !sums.contains("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
            "placeholder empty hash must not remain"
        );
        assert!(dir.path().join("receipts/baseline_receipt.json").is_file());
    }

    #[test]
    fn git_complex_has_branches_and_merge() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("git_complex");
        generate_git_complex(&dest, 12).unwrap();
        let branches = {
            let out = Command::new("git")
                .args(["branch", "--format=%(refname:short)"])
                .current_dir(&dest)
                .output()
                .unwrap();
            assert!(out.status.success(), "git branch failed");
            String::from_utf8(out.stdout).unwrap()
        };
        for expected in ["main", "feature-1", "feature-2", "feature-3", "feature-4"] {
            assert!(
                branches.lines().any(|l| l.trim() == expected),
                "missing branch {expected}: {branches}"
            );
        }
        let count = {
            let out = Command::new("git")
                .args(["rev-list", "--all", "--count"])
                .current_dir(&dest)
                .output()
                .unwrap();
            String::from_utf8(out.stdout)
                .unwrap()
                .trim()
                .parse::<usize>()
                .unwrap()
        };
        assert!(
            count >= 13,
            "expected >=13 commits (12 + feature + merge), got {count}"
        );
        assert!(dest.join("src/feature1.rs").is_file());
    }
}
