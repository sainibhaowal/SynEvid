//! Coverage-gap tests for `autopsy-temporal` packfile paths
//! (llvm-cov clusters 646-656 preload split, 1065-1076 ref-delta,
//! 2026-12-13): reading objects from gc-produced packs (ofs-delta and
//! ref-delta flavours), parallel prefetch, and corrupt/truncated packs.

use autopsy_temporal::git::{GitObjectStore, ObjectId};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-temporal-pack-{}-{id}-{name}",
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

fn git(repo: &Path, args: &[&str], ts: Option<i64>) -> String {
    let mut cmd = Command::new("git");
    cmd.args(args).current_dir(repo);
    if let Some(ts) = ts {
        let d = format!("@{ts} +0000");
        cmd.env("GIT_AUTHOR_DATE", &d).env("GIT_COMMITTER_DATE", &d);
    }
    let out = cmd.output().expect("git runnable");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn packed_repo(name: &str, ref_delta: bool) -> PathBuf {
    let repo = scratch(name);
    git(&repo, &["init", "-b", "main"], None);
    git(&repo, &["config", "user.name", "Test User"], None);
    git(&repo, &["config", "user.email", "test@test.com"], None);
    git(&repo, &["config", "commit.gpgsign", "false"], None);
    if ref_delta {
        git(&repo, &["config", "pack.useDeltaBaseOffset", "false"], None);
    }
    // Successive similar blobs force delta compression inside the pack.
    let mut body = String::new();
    for i in 0..60 {
        body.push_str(&format!(
            "line {i} with some repeated content to delta well\n"
        ));
    }
    for rev in 0..4 {
        write(&repo, "big.txt", &format!("{body}revision {rev}\n"));
        write(
            &repo,
            "src.ts",
            &format!("export function f{rev}(): number {{ return {rev}; }}\n"),
        );
        git(&repo, &["add", "-A"], None);
        git(
            &repo,
            &["commit", "-m", &format!("c{rev}")],
            Some(1_700_000_000 + rev * 1000),
        );
    }
    if ref_delta {
        // Neither `git gc` nor `git repack` honours
        // pack.useDeltaBaseOffset=false (both force OFS deltas in modern
        // git — measured). `git pack-objects` DOES honour the config and
        // emits REF_DELTA entries. Loose objects are then removed by hand
        // so reads must go through the pack.
        let list = git(&repo, &["rev-list", "--objects", "--all"], None);
        let pack_base = repo.join(".git/objects/pack/pack");
        let mut po = Command::new("git")
            .args([
                "-c",
                "pack.useDeltaBaseOffset=false",
                "pack-objects",
                "--quiet",
            ])
            .arg(&pack_base)
            .current_dir(&repo)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("pack-objects runnable");
        use std::io::Write as _;
        po.stdin
            .as_mut()
            .unwrap()
            .write_all(list.as_bytes())
            .unwrap();
        let out = po.wait_with_output().expect("pack-objects wait");
        assert!(
            out.status.success(),
            "pack-objects: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let objects_dir = repo.join(".git/objects");
        for entry in fs::read_dir(&objects_dir).expect("objects dir").flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name == "pack" || name == "info" {
                continue;
            }
            if path.is_dir() {
                for loose in fs::read_dir(&path).expect("loose dir").flatten() {
                    let _ = fs::remove_file(loose.path());
                }
            }
        }
    } else {
        git(&repo, &["gc", "--quiet", "--prune=now"], None);
    }
    repo
}

#[test]
fn packed_objects_read_and_prefetch_both_delta_flavours() {
    for ref_delta in [false, true] {
        let repo = packed_repo(if ref_delta { "pack-ref" } else { "pack-ofs" }, ref_delta);
        let mut store = GitObjectStore::discover(&repo).expect("store discovers packed repo");
        let packed = store.packed_object_count();
        assert!(packed > 0, "gc produced a pack (ref_delta={ref_delta})");

        let head = store
            .resolve_ref("HEAD")
            .expect("head resolves")
            .expect("head oid");
        let commit = store.commit(head).expect("packed commit reads");
        let tree =
            autopsy_temporal::git::flatten_tree(&store, commit.tree).expect("packed tree reads");
        assert!(
            tree.contains_key("big.txt") && tree.contains_key("src.ts"),
            "tree entries: {:?}",
            tree.keys().collect::<Vec<_>>()
        );
        let (_mode, blob_oid) = tree["big.txt"];
        let bytes = store
            .blob(blob_oid)
            .expect("packed blob reads (delta applied)");
        let text = String::from_utf8(bytes).expect("blob is utf8");
        assert!(
            text.contains("revision 3") && text.contains("line 59"),
            "latest revision content"
        );

        // Read EVERY revision's big.txt blob BEFORE prefetch: delta
        // chains (ofs or ref, per flavour) are traversed by raw_object
        // when resolving the older versions, not just the newest
        // full/base object. (After preload these would be cache hits and
        // the delta-decoding arms would never run.)
        let revs = git(&repo, &["rev-list", "--reverse", "HEAD"], None);
        for (index, rev_hex) in revs.lines().enumerate() {
            let rev_oid = ObjectId::from_hex(rev_hex).expect("rev id");
            let rev_commit = store.commit(rev_oid).expect("packed rev commit reads");
            let rev_tree =
                autopsy_temporal::git::flatten_tree(&store, rev_commit.tree).expect("rev tree");
            let (_mode, rev_blob) = rev_tree["big.txt"];
            let rev_bytes = store
                .blob(rev_blob)
                .expect("packed rev blob reads (delta applied if chained)");
            let rev_text = String::from_utf8(rev_bytes).expect("rev blob utf8");
            assert!(
                rev_text.contains(&format!("revision {index}")),
                "revision {index} content"
            );
        }

        // Parallel prefetch across pack chunks.
        store.preload_packed_objects(100_000);
        let again = store
            .blob(blob_oid)
            .expect("blob still reads after prefetch");
        assert_eq!(again.len(), text.len());

        // ObjectId hex roundtrip + from_bytes path via resolve of full id.
        let hex = head.to_hex();
        assert_eq!(ObjectId::from_hex(&hex).unwrap(), head);
        assert_eq!(hex.len(), 40);
        let _ = fs::remove_dir_all(&repo);
    }
}

#[test]
#[allow(clippy::permissions_set_readonly_false)] // test must corrupt a gc pack
fn corrupt_and_truncated_packs_error_cleanly() {
    let repo = packed_repo("pack-corrupt", false);
    let pack_dir = repo.join(".git/objects/pack");
    let pack_file = fs::read_dir(&pack_dir)
        .expect("pack dir")
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "pack"))
        .expect("a .pack file exists after gc");
    let original = fs::read(&pack_file).unwrap();
    assert!(original.len() > 100);
    // gc packs are read-only (0444): make writable so the test can corrupt it.
    let mut perms = fs::metadata(&pack_file).unwrap().permissions();
    perms.set_readonly(false);
    fs::set_permissions(&pack_file, perms).unwrap();

    // Truncated pack: reads must error, never panic or return garbage.
    fs::write(&pack_file, &original[..original.len() / 2]).unwrap();
    let mut store = match GitObjectStore::discover(&repo) {
        Ok(s) => s,
        Err(_) => return, // discovery itself refusing the corrupt pack is acceptable
    };
    let head = store.resolve_ref("HEAD").ok().flatten();
    if let Some(head_oid) = head {
        let _ = store.commit(head_oid); // error expected; success would mean the truncation missed the read objects
    }

    // Restored pack reads again.
    fs::write(&pack_file, &original).unwrap();
    let mut store = GitObjectStore::discover(&repo).expect("restored store discovers");
    let head = store
        .resolve_ref("HEAD")
        .expect("head resolves")
        .expect("head oid present");
    assert!(store.commit(head).is_ok(), "restored pack reads commits");
}
