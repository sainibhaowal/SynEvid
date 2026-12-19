//! Read-only, pure-Rust Git object access.
//!
//! # Why this exists
//! Pillar 1 needs commit-level history, but the engine is bound by
//! `INV-SANDBOX-001..004`: **zero sub-process execution**, zero outbound
//! network sockets, and **zero mutation** of source or git history
//! (`FR-026`). Shelling out to `git log` is therefore architecturally
//! forbidden, not merely discouraged.
//!
//! This module reads `.git` directly:
//! * ref resolution (`HEAD`, loose refs, `packed-refs`);
//! * loose objects (zlib-inflated);
//! * packfiles (`.idx` v2 + `.pack`) including `ofs-delta` / `ref-delta`;
//! * commit, tree, tag, and blob decoding.
//!
//! Everything is read-only. Nothing is ever written back to the repository.
//!
//! Object alternates (`objects/info/alternates`, including nested
//! alternates with cycle protection) and shallow clones (`.git/shallow`)
//! are supported: alternates extend the loose/pack search path after the
//! primary object directory, and shallow-boundary commits are treated as
//! roots by history walks.
//!
//! # Deliberate limitations
//! Object ids are SHA-1 (Git's default format). Repositories using the
//! SHA-256 object format, `.idx` v1, pack index extensions, and multi-pack
//! indexes are reported as explicit [`GitError::Unsupported`] rather than
//! being silently misread (`FR-014`, `FR-030`).

use flate2::read::ZlibDecoder;
use sha1::{Digest, Sha1};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use thiserror::Error;

/// Upper bound on a single decompressed object, guarding against zlib bombs.
const MAX_OBJECT_BYTES: u64 = 256 * 1024 * 1024;

/// Upper bound on delta resolution chain depth, guarding against cycles.
const MAX_DELTA_DEPTH: usize = 64;

#[derive(Debug, Error)]
pub enum GitError {
    #[error("not a git repository: {0}")]
    NotARepository(PathBuf),
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("malformed git object: {0}")]
    Malformed(String),
    #[error("object {0} not found")]
    ObjectNotFound(String),
    #[error("unsupported git feature: {0}")]
    Unsupported(String),
    #[error("zlib failure decoding {0}: {1}")]
    Inflate(String, String),
    #[error("reference {0} does not resolve to a commit")]
    NotACommit(String),
}

fn io_err(path: &Path, source: std::io::Error) -> GitError {
    GitError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// A 20-byte SHA-1 git object identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectId(pub [u8; 20]);

impl ObjectId {
    /// Renders the canonical 40-character lowercase hex form.
    pub fn to_hex(self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut out = [0_u8; 40];
        for (index, byte) in self.0.into_iter().enumerate() {
            out[index * 2] = HEX[(byte >> 4) as usize];
            out[index * 2 + 1] = HEX[(byte & 0x0f) as usize];
        }
        // The lookup table contains ASCII bytes only, so this conversion is
        // infallible and avoids one formatting allocation per byte.
        String::from_utf8(out.to_vec()).expect("hex lookup table is ASCII")
    }

    /// Parses 40 hex characters. Rejects any other length or charset.
    pub fn from_hex(s: &str) -> Result<Self, GitError> {
        if s.len() != 40 {
            return Err(GitError::Malformed(format!(
                "object id must be 40 hex chars, got {}",
                s.len()
            )));
        }
        let mut out = [0u8; 20];
        for (i, chunk) in s.as_bytes().chunks(2).enumerate() {
            let hi = hex_val(chunk[0])?;
            let lo = hex_val(chunk[1])?;
            out[i] = (hi << 4) | lo;
        }
        Ok(Self(out))
    }

    /// First byte, used for pack-index fanout lookups.
    fn first_byte(self) -> usize {
        self.0[0] as usize
    }
}

fn hex_val(b: u8) -> Result<u8, GitError> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        other => Err(GitError::Malformed(format!(
            "non-hex character 0x{other:02x} in object id"
        ))),
    }
}

impl fmt::Display for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

/// Entry within a git tree object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    /// Octal mode, e.g. `0o100644` for a blob, `0o40000` for a subtree.
    pub mode: u32,
    pub name: String,
    pub oid: ObjectId,
}

impl TreeEntry {
    /// True when this entry is a subtree rather than a blob or symlink.
    pub fn is_tree(&self) -> bool {
        self.mode & 0o170_000 == 0o040_000
    }
}

/// Decoded git commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub oid: ObjectId,
    pub tree: ObjectId,
    pub parents: Vec<ObjectId>,
    /// Raw `author` line, retained verbatim for evidence.
    pub author: String,
    /// Raw `committer` line.
    pub committer: String,
    pub message: String,
}

impl Commit {
    /// First line of the commit message.
    pub fn summary(&self) -> &str {
        self.message.lines().next().unwrap_or("")
    }

    /// Timestamp from the `committer` line, as seconds since the epoch.
    ///
    /// Used only for human-facing ordering and co-change windows. It must
    /// never enter a canonical digest (NFR-001).
    pub fn committer_timestamp(&self) -> Option<i64> {
        parse_git_timestamp(&self.committer)
    }
}

/// Extracts the trailing `<seconds> <tz>` from an identity line.
fn parse_git_timestamp(line: &str) -> Option<i64> {
    let mut parts = line.rsplit(' ');
    let _tz = parts.next()?;
    parts.next()?.parse::<i64>().ok()
}

/// Decoded tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tree {
    pub oid: ObjectId,
    pub entries: Vec<TreeEntry>,
}

impl Tree {
    /// Looks up a direct child by name.
    pub fn get(&self, name: &str) -> Option<&TreeEntry> {
        self.entries.iter().find(|e| e.name == name)
    }
}

/// A decoded git object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitObject {
    Commit(Box<Commit>),
    Tree(Box<Tree>),
    Blob(Vec<u8>),
    Tag { target: ObjectId, kind: String },
}

impl GitObject {
    /// Git type name: `commit`, `tree`, `blob`, or `tag`.
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Commit(_) => "commit",
            Self::Tree(_) => "tree",
            Self::Blob(_) => "blob",
            Self::Tag { .. } => "tag",
        }
    }
}

/// Parsed `.idx` v2 pack index.
#[derive(Debug)]
struct PackIndex {
    /// Sorted object ids, parallel to `offsets`.
    oids: Vec<ObjectId>,
    /// Pack offsets, parallel to `oids`.
    offsets: Vec<u64>,
    /// Cumulative per-high-byte counts; `fanout[i]` = number of ids whose
    /// first byte is `<= i`.
    fanout: [u32; 256],
}

impl PackIndex {
    /// Parses a v2 pack index. v1 and exotic extensions are rejected.
    fn parse(bytes: &[u8]) -> Result<Self, GitError> {
        // v2 magic: \377tOc
        if bytes.len() < 8 || &bytes[0..4] != b"\xfftOc" {
            return Err(GitError::Unsupported(
                "pack index v1 or unrecognized magic (only idx v2 supported)".to_string(),
            ));
        }
        let version = read_u32(bytes, 4)?;
        if version != 2 {
            return Err(GitError::Unsupported(format!(
                "pack index version {version} (only v2 supported)"
            )));
        }

        // Fanout table: 256 big-endian u32 cumulative counts.
        let fanout_start = 8;
        let fanout_end = fanout_start + 256 * 4;
        if bytes.len() < fanout_end {
            return Err(GitError::Malformed("truncated pack index fanout".into()));
        }
        let fanout: Vec<u32> = (0..256)
            .map(|i| read_u32(bytes, fanout_start + i * 4))
            .collect::<Result<_, _>>()?;
        let count = *fanout.last().unwrap() as usize;
        let mut fanout_arr = [0u32; 256];
        fanout_arr.copy_from_slice(&fanout);
        if count == 0 {
            return Ok(Self {
                oids: Vec::new(),
                offsets: Vec::new(),
                fanout: fanout_arr,
            });
        }

        let names_start = fanout_end;
        let names_end = names_start + count * 20;
        let crc_start = names_end;
        let crc_end = crc_start + count * 4;
        let off_start = crc_end;
        let off_end = off_start + count * 4;
        if bytes.len() < off_end {
            return Err(GitError::Malformed("truncated pack index tables".into()));
        }

        let mut oids = Vec::with_capacity(count);
        for i in 0..count {
            let base = names_start + i * 20;
            let mut arr = [0u8; 20];
            arr.copy_from_slice(&bytes[base..base + 20]);
            oids.push(ObjectId(arr));
        }

        let mut offsets = Vec::with_capacity(count);
        for i in 0..count {
            let raw = read_u32(bytes, off_start + i * 4)?;
            if raw & 0x8000_0000 != 0 {
                // Large-offset table follows the 32-bit table.
                let idx = (raw & 0x7fff_ffff) as usize;
                let large_base = off_end + idx * 8;
                if bytes.len() < large_base + 8 {
                    return Err(GitError::Malformed("truncated large-offset table".into()));
                }
                offsets.push(read_u64(bytes, large_base)?);
            } else {
                offsets.push(u64::from(raw));
            }
        }

        Ok(Self {
            oids,
            offsets,
            fanout: fanout_arr,
        })
    }

    /// Binary-searches the index, using the fanout table to bound the range.
    ///
    /// The fanout bounds the search to the bucket for the id's high byte, so a
    /// corrupt or non-monotonic index cannot cause a whole-table scan.
    fn offset_of(&self, oid: ObjectId) -> Option<u64> {
        if self.oids.is_empty() {
            return None;
        }
        let bucket = oid.first_byte();
        let start = if bucket == 0 {
            0
        } else {
            self.fanout[bucket - 1] as usize
        };
        let end = self.fanout[bucket] as usize;
        if start > end || end > self.oids.len() {
            return None;
        }
        self.oids[start..end]
            .binary_search_by(|probe| probe.0.cmp(&oid.0))
            .ok()
            .map(|i| self.offsets[start + i])
    }
}

fn read_u32(bytes: &[u8], at: usize) -> Result<u32, GitError> {
    let end = at + 4;
    if bytes.len() < end {
        return Err(GitError::Malformed("unexpected end of buffer (u32)".into()));
    }
    Ok(u32::from_be_bytes([
        bytes[at],
        bytes[at + 1],
        bytes[at + 2],
        bytes[at + 3],
    ]))
}

fn read_u64(bytes: &[u8], at: usize) -> Result<u64, GitError> {
    let end = at + 8;
    if bytes.len() < end {
        return Err(GitError::Malformed("unexpected end of buffer (u64)".into()));
    }
    let mut arr = [0u8; 8];
    arr.copy_from_slice(&bytes[at..end]);
    Ok(u64::from_be_bytes(arr))
}

/// Pack object header types, per the packfile format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PackEntryKind {
    Commit,
    Tree,
    Blob,
    Tag,
    OfsDelta,
    RefDelta,
}

impl PackEntryKind {
    fn from_bits(bits: u8) -> Result<Self, GitError> {
        Ok(match bits {
            1 => Self::Commit,
            2 => Self::Tree,
            3 => Self::Blob,
            4 => Self::Tag,
            6 => Self::OfsDelta,
            7 => Self::RefDelta,
            other => {
                return Err(GitError::Malformed(format!(
                    "unknown pack object type {other}"
                )));
            }
        })
    }

    /// Resolved git type name for non-delta kinds.
    fn type_name(self) -> Option<&'static str> {
        match self {
            Self::Commit => Some("commit"),
            Self::Tree => Some("tree"),
            Self::Blob => Some("blob"),
            Self::Tag => Some("tag"),
            Self::OfsDelta | Self::RefDelta => None,
        }
    }
}

type RawObject = (String, Vec<u8>);
type PackedOffset = (usize, u64);

/// A read-only git object database supporting loose and packed objects.
#[derive(Debug)]
pub struct GitObjectStore {
    git_dir: PathBuf,
    /// Primary object directory first, then alternates in file order
    /// (deduplicated). Loose and packed lookups search in this order.
    object_dirs: Vec<PathBuf>,
    /// Shallow-boundary commit ids from `.git/shallow` (empty for full clones).
    shallow: BTreeSet<ObjectId>,
    has_loose_objects: bool,
    packs: Vec<PackedObjects>,
    packed_refs: BTreeMap<String, ObjectId>,
    resolved_refs: BTreeMap<String, ObjectId>,
    // These are private hot-path caches. Their iteration order is never
    // serialized, so hash maps reduce lookup overhead without affecting
    // deterministic output ordering.
    raw_cache: Mutex<HashMap<ObjectId, Arc<RawObject>>>,
    packed_offset_cache: Mutex<HashMap<PackedOffset, RawObject>>,
}

/// A single `.pack` / `.idx` pair with in-memory pack cache.
#[derive(Debug)]
struct PackedObjects {
    index: PackIndex,
    pack_path: PathBuf,
    pack_data: Vec<u8>,
}

impl GitObjectStore {
    /// Discovers the `.git` directory upward from `start`.
    ///
    /// Honours `GITDIR`-style `.git` *files* (`gitdir: <path>`) used by
    /// worktrees and submodules. Performs no writes and no traversal
    /// outside the repository (symlinks are not followed).
    pub fn discover(start: impl AsRef<Path>) -> Result<Self, GitError> {
        let mut dir = start.as_ref().canonicalize().map_err(|e| GitError::Io {
            path: start.as_ref().to_path_buf(),
            source: e,
        })?;

        loop {
            let candidate = dir.join(".git");
            if candidate.is_dir() {
                let store = Self::open(&candidate)?;
                return Ok(store);
            }
            if candidate.is_file() {
                let contents = fs::read_to_string(&candidate).map_err(|e| io_err(&candidate, e))?;
                let target = contents
                    .trim()
                    .strip_prefix("gitdir:")
                    .map(str::trim)
                    .ok_or_else(|| {
                        GitError::Malformed(format!(
                            "{} is not a gitdir pointer",
                            candidate.display()
                        ))
                    })?;
                let resolved = if Path::new(target).is_absolute() {
                    PathBuf::from(target)
                } else {
                    dir.join(target)
                };
                return Self::open(&resolved);
            }
            if !dir.pop() {
                return Err(GitError::NotARepository(start.as_ref().to_path_buf()));
            }
        }
    }

    /// Opens an explicit git directory (e.g. `/repo/.git`).
    pub fn open(git_dir: impl AsRef<Path>) -> Result<Self, GitError> {
        let git_dir = git_dir.as_ref().canonicalize().map_err(|e| GitError::Io {
            path: git_dir.as_ref().to_path_buf(),
            source: e,
        })?;

        if git_dir.join("commondir").exists() {
            return Err(GitError::Unsupported(
                "linked worktrees (commondir) are not yet supported".to_string(),
            ));
        }

        let primary_objects = git_dir.join("objects");
        let object_dirs = Self::load_object_dirs(&primary_objects);
        let has_loose_objects = object_dirs.iter().any(|dir| Self::dir_has_loose(dir));
        let shallow = Self::load_shallow(&git_dir)?;
        let packed_refs = Self::load_packed_refs(&git_dir)?;
        let mut packs = Vec::new();
        for dir in &object_dirs {
            // Primary packs take precedence: alternates are appended after.
            packs.extend(Self::load_packs(dir)?);
        }

        Ok(Self {
            git_dir,
            object_dirs,
            shallow,
            has_loose_objects,
            packs,
            packed_refs,
            resolved_refs: BTreeMap::new(),
            raw_cache: Mutex::new(HashMap::new()),
            packed_offset_cache: Mutex::new(HashMap::new()),
        })
    }

    /// Path to the discovered git directory.
    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }

    /// Whether `oid` is a shallow-boundary commit (`.git/shallow`).
    ///
    /// Shallow commits record parents that are intentionally absent from
    /// the clone; history walks treat them as roots instead of failing
    /// with [`GitError::ObjectNotFound`].
    pub fn is_shallow(&self, oid: ObjectId) -> bool {
        self.shallow.contains(&oid)
    }

    /// All shallow-boundary commits in `.git/shallow`, in id order.
    pub fn shallow_commits(&self) -> &BTreeSet<ObjectId> {
        &self.shallow
    }

    /// Object directories in search order: primary first, then alternates
    /// from `objects/info/alternates` (recursively, cycle-safe, depth-capped).
    /// Missing or unreadable alternate directories are skipped; lookups for
    /// objects they would have held surface as `ObjectNotFound`.
    fn load_object_dirs(primary: &Path) -> Vec<PathBuf> {
        const MAX_ALTERNATE_DEPTH: usize = 8;
        fn visit(
            dir: &Path,
            depth: usize,
            visited: &mut BTreeSet<PathBuf>,
            out: &mut Vec<PathBuf>,
        ) {
            let canonical = match dir.canonicalize() {
                Ok(path) if path.is_dir() => path,
                _ => return,
            };
            if !visited.insert(canonical.clone()) {
                return;
            }
            out.push(canonical.clone());
            if depth >= MAX_ALTERNATE_DEPTH {
                return;
            }
            let alternates_path = canonical.join("info").join("alternates");
            let Ok(contents) = fs::read_to_string(&alternates_path) else {
                return;
            };
            for line in contents.lines() {
                // git alternates format: one path per line, '#' comments.
                let line = line.split('#').next().unwrap_or("").trim();
                if line.is_empty() {
                    continue;
                }
                let candidate = if Path::new(line).is_absolute() {
                    PathBuf::from(line)
                } else {
                    canonical.join(line)
                };
                visit(&candidate, depth + 1, visited, out);
            }
        }

        let mut visited = BTreeSet::new();
        let mut out = Vec::new();
        visit(primary, 0, &mut visited, &mut out);
        out
    }

    fn dir_has_loose(objects_dir: &Path) -> bool {
        fs::read_dir(objects_dir)
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false))
            .any(|entry| {
                fs::read_dir(entry.path())
                    .ok()
                    .and_then(|mut children| children.next())
                    .is_some()
            })
    }

    fn load_shallow(git_dir: &Path) -> Result<BTreeSet<ObjectId>, GitError> {
        let path = git_dir.join("shallow");
        let mut shallow = BTreeSet::new();
        if !path.exists() {
            return Ok(shallow);
        }
        let contents = fs::read_to_string(&path).map_err(|e| io_err(&path, e))?;
        for line in contents.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            shallow.insert(ObjectId::from_hex(line)?);
        }
        Ok(shallow)
    }

    fn load_packed_refs(git_dir: &Path) -> Result<BTreeMap<String, ObjectId>, GitError> {
        let path = git_dir.join("packed-refs");
        let mut map = BTreeMap::new();
        if !path.exists() {
            return Ok(map);
        }
        let contents = fs::read_to_string(&path).map_err(|e| io_err(&path, e))?;
        for line in contents.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('^') {
                continue;
            }
            let (oid_hex, name) = line
                .split_once(' ')
                .ok_or_else(|| GitError::Malformed(format!("bad packed-refs line: {line}")))?;
            map.insert(name.to_string(), ObjectId::from_hex(oid_hex.trim())?);
        }
        Ok(map)
    }

    fn load_packs(objects_dir: &Path) -> Result<Vec<PackedObjects>, GitError> {
        let pack_dir = objects_dir.join("pack");
        let mut packs = Vec::new();
        if !pack_dir.is_dir() {
            return Ok(packs);
        }
        let mut idx_paths: Vec<PathBuf> = fs::read_dir(&pack_dir)
            .map_err(|e| io_err(&pack_dir, e))?
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|ext| ext == "idx"))
            .collect();
        // Sorted for deterministic pack precedence.
        idx_paths.sort();

        for idx_path in idx_paths {
            let bytes = fs::read(&idx_path).map_err(|e| io_err(&idx_path, e))?;
            let index = PackIndex::parse(&bytes)?;
            let pack_path = idx_path.with_extension("pack");
            let pack_data = fs::read(&pack_path).map_err(|e| io_err(&pack_path, e))?;
            packs.push(PackedObjects {
                index,
                pack_path,
                pack_data,
            });
        }
        Ok(packs)
    }

    /// Resolves a fully-qualified ref (`HEAD`, `refs/heads/main`, ...).
    ///
    /// Resolution order is loose ref, then packed ref, then `HEAD` deref.
    /// Results are memoized for repeat lookups.
    pub fn resolve_ref(&mut self, name: &str) -> Result<Option<ObjectId>, GitError> {
        if let Some(oid) = self.resolved_refs.get(name) {
            return Ok(Some(*oid));
        }
        let oid = self.resolve_ref_inner(name, 0)?;
        if let Some(oid) = oid {
            self.resolved_refs.insert(name.to_string(), oid);
        }
        Ok(oid)
    }

    fn resolve_ref_inner(&self, name: &str, depth: usize) -> Result<Option<ObjectId>, GitError> {
        if depth > 8 {
            return Err(GitError::Malformed(format!(
                "symbolic ref chain too deep at {name}"
            )));
        }

        let loose = self.git_dir.join(name);
        if loose.exists() {
            let contents = fs::read_to_string(&loose).map_err(|e| io_err(&loose, e))?;
            let contents = contents.trim();
            if let Some(target) = contents.strip_prefix("ref:") {
                return self.resolve_ref_inner(target.trim(), depth + 1);
            }
            return Ok(Some(ObjectId::from_hex(contents)?));
        }

        if let Some(oid) = self.packed_refs.get(name) {
            return Ok(Some(*oid));
        }

        Ok(None)
    }

    /// Resolves the current `HEAD` to a commit, dereferencing annotated tags.
    pub fn head_commit(&mut self) -> Result<Commit, GitError> {
        let oid = self
            .resolve_ref("HEAD")?
            .ok_or_else(|| GitError::Malformed("HEAD does not resolve".into()))?;
        self.commit(oid)
    }

    /// Number of objects reachable in packfiles (diagnostics only).
    pub fn packed_object_count(&self) -> usize {
        self.packs.iter().map(|p| p.index.oids.len()).sum()
    }

    /// Warm a bounded packed-object history in parallel.
    ///
    /// Large history views otherwise follow a linear parent chain and pay one
    /// zlib decode at a time even though every indexed pack entry is already
    /// resident in memory. This is an in-memory read-only optimization: it
    /// never writes the repository, and cache population does not affect the
    /// deterministic order or bytes returned by any public API. The bound is
    /// deliberate so a repository with a very large asset pack is not scanned
    /// merely because a caller requested a large history window.
    pub fn preload_packed_objects(&self, max_objects: usize) {
        let mut total_objects = 0usize;
        for (pack_index, pack) in self.packs.iter().enumerate() {
            if total_objects.saturating_add(pack.index.oids.len()) > max_objects {
                return;
            }
            total_objects = total_objects.saturating_add(pack.index.oids.len());
            if pack.index.oids.len() < 2 {
                continue;
            }

            // The index is sorted by object id, while decompression benefits
            // from visiting pack entries in their physical offset order. Keep
            // the known offsets so each worker avoids a second index lookup and
            // pack scan. This only changes cache-warming order; public output
            // remains sorted by the caller's deterministic DAG traversal.
            let mut entries: Vec<(u64, ObjectId)> = pack
                .index
                .oids
                .iter()
                .copied()
                .zip(pack.index.offsets.iter().copied())
                .map(|(oid, offset)| (offset, oid))
                .collect();
            entries.sort_unstable_by_key(|(offset, _)| *offset);

            let workers = std::thread::available_parallelism()
                .map(|count| count.get().min(16))
                .unwrap_or(2)
                .min(entries.len());
            let chunk_size = entries.len().div_ceil(workers);
            std::thread::scope(|scope| {
                let mut jobs = Vec::with_capacity(workers);
                for chunk in entries.chunks(chunk_size) {
                    jobs.push(scope.spawn(move || {
                        let mut objects = Vec::with_capacity(chunk.len());
                        for (offset, oid) in chunk.iter().copied() {
                            // A later authoritative read reports malformed
                            // data normally; prefetch is only a latency
                            // optimization.
                            if let Ok(object) = self.read_packed(pack_index, pack, offset, oid, 0) {
                                objects.push((oid, Arc::new(object)));
                            }
                        }
                        objects
                    }));
                }
                for job in jobs {
                    if let Ok(objects) = job.join()
                        && let Ok(mut cache) = self.raw_cache.lock()
                    {
                        cache.extend(objects);
                    }
                }
            });
        }
    }

    /// Warm a bounded loose-object history in parallel.
    ///
    /// This mirrors [`Self::preload_packed_objects`] for repositories before
    /// maintenance has packed their objects. Only canonical two-hex fanout
    /// files are considered; `info/`, `pack/`, and symlinks are ignored.
    pub fn preload_loose_objects(&self, max_objects: usize) {
        if !self.has_loose_objects {
            return;
        }
        let mut oids = Vec::new();
        for objects_dir in &self.object_dirs {
            let Ok(prefixes) = fs::read_dir(objects_dir) else {
                continue;
            };
            for prefix_entry in prefixes.flatten() {
                let prefix_path = prefix_entry.path();
                let Ok(prefix_type) = prefix_entry.file_type() else {
                    continue;
                };
                if !prefix_type.is_dir() {
                    continue;
                }
                let prefix = prefix_entry.file_name().to_string_lossy().to_string();
                if prefix.len() != 2 || !prefix.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                    continue;
                }
                let Ok(objects) = fs::read_dir(prefix_path) else {
                    continue;
                };
                for object_entry in objects.flatten() {
                    let Ok(object_type) = object_entry.file_type() else {
                        continue;
                    };
                    if !object_type.is_file() {
                        continue;
                    }
                    let suffix = object_entry.file_name().to_string_lossy().to_string();
                    if suffix.len() != 38 || !suffix.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                        continue;
                    }
                    if let Ok(oid) = ObjectId::from_hex(&format!("{prefix}{suffix}")) {
                        oids.push(oid);
                    }
                }
            }
        }
        if oids.len() < 2 || oids.len() > max_objects {
            return;
        }
        // Keep the worker assignment deterministic even though this cache is
        // private and never serialized. Deterministic assignment makes timing
        // comparisons reproducible across repeated benchmark runs and avoids
        // depending on filesystem directory enumeration order.
        oids.sort_unstable();
        // The same object may exist in the primary dir and an alternate.
        oids.dedup();
        // Phase 10: loose prefetch is I/O-bound (per-file open cost dominates,
        // measured 2026-12-13: sequential raw reads 3.59s vs ~0.37s parallel),
        // and worker threads mostly block in the kernel, so oversubscribe 2x
        // (capped) instead of tying concurrency to logical CPUs.
        let workers = std::thread::available_parallelism()
            .map(|count| count.get().saturating_mul(2).min(32))
            .unwrap_or(8)
            .min(oids.len());
        let chunk_size = oids.len().div_ceil(workers);
        std::thread::scope(|scope| {
            let mut jobs = Vec::with_capacity(workers);
            for chunk in oids.chunks(chunk_size) {
                jobs.push(scope.spawn(move || {
                    let mut objects = Vec::with_capacity(chunk.len());
                    for oid in chunk.iter().copied() {
                        // Prefetch is only a latency optimization. The
                        // authoritative raw_object path verifies the SHA-1
                        // before returning a cached object, so doing the hash
                        // here would duplicate work for every history commit.
                        // Malformed entries are deliberately skipped and are
                        // reported by that authoritative read when reachable.
                        if let Ok(Some(object)) = self.read_loose(oid)
                            && verify_object_id(oid, &object).is_ok()
                        {
                            objects.push((oid, Arc::new(object)));
                        }
                    }
                    objects
                }));
            }
            for job in jobs {
                if let Ok(objects) = job.join()
                    && let Ok(mut cache) = self.raw_cache.lock()
                {
                    cache.extend(objects);
                }
            }
        });
    }

    /// Reads and decodes any object by id.
    pub fn object(&self, oid: ObjectId) -> Result<GitObject, GitError> {
        let object = self.raw_object(oid, 0)?;
        decode_object(&object.0, &object.1, oid)
    }

    /// Reads a commit, following tag indirection.
    pub fn commit(&self, oid: ObjectId) -> Result<Commit, GitError> {
        match self.object(oid)? {
            GitObject::Commit(c) => Ok(*c),
            GitObject::Tag { target, .. } => match self.object(target)? {
                GitObject::Commit(c) => Ok(*c),
                other => Err(GitError::NotACommit(format!(
                    "{} resolves to {}",
                    oid,
                    other.type_name()
                ))),
            },
            other => Err(GitError::NotACommit(format!(
                "{} is a {}",
                oid,
                other.type_name()
            ))),
        }
    }

    /// Reads a tree object.
    pub fn tree(&self, oid: ObjectId) -> Result<Tree, GitError> {
        match self.object(oid)? {
            GitObject::Tree(t) => Ok(*t),
            other => Err(GitError::Malformed(format!(
                "{oid} is a {}, expected tree",
                other.type_name()
            ))),
        }
    }

    /// Reads a blob's raw bytes.
    pub fn blob(&self, oid: ObjectId) -> Result<Vec<u8>, GitError> {
        match self.object(oid)? {
            GitObject::Blob(b) => Ok(b),
            other => Err(GitError::Malformed(format!(
                "{oid} is a {}, expected blob",
                other.type_name()
            ))),
        }
    }

    /// Walks first-parent history from `start`, newest first.
    ///
    /// Deterministic: parents are always visited in recorded order and the
    /// result is capped by `limit`. Merge commits are traversed through the
    /// first parent only, matching `git log --first-parent`.
    pub fn walk_first_parent(
        &self,
        start: ObjectId,
        limit: usize,
    ) -> Result<Vec<Commit>, GitError> {
        let mut out = Vec::new();
        let mut cursor = Some(start);
        while let Some(oid) = cursor {
            if out.len() >= limit {
                break;
            }
            let commit = self.commit(oid)?;
            // Shallow-boundary commits are roots of the available history:
            // their recorded parents are absent by construction.
            cursor = if self.shallow.contains(&oid) {
                None
            } else {
                commit.parents.first().copied()
            };
            out.push(commit);
        }
        Ok(out)
    }

    /// Reads raw `(type_name, payload)` for an object, resolving deltas.
    fn raw_object(&self, oid: ObjectId, depth: usize) -> Result<Arc<RawObject>, GitError> {
        if depth > MAX_DELTA_DEPTH {
            return Err(GitError::Malformed(format!(
                "delta chain deeper than {MAX_DELTA_DEPTH} at {oid}"
            )));
        }

        if let Ok(cache) = self.raw_cache.lock()
            && let Some(object) = cache.get(&oid)
        {
            return Ok(object.clone());
        }

        if self.has_loose_objects
            && let Some(loose) = self.read_loose(oid)?
        {
            verify_object_id(oid, &loose)?;
            let loose = Arc::new(loose);
            if let Ok(mut cache) = self.raw_cache.lock() {
                cache.insert(oid, loose.clone());
            }
            return Ok(loose);
        }

        for (pack_index, pack) in self.packs.iter().enumerate() {
            if let Some(offset) = pack.index.offset_of(oid) {
                let object = self.read_packed(pack_index, pack, offset, oid, depth)?;
                verify_object_id(oid, &object)?;
                let object = Arc::new(object);
                if let Ok(mut cache) = self.raw_cache.lock() {
                    cache.insert(oid, object.clone());
                }
                return Ok(object);
            }
        }

        Err(GitError::ObjectNotFound(oid.to_hex()))
    }

    /// Reads a loose object into `(type, payload)`, searching the primary
    /// object directory first and then each alternate in order.
    fn read_loose(&self, oid: ObjectId) -> Result<Option<(String, Vec<u8>)>, GitError> {
        let hex = oid.to_hex();
        for objects_dir in &self.object_dirs {
            let path = objects_dir.join(&hex[0..2]).join(&hex[2..]);
            let compressed = match fs::read(&path) {
                Ok(compressed) => compressed,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(io_err(&path, error)),
            };
            let inflated = inflate(&compressed, &hex)?;
            let (kind, payload) = split_loose_header(&inflated)?;
            return Ok(Some((kind, payload)));
        }
        Ok(None)
    }

    /// Reads an object stored at a pack offset, resolving delta chains.
    fn read_packed(
        &self,
        pack_index: usize,
        pack: &PackedObjects,
        offset: u64,
        oid: ObjectId,
        depth: usize,
    ) -> Result<(String, Vec<u8>), GitError> {
        if let Ok(cache) = self.packed_offset_cache.lock()
            && let Some(object) = cache.get(&(pack_index, offset))
        {
            let object = object.clone();
            verify_object_id(oid, &object)?;
            return Ok(object);
        }
        let bytes = &pack.pack_data;
        let at = offset as usize;

        if bytes.len() < 12 || &bytes[0..4] != b"PACK" {
            return Err(GitError::Malformed(format!(
                "{} is not a packfile",
                pack.pack_path.display()
            )));
        }
        let pack_version = read_u32(bytes, 4)?;
        if pack_version != 2 && pack_version != 3 {
            return Err(GitError::Unsupported(format!(
                "pack version {pack_version}"
            )));
        }

        // Variable-length object header: 3 type bits + continuation.
        let mut cursor = at;
        if cursor >= bytes.len() {
            return Err(GitError::Malformed("pack offset past end".into()));
        }
        let mut byte = bytes[cursor];
        cursor += 1;
        let kind = PackEntryKind::from_bits((byte >> 4) & 0x7)?;
        let mut declared_size = u64::from(byte & 0x0f);
        let mut shift = 4;
        while byte & 0x80 != 0 {
            if cursor >= bytes.len() {
                return Err(GitError::Malformed("truncated pack object header".into()));
            }
            byte = bytes[cursor];
            cursor += 1;
            declared_size |= u64::from(byte & 0x7f) << shift;
            shift += 7;
            if shift > 63 {
                return Err(GitError::Malformed("pack size varint overflow".into()));
            }
        }

        let object = match kind {
            PackEntryKind::OfsDelta => {
                // Negative offset to the base, big-endian, 7 bits per byte.
                let mut b = bytes
                    .get(cursor)
                    .copied()
                    .ok_or_else(|| GitError::Malformed("truncated ofs-delta".into()))?;
                cursor += 1;
                let mut base_rel = u64::from(b & 0x7f);
                while b & 0x80 != 0 {
                    b = *bytes
                        .get(cursor)
                        .ok_or_else(|| GitError::Malformed("truncated ofs-delta".into()))?;
                    cursor += 1;
                    base_rel = ((base_rel + 1) << 7) | u64::from(b & 0x7f);
                }
                let base_offset = offset
                    .checked_sub(base_rel)
                    .ok_or_else(|| GitError::Malformed("ofs-delta base underflow".into()))?;

                let (kind_name, base) =
                    self.read_packed_at(pack_index, bytes, base_offset, depth + 1)?;
                let delta = inflate_from(bytes, cursor, &oid.to_hex())?;
                verify_declared_size(declared_size, delta.len(), &oid.to_hex())?;
                let resolved = apply_delta(&base, &delta)?;
                Ok((kind_name, resolved))
            }
            PackEntryKind::RefDelta => {
                if cursor + 20 > bytes.len() {
                    return Err(GitError::Malformed("truncated ref-delta id".into()));
                }
                let mut arr = [0u8; 20];
                arr.copy_from_slice(&bytes[cursor..cursor + 20]);
                cursor += 20;
                let base_oid = ObjectId(arr);

                let base = self.raw_object(base_oid, depth + 1)?;
                let delta = inflate_from(bytes, cursor, &oid.to_hex())?;
                verify_declared_size(declared_size, delta.len(), &oid.to_hex())?;
                let resolved = apply_delta(&base.1, &delta)?;
                Ok((base.0.clone(), resolved))
            }
            concrete => {
                let data = inflate_from(bytes, cursor, &oid.to_hex())?;
                verify_declared_size(declared_size, data.len(), &oid.to_hex())?;
                let name = concrete
                    .type_name()
                    .ok_or_else(|| GitError::Malformed("unexpected delta kind".into()))?;
                Ok((name.to_string(), data))
            }
        }?;
        verify_object_id(oid, &object)?;
        if let Ok(mut cache) = self.packed_offset_cache.lock() {
            cache.insert((pack_index, offset), object.clone());
        }
        Ok(object)
    }

    /// Reads a pack object at an offset without a known id (delta bases).
    fn read_packed_at(
        &self,
        pack_index: usize,
        bytes: &[u8],
        offset: u64,
        depth: usize,
    ) -> Result<(String, Vec<u8>), GitError> {
        if depth > MAX_DELTA_DEPTH {
            return Err(GitError::Malformed("delta chain too deep".into()));
        }
        if let Ok(cache) = self.packed_offset_cache.lock()
            && let Some(object) = cache.get(&(pack_index, offset))
        {
            return Ok(object.clone());
        }
        let at = offset as usize;
        let mut cursor = at;
        let mut byte = *bytes
            .get(cursor)
            .ok_or_else(|| GitError::Malformed("offset past end".into()))?;
        cursor += 1;
        let kind = PackEntryKind::from_bits((byte >> 4) & 0x7)?;
        let mut declared_size = u64::from(byte & 0x0f);
        let mut shift = 4;
        while byte & 0x80 != 0 {
            byte = *bytes
                .get(cursor)
                .ok_or_else(|| GitError::Malformed("truncated header".into()))?;
            cursor += 1;
            declared_size |= u64::from(byte & 0x7f) << shift;
            shift += 7;
            if shift > 63 {
                return Err(GitError::Malformed("pack size varint overflow".into()));
            }
        }

        let object = match kind {
            PackEntryKind::OfsDelta => {
                let mut b = *bytes
                    .get(cursor)
                    .ok_or_else(|| GitError::Malformed("truncated ofs-delta".into()))?;
                cursor += 1;
                let mut base_rel = u64::from(b & 0x7f);
                while b & 0x80 != 0 {
                    b = *bytes
                        .get(cursor)
                        .ok_or_else(|| GitError::Malformed("truncated ofs-delta".into()))?;
                    cursor += 1;
                    base_rel = ((base_rel + 1) << 7) | u64::from(b & 0x7f);
                }
                let base_offset = offset
                    .checked_sub(base_rel)
                    .ok_or_else(|| GitError::Malformed("ofs-delta base underflow".into()))?;
                let (kind_name, base) =
                    self.read_packed_at(pack_index, bytes, base_offset, depth + 1)?;
                let delta = inflate_from(bytes, cursor, "<delta>")?;
                verify_declared_size(declared_size, delta.len(), "<delta>")?;
                let resolved = apply_delta(&base, &delta)?;
                Ok((kind_name, resolved))
            }
            PackEntryKind::RefDelta => {
                if cursor + 20 > bytes.len() {
                    return Err(GitError::Malformed("truncated ref-delta id".into()));
                }
                let mut arr = [0u8; 20];
                arr.copy_from_slice(&bytes[cursor..cursor + 20]);
                cursor += 20;
                let base = self.raw_object(ObjectId(arr), depth + 1)?;
                let delta = inflate_from(bytes, cursor, "<delta>")?;
                verify_declared_size(declared_size, delta.len(), "<delta>")?;
                let resolved = apply_delta(&base.1, &delta)?;
                Ok((base.0.clone(), resolved))
            }
            concrete => {
                let data = inflate_from(bytes, cursor, "<pack>")?;
                verify_declared_size(declared_size, data.len(), "<pack>")?;
                let name = concrete
                    .type_name()
                    .ok_or_else(|| GitError::Malformed("unexpected delta kind".into()))?;
                Ok((name.to_string(), data))
            }
        }?;
        if let Ok(mut cache) = self.packed_offset_cache.lock() {
            cache.insert((pack_index, offset), object.clone());
        }
        Ok(object)
    }
}

/// Decodes raw object bytes into a [`GitObject`].
fn decode_object(kind: &str, data: &[u8], oid: ObjectId) -> Result<GitObject, GitError> {
    match kind {
        "commit" => Ok(GitObject::Commit(Box::new(parse_commit(data, oid)?))),
        "tree" => Ok(GitObject::Tree(Box::new(parse_tree(data, oid)?))),
        "blob" => Ok(GitObject::Blob(data.to_vec())),
        "tag" => {
            let text = String::from_utf8_lossy(data);
            let mut target = None;
            let mut obj_type = String::new();
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("object ") {
                    target = Some(ObjectId::from_hex(rest.trim())?);
                } else if let Some(rest) = line.strip_prefix("type ") {
                    obj_type = rest.trim().to_string();
                }
                if line.is_empty() {
                    break;
                }
            }
            let target = target
                .ok_or_else(|| GitError::Malformed(format!("tag {oid} has no target object")))?;
            Ok(GitObject::Tag {
                target,
                kind: obj_type,
            })
        }
        other => Err(GitError::Malformed(format!(
            "unknown object type `{other}`"
        ))),
    }
}

/// Parses a commit payload.
fn parse_commit(data: &[u8], oid: ObjectId) -> Result<Commit, GitError> {
    let text = std::str::from_utf8(data)
        .map_err(|_| GitError::Malformed(format!("commit {oid} is not valid UTF-8")))?;

    let (headers, message) = match text.split_once("\n\n") {
        Some((h, m)) => (h, m.to_string()),
        None => (text, String::new()),
    };

    let mut tree = None;
    let mut parents = Vec::new();
    let mut author = String::new();
    let mut committer = String::new();

    // Continuation lines (indented) belong to the previous header; they are
    // irrelevant to the fields we extract, so they are skipped explicitly.
    for line in headers.lines() {
        if line.starts_with(' ') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("tree ") {
            tree = Some(ObjectId::from_hex(rest.trim())?);
        } else if let Some(rest) = line.strip_prefix("parent ") {
            parents.push(ObjectId::from_hex(rest.trim())?);
        } else if let Some(rest) = line.strip_prefix("author ") {
            author = rest.to_string();
        } else if let Some(rest) = line.strip_prefix("committer ") {
            committer = rest.to_string();
        }
    }

    let tree = tree.ok_or_else(|| GitError::Malformed(format!("commit {oid} has no tree")))?;

    Ok(Commit {
        oid,
        tree,
        parents,
        author,
        committer,
        message,
    })
}

/// Parses a tree payload. Entries are returned in recorded (sorted) order.
fn parse_tree(data: &[u8], oid: ObjectId) -> Result<Tree, GitError> {
    let mut entries = Vec::new();
    let mut i = 0usize;
    while i < data.len() {
        // `<mode> <name>\0<20-byte sha>`
        let space = data[i..]
            .iter()
            .position(|&b| b == b' ')
            .ok_or_else(|| GitError::Malformed(format!("tree {oid}: missing mode space")))?;
        let mode_str = std::str::from_utf8(&data[i..i + space])
            .map_err(|_| GitError::Malformed(format!("tree {oid}: non-UTF8 mode")))?;
        let mode = u32::from_str_radix(mode_str, 8)
            .map_err(|_| GitError::Malformed(format!("tree {oid}: bad mode `{mode_str}`")))?;
        i += space + 1;

        let nul = data[i..]
            .iter()
            .position(|&b| b == 0)
            .ok_or_else(|| GitError::Malformed(format!("tree {oid}: unterminated name")))?;
        let name = String::from_utf8_lossy(&data[i..i + nul]).into_owned();
        i += nul + 1;

        if i + 20 > data.len() {
            return Err(GitError::Malformed(format!(
                "tree {oid}: truncated object id"
            )));
        }
        let mut arr = [0u8; 20];
        arr.copy_from_slice(&data[i..i + 20]);
        i += 20;

        entries.push(TreeEntry {
            mode,
            name,
            oid: ObjectId(arr),
        });
    }
    Ok(Tree { oid, entries })
}

/// Splits the `"<type> <len>\0"` loose-object header from its payload.
fn split_loose_header(inflated: &[u8]) -> Result<(String, Vec<u8>), GitError> {
    let nul = inflated
        .iter()
        .position(|&b| b == 0)
        .ok_or_else(|| GitError::Malformed("loose object missing header terminator".into()))?;
    let header = std::str::from_utf8(&inflated[..nul])
        .map_err(|_| GitError::Malformed("loose object header is not UTF-8".into()))?;
    let (kind, len_str) = header
        .split_once(' ')
        .ok_or_else(|| GitError::Malformed(format!("bad loose header `{header}`")))?;
    let recorded: usize = len_str
        .parse()
        .map_err(|_| GitError::Malformed(format!("bad loose length `{len_str}`")))?;
    let payload = &inflated[nul + 1..];
    if payload.len() != recorded {
        return Err(GitError::Malformed(format!(
            "loose object length mismatch: header says {recorded}, found {}",
            payload.len()
        )));
    }
    Ok((kind.to_string(), payload.to_vec()))
}

/// Fully inflates a buffer, enforcing [`MAX_OBJECT_BYTES`].
fn inflate(compressed: &[u8], context: &str) -> Result<Vec<u8>, GitError> {
    let mut decoder = ZlibDecoder::new(compressed);
    let mut out = Vec::new();
    decoder
        .by_ref()
        .take(MAX_OBJECT_BYTES)
        .read_to_end(&mut out)
        .map_err(|e| GitError::Inflate(context.to_string(), e.to_string()))?;
    Ok(out)
}

/// Inflates a zlib stream starting at `start`, ignoring trailing bytes.
fn inflate_from(bytes: &[u8], start: usize, context: &str) -> Result<Vec<u8>, GitError> {
    let slice = bytes
        .get(start..)
        .ok_or_else(|| GitError::Malformed("inflate offset past end".into()))?;
    inflate(slice, context)
}

/// Applies a git delta (`base` + instructions) producing the target payload.
fn apply_delta(base: &[u8], delta: &[u8]) -> Result<Vec<u8>, GitError> {
    let mut i = 0usize;
    let read_varint = |i: &mut usize, delta: &[u8]| -> Result<u64, GitError> {
        let mut value: u64 = 0;
        let mut shift = 0;
        loop {
            let b = *delta
                .get(*i)
                .ok_or_else(|| GitError::Malformed("truncated delta varint".into()))?;
            *i += 1;
            value |= u64::from(b & 0x7f) << shift;
            shift += 7;
            if b & 0x80 == 0 {
                break;
            }
            if shift > 63 {
                return Err(GitError::Malformed("delta varint overflow".into()));
            }
        }
        Ok(value)
    };

    let base_size = read_varint(&mut i, delta)? as usize;
    if base_size != base.len() {
        return Err(GitError::Malformed(format!(
            "delta base size mismatch: expected {base_size}, have {}",
            base.len()
        )));
    }
    let target_size = read_varint(&mut i, delta)? as usize;
    let mut out = Vec::with_capacity(target_size);

    while i < delta.len() {
        let op = delta[i];
        i += 1;
        if op & 0x80 != 0 {
            // Copy from base: 4 offset bytes + 3 size bytes, each optional.
            let mut copy_offset: u64 = 0;
            let mut copy_size: u64 = 0;
            for (bit, shift) in [(0x01u8, 0u32), (0x02, 8), (0x04, 16), (0x08, 24)] {
                if op & bit != 0 {
                    let b = *delta
                        .get(i)
                        .ok_or_else(|| GitError::Malformed("truncated delta copy".into()))?;
                    i += 1;
                    copy_offset |= u64::from(b) << shift;
                }
            }
            for (bit, shift) in [(0x10u8, 0u32), (0x20, 8), (0x40, 16)] {
                if op & bit != 0 {
                    let b = *delta
                        .get(i)
                        .ok_or_else(|| GitError::Malformed("truncated delta copy".into()))?;
                    i += 1;
                    copy_size |= u64::from(b) << shift;
                }
            }
            if copy_size == 0 {
                copy_size = 0x10000; // Git's implicit 64 KiB.
            }
            let start = copy_offset as usize;
            let end = start
                .checked_add(copy_size as usize)
                .ok_or_else(|| GitError::Malformed("delta copy range overflow".into()))?;
            if end > base.len() {
                return Err(GitError::Malformed(format!(
                    "delta copy out of range: {start}..{end} of {}",
                    base.len()
                )));
            }
            out.extend_from_slice(&base[start..end]);
        } else if op != 0 {
            // Insert `op` literal bytes.
            let end = i + op as usize;
            if end > delta.len() {
                return Err(GitError::Malformed("truncated delta insert".into()));
            }
            out.extend_from_slice(&delta[i..end]);
            i = end;
        } else {
            return Err(GitError::Malformed("delta opcode 0 is reserved".into()));
        }
    }

    if out.len() != target_size {
        return Err(GitError::Malformed(format!(
            "delta produced {} bytes, expected {target_size}",
            out.len()
        )));
    }
    Ok(out)
}

/// Computes a git object id for `payload` of `kind`, for integrity checks.
///
/// Git hashes `"<kind> <len>\0<payload>"` with SHA-1.
pub fn compute_object_id(kind: &str, payload: &[u8]) -> ObjectId {
    let mut hasher = Sha1::new();
    hasher.update(kind.as_bytes());
    hasher.update(b" ");
    hasher.update(payload.len().to_string().as_bytes());
    hasher.update([0u8]);
    hasher.update(payload);
    let digest = hasher.finalize();
    let mut out = [0u8; 20];
    out.copy_from_slice(&digest);
    ObjectId(out)
}

fn verify_object_id(oid: ObjectId, object: &(String, Vec<u8>)) -> Result<(), GitError> {
    let computed = compute_object_id(&object.0, &object.1);
    if computed != oid {
        return Err(GitError::Malformed(format!(
            "object hash mismatch: requested {}, computed {}",
            oid.to_hex(),
            computed.to_hex()
        )));
    }
    Ok(())
}

fn verify_declared_size(declared: u64, actual: usize, label: &str) -> Result<(), GitError> {
    if declared != actual as u64 {
        return Err(GitError::Malformed(format!(
            "{label} size mismatch: pack declares {declared} bytes, decoded {actual}"
        )));
    }
    Ok(())
}

/// Recursively flattens a tree into `path -> (mode, ObjectId)`.
///
/// Paths use POSIX separators and are sorted, so the map is deterministic.
/// Submodules (mode `0o160000`) are recorded as entries but never descended
/// into, since their objects live in another repository.
pub fn flatten_tree(
    store: &GitObjectStore,
    tree_oid: ObjectId,
) -> Result<BTreeMap<String, (u32, ObjectId)>, GitError> {
    let mut out = BTreeMap::new();
    flatten_into(store, tree_oid, "", &mut out, 0)?;
    Ok(out)
}

fn flatten_into(
    store: &GitObjectStore,
    tree_oid: ObjectId,
    prefix: &str,
    out: &mut BTreeMap<String, (u32, ObjectId)>,
    depth: usize,
) -> Result<(), GitError> {
    if depth > 128 {
        return Err(GitError::Malformed("tree nesting too deep".into()));
    }
    let tree = store.tree(tree_oid)?;
    for entry in tree.entries {
        let path = if prefix.is_empty() {
            entry.name.clone()
        } else {
            format!("{prefix}/{}", entry.name)
        };
        if entry.is_tree() {
            flatten_into(store, entry.oid, &path, out, depth + 1)?;
        } else {
            out.insert(path, (entry.mode, entry.oid));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::ZlibEncoder;
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn write_loose_object(root: &Path, oid: ObjectId, kind: &str, payload: &[u8]) {
        let hex = oid.to_hex();
        let object_path = root.join("objects").join(&hex[..2]).join(&hex[2..]);
        fs::create_dir_all(object_path.parent().expect("object parent")).expect("object dir");
        let raw = format!("{kind} {}\0", payload.len());
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(raw.as_bytes()).expect("header");
        encoder.write_all(payload).expect("payload");
        fs::write(object_path, encoder.finish().expect("compress")).expect("object");
    }

    #[test]
    fn loose_object_hash_mismatch_is_an_error() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root = std::env::temp_dir().join(format!("synevid_git_hash_test_{nonce}"));
        let git_dir = root.join(".git");
        fs::create_dir_all(git_dir.join("objects")).expect("objects");
        let expected_payload = b"trusted";
        let oid = compute_object_id("blob", expected_payload);
        write_loose_object(&git_dir, oid, "blob", b"tampered");

        let store = GitObjectStore::open(&git_dir).expect("open git store");
        let error = store
            .blob(oid)
            .expect_err("tampered object must fail integrity check");
        assert!(error.to_string().contains("object hash mismatch"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn declared_pack_size_helper_rejects_truncated_data() {
        let error = verify_declared_size(9, 8, "test-object").expect_err("size mismatch");
        assert!(error.to_string().contains("size mismatch"));
    }

    // -- Coverage-gap tests (llvm-cov zero-hit lines, 2026-12-13)----------

    fn scratch_git_dir(name: &str) -> PathBuf {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "synevid_temporal_git_{}_{name}_{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let git_dir = root.join(".git");
        fs::create_dir_all(git_dir.join("objects")).expect("objects");
        root
    }

    fn commit_payload(tree: ObjectId, message: &str) -> Vec<u8> {
        format!(
            "tree {}\nauthor A U Thor <a@example.com> 1700000000 +0000\ncommitter A U Thor <a@example.com> 1700000000 +0000\n\n{message}",
            tree.to_hex()
        )
        .into_bytes()
    }

    fn commit_obj(oid: ObjectId, tree: ObjectId, message: &str) -> Commit {
        Commit {
            oid,
            tree,
            parents: vec![],
            author: "A U Thor <a@example.com> 1700000000 +0000".to_string(),
            committer: "A U Thor <a@example.com> 1700000000 +0000".to_string(),
            message: message.to_string(),
        }
    }

    #[test]
    fn object_id_hex_roundtrip_and_rejections() {
        let oid = ObjectId::from_hex("0123456789abcdef0123456789abcdef01234567").unwrap();
        assert_eq!(oid.to_hex(), "0123456789abcdef0123456789abcdef01234567");
        assert_eq!(oid.to_string(), oid.to_hex());
        // Uppercase hex accepted, canonical form is lowercase.
        let upper = ObjectId::from_hex("0123456789ABCDEF0123456789ABCDEF01234567").unwrap();
        assert_eq!(upper, oid);

        let short = ObjectId::from_hex("0123").unwrap_err();
        assert!(short.to_string().contains("40 hex"), "{short}");
        let non_hex = ObjectId::from_hex("zz23456789abcdef0123456789abcdef01234567").unwrap_err();
        assert!(non_hex.to_string().contains("non-hex"), "{non_hex}");
        let mixed = ObjectId::from_hex("0123456789abcdef0123456789abcdef0123456g").unwrap_err();
        assert!(mixed.to_string().contains("non-hex"), "{mixed}");
    }

    #[test]
    fn commit_summary_and_timestamp_edges() {
        let zero = ObjectId([0; 20]);
        let multi = commit_obj(zero, zero, "first line\nsecond line\n");
        assert_eq!(multi.summary(), "first line");
        assert_eq!(multi.committer_timestamp(), Some(1_700_000_000));

        let empty = commit_obj(zero, zero, "");
        assert_eq!(empty.summary(), "");

        let mut no_ts = commit_obj(zero, zero, "msg");
        no_ts.committer = "A U Thor <a@example.com>".to_string();
        assert_eq!(no_ts.committer_timestamp(), None);

        let mut one_token = commit_obj(zero, zero, "msg");
        one_token.committer = "nonsense".to_string();
        assert_eq!(one_token.committer_timestamp(), None);

        let mut bad_num = commit_obj(zero, zero, "msg");
        bad_num.committer = "A <a@b> soon +0000".to_string();
        assert_eq!(bad_num.committer_timestamp(), None);
    }

    #[test]
    fn tree_get_and_entry_kind_predicates() {
        let oid = ObjectId([7; 20]);
        let tree = Tree {
            oid,
            entries: vec![
                TreeEntry {
                    mode: 0o100644,
                    name: "file.rs".to_string(),
                    oid,
                },
                TreeEntry {
                    mode: 0o40000,
                    name: "src".to_string(),
                    oid,
                },
                TreeEntry {
                    mode: 0o120000,
                    name: "link".to_string(),
                    oid,
                },
            ],
        };
        assert!(!tree.entries[0].is_tree(), "regular file");
        assert!(tree.entries[1].is_tree(), "directory mode");
        assert!(!tree.entries[2].is_tree(), "symlink is not a tree");
        assert_eq!(tree.get("file.rs").map(|e| e.mode), Some(0o100644));
        assert_eq!(tree.get("missing"), None);
    }

    #[test]
    fn git_object_type_names_cover_every_variant() {
        let zero = ObjectId([0; 20]);
        let commit = GitObject::Commit(Box::new(commit_obj(zero, zero, "m")));
        let tree = GitObject::Tree(Box::new(Tree {
            oid: zero,
            entries: vec![],
        }));
        let blob = GitObject::Blob(vec![1, 2, 3]);
        let tag = GitObject::Tag {
            target: zero,
            kind: "commit".to_string(),
        };
        assert_eq!(commit.type_name(), "commit");
        assert_eq!(tree.type_name(), "tree");
        assert_eq!(blob.type_name(), "blob");
        assert_eq!(tag.type_name(), "tag");
    }

    #[test]
    fn pack_entry_kind_bits_and_names() {
        assert_eq!(PackEntryKind::from_bits(1).unwrap(), PackEntryKind::Commit);
        assert_eq!(
            PackEntryKind::from_bits(7).unwrap(),
            PackEntryKind::RefDelta
        );
        for bad in [0u8, 5, 8, 255] {
            let e = PackEntryKind::from_bits(bad).unwrap_err();
            assert!(e.to_string().contains("unknown pack object type"), "{e}");
        }
        assert_eq!(PackEntryKind::OfsDelta.type_name(), None);
        assert_eq!(PackEntryKind::RefDelta.type_name(), None);
        assert_eq!(PackEntryKind::Blob.type_name(), Some("blob"));
    }

    fn idx_header(version: u32) -> Vec<u8> {
        let mut b = b"\xfftOc".to_vec();
        b.extend_from_slice(&version.to_be_bytes());
        b
    }

    #[test]
    fn pack_index_rejects_bad_magic_version_and_truncation() {
        let e = PackIndex::parse(&[]).unwrap_err();
        assert!(e.to_string().contains("only idx v2"), "{e}");

        let e = PackIndex::parse(&idx_header(1)).unwrap_err();
        assert!(e.to_string().contains("version 1"), "{e}");

        // v2 header but fanout table truncated.
        let mut short = idx_header(2);
        short.extend_from_slice(&[0u8; 100]);
        let e = PackIndex::parse(&short).unwrap_err();
        assert!(e.to_string().contains("truncated"), "{e}");

        // read_u32 past end inside fanout is also a truncation error path:
        // header + exactly fanout_end bytes but count>0 with tables missing.
        let mut truncated_tables = idx_header(2);
        let mut fanout = vec![0u8; 256 * 4];
        fanout[255 * 4 + 3] = 1; // count = 1
        truncated_tables.extend_from_slice(&fanout);
        let e = PackIndex::parse(&truncated_tables).unwrap_err();
        assert!(e.to_string().contains("truncated"), "{e}");
    }

    #[test]
    fn pack_index_empty_and_single_entry_lookups() {
        // Empty index: fanout all zero -> early return, lookup misses.
        let mut empty = idx_header(2);
        empty.extend_from_slice(&vec![0u8; 256 * 4]);
        let idx = PackIndex::parse(&empty).unwrap();
        assert!(idx.oids.is_empty());
        assert_eq!(idx.offset_of(ObjectId([0xAB; 20])), None);

        // One entry: oid first byte 0xAB, offset 42 (plain) and via the
        // large-offset table for a second index.
        let oid = ObjectId([0xAB; 20]);
        let build = |offset_raw: u32, large: Option<u64>| -> PackIndex {
            let mut b = idx_header(2);
            for i in 0..256u32 {
                let v: u32 = if i < 0xAB { 0 } else { 1 };
                b.extend_from_slice(&v.to_be_bytes());
            }
            b.extend_from_slice(&oid.0);
            b.extend_from_slice(&0u32.to_be_bytes()); // crc
            b.extend_from_slice(&offset_raw.to_be_bytes());
            if let Some(v) = large {
                b.extend_from_slice(&v.to_be_bytes());
            }
            PackIndex::parse(&b).unwrap()
        };
        assert_eq!(build(42, None).offset_of(oid), Some(42));
        assert_eq!(build(0x8000_0000, Some(9_999)).offset_of(oid), Some(9_999));
        // Different first byte -> fanout bucket for that byte does not
        // contain this oid (bucket 0x10 ends at fanout[0x10] = 0).
        assert_eq!(build(42, None).offset_of(ObjectId([0x10; 20])), None);

        // Large-offset table truncated.
        let mut b = idx_header(2);
        for i in 0..256u32 {
            let v: u32 = if i < 0xAB { 0 } else { 1 };
            b.extend_from_slice(&v.to_be_bytes());
        }
        b.extend_from_slice(&oid.0);
        b.extend_from_slice(&0u32.to_be_bytes());
        b.extend_from_slice(&0x8000_0000u32.to_be_bytes());
        let e = PackIndex::parse(&b).unwrap_err();
        assert!(e.to_string().contains("large-offset"), "{e}");
    }

    #[test]
    fn discover_walks_up_and_honours_gitdir_files() {
        let root = scratch_git_dir("discover");
        let nested = root.join("a/b/c");
        fs::create_dir_all(&nested).unwrap();
        let store = GitObjectStore::discover(&nested).expect("discover upward");
        assert!(
            store.git_dir().ends_with(".git"),
            "found dir: {}",
            store.git_dir().display()
        );
        assert!(store.git_dir().join("objects").is_dir());

        // .git *file* pointing at the real git dir (worktree style).
        let wt = scratch_git_dir("worktree");
        let real = wt.join("real");
        fs::create_dir_all(real.join("objects")).unwrap();
        // scratch_git_dir creates .git as a directory; a worktree has .git as a file.
        fs::remove_dir_all(wt.join(".git")).unwrap();
        fs::write(wt.join(".git"), format!("gitdir: {}\n", real.display())).unwrap();
        let store = GitObjectStore::discover(&wt).unwrap();
        assert!(
            store.git_dir().ends_with("real"),
            "gitdir file target: {}",
            store.git_dir().display()
        );

        // Malformed gitdir pointer is an error, not a silent miss.
        let bad = scratch_git_dir("badgitdir");
        fs::remove_dir_all(bad.join(".git")).unwrap();
        fs::write(bad.join(".git"), "not a pointer\n").unwrap();
        let e = GitObjectStore::discover(&bad).unwrap_err();
        assert!(e.to_string().contains("not a gitdir pointer"), "{e}");

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&wt);
        let _ = fs::remove_dir_all(&bad);
    }

    #[test]
    fn open_rejects_commondir_and_tolerates_missing_alternate() {
        let root = scratch_git_dir("commondir");
        fs::write(root.join(".git/commondir"), "../.git\n").unwrap();
        let e = GitObjectStore::open(root.join(".git")).unwrap_err();
        assert!(e.to_string().contains("commondir"), "{e}");

        // Alternates are supported; a dangling alternate path is skipped
        // (objects it would have held surface later as ObjectNotFound).
        let root = scratch_git_dir("alternates");
        let alt_dir = root.join(".git/objects/info");
        fs::create_dir_all(&alt_dir).unwrap();
        fs::write(alt_dir.join("alternates"), "/elsewhere/objects\n").unwrap();
        let store = GitObjectStore::open(root.join(".git")).unwrap();
        assert_eq!(store.object_dirs.len(), 1);
    }

    #[test]
    fn resolve_ref_chain_memoization_and_head_commit() {
        let root = scratch_git_dir("refs");
        let git_dir = root.join(".git");
        let tree_oid = ObjectId([1; 20]);
        let payload = commit_payload(tree_oid, "initial");
        let commit_oid = compute_object_id("commit", &payload);
        write_loose_object(&git_dir, commit_oid, "commit", &payload);

        fs::create_dir_all(git_dir.join("refs/heads")).unwrap();
        fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(
            git_dir.join("refs/heads/main"),
            format!("{}\n", commit_oid.to_hex()),
        )
        .unwrap();

        let mut store = GitObjectStore::open(&git_dir).unwrap();
        assert_eq!(store.resolve_ref("HEAD").unwrap(), Some(commit_oid));
        // Memoized second lookup must agree.
        assert_eq!(store.resolve_ref("HEAD").unwrap(), Some(commit_oid));
        assert_eq!(
            store.resolve_ref("refs/heads/main").unwrap(),
            Some(commit_oid)
        );
        assert_eq!(store.resolve_ref("refs/heads/missing").unwrap(), None);

        let head = store.head_commit().unwrap();
        assert_eq!(head.oid, commit_oid);
        assert_eq!(head.summary(), "initial");

        // Wrong-kind deref: commit() on a blob oid is NotACommit, and
        // tree() on a commit oid is Malformed.
        let blob_payload = b"raw bytes";
        let blob_oid = compute_object_id("blob", blob_payload);
        write_loose_object(&git_dir, blob_oid, "blob", blob_payload);
        let store2 = GitObjectStore::open(&git_dir).unwrap();
        let e = store2.commit(blob_oid).unwrap_err();
        assert!(e.to_string().contains("is a blob"), "{e}");
        let e = store2.tree(commit_oid).unwrap_err();
        assert!(e.to_string().contains("expected tree"), "{e}");
        let e = store2.blob(commit_oid).unwrap_err();
        assert!(e.to_string().contains("expected blob"), "{e}");
        // Missing object errors instead of inventing empty content.
        assert!(store2.blob(ObjectId([9; 20])).is_err());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn head_commit_without_head_file_is_malformed() {
        let root = scratch_git_dir("nohead");
        let mut store = GitObjectStore::open(root.join(".git")).unwrap();
        let e = store.head_commit().unwrap_err();
        assert!(e.to_string().contains("HEAD does not resolve"), "{e}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn preload_loose_objects_warms_cache_and_packed_count_zero() {
        let root = scratch_git_dir("preload");
        let git_dir = root.join(".git");
        let mut oids = Vec::new();
        for i in 0..3u8 {
            let payload = format!("payload-{i}").into_bytes();
            let oid = compute_object_id("blob", &payload);
            write_loose_object(&git_dir, oid, "blob", &payload);
            oids.push((oid, payload));
        }
        let store = GitObjectStore::open(&git_dir).unwrap();
        assert_eq!(
            store.packed_object_count(),
            0,
            "loose-only repo has no packed objects"
        );

        store.preload_loose_objects(10);
        for (oid, payload) in &oids {
            assert_eq!(&store.blob(*oid).unwrap(), payload);
        }
        // Bounded preloads (incl. zero) must be no-ops, never panics, and
        // lazy reads still work afterwards.
        store.preload_loose_objects(0);
        store.preload_packed_objects(0);
        store.preload_packed_objects(10);
        for (oid, payload) in &oids {
            assert_eq!(&store.blob(*oid).unwrap(), payload);
        }
        // Tag objects round-trip through object() and commit() deref.
        let tree_oid = ObjectId([2; 20]);
        let cpayload = commit_payload(tree_oid, "tagged");
        let commit_oid = compute_object_id("commit", &cpayload);
        write_loose_object(&git_dir, commit_oid, "commit", &cpayload);
        let tag_payload = format!(
            "object {}\ntype commit\ntag v1\ntagger A <a@b> 1700000000 +0000\n\nrelease\n",
            commit_oid.to_hex()
        )
        .into_bytes();
        let tag_oid = compute_object_id("tag", &tag_payload);
        write_loose_object(&git_dir, tag_oid, "tag", &tag_payload);
        let obj = store.object(tag_oid).unwrap();
        assert_eq!(obj.type_name(), "tag");
        assert_eq!(store.commit(tag_oid).unwrap().oid, commit_oid);

        let _ = fs::remove_dir_all(&root);
    }

    fn zlib_compress(data: &[u8]) -> Vec<u8> {
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(data).unwrap();
        enc.finish().unwrap()
    }

    fn pack_obj_header(type_bits: u8, mut size: u64) -> Vec<u8> {
        let mut out = Vec::new();
        let mut first = (type_bits << 4) | (size as u8 & 0x0f);
        size >>= 4;
        if size != 0 {
            first |= 0x80;
        }
        out.push(first);
        while size != 0 {
            let mut b = (size & 0x7f) as u8;
            size >>= 7;
            if size != 0 {
                b |= 0x80;
            }
            out.push(b);
        }
        out
    }

    fn encode_ofs_delta_rel(mut rel: u64) -> Vec<u8> {
        let mut buf = vec![(rel & 0x7f) as u8];
        rel >>= 7;
        while rel != 0 {
            rel -= 1;
            buf.push(0x80 | (rel & 0x7f) as u8);
            rel >>= 7;
        }
        buf.reverse();
        buf
    }

    fn encode_delta_varint(mut n: u64, out: &mut Vec<u8>) {
        loop {
            let mut b = (n & 0x7f) as u8;
            n >>= 7;
            if n != 0 {
                b |= 0x80;
            }
            out.push(b);
            if n == 0 {
                break;
            }
        }
    }

    fn write_idx_v2(pack_dir: &Path, stem: &str, entries: &[(ObjectId, u64)]) {
        let mut sorted = entries.to_vec();
        sorted.sort_by_key(|(oid, _)| oid.0);
        let mut idx = idx_header(2);
        let mut count = 0u32;
        let mut cursor = 0usize;
        for byte in 0u8..=255u8 {
            while cursor < sorted.len() && sorted[cursor].0.0[0] == byte {
                count += 1;
                cursor += 1;
            }
            idx.extend_from_slice(&count.to_be_bytes());
        }
        for (oid, _) in &sorted {
            idx.extend_from_slice(&oid.0);
        }
        for _ in &sorted {
            idx.extend_from_slice(&0u32.to_be_bytes());
        }
        for (_, off) in &sorted {
            idx.extend_from_slice(&(*off as u32).to_be_bytes());
        }
        idx.extend_from_slice(&[0u8; 40]); // checksums
        fs::write(pack_dir.join(format!("{stem}.idx")), idx).unwrap();
    }

    fn write_pack_pair(pack_dir: &Path, stem: &str, pack: &[u8], entries: &[(ObjectId, u64)]) {
        fs::create_dir_all(pack_dir).unwrap();
        fs::write(pack_dir.join(format!("{stem}.pack")), pack).unwrap();
        write_idx_v2(pack_dir, stem, entries);
    }

    #[test]
    fn helpers_cover_low_level_errors_and_variants() {
        assert!(read_u32(&[0; 2], 0).is_err());
        assert!(read_u64(&[0; 4], 0).is_err());
        assert_eq!(PackEntryKind::from_bits(4).unwrap(), PackEntryKind::Tag);
        assert_eq!(PackEntryKind::Commit.type_name(), Some("commit"));
        assert_eq!(PackEntryKind::Tree.type_name(), Some("tree"));
        assert_eq!(PackEntryKind::Tag.type_name(), Some("tag"));

        // Non-monotonic fanout returns None in offset_of.
        let mut fanout = [0u32; 256];
        fanout[0] = 2;
        fanout[1] = 1;
        let idx = PackIndex {
            oids: vec![ObjectId([1; 20])],
            offsets: vec![12],
            fanout,
        };
        assert_eq!(idx.offset_of(ObjectId([1; 20])), None);

        // decode_object errors.
        let zero = ObjectId([0; 20]);
        assert!(decode_object("tag", b"type commit\n\nbody", zero).is_err());
        assert!(decode_object("bogus", b"", zero).is_err());

        // parse_commit errors and header-only commit.
        assert!(parse_commit(&[0xff, 0xfe], zero).is_err());
        let no_msg = format!("tree {}", zero.to_hex());
        let c = parse_commit(no_msg.as_bytes(), zero).unwrap();
        assert_eq!(c.message, "");

        // parse_tree error paths.
        assert!(parse_tree(b"100644", zero).is_err());
        assert!(parse_tree(b"\xff file\0", zero).is_err());
        assert!(parse_tree(b"9999 file\0", zero).is_err());
        assert!(parse_tree(b"100644 file", zero).is_err());
        assert!(parse_tree(b"100644 file\0short", zero).is_err());

        // split_loose_header error paths.
        assert!(split_loose_header(b"blob 3").is_err());
        assert!(split_loose_header(b"\xff\xfe\0abc").is_err());
        assert!(split_loose_header(b"blob3\0abc").is_err());
        assert!(split_loose_header(b"blob xyz\0abc").is_err());

        // inflate_from past end.
        assert!(inflate_from(&[1, 2], 10, "ctx").is_err());
    }

    #[test]
    fn apply_delta_covers_copy_insert_implicit_64k_and_errors() {
        // Empty delta -> truncated varint.
        assert!(apply_delta(b"", &[]).is_err());
        // Varint overflow (10 continuation bytes).
        assert!(apply_delta(b"", &[0x80; 11]).is_err());

        // Valid copy + insert.
        let base = b"hello world";
        let mut d = Vec::new();
        encode_delta_varint(base.len() as u64, &mut d);
        encode_delta_varint(12, &mut d);
        d.push(0x80 | 0x10);
        d.push(11);
        d.push(1);
        d.push(b'!');
        assert_eq!(apply_delta(base, &d).unwrap(), b"hello world!");

        // Implicit 64 KiB copy size (copy_size == 0).
        let big = vec![b'a'; 0x10000];
        let mut d64 = Vec::new();
        encode_delta_varint(0x10000, &mut d64);
        encode_delta_varint(0x10000, &mut d64);
        d64.push(0x80);
        assert_eq!(apply_delta(&big, &d64).unwrap().len(), 0x10000);

        // Truncated copy offset, truncated copy size.
        let mut trunc_off = Vec::new();
        encode_delta_varint(1, &mut trunc_off);
        encode_delta_varint(1, &mut trunc_off);
        trunc_off.push(0x80 | 0x01);
        assert!(apply_delta(b"a", &trunc_off).is_err());

        let mut trunc_sz = Vec::new();
        encode_delta_varint(1, &mut trunc_sz);
        encode_delta_varint(1, &mut trunc_sz);
        trunc_sz.push(0x80 | 0x10);
        assert!(apply_delta(b"a", &trunc_sz).is_err());

        // Copy out of range.
        let mut oor = Vec::new();
        encode_delta_varint(1, &mut oor);
        encode_delta_varint(5, &mut oor);
        oor.push(0x80 | 0x10);
        oor.push(5);
        assert!(apply_delta(b"a", &oor).is_err());

        // Truncated literal insert.
        let mut trunc_ins = Vec::new();
        encode_delta_varint(0, &mut trunc_ins);
        encode_delta_varint(5, &mut trunc_ins);
        trunc_ins.push(5);
        trunc_ins.extend_from_slice(b"ab");
        assert!(apply_delta(b"", &trunc_ins).is_err());

        // Reserved opcode 0.
        let mut op0 = Vec::new();
        encode_delta_varint(0, &mut op0);
        encode_delta_varint(0, &mut op0);
        op0.push(0);
        assert!(apply_delta(b"", &op0).is_err());

        // Output size mismatch.
        let mut mismatch = Vec::new();
        encode_delta_varint(0, &mut mismatch);
        encode_delta_varint(5, &mut mismatch);
        mismatch.push(1);
        mismatch.push(b'x');
        assert!(apply_delta(b"", &mismatch).is_err());
    }

    #[test]
    fn repo_discovery_alternates_shallow_packed_refs_and_ref_cycle() {
        let missing = std::env::temp_dir().join("synevid_definitely_missing_git_dir_xyz");
        assert!(GitObjectStore::discover(&missing).is_err());
        assert!(GitObjectStore::open(&missing).is_err());

        // Relative gitdir pointer.
        let wt = scratch_git_dir("rel_gitdir");
        let real = wt.join("real_git");
        fs::create_dir_all(real.join("objects")).unwrap();
        fs::remove_dir_all(wt.join(".git")).unwrap();
        fs::write(wt.join(".git"), "gitdir: ./real_git\n").unwrap();
        assert!(
            GitObjectStore::discover(&wt)
                .unwrap()
                .git_dir()
                .ends_with("real_git")
        );

        // Shallow blank line, malformed packed-refs, alternate comments + depth cap.
        let root = scratch_git_dir("alt_shallow_refs");
        let git_dir = root.join(".git");
        fs::write(git_dir.join("shallow"), "\n").unwrap();
        fs::write(git_dir.join("packed-refs"), "malformed_line\n").unwrap();
        assert!(GitObjectStore::open(&git_dir).is_err());
        fs::remove_file(git_dir.join("packed-refs")).unwrap();

        // Build alternate chain exceeding MAX_ALTERNATE_DEPTH (8).
        let mut prev_obj = git_dir.join("objects");
        for i in 0..10 {
            let next_obj = root.join(format!("alt_{i}")).join("objects");
            fs::create_dir_all(next_obj.join("info")).unwrap();
            fs::create_dir_all(prev_obj.join("info")).unwrap();
            let content = format!("# comment\n\n{}\n", next_obj.display());
            fs::write(prev_obj.join("info/alternates"), content).unwrap();
            prev_obj = next_obj;
        }
        let store = GitObjectStore::open(&git_dir).unwrap();
        assert_eq!(store.object_dirs.len(), 9); // depth 0..=8

        // Symbolic ref cycle -> depth > 8 error.
        fs::write(git_dir.join("HEAD"), "ref: refs/heads/loop_a\n").unwrap();
        fs::create_dir_all(git_dir.join("refs/heads")).unwrap();
        fs::write(
            git_dir.join("refs/heads/loop_a"),
            "ref: refs/heads/loop_b\n",
        )
        .unwrap();
        fs::write(
            git_dir.join("refs/heads/loop_b"),
            "ref: refs/heads/loop_a\n",
        )
        .unwrap();
        let mut store = GitObjectStore::open(&git_dir).unwrap();
        assert!(store.resolve_ref("HEAD").is_err());

        // Tag pointing to a blob -> NotACommit.
        let blob_oid = compute_object_id("blob", b"not a commit");
        write_loose_object(&git_dir, blob_oid, "blob", b"not a commit");
        let tag_body = format!(
            "object {}\ntype blob\ntag btag\ntagger A <a@b> 1700000000 +0000\n\nmsg\n",
            blob_oid.to_hex()
        );
        let tag_oid = compute_object_id("tag", tag_body.as_bytes());
        write_loose_object(&git_dir, tag_oid, "tag", tag_body.as_bytes());
        let store = GitObjectStore::open(&git_dir).unwrap();
        assert!(matches!(
            store.commit(tag_oid),
            Err(GitError::NotACommit(_))
        ));
        assert!(store.raw_object(blob_oid, MAX_DELTA_DEPTH + 1).is_err());

        // flatten_into depth cap.
        let mut flat = BTreeMap::new();
        assert!(flatten_into(&store, blob_oid, "", &mut flat, 129).is_err());

        // preload_loose_objects ignores non-dir, non-2-hex dir, subdir, and bad filenames.
        let objs = git_dir.join("objects");
        fs::write(objs.join("stray"), b"x").unwrap();
        fs::create_dir_all(objs.join("zz")).unwrap();
        fs::create_dir_all(objs.join("aa/nested_dir")).unwrap();
        fs::write(objs.join("aa/short"), b"x").unwrap();
        let b2 = compute_object_id("blob", b"second");
        write_loose_object(&git_dir, b2, "blob", b"second");
        let store = GitObjectStore::open(&git_dir).unwrap();
        store.preload_loose_objects(100);
        assert_eq!(store.blob(b2).unwrap(), b"second");

        let _ = fs::remove_dir_all(&wt);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn packfile_reads_deltas_preloads_and_reports_corruption() {
        let root = scratch_git_dir("pack_valid");
        let git_dir = root.join(".git");
        let pack_dir = git_dir.join("objects/pack");

        let base_bytes = b"hello world";
        let base_oid = compute_object_id("blob", base_bytes);
        let target1 = b"hello world!";
        let target1_oid = compute_object_id("blob", target1);
        let target2 = b"hello world!?";
        let target2_oid = compute_object_id("blob", target2);

        let mut d1 = Vec::new();
        encode_delta_varint(base_bytes.len() as u64, &mut d1);
        encode_delta_varint(target1.len() as u64, &mut d1);
        d1.push(0x80 | 0x10);
        d1.push(base_bytes.len() as u8);
        d1.push(1);
        d1.push(b'!');

        let mut d2 = Vec::new();
        encode_delta_varint(target1.len() as u64, &mut d2);
        encode_delta_varint(target2.len() as u64, &mut d2);
        d2.push(0x80 | 0x10);
        d2.push(target1.len() as u8);
        d2.push(1);
        d2.push(b'?');

        // Build pack: base blob (type 3), ofs-delta -> target1 (type 6),
        // ref-delta -> target2 (type 7, referencing target1), ofs-delta chain -> target2 via d2.
        let mut pack = b"PACK".to_vec();
        pack.extend_from_slice(&2u32.to_be_bytes());
        pack.extend_from_slice(&3u32.to_be_bytes());

        let base_off = pack.len() as u64;
        pack.extend_from_slice(&pack_obj_header(3, base_bytes.len() as u64));
        pack.extend_from_slice(&zlib_compress(base_bytes));

        let ofs_off = pack.len() as u64;
        pack.extend_from_slice(&pack_obj_header(6, d1.len() as u64));
        pack.extend_from_slice(&encode_ofs_delta_rel(ofs_off - base_off));
        pack.extend_from_slice(&zlib_compress(&d1));

        let ref_off = pack.len() as u64;
        pack.extend_from_slice(&pack_obj_header(7, d2.len() as u64));
        pack.extend_from_slice(&target1_oid.0);
        pack.extend_from_slice(&zlib_compress(&d2));

        pack.extend_from_slice(&[0u8; 20]); // trailer
        write_pack_pair(
            &pack_dir,
            "pack-test",
            &pack,
            &[
                (base_oid, base_off),
                (target1_oid, ofs_off),
                (target2_oid, ref_off),
            ],
        );

        let store = GitObjectStore::open(&git_dir).unwrap();
        assert_eq!(store.packed_object_count(), 3);
        assert_eq!(store.blob(base_oid).unwrap(), base_bytes);
        assert_eq!(store.blob(target1_oid).unwrap(), target1);
        assert_eq!(store.blob(target2_oid).unwrap(), target2);

        // Preload early-return when max_objects < pack size, then full preload.
        store.preload_packed_objects(1);
        let store_fresh = GitObjectStore::open(&git_dir).unwrap();
        store_fresh.preload_packed_objects(100);
        assert_eq!(store_fresh.blob(target2_oid).unwrap(), target2);

        // read_packed_at depth limit & offset past end.
        assert!(
            store_fresh
                .read_packed_at(0, &pack, 12, MAX_DELTA_DEPTH + 1)
                .is_err()
        );
        assert!(
            store_fresh
                .read_packed_at(0, &pack, pack.len() as u64 + 5, 0)
                .is_err()
        );

        // Malformed pack cases via read_packed directly.
        let bad_magic = PackedObjects {
            index: PackIndex {
                oids: vec![],
                offsets: vec![],
                fanout: [0; 256],
            },
            pack_path: PathBuf::from("bad.pack"),
            pack_data: b"NOPE12345678".to_vec(),
        };
        assert!(
            store_fresh
                .read_packed(99, &bad_magic, 12, base_oid, 0)
                .is_err()
        );

        let mut bad_ver = b"PACK".to_vec();
        bad_ver.extend_from_slice(&1u32.to_be_bytes());
        bad_ver.extend_from_slice(&0u32.to_be_bytes());
        let bad_ver_pack = PackedObjects {
            index: PackIndex {
                oids: vec![],
                offsets: vec![],
                fanout: [0; 256],
            },
            pack_path: PathBuf::from("v1.pack"),
            pack_data: bad_ver,
        };
        assert!(
            store_fresh
                .read_packed(99, &bad_ver_pack, 12, base_oid, 0)
                .is_err()
        );

        let make_v2 = |extra: &[u8]| PackedObjects {
            index: PackIndex {
                oids: vec![],
                offsets: vec![],
                fanout: [0; 256],
            },
            pack_path: PathBuf::from("e.pack"),
            pack_data: {
                let mut v = b"PACK".to_vec();
                v.extend_from_slice(&2u32.to_be_bytes());
                v.extend_from_slice(&1u32.to_be_bytes());
                v.extend_from_slice(extra);
                v
            },
        };
        // Offset past end, truncated header, varint overflow, truncated ofs-delta,
        // ofs-delta underflow, truncated ref-delta id.
        assert!(
            store_fresh
                .read_packed(99, &make_v2(&[]), 12, base_oid, 0)
                .is_err()
        );
        assert!(
            store_fresh
                .read_packed(99, &make_v2(&[0xb0]), 12, base_oid, 0)
                .is_err()
        );
        assert!(
            store_fresh
                .read_packed(99, &make_v2(&[0xb0; 12]), 12, base_oid, 0)
                .is_err()
        );
        assert!(
            store_fresh
                .read_packed(99, &make_v2(&[0x60]), 12, base_oid, 0)
                .is_err()
        );
        assert!(
            store_fresh
                .read_packed(99, &make_v2(&[0x60, 0x80]), 12, base_oid, 0)
                .is_err()
        );
        assert!(
            store_fresh
                .read_packed(99, &make_v2(&[0x60, 0x7f]), 12, base_oid, 0)
                .is_err()
        );
        assert!(
            store_fresh
                .read_packed(99, &make_v2(&[0x70, 1, 2]), 12, base_oid, 0)
                .is_err()
        );

        // Same error branches inside read_packed_at.
        let mut p_trunc = b"PACK\0\0\0\x02\0\0\0\x01".to_vec();
        p_trunc.push(0xb0);
        assert!(store_fresh.read_packed_at(99, &p_trunc, 12, 0).is_err());
        let mut p_ovf = b"PACK\0\0\0\x02\0\0\0\x01".to_vec();
        p_ovf.extend_from_slice(&[0xb0; 12]);
        assert!(store_fresh.read_packed_at(99, &p_ovf, 12, 0).is_err());
        let mut p_ofs0 = b"PACK\0\0\0\x02\0\0\0\x01".to_vec();
        p_ofs0.push(0x60);
        assert!(store_fresh.read_packed_at(99, &p_ofs0, 12, 0).is_err());
        let mut p_ofs1 = b"PACK\0\0\0\x02\0\0\0\x01".to_vec();
        p_ofs1.extend_from_slice(&[0x60, 0x80]);
        assert!(store_fresh.read_packed_at(99, &p_ofs1, 12, 0).is_err());
        let mut p_ofsu = b"PACK\0\0\0\x02\0\0\0\x01".to_vec();
        p_ofsu.extend_from_slice(&[0x60, 0x7f]);
        assert!(store_fresh.read_packed_at(99, &p_ofsu, 12, 0).is_err());
        let mut p_ref = b"PACK\0\0\0\x02\0\0\0\x01".to_vec();
        p_ref.extend_from_slice(&[0x70, 1, 2]);
        assert!(store_fresh.read_packed_at(99, &p_ref, 12, 0).is_err());

        let _ = fs::remove_dir_all(&root);
    }
}
