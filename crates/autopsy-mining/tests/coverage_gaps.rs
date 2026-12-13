//! Coverage-gap tests for `autopsy-mining` zero-hit lines (llvm-cov
//! all-targets, 2026-12-13): options Default (cochange 125–127, history
//! 282–284), `interval_towards` a-arm (201–204), `CoChangeReport::strongest`
//! (235–238), Wilson x=0 lower bound (321), edge sort tie-breaks
//! (547–549), together<3 downgrade (510–516), gitlink skipping +
//! tree-depth bound + undecodable trees + outside-window + rename
//! leftovers in history.rs (299–315, 386, 471, 496–497).

#[path = "../../autopsy-temporal/tests/common/mod.rs"]
mod common;

use autopsy_domain::{CoverageState, EdgeKind};
use autopsy_mining::{
    ChangeSet, CoChangeEdge, CoChangeOptions, EdgeClaim, ExclusionReason, HistoryOptions,
    HistoryWindow, mine, recent_changes, wilson_interval_ppm,
};
use autopsy_temporal::git::{GitObjectStore, ObjectId};
use common::{commit_payload, scratch, tree_payload, write_head, write_loose, write_ref};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_SCRATCH: AtomicUsize = AtomicUsize::new(0);

fn scratch_dir(name: &str) -> PathBuf {
    let unique = NEXT_SCRATCH.fetch_add(1, Ordering::Relaxed);
    scratch(&format!("gaps-{unique}-{name}"))
}

// ---------------------------------------------------------------------------
// Pure cochange units
// ---------------------------------------------------------------------------

#[test]
fn options_default_matches_new() {
    let d = CoChangeOptions::default();
    let n = CoChangeOptions::new();
    assert_eq!(d.min_pair_commits, n.min_pair_commits);
    assert_eq!(d.max_edges, n.max_edges);
    assert_eq!(d.max_pairs, n.max_pairs);

    let hd = HistoryOptions::default();
    let hn = HistoryOptions::new();
    assert_eq!(hd.window_seconds, hn.window_seconds);
    assert_eq!(hd.max_commits, hn.max_commits);
    assert_eq!(hd.max_files_per_commit, hn.max_files_per_commit);
}

fn edge(a: &str, b: &str) -> CoChangeEdge {
    CoChangeEdge {
        a: a.to_string(),
        b: b.to_string(),
        kind: EdgeKind::StatisticalCoChange,
        claim: EdgeClaim::TemporalCoOccurrenceOnly,
        commits_together: 3,
        commits_with_a: 4,
        commits_with_b: 5,
        total_commits: 10,
        support_ppm: 300_000,
        confidence_a_to_b_ppm: 750_000,
        confidence_a_to_b_lower_ppm: 111_111,
        confidence_a_to_b_upper_ppm: 222_222,
        confidence_b_to_a_ppm: 600_000,
        confidence_b_to_a_lower_ppm: 333_333,
        confidence_b_to_a_upper_ppm: 444_444,
        lift_ppm: 1_500_000,
        coverage: CoverageState::Verified,
    }
}

#[test]
fn interval_towards_selects_the_requested_direction() {
    let e = edge("src/a.ts", "src/b.ts");
    assert_eq!(e.interval_towards("src/a.ts"), Some((111_111, 222_222)));
    assert_eq!(e.interval_towards("src/b.ts"), Some((333_333, 444_444)));
    assert_eq!(e.interval_towards("src/other.ts"), None);
}

#[test]
fn wilson_zero_successes_has_zero_lower_bound() {
    let (lower, upper) = wilson_interval_ppm(0, 10);
    assert_eq!(lower, 0);
    assert!(upper > 0 && upper <= 1_000_000, "upper={upper}");
    let (l_all, u_all) = wilson_interval_ppm(10, 10);
    assert!(l_all > 0 && u_all == 1_000_000, "{l_all}..{u_all}");
}

fn synthetic(change_sets: &[&[&str]]) -> HistoryWindow {
    let mut window = HistoryWindow::empty(1_000_000, 30);
    window.accounting.commits_seen = change_sets.len();
    window.accounting.commits_considered = change_sets.len();
    window.reference_oid = "0".repeat(40);
    window.changes = change_sets
        .iter()
        .enumerate()
        .map(|(index, paths)| ChangeSet {
            oid: format!("{index:040}"),
            paths: paths.iter().map(|p| (*p).to_string()).collect(),
            renamed: 0,
        })
        .collect();
    window.commit_set_digest = "0".repeat(64);
    window
}

#[test]
fn strongest_truncates_and_never_panics() {
    let window = synthetic(&[
        &["a.txt", "b.txt"],
        &["a.txt", "b.txt"],
        &["a.txt", "b.txt"],
    ]);
    let report = mine(&window, &CoChangeOptions::new());
    assert_eq!(report.edges.len(), 1);
    assert_eq!(report.strongest(0).len(), 0);
    assert_eq!(report.strongest(1).len(), 1);
    assert_eq!(report.strongest(999).len(), 1, "count beyond edges clamps");
    assert_eq!(report.strongest(999)[0].a, "a.txt");
}

#[test]
fn equal_lift_edges_sort_by_name_tiebreak() {
    // All three pairs: together=3, with_*=3, total=3 -> lift identical,
    // commits_together identical -> a asc, then b asc decides.
    let window = synthetic(&[
        &["a.txt", "b.txt", "c.txt"],
        &["a.txt", "b.txt", "c.txt"],
        &["a.txt", "b.txt", "c.txt"],
    ]);
    let report = mine(&window, &CoChangeOptions::new());
    let order: Vec<(&str, &str)> = report
        .edges
        .iter()
        .map(|e| (e.a.as_str(), e.b.as_str()))
        .collect();
    assert_eq!(
        order,
        vec![("a.txt", "b.txt"), ("a.txt", "c.txt"), ("b.txt", "c.txt")],
        "deterministic tie-break order"
    );
}

#[test]
fn small_together_count_downgrades_edge_coverage() {
    let window = synthetic(&[&["a.txt", "b.txt"], &["a.txt", "b.txt"]]);
    let report = mine(&window, &CoChangeOptions::new());
    assert_eq!(report.edges.len(), 1);
    assert_eq!(
        report.edges[0].coverage,
        CoverageState::Partial,
        "together < 3 must be labelled Partial (unstable lift)"
    );
}

// ---------------------------------------------------------------------------
// Repository-history scenarios (gitlink, depth, window, undecodable, rename)
// ---------------------------------------------------------------------------

struct Repo {
    dir: PathBuf,
    head: ObjectId,
}

impl Repo {
    fn start(name: &str) -> Self {
        let dir = scratch_dir(name);
        write_head(&dir, "refs/heads/main");
        Self {
            dir,
            head: ObjectId([0; 20]),
        }
    }
    fn store(&self) -> GitObjectStore {
        GitObjectStore::open(&self.dir).expect("fixture git dir")
    }
    fn commit_tree(&mut self, tree: ObjectId, parents: &[ObjectId], ts: i64) -> ObjectId {
        let oid = write_loose(
            &self.dir,
            "commit",
            &commit_payload(tree, parents, "fixture", ts),
        );
        self.head = oid;
        oid
    }
    fn commit(&mut self, files: &[(&str, &str)], ts: i64) -> ObjectId {
        let parents: Vec<ObjectId> = if self.head == ObjectId([0; 20]) {
            vec![]
        } else {
            vec![self.head]
        };
        let entries: Vec<(u32, &str, ObjectId)> = files
            .iter()
            .map(|(name, content)| {
                (
                    0o100644,
                    *name,
                    write_loose(&self.dir, "blob", content.as_bytes()),
                )
            })
            .collect();
        let tree = write_loose(&self.dir, "tree", &tree_payload(&entries));
        self.commit_tree(tree, &parents, ts)
    }
    fn publish(&mut self) {
        write_ref(&self.dir, "refs/heads/main", self.head);
    }
    fn report_window(&self, options: &HistoryOptions) -> HistoryWindow {
        recent_changes(&mut self.store(), options).expect("recent_changes over fixture")
    }
}

#[test]
fn gitlink_entries_are_skipped_not_recorded_as_paths() {
    let mut repo = Repo::start("gitlink");
    let sub1 = ObjectId([0x11; 20]);
    let sub2 = ObjectId([0x22; 20]);
    let blob1 = write_loose(&repo.dir, "blob", b"one");
    let blob2 = write_loose(&repo.dir, "blob", b"two");
    let t1 = write_loose(
        &repo.dir,
        "tree",
        &tree_payload(&[(0o100644, "a.txt", blob1), (0o160000, "sub", sub1)]),
    );
    repo.commit_tree(t1, &[], 1000);
    let parent = repo.head;
    let t2 = write_loose(
        &repo.dir,
        "tree",
        &tree_payload(&[(0o100644, "a.txt", blob2), (0o160000, "sub", sub2)]),
    );
    repo.commit_tree(t2, &[parent], 2000);
    repo.publish();

    let window = repo.report_window(&HistoryOptions::new());
    assert_eq!(
        window.changes.len(),
        1,
        "only the child commit is considered: {:?}",
        window.changes.iter().map(|c| &c.paths).collect::<Vec<_>>()
    );
    assert_eq!(
        window.changes[0].paths,
        BTreeSet::from(["a.txt".to_string()])
    );
}

#[test]
fn tree_beyond_depth_bound_is_excluded_not_fatal() {
    let mut repo = Repo::start("deep");
    repo.commit(&[("a.txt", "1")], 1000);
    // Build a 70-deep nested tree chain.
    let leaf_blob = write_loose(&repo.dir, "blob", b"deep");
    let mut tree = write_loose(
        &repo.dir,
        "tree",
        &tree_payload(&[(0o100644, "leaf.txt", leaf_blob)]),
    );
    for _ in 0..70 {
        tree = write_loose(&repo.dir, "tree", &tree_payload(&[(0o40000, "d", tree)]));
    }
    let parent = repo.head;
    repo.commit_tree(tree, &[parent], 2000);
    repo.publish();

    let window = repo.report_window(&HistoryOptions::new());
    assert_eq!(
        window
            .accounting
            .excluded
            .get(&ExclusionReason::UndecodableTree)
            .copied()
            .unwrap_or(0)
            >= 1,
        true,
        "depth-bound tree must be excluded as undecodable: {:?}",
        window.accounting.excluded
    );
    assert!(
        window.changes.is_empty(),
        "no change set may come from the deep commit"
    );
}

#[test]
fn commits_outside_window_are_excluded_and_counted() {
    let mut repo = Repo::start("window");
    repo.commit(&[("a.txt", "1")], 1000);
    repo.commit(&[("a.txt", "2")], 2000);
    repo.commit(&[("a.txt", "3")], 9000);
    repo.publish();

    let options = HistoryOptions::new().with_window_seconds(1000);
    let window = repo.report_window(&options);
    assert!(
        window
            .accounting
            .excluded
            .get(&ExclusionReason::OutsideWindow)
            .copied()
            .unwrap_or(0)
            >= 1,
        "stale commit must be counted OutsideWindow: {:?}",
        window.accounting.excluded
    );
}

#[test]
fn undecodable_parent_tree_excludes_both_commits() {
    let mut repo = Repo::start("badparent");
    // c1: tree oid actually points at a blob -> flatten of its tree fails.
    let blob_as_tree = write_loose(&repo.dir, "blob", b"not a tree");
    let c1 = repo.commit_tree(blob_as_tree, &[], 1000);
    // c2: healthy tree, parent c1 (whose tree cannot be flattened).
    let good_blob = write_loose(&repo.dir, "blob", b"healthy");
    let good_tree = write_loose(
        &repo.dir,
        "tree",
        &tree_payload(&[(0o100644, "a.txt", good_blob)]),
    );
    repo.commit_tree(good_tree, &[c1], 2000);
    repo.publish();

    let window = repo.report_window(&HistoryOptions::new());
    // c1 is the root commit: excluded as RootCommit without flattening.
    // c2 is healthy, but its parent tree (a blob) cannot be flattened, so
    // c2 is excluded as UndecodableTree rather than diffed against empty.
    assert_eq!(
        window
            .accounting
            .excluded
            .get(&ExclusionReason::RootCommit)
            .copied()
            .unwrap_or(0),
        1,
        "excluded: {:?}",
        window.accounting.excluded
    );
    assert_eq!(
        window
            .accounting
            .excluded
            .get(&ExclusionReason::UndecodableTree)
            .copied()
            .unwrap_or(0),
        1,
        "child of corrupt-tree parent must be excluded: {:?}",
        window.accounting.excluded
    );
    assert!(window.changes.is_empty());
}

#[test]
fn rename_pairing_leaves_unpaired_paths_changed() {
    let mut repo = Repo::start("renameleft");
    // c1: same blob at two paths. c2: blob survives at one new path only.
    repo.commit(&[("p1.txt", "same"), ("p2.txt", "same")], 1000);
    let parent = repo.head;
    let blob = write_loose(&repo.dir, "blob", b"same");
    let tree2 = write_loose(
        &repo.dir,
        "tree",
        &tree_payload(&[(0o100644, "p3.txt", blob)]),
    );
    repo.commit_tree(tree2, &[parent], 2000);
    repo.publish();

    let window = repo.report_window(&HistoryOptions::new());
    assert_eq!(window.changes.len(), 1, "{:?}", window.changes);
    let change = &window.changes[0];
    assert_eq!(
        change.renamed, 1,
        "one gone/arrived pair collapses as a rename"
    );
    assert_eq!(
        change.paths,
        BTreeSet::from(["p2.txt".to_string()]),
        "the unpaired gone path (sorted second) remains a change"
    );
}
