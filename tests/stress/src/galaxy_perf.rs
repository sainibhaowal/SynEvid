//! Phase 10 gate fixture F-PACK5000: 5,000-commit Galaxy read as a recorded
//! sample set (spec section 4.1), replacing the single-elapsed assert with a
//! p95 over repeated isolated reads of the same packed fixture.
//!
//! Fixture construction mirrors `crates/autopsy-git-engine/src/tests.rs:451`
//! (5,000 linear commits over one empty tree, then `git repack -ad`), but uses
//! git plumbing (`mktree`/`commit-tree`) because the engine's loose-object
//! writer is crate-private. Loose-object measurement (F-LOOSE5000) stays with
//! the engine test's env-gated path (spec section 4.2) — it is a tracked miss
//! on some Windows hosts and must never be hidden by this packed gate.

use crate::resource_meter::sample_resources;
use crate::sample_record::SampleRecord;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};
use tempfile::tempdir;

const COMMITS: usize = 5_000;
const SAMPLES: usize = 30;
const PACKED_BUDGET_MS: f64 = 150.0;

fn git(repo: &Path, args: &[&str], stdin: Option<&str>) -> String {
    let mut cmd = Command::new("git");
    cmd.current_dir(repo)
        .args(args)
        .env("GIT_AUTHOR_NAME", "Perf")
        .env("GIT_AUTHOR_EMAIL", "perf@example.test")
        .env("GIT_COMMITTER_NAME", "Perf")
        .env("GIT_COMMITTER_EMAIL", "perf@example.test")
        .env("GIT_AUTHOR_DATE", "1700000000 +0000")
        .env("GIT_COMMITTER_DATE", "1700000000 +0000");
    if stdin.is_some() {
        cmd.stdin(std::process::Stdio::piped());
    }
    let mut child = cmd
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("git spawn");
    if let Some(input) = stdin {
        use std::io::Write;
        child
            .stdin
            .as_mut()
            .expect("stdin")
            .write_all(input.as_bytes())
            .expect("git stdin");
    }
    let out = child.wait_with_output().expect("git wait");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn build_packed_fixture(repo: &Path) {
    fs::create_dir_all(repo).expect("repo dir");
    git(repo, &["init", "-q"], None);
    let tree = git(repo, &["mktree"], Some(""));
    let mut parent: Option<String> = None;
    for i in 0..COMMITS {
        let message = format!("commit {i}");
        let mut args = vec!["commit-tree", &tree];
        if let Some(p) = &parent {
            args.push("-p");
            args.push(p);
        }
        args.push("-m");
        args.push(&message);
        parent = Some(git(repo, &args, None));
    }
    let head = parent.expect("head");
    git(repo, &["update-ref", "refs/heads/main", &head], None);
    fs::write(repo.join(".git").join("HEAD"), "ref: refs/heads/main\n").expect("HEAD");
    let pack = Command::new("git")
        .args(["repack", "-ad", "-q"])
        .current_dir(repo)
        .output()
        .expect("repack");
    assert!(
        pack.status.success(),
        "git repack failed: {}",
        String::from_utf8_lossy(&pack.stderr)
    );
}

#[test]
#[ignore = "timing-sensitive; run as isolated performance gate (CI performance-gate job)"]
fn test_galaxy_5000_packed_sample_set_p95() {
    let tmp = tempdir().expect("tempdir");
    let repo = tmp.path().join("galaxy5000");
    build_packed_fixture(&repo);

    let reader = autopsy_git_engine::GitGalaxyReader::new(&repo);
    // Warmup: one untimed read so first-touch OS effects are not mixed into the set.
    let warm = reader.read_galaxy(COMMITS).expect("warmup galaxy");
    assert_eq!(warm.total_commits, COMMITS);

    let resources_before = sample_resources();
    let mut samples = Vec::with_capacity(SAMPLES);
    let mut last_digest = String::new();
    for _ in 0..SAMPLES {
        let started = Instant::now();
        let galaxy = reader.read_galaxy(COMMITS).expect("galaxy read");
        samples.push(started.elapsed().as_secs_f64() * 1000.0);
        // GitGalaxy carries no result digest; identify the read by head + count.
        last_digest = format!(
            "blake3:{}",
            blake3::hash(
                format!(
                    "{}:{}",
                    galaxy.head_oid.as_deref().unwrap_or(""),
                    galaxy.total_commits
                )
                .as_bytes()
            )
            .to_hex()
        );
        assert_eq!(galaxy.total_commits, COMMITS);
    }

    // Fixture digest: BLAKE3 over the head ref content identifying this fixture.
    let head_ref = fs::read_to_string(repo.join(".git").join("refs").join("heads").join("main"))
        .expect("head ref");
    let fixture_digest = format!("blake3:{}", blake3::hash(head_ref.as_bytes()).to_hex());

    let record = SampleRecord::from_samples(
        "F-PACK5000",
        &fixture_digest,
        Some(PACKED_BUDGET_MS),
        "warm",
        false,
        &last_digest,
        &samples,
    )
    .expect("sample record")
    .with_memory_high_water(sample_resources().memory_high_water_bytes)
    .with_cpu_ms(sample_resources().cpu_delta_ms(&resources_before));
    record.emit();
    if let Some(hwm) = record.memory_high_water_bytes {
        assert!(
            hwm <= crate::resource_meter::CEILING_HWM_S_BYTES,
            "F-PACK5000 memory ceiling exceeded: {hwm} bytes"
        );
    }

    if cfg!(debug_assertions) {
        assert!(
            record.p95_ms.expect("p95") < Duration::from_secs(30).as_secs_f64() * 1000.0,
            "debug packed galaxy p95 exceeded diagnostic ceiling: {:?} ms",
            record.p95_ms
        );
    } else {
        assert!(
            !record.budget_exhausted,
            "packed 5,000-commit galaxy p95 {:?} ms exceeded {PACKED_BUDGET_MS} ms budget (samples: {samples:?})",
            record.p95_ms
        );
    }
}
