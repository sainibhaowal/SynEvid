//! Criterion benches for read-only git history walks over a hermetic
//! loose-object fixture (200-commit chain built byte-by-byte, mirroring
//! tests/common helpers; zero subprocesses).

use autopsy_temporal::git::{GitObjectStore, ObjectId, compute_object_id};
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use flate2::Compression;
use flate2::write::ZlibEncoder;
use std::hint::black_box;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

struct Fixture {
    _root: PathBuf,
    git_dir: PathBuf,
    head: ObjectId,
    commits: usize,
}

fn loose_body(kind: &str, payload: &[u8]) -> Vec<u8> {
    let mut out = format!("{kind} {}\0", payload.len()).into_bytes();
    out.extend_from_slice(payload);
    out
}

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(data).unwrap();
    enc.finish().unwrap()
}

fn write_loose(git_dir: &Path, kind: &str, payload: &[u8]) -> ObjectId {
    let oid = compute_object_id(kind, payload);
    let hex = oid.to_hex();
    let dir = git_dir.join("objects").join(&hex[0..2]);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(&hex[2..]), zlib(&loose_body(kind, payload))).unwrap();
    oid
}

fn tree_payload(entries: &[(u32, &str, ObjectId)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (mode, name, oid) in entries {
        out.extend_from_slice(format!("{mode:o} {name}\0").as_bytes());
        out.extend_from_slice(&oid.0);
    }
    out
}

fn commit_payload(tree: ObjectId, parents: &[ObjectId], message: &str, ts: i64) -> Vec<u8> {
    let mut out = format!("tree {}\n", tree.to_hex()).into_bytes();
    for parent in parents {
        out.extend_from_slice(format!("parent {}\n", parent.to_hex()).as_bytes());
    }
    out.extend_from_slice(
        format!("author Bench <bench@example.com> {ts} +0000\ncommitter Bench <bench@example.com> {ts} +0000\n\n{message}\n")
            .as_bytes(),
    );
    out
}

fn build_fixture(commits: usize) -> Fixture {
    let root = std::env::temp_dir().join(format!("autopsy-temporal-bench-{}", std::process::id()));
    let git_dir = root.join(".git");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(git_dir.join("objects")).unwrap();
    std::fs::create_dir_all(git_dir.join("refs/heads")).unwrap();

    let blob = write_loose(&git_dir, "blob", b"bench payload\n");
    let tree = write_loose(
        &git_dir,
        "tree",
        &tree_payload(&[(0o100644, "a.txt", blob)]),
    );

    let mut parent: Option<ObjectId> = None;
    for i in 0..commits {
        let parents: Vec<ObjectId> = parent.into_iter().collect();
        let oid = write_loose(
            &git_dir,
            "commit",
            &commit_payload(
                tree,
                &parents,
                &format!("bench commit {i}"),
                1_700_000_000 + i as i64,
            ),
        );
        parent = Some(oid);
    }
    let head = parent.expect("at least one commit");
    std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(
        git_dir.join("refs/heads/main"),
        format!("{}\n", head.to_hex()),
    )
    .unwrap();

    Fixture {
        _root: root,
        git_dir,
        head,
        commits,
    }
}

fn fixture() -> &'static Fixture {
    static FIXTURE: OnceLock<Fixture> = OnceLock::new();
    FIXTURE.get_or_init(|| build_fixture(200))
}

fn bench_git_walk(c: &mut Criterion) {
    let fx = fixture();
    let mut group = c.benchmark_group("git_store");

    group.bench_function("open_and_walk_first_parent_200", |b| {
        b.iter_batched(
            || GitObjectStore::open(&fx.git_dir).expect("open fixture"),
            |store| {
                let history = store
                    .walk_first_parent(black_box(fx.head), fx.commits)
                    .expect("walk");
                black_box(history.len())
            },
            BatchSize::SmallInput,
        );
    });

    group.bench_function("walk_first_parent_cached_store", |b| {
        let store = GitObjectStore::open(&fx.git_dir).expect("open fixture");
        b.iter(|| {
            let history = store
                .walk_first_parent(black_box(fx.head), fx.commits)
                .expect("walk");
            black_box(history.len())
        });
    });

    group.bench_function("preload_loose_then_walk", |b| {
        b.iter_batched(
            || GitObjectStore::open(&fx.git_dir).expect("open fixture"),
            |store| {
                store.preload_loose_objects(fx.commits + 16);
                let history = store
                    .walk_first_parent(black_box(fx.head), fx.commits)
                    .expect("walk");
                black_box(history.len())
            },
            BatchSize::SmallInput,
        );
    });

    group.finish();
}

criterion_group!(benches, bench_git_walk);
criterion_main!(benches);
