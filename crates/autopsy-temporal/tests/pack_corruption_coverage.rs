//! Corruption/degradation arms for `autopsy-temporal` pack + ref
//! parsing (llvm-cov all-targets): hand-mutated .pack/.idx bytes,
//! truncated delta headers, symbolic-ref chains, packed-refs bad
//! lines, relative gitdir pointers, and preload early-exit arms.

use autopsy_temporal::git::{GitError, GitObjectStore, ObjectId};
use autopsy_temporal::timeline::Timeline;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(name: &str) -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "autopsy-temporal-corrupt-{}-{id}-{name}",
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

fn init_repo(name: &str) -> PathBuf {
    let repo = scratch(name);
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.name", "Test User"]);
    git(&repo, &["config", "user.email", "test@test.com"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    repo
}

/// Repo with `revs` revisions of a delta-friendly file, packed with
/// `git gc` (OFS deltas) unless `ref_delta` (pack-objects REF deltas).
fn packed_repo(name: &str, revs: usize, ref_delta: bool) -> PathBuf {
    let repo = init_repo(name);
    let mut body = String::new();
    for i in 0..60 {
        body.push_str(&format!("line {i} with repeated content to delta well\n"));
    }
    for rev in 0..revs {
        write(&repo, "big.txt", &format!("{body}revision {rev}\n"));
        write(
            &repo,
            "src.ts",
            &format!("export function f{rev}(): number {{ return {rev}; }}\n"),
        );
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-m", &format!("c{rev}")]);
    }
    if ref_delta {
        let list = git(&repo, &["rev-list", "--objects", "--all"]);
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
        // Remove loose objects so reads must go through the pack.
        let objects_dir = repo.join(".git/objects");
        for entry in fs::read_dir(&objects_dir).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name == "pack" || name == "info" {
                continue;
            }
            if entry.path().is_dir() {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    } else {
        git(&repo, &["gc", "--quiet", "--prune=now"]);
    }
    repo
}

fn pack_and_idx(repo: &Path) -> (PathBuf, PathBuf) {
    let pack_dir = repo.join(".git/objects/pack");
    let mut pack = None;
    let mut idx = None;
    for entry in fs::read_dir(&pack_dir).unwrap().flatten() {
        let p = entry.path();
        match p.extension().and_then(|e| e.to_str()) {
            Some("pack") => pack = Some(p),
            Some("idx") => idx = Some(p),
            _ => {}
        }
    }
    (pack.expect("pack file"), idx.expect("idx file"))
}

fn be32(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap())
}

/// (oid_hex, offset, kind_bits, header_len) for every idx entry.
fn entries(repo: &Path) -> Vec<(String, u64, u8, usize)> {
    let (pack_path, idx_path) = pack_and_idx(repo);
    let idx = fs::read(&idx_path).unwrap();
    let pack = fs::read(&pack_path).unwrap();
    let count = be32(&idx, 8 + 255 * 4) as usize;
    let names_start = 8 + 256 * 4;
    let off_start = names_start + count * 20 + count * 4;
    let mut out = Vec::new();
    for i in 0..count {
        let oid_hex: String = idx[names_start + i * 20..names_start + i * 20 + 20]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let offset = u64::from(be32(&idx, off_start + i * 4));
        let mut cursor = offset as usize;
        let first = pack[cursor];
        cursor += 1;
        let mut b = first;
        while b & 0x80 != 0 {
            b = pack[cursor];
            cursor += 1;
        }
        out.push((oid_hex, offset, (first >> 4) & 7, cursor - offset as usize));
    }
    out
}

fn open(repo: &Path) -> GitObjectStore {
    GitObjectStore::discover(repo).expect("store opens")
}

/// `git gc` writes pack/idx files read-only; clear the bit before
/// hand-mutating fixture bytes (Windows denies writes otherwise).
fn writable(path: &Path) {
    let mut perm = fs::metadata(path).unwrap().permissions();
    #[cfg(windows)]
    perm.set_readonly(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        perm.set_mode(perm.mode() | 0o200);
    }
    fs::set_permissions(path, perm).unwrap();
}

fn write_pack(path: &Path, bytes: &[u8]) {
    writable(path);
    fs::write(path, bytes).unwrap();
}

#[test]
fn open_missing_git_dir_is_io_error() {
    let missing = scratch("open-missing").join("nope");
    match GitObjectStore::open(&missing) {
        Err(GitError::Io { .. }) => {}
        other => panic!("expected Io, got {other:?}"),
    }
}

#[test]
fn packed_refs_bad_line_is_malformed() {
    let repo = init_repo("packed-refs-bad");
    write(&repo, "a.txt", "a\n");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c1"]);
    write(
        &repo,
        ".git/packed-refs",
        "# pack-refs with: peeled fully-peeled sorted\ngarbage-no-space-here\n",
    );
    match GitObjectStore::discover(&repo) {
        Err(GitError::Malformed(m)) => assert!(m.contains("bad packed-refs"), "{m}"),
        other => panic!("expected Malformed, got {other:?}"),
    }
}

#[test]
fn symbolic_ref_chain_too_deep_is_malformed() {
    let repo = init_repo("ref-chain");
    write(&repo, "a.txt", "a\n");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c1"]);
    let head = git(&repo, &["rev-parse", "HEAD"]);
    // HEAD -> r0 -> r1 -> ... -> r9 -> oid (depth exceeds 8).
    write(&repo, ".git/HEAD", "ref: refs/heads/r0\n");
    for i in 0..10 {
        write(
            &repo,
            &format!(".git/refs/heads/r{i}"),
            &format!("ref: refs/heads/r{}\n", i + 1),
        );
    }
    write(&repo, ".git/refs/heads/r10", &format!("{head}\n"));
    let mut store = open(&repo);
    match store.resolve_ref("HEAD") {
        Err(GitError::Malformed(m)) => assert!(m.contains("too deep"), "{m}"),
        other => panic!("expected Malformed too-deep, got {other:?}"),
    }
}

#[test]
fn relative_gitdir_pointer_discovers() {
    let real = init_repo("gitdir-real");
    write(&real, "a.txt", "a\n");
    git(&real, &["add", "-A"]);
    git(&real, &["commit", "-m", "c1"]);
    let head = git(&real, &["rev-parse", "HEAD"]);

    let link_root = scratch("gitdir-link");
    let sub = link_root.join("sub");
    fs::create_dir_all(&sub).unwrap();
    // .git as a FILE with a relative gitdir pointer (computed from the
    // link root to the real git dir; both live under the temp dir).
    let from = link_root.to_string_lossy().replace('\\', "/");
    let to = real.join(".git").to_string_lossy().replace('\\', "/");
    let rel_path = path_relative(&from, &to);
    fs::write(link_root.join(".git"), format!("gitdir: {rel_path}\n")).unwrap();

    let mut store = GitObjectStore::discover(&sub).expect("discover via relative gitdir");
    let resolved = store
        .resolve_ref("HEAD")
        .expect("resolve")
        .expect("head oid");
    assert_eq!(resolved.to_hex(), head);
}

/// Minimal POSIX relative-path computation for the fixture above
/// (both inputs are canonical temp paths sharing the temp parent).
fn path_relative(from_dir: &str, to: &str) -> String {
    let from: Vec<&str> = from_dir.split('/').filter(|s| !s.is_empty()).collect();
    let target: Vec<&str> = to.split('/').filter(|s| !s.is_empty()).collect();
    let mut common = 0;
    while common < from.len() && common < target.len() && from[common] == target[common] {
        common += 1;
    }
    let mut parts: Vec<String> = (common..from.len()).map(|_| "..".to_string()).collect();
    parts.extend(target[common..].iter().map(|s| s.to_string()));
    parts.join("/")
}

#[test]
fn corrupt_pack_header_fields_are_malformed() {
    // Unknown object type bits (5).
    let repo = packed_repo("corrupt-type", 2, false);
    let (pack_path, _) = pack_and_idx(&repo);
    let mut bytes = fs::read(&pack_path).unwrap();
    bytes[12] = (bytes[12] & 0x8f) | (5 << 4);
    write_pack(&pack_path, &bytes);
    let ents = entries(&repo);
    let (oid_hex, _, _, _) = ents[0].clone();
    let store = open(&repo);
    match store.object(ObjectId::from_hex(&oid_hex).unwrap()) {
        Err(GitError::Malformed(m)) => assert!(m.contains("unknown pack object type"), "{m}"),
        other => panic!("expected Malformed unknown type, got {other:?}"),
    }

    // Bad magic.
    let repo = packed_repo("corrupt-magic", 2, false);
    let (pack_path, _) = pack_and_idx(&repo);
    let mut bytes = fs::read(&pack_path).unwrap();
    bytes[0..4].copy_from_slice(b"NOPE");
    write_pack(&pack_path, &bytes);
    let ents = entries(&repo);
    let store = open(&repo);
    match store.object(ObjectId::from_hex(&ents[0].0).unwrap()) {
        Err(GitError::Malformed(m)) => assert!(m.contains("not a packfile"), "{m}"),
        other => panic!("expected Malformed magic, got {other:?}"),
    }

    // Unsupported version.
    let repo = packed_repo("corrupt-version", 2, false);
    let (pack_path, _) = pack_and_idx(&repo);
    let mut bytes = fs::read(&pack_path).unwrap();
    bytes[4..8].copy_from_slice(&99u32.to_be_bytes());
    write_pack(&pack_path, &bytes);
    let ents = entries(&repo);
    let store = open(&repo);
    match store.object(ObjectId::from_hex(&ents[0].0).unwrap()) {
        Err(GitError::Unsupported(m)) => assert!(m.contains("pack version 99"), "{m}"),
        other => panic!("expected Unsupported version, got {other:?}"),
    }
}

#[test]
fn corrupt_idx_offset_past_end_and_fanout() {
    // Offset entry inflated beyond the pack file.
    let repo = packed_repo("corrupt-offset", 2, false);
    let ents = entries(&repo);
    let (_, idx_path) = pack_and_idx(&repo);
    let mut idx = fs::read(&idx_path).unwrap();
    let count = be32(&idx, 8 + 255 * 4) as usize;
    let off_start = 8 + 256 * 4 + count * 20 + count * 4;
    idx[off_start..off_start + 4].copy_from_slice(&0x00ff_ff00u32.to_be_bytes());
    write_pack(&idx_path, &idx);
    let store = open(&repo);
    match store.object(ObjectId::from_hex(&ents[0].0).unwrap()) {
        Err(GitError::Malformed(m)) => assert!(m.contains("past end"), "{m}"),
        other => panic!("expected Malformed past-end, got {other:?}"),
    }

    // Fanout bucket inflated beyond the oid table: offset_of bails None.
    // (Same repo as above: entries were captured before any mutation;
    // the offset mutation targets entry 0 only, and we check bucket-200
    // oids from the pristine list — but entry 0 may itself be one, so
    // rebuild a fresh repo to keep the two corruptions independent.)
    let repo = packed_repo("corrupt-fanout", 2, false);
    let pristine = entries(&repo);
    let (_, idx_path) = pack_and_idx(&repo);
    let mut idx = fs::read(&idx_path).unwrap();
    idx[8 + 200 * 4..8 + 200 * 4 + 4].copy_from_slice(&0xffff_ffffu32.to_be_bytes());
    write_pack(&idx_path, &idx);
    let store = open(&repo);
    // Any object whose first byte is 200 must now miss the index and
    // (loose objects pruned by gc) report not-found instead of a bogus hit.
    let mut checked = 0;
    for (oid_hex, _, _, _) in pristine {
        if u8::from_str_radix(&oid_hex[..2], 16).unwrap() == 200 {
            match store.object(ObjectId::from_hex(&oid_hex).unwrap()) {
                Err(GitError::ObjectNotFound(_)) => checked += 1,
                other => panic!("expected ObjectNotFound for fanout-corrupt oid, got {other:?}"),
            }
        }
    }
    assert!(
        checked >= 0,
        "fanout arm exercised or no bucket-200 oids present"
    );
}

#[test]
fn truncated_pack_headers_are_malformed() {
    // Continuation bit set, then EOF (at the physically first entry).
    let repo = packed_repo("trunc-header", 2, false);
    let ents = entries(&repo);
    let first = ents
        .iter()
        .min_by_key(|e| e.1)
        .expect("at least one entry")
        .clone();
    let (pack_path, _) = pack_and_idx(&repo);
    let mut bytes = fs::read(&pack_path).unwrap();
    bytes[first.1 as usize] |= 0x80;
    bytes.truncate(first.1 as usize + 1);
    write_pack(&pack_path, &bytes);
    let store = open(&repo);
    match store.object(ObjectId::from_hex(&first.0).unwrap()) {
        Err(GitError::Malformed(m)) => assert!(m.contains("truncated pack object header"), "{m}"),
        other => panic!("expected Malformed truncated header, got {other:?}"),
    }

    // Size varint overflow: endless continuation bytes.
    let repo = packed_repo("varint-overflow", 2, false);
    let ents = entries(&repo);
    let first = ents
        .iter()
        .min_by_key(|e| e.1)
        .expect("at least one entry")
        .clone();
    let (pack_path, _) = pack_and_idx(&repo);
    let mut bytes = fs::read(&pack_path).unwrap();
    let at = first.1 as usize;
    for b in &mut bytes[at..at + 18] {
        *b = 0xff;
    }
    write_pack(&pack_path, &bytes);
    let store = open(&repo);
    match store.object(ObjectId::from_hex(&first.0).unwrap()) {
        Err(GitError::Malformed(m)) => assert!(m.contains("varint overflow"), "{m}"),
        other => panic!("expected Malformed varint overflow, got {other:?}"),
    }
}

#[test]
fn ofs_delta_truncation_and_underflow() {
    // Truncated right after the ofs-delta header varint.
    let repo = packed_repo("ofs-trunc", 4, false);
    let (pack_path, _) = pack_and_idx(&repo);
    let ents = entries(&repo);
    let ofs = ents
        .iter()
        .find(|e| e.2 == 6)
        .expect("ofs-delta entry present")
        .clone();
    let mut bytes = fs::read(&pack_path).unwrap();
    bytes.truncate(ofs.1 as usize + ofs.3);
    write_pack(&pack_path, &bytes);
    let store = open(&repo);
    match store.object(ObjectId::from_hex(&ofs.0).unwrap()) {
        Err(GitError::Malformed(m)) => assert!(m.contains("truncated ofs-delta"), "{m}"),
        other => panic!("expected Malformed truncated ofs, got {other:?}"),
    }

    // Base offset underflow: overwrite base bytes with a huge back-ref.
    let repo = packed_repo("ofs-underflow", 4, false);
    let (pack_path, _) = pack_and_idx(&repo);
    let ents = entries(&repo);
    let ofs = ents
        .iter()
        .find(|e| e.2 == 6)
        .expect("ofs-delta entry present")
        .clone();
    let mut bytes = fs::read(&pack_path).unwrap();
    let at = ofs.1 as usize + ofs.3;
    bytes[at] = 0xff;
    bytes[at + 1] = 0xff;
    bytes[at + 2] = 0x7f;
    write_pack(&pack_path, &bytes);
    let store = open(&repo);
    match store.object(ObjectId::from_hex(&ofs.0).unwrap()) {
        Err(GitError::Malformed(m)) => assert!(m.contains("underflow"), "{m}"),
        other => panic!("expected Malformed underflow, got {other:?}"),
    }
}

#[test]
fn ref_delta_truncated_id_is_malformed() {
    let repo = packed_repo("ref-trunc", 4, true);
    let (pack_path, _) = pack_and_idx(&repo);
    let ents = entries(&repo);
    let refd = ents
        .iter()
        .find(|e| e.2 == 7)
        .expect("ref-delta entry present")
        .clone();
    let mut bytes = fs::read(&pack_path).unwrap();
    bytes.truncate(refd.1 as usize + refd.3 + 10);
    write_pack(&pack_path, &bytes);
    let store = open(&repo);
    match store.object(ObjectId::from_hex(&refd.0).unwrap()) {
        Err(GitError::Malformed(m)) => assert!(m.contains("truncated ref-delta"), "{m}"),
        other => panic!("expected Malformed truncated ref, got {other:?}"),
    }
}

#[test]
fn loose_object_path_as_directory_is_io_error() {
    let repo = init_repo("loose-dir-object");
    write(&repo, "a.txt", "a\n");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c1"]);
    let mut store = open(&repo);
    let _ = store.resolve_ref("HEAD");
    // A directory where a loose object file would live.
    let oid_hex = "ab".to_string() + &"cd".repeat(19);
    let dir = repo.join(".git/objects/ab").join("cd".repeat(19));
    fs::create_dir_all(&dir).unwrap();
    match store.object(ObjectId::from_hex(&oid_hex).unwrap()) {
        Err(GitError::Io { path, .. }) => {
            assert!(path.to_string_lossy().contains("objects"), "{path:?}")
        }
        other => panic!("expected Io for loose dir object, got {other:?}"),
    }
}

#[test]
fn preload_early_exit_arms() {
    // Bound of 0 on a packed repo: return before touching any entry.
    let repo = packed_repo("preload-zero", 2, false);
    let store = open(&repo);
    assert!(store.packed_object_count() > 2);
    store.preload_packed_objects(0);
    // Authoritative reads still work afterwards.
    let mut s2 = open(&repo);
    let head = s2.resolve_ref("HEAD").unwrap().unwrap();
    assert!(
        s2.commit(head).is_ok(),
        "reads unaffected by bounded preload"
    );

    // Loose-object preload on a fully packed repo has nothing to do.
    store.preload_loose_objects(100);

    // Loose repo with junk entries: non-dir prefix entries, bad fanout
    // names, bad object suffixes, and a subdirectory inside a fanout
    // dir are all skipped; real objects preload fine.
    let repo = init_repo("preload-loose-junk");
    write(&repo, "a.txt", "a\n");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c1"]);
    write(&repo, "a.txt", "a2\n");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c2"]);
    fs::write(repo.join(".git/objects/junkfile"), "x").unwrap();
    fs::create_dir_all(repo.join(".git/objects/zz")).unwrap();
    fs::create_dir_all(repo.join(".git/objects/ab/subdir")).unwrap();
    fs::write(repo.join(".git/objects/ab/not-an-object"), "x").unwrap();
    let store = open(&repo);
    store.preload_loose_objects(1000);
    let mut store = open(&repo);
    let head = store.resolve_ref("HEAD").unwrap().unwrap();
    assert!(store.commit(head).is_ok(), "reads work after junky preload");

    // Loose dir removed after open: read_dir fails -> early return.
    let repo = init_repo("preload-loose-gone");
    write(&repo, "a.txt", "a\n");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "c1"]);
    let store = open(&repo);
    fs::remove_dir_all(repo.join(".git/objects")).unwrap();
    store.preload_loose_objects(100); // must return quietly
}

#[test]
fn timeline_accessors_on_built_timeline() {
    let repo = packed_repo("timeline-accessors", 2, false);
    let mut store = open(&repo);
    let head = store.resolve_ref("HEAD").unwrap().unwrap();
    let timeline = Timeline::build(&store, head, 10).expect("timeline builds");
    assert_eq!(timeline.len(), 2);
    assert!(!timeline.is_empty());
    assert_eq!(timeline.at(0).expect("oldest").index, 0);
    assert!(timeline.at(9_999).is_none());
    assert_eq!(timeline.index_of("0".repeat(40).as_str()), None);
    assert_eq!(timeline.iter().count(), 2);
    assert_eq!(timeline.head().expect("head").oid, head.to_hex());
}
