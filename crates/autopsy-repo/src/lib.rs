//! autopsy-repo: Repository discovery, ignore rules, and deterministic snapshot generation.
//!
//! Hard boundary: Snapshot IDs must be derived strictly from content digests, configuration hash,
//! and analyzer version. Timestamps are excluded to guarantee 100/100 deterministic repeatability.

use autopsy_domain::{FileUnit, RepoSnapshot, SnapshotId};
use glob::Pattern;
use ignore::WalkBuilder;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Error types for repository and configuration operations.
#[derive(Debug, Error)]
pub enum RepoError {
    #[error("Configuration file not found: {0}")]
    ConfigNotFound(PathBuf),

    #[error("Failed to parse configuration at {path}: {reason}")]
    ConfigParseError { path: PathBuf, reason: String },

    #[error("Invalid configuration at {path}: {reason}")]
    InvalidConfig { path: PathBuf, reason: String },

    #[error("Invalid glob pattern '{pattern}' in config: {reason}")]
    InvalidGlobPattern { pattern: String, reason: String },

    #[error("Path traversal attempt detected in {path}: {reason}")]
    PathTraversal { path: PathBuf, reason: String },

    #[error("Symlink escape attempt detected: {0}")]
    SymlinkEscape(PathBuf),

    #[error("I/O error during repository scanning: {0}")]
    Io(#[from] std::io::Error),
}

/// Root configuration schema corresponding to `autopsy.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutopsyConfig {
    pub config_version: String,
    pub repository: RepositoryConfig,
    pub analysis: AnalysisConfig,
    pub cache: CacheConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryConfig {
    pub roots: Vec<String>,
    pub exclude: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalysisConfig {
    pub default_profile: String,
    pub max_traversal_nodes: u64,
    /// Per-file byte cap (Pillar C resource bound). Files larger than
    /// this are excluded from the snapshot and reported in
    /// `RepoSnapshot.skipped_oversize_files` instead of being read.
    #[serde(default = "default_max_file_bytes")]
    pub max_file_bytes: u64,
}

/// Default per-file resource bound: 10 MiB.
pub fn default_max_file_bytes() -> u64 {
    10_485_760
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheConfig {
    pub directory: String,
}

impl Default for AutopsyConfig {
    fn default() -> Self {
        Self {
            config_version: "0.0.1".to_string(),
            repository: RepositoryConfig::default(),
            analysis: AnalysisConfig::default(),
            cache: CacheConfig::default(),
        }
    }
}

impl Default for RepositoryConfig {
    fn default() -> Self {
        Self {
            roots: vec![".".to_string()],
            exclude: vec!["target/**".to_string(), "node_modules/**".to_string()],
        }
    }
}

impl Default for AnalysisConfig {
    fn default() -> Self {
        Self {
            default_profile: "pr".to_string(),
            max_traversal_nodes: 50_000,
            max_file_bytes: default_max_file_bytes(),
        }
    }
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            directory: ".autopsy/cache".to_string(),
        }
    }
}

/// Invariant configuration schema corresponding to `.autopsy/invariants.yml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvariantsConfig {
    pub version: String,
    pub invariants: Vec<InvariantDef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvariantScope {
    pub source: Option<String>,
    pub target: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvariantDef {
    pub id: String,
    pub description: String,
    pub kind: String,
    pub severity: String,
    #[serde(default)]
    pub scope: Option<InvariantScope>,
}

impl AutopsyConfig {
    /// Load and validate `autopsy.toml`.
    pub fn load_from_file(path: impl AsRef<Path>) -> Result<Self, RepoError> {
        let path = path.as_ref();
        if !path.exists() {
            return Err(RepoError::ConfigNotFound(path.to_path_buf()));
        }

        let content = fs::read_to_string(path)?;
        let config: Self = toml::from_str(&content).map_err(|e| RepoError::ConfigParseError {
            path: path.to_path_buf(),
            reason: e.to_string(),
        })?;

        config.validate(path)?;
        Ok(config)
    }

    /// Validate configuration constraints before analysis.
    pub fn validate(&self, path: &Path) -> Result<(), RepoError> {
        if self.config_version.is_empty() {
            return Err(RepoError::InvalidConfig {
                path: path.to_path_buf(),
                reason: "'config_version' cannot be empty".to_string(),
            });
        }
        if self.repository.roots.is_empty() {
            return Err(RepoError::InvalidConfig {
                path: path.to_path_buf(),
                reason: "'repository.roots' must contain at least one root directory".to_string(),
            });
        }
        if self.analysis.max_traversal_nodes == 0 {
            return Err(RepoError::InvalidConfig {
                path: path.to_path_buf(),
                reason: "'analysis.max_traversal_nodes' must be greater than zero".to_string(),
            });
        }
        for root in &self.repository.roots {
            if root != "." && !is_safe_relative_path(root) {
                return Err(RepoError::PathTraversal {
                    path: path.to_path_buf(),
                    reason: format!(
                        "Repository root '{}' attempts path traversal ('..') or is an absolute path",
                        root
                    ),
                });
            }
        }
        if !is_safe_relative_path(&self.cache.directory) {
            return Err(RepoError::PathTraversal {
                path: path.to_path_buf(),
                reason: format!(
                    "Cache directory '{}' attempts path traversal ('..') or is an absolute path",
                    self.cache.directory
                ),
            });
        }
        if self.analysis.max_traversal_nodes == 0 {
            return Err(RepoError::InvalidConfig {
                path: path.to_path_buf(),
                reason: "'analysis.max_traversal_nodes' must be greater than zero".to_string(),
            });
        }
        if self.analysis.max_file_bytes == 0 {
            return Err(RepoError::InvalidConfig {
                path: path.to_path_buf(),
                reason: "'analysis.max_file_bytes' must be greater than zero".to_string(),
            });
        }
        for pattern in &self.repository.exclude {
            Pattern::new(pattern).map_err(|e| RepoError::InvalidGlobPattern {
                pattern: pattern.clone(),
                reason: e.to_string(),
            })?;
        }
        Ok(())
    }

    /// Compute deterministic BLAKE3 hash of normalized configuration.
    pub fn content_hash(&self) -> String {
        let mut hasher = blake3::Hasher::new();
        hasher.update(self.config_version.as_bytes());
        for root in &self.repository.roots {
            hasher.update(root.as_bytes());
        }
        for exc in &self.repository.exclude {
            hasher.update(exc.as_bytes());
        }
        hasher.update(self.analysis.default_profile.as_bytes());
        hasher.update(&self.analysis.max_traversal_nodes.to_be_bytes());
        hasher.update(&self.analysis.max_file_bytes.to_be_bytes());
        hasher.update(self.cache.directory.as_bytes());
        hasher.finalize().to_hex().to_string()
    }
}

impl InvariantsConfig {
    /// Load and validate `.autopsy/invariants.yml`.
    pub fn load_from_file(path: impl AsRef<Path>) -> Result<Self, RepoError> {
        let path = path.as_ref();
        if !path.exists() {
            return Err(RepoError::ConfigNotFound(path.to_path_buf()));
        }

        let content = fs::read_to_string(path)?;
        let config: Self =
            serde_yaml::from_str(&content).map_err(|e| RepoError::ConfigParseError {
                path: path.to_path_buf(),
                reason: e.to_string(),
            })?;

        config.validate(path)?;
        Ok(config)
    }

    /// Validate invariants before analysis.
    pub fn validate(&self, path: &Path) -> Result<(), RepoError> {
        for inv in &self.invariants {
            if inv.id.is_empty() {
                return Err(RepoError::InvalidConfig {
                    path: path.to_path_buf(),
                    reason: "Invariant id cannot be empty".to_string(),
                });
            }
            if !inv
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                return Err(RepoError::InvalidConfig {
                    path: path.to_path_buf(),
                    reason: format!("Invariant id '{}' contains invalid characters", inv.id),
                });
            }
            match inv.severity.as_str() {
                "info" | "warning" | "error" => {}
                other => {
                    return Err(RepoError::InvalidConfig {
                        path: path.to_path_buf(),
                        reason: format!("Invariant '{}' has unknown severity '{}'", inv.id, other),
                    });
                }
            }
        }
        Ok(())
    }
}

/// Helper function to classify language from file extension.
pub fn classify_language(path: &Path) -> String {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("ts") | Some("tsx") | Some("mts") | Some("cts") => "typescript".to_string(),
        Some("js") | Some("jsx") | Some("mjs") | Some("cjs") => "javascript".to_string(),
        Some("rs") => "rust".to_string(),
        Some("py") => "python".to_string(),
        Some("go") => "go".to_string(),
        Some("java") => "java".to_string(),
        Some("kt") | Some("kts") => "kotlin".to_string(),
        Some("cs") => "csharp".to_string(),
        Some("c") | Some("h") => "c".to_string(),
        Some("cpp") | Some("cc") | Some("cxx") | Some("c++") | Some("hpp") | Some("hh")
        | Some("hxx") | Some("h++") => "cpp".to_string(),
        Some("json") => "json".to_string(),
        Some("toml") => "toml".to_string(),
        Some("yaml") | Some("yml") => "yaml".to_string(),
        Some("md") => "markdown".to_string(),
        Some("html") => "html".to_string(),
        Some("css") => "css".to_string(),
        Some(other) => other.to_ascii_lowercase(),
        None => "unknown".to_string(),
    }
}

/// Checks if a recognized language is text-based source code subject to line-ending normalization.
pub fn is_text_language(lang: &str) -> bool {
    matches!(
        lang,
        "typescript"
            | "javascript"
            | "rust"
            | "go"
            | "python"
            | "java"
            | "kotlin"
            | "csharp"
            | "c"
            | "cpp"
            | "json"
            | "toml"
            | "yaml"
            | "markdown"
            | "html"
            | "css"
    )
}

/// Normalizes CRLF (`\r\n`) line endings to POSIX LF (`\n`) for deterministic hashing across OSs.
pub fn normalize_line_endings(bytes: &[u8]) -> Vec<u8> {
    if !bytes.contains(&b'\r') {
        return bytes.to_vec();
    }
    let mut normalized = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
            normalized.push(b'\n');
            i += 2;
        } else {
            normalized.push(bytes[i]);
            i += 1;
        }
    }
    normalized
}

/// Validates whether a relative path string is safe from path traversal (`..`) and is not absolute.
pub fn is_safe_relative_path(path_str: &str) -> bool {
    let trimmed = path_str.trim();
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.starts_with('\\') {
        return false;
    }
    // Check for Windows drive prefix (e.g., C:)
    if trimmed.len() >= 2 && trimmed.chars().nth(1) == Some(':') {
        return false;
    }
    for segment in trimmed.split(['/', '\\']) {
        if segment == ".." {
            return false;
        }
    }
    true
}

/// Sanitizes and normalizes a relative repository path, ensuring it contains no `..` traversal sequences,
/// is not absolute, and normalizes all separators to POSIX `/`.
pub fn sanitize_relative_path(path: &Path) -> Result<String, RepoError> {
    let s = path.to_string_lossy().replace('\\', "/");
    if s.starts_with('/') {
        return Err(RepoError::PathTraversal {
            path: path.to_path_buf(),
            reason: "Path must be relative; cannot start with leading slash".to_string(),
        });
    }
    for segment in s.split('/') {
        if segment == ".." {
            return Err(RepoError::PathTraversal {
                path: path.to_path_buf(),
                reason: "Path contains forbidden '..' traversal sequence".to_string(),
            });
        }
    }
    Ok(s)
}

/// Helper function to detect if content represents generated code.
pub fn is_generated_code(content: &[u8]) -> bool {
    let prefix_len = content.len().min(4096);
    if let Ok(text) = std::str::from_utf8(&content[..prefix_len]) {
        text.contains("@generated")
            || text.contains("@auto-generated")
            || text.contains("DO NOT EDIT")
            || text.contains("<auto-generated")
    } else {
        false
    }
}

/// Compute snapshot identity from files, config hash, and analyzer version.
/// Excludes timestamps to preserve determinism.
pub fn compute_snapshot_id(
    file_set_digest: &str,
    config_hash: &str,
    analyzer_version: &str,
) -> SnapshotId {
    let mut hasher = blake3::Hasher::new();
    hasher.update(file_set_digest.as_bytes());
    hasher.update(config_hash.as_bytes());
    hasher.update(analyzer_version.as_bytes());
    SnapshotId::new(hasher.finalize().to_hex().to_string())
}

/// Computes the canonical digest over a set of files.
/// Files are processed in canonical path order.
pub fn compute_file_set_digest(files: &BTreeMap<String, FileUnit>) -> String {
    let mut hasher = blake3::Hasher::new();
    for (path, unit) in files {
        hasher.update(path.as_bytes());
        hasher.update(unit.content_hash.as_bytes());
        hasher.update(unit.language.as_bytes());
        hasher.update(&[if unit.is_generated { 1 } else { 0 }]);
    }
    hasher.finalize().to_hex().to_string()
}

/// Create a repository snapshot from an existing map of file units.
pub fn create_snapshot(
    files: BTreeMap<String, FileUnit>,
    revision: &str,
    config_hash: &str,
    analyzer_version: &str,
) -> RepoSnapshot {
    create_snapshot_with_skipped(files, Vec::new(), revision, config_hash, analyzer_version)
}

/// Create a snapshot that additionally records size-capped exclusions.
pub fn create_snapshot_with_skipped(
    files: BTreeMap<String, FileUnit>,
    skipped_oversize_files: Vec<String>,
    revision: &str,
    config_hash: &str,
    analyzer_version: &str,
) -> RepoSnapshot {
    create_snapshot_with_scan_state(
        files,
        skipped_oversize_files,
        false,
        revision,
        config_hash,
        analyzer_version,
    )
}

/// Create a snapshot with explicit records for bounded-scan outcomes.
pub fn create_snapshot_with_scan_state(
    files: BTreeMap<String, FileUnit>,
    mut skipped_oversize_files: Vec<String>,
    traversal_limit_reached: bool,
    revision: &str,
    config_hash: &str,
    analyzer_version: &str,
) -> RepoSnapshot {
    let file_set_digest = compute_file_set_digest(&files);
    let snapshot_id = compute_snapshot_id(&file_set_digest, config_hash, analyzer_version);
    skipped_oversize_files.sort();

    RepoSnapshot {
        snapshot_id,
        revision: revision.to_string(),
        config_hash: config_hash.to_string(),
        file_set_digest,
        files,
        skipped_oversize_files,
        traversal_limit_reached,
    }
}

/// Discover repository files, apply ignore rules, and generate a deterministic snapshot.
pub fn scan_repository(
    repo_root: &Path,
    config: &AutopsyConfig,
    analyzer_version: &str,
    revision: Option<&str>,
) -> Result<RepoSnapshot, RepoError> {
    let mut exclude_patterns = Vec::new();
    for pat in &config.repository.exclude {
        exclude_patterns.push(
            Pattern::new(pat).map_err(|e| RepoError::InvalidGlobPattern {
                pattern: pat.clone(),
                reason: e.to_string(),
            })?,
        );
    }

    let mut files: BTreeMap<String, FileUnit> = BTreeMap::new();
    let mut skipped_oversize: Vec<String> = Vec::new();
    let mut visited_nodes = 0u64;
    let mut traversal_limit_reached = false;

    for root_rel in &config.repository.roots {
        let scan_path = if root_rel == "." {
            repo_root.to_path_buf()
        } else {
            repo_root.join(root_rel)
        };

        if !scan_path.exists() {
            continue;
        }

        let walker = WalkBuilder::new(&scan_path)
            .hidden(true)
            .git_ignore(true)
            .git_global(true)
            .git_exclude(true)
            .follow_links(false) // Hard Invariant: Never follow symlinks outside or within workspace
            .same_file_system(false)
            .filter_entry(|entry| entry.file_name() != ".autopsy" && entry.file_name() != ".git")
            .sort_by_file_path(|left, right| left.cmp(right))
            .build();

        for entry_res in walker {
            if visited_nodes >= config.analysis.max_traversal_nodes {
                traversal_limit_reached = true;
                break;
            }
            visited_nodes += 1;
            let entry = match entry_res {
                Ok(e) => e,
                Err(_) => continue,
            };

            // Hard Invariant: Reject symlink entries to prevent escaping workspace roots
            if entry.path_is_symlink() || entry.file_type().is_some_and(|ft| ft.is_symlink()) {
                continue;
            }

            let path = entry.path();
            if !path.is_file() {
                continue;
            }

            // Verify canonical containment within repo_root
            let is_contained = match (path.canonicalize(), repo_root.canonicalize()) {
                (Ok(canon_path), Ok(canon_root)) => canon_path.starts_with(&canon_root),
                _ => true,
            };
            if !is_contained {
                continue; // Symlink or mount escape contained
            }

            let rel_path_raw = match path.strip_prefix(repo_root) {
                Ok(p) => p,
                Err(_) => continue,
            };

            let rel_path = match sanitize_relative_path(rel_path_raw) {
                Ok(p) => p,
                Err(_) => continue, // Discard any path failing traversal sanitization
            };
            if rel_path
                .split('/')
                .any(|segment| segment == ".autopsy" || segment == ".git")
            {
                continue;
            }

            // Check against exclude glob patterns
            let mut excluded = false;
            for pattern in &exclude_patterns {
                if pattern.matches(&rel_path) {
                    excluded = true;
                    break;
                }
            }
            if excluded {
                continue;
            }

            // Pillar C resource bound: check size BEFORE reading so
            // adversarial multi-gigabyte files never enter memory.
            // Oversized files are excluded from the snapshot and
            // reported (never silently dropped). Metadata failures keep
            // the historical hard-error semantics.
            let file_len = fs::metadata(path)?.len();
            if file_len > config.analysis.max_file_bytes {
                skipped_oversize.push(rel_path.clone());
                continue;
            }

            let raw_bytes = fs::read(path)?;
            let language = classify_language(path);
            let canonical_bytes = if is_text_language(&language) {
                normalize_line_endings(&raw_bytes)
            } else {
                raw_bytes
            };
            let content_hash = blake3::hash(&canonical_bytes).to_hex().to_string();
            let is_generated = is_generated_code(&canonical_bytes);

            files.insert(
                rel_path.clone(),
                FileUnit {
                    path: rel_path,
                    language,
                    content_hash,
                    is_generated,
                },
            );
        }
        if traversal_limit_reached {
            break;
        }
    }

    let config_hash = config.content_hash();
    let rev = revision.unwrap_or("HEAD");
    Ok(create_snapshot_with_scan_state(
        files,
        skipped_oversize,
        traversal_limit_reached,
        rev,
        &config_hash,
        analyzer_version,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compute_snapshot_id_golden_100_runs() {
        let file_digest = "a1b2c3d4e5f6";
        let config_hash = "config_hash_xyz";
        let analyzer_ver = "0.0.1";

        let baseline = compute_snapshot_id(file_digest, config_hash, analyzer_ver);
        for _ in 0..100 {
            let rerun = compute_snapshot_id(file_digest, config_hash, analyzer_ver);
            assert_eq!(baseline, rerun, "Snapshot ID must be 100/100 deterministic");
        }
    }

    #[test]
    fn test_file_set_digest_order_invariance() {
        // BTreeMap guarantees sorted iteration regardless of insertion order
        let mut map1 = BTreeMap::new();
        map1.insert(
            "b.ts".to_string(),
            FileUnit {
                path: "b.ts".to_string(),
                language: "typescript".to_string(),
                content_hash: "h2".to_string(),
                is_generated: false,
            },
        );
        map1.insert(
            "a.ts".to_string(),
            FileUnit {
                path: "a.ts".to_string(),
                language: "typescript".to_string(),
                content_hash: "h1".to_string(),
                is_generated: false,
            },
        );

        let mut map2 = BTreeMap::new();
        map2.insert(
            "a.ts".to_string(),
            FileUnit {
                path: "a.ts".to_string(),
                language: "typescript".to_string(),
                content_hash: "h1".to_string(),
                is_generated: false,
            },
        );
        map2.insert(
            "b.ts".to_string(),
            FileUnit {
                path: "b.ts".to_string(),
                language: "typescript".to_string(),
                content_hash: "h2".to_string(),
                is_generated: false,
            },
        );

        assert_eq!(
            compute_file_set_digest(&map1),
            compute_file_set_digest(&map2)
        );
    }

    #[test]
    fn test_autopsy_config_validation() {
        let valid_toml = r#"
            config_version = "0.0.1"
            [repository]
            roots = ["."]
            exclude = ["target/**"]
            [analysis]
            default_profile = "pr"
            max_traversal_nodes = 5000
            [cache]
            directory = ".autopsy/cache"
        "#;
        let config: AutopsyConfig = toml::from_str(valid_toml).unwrap();
        assert!(config.validate(Path::new("autopsy.toml")).is_ok());

        // Invalid config: empty roots
        let invalid_toml = r#"
            config_version = "0.0.1"
            [repository]
            roots = []
            exclude = []
            [analysis]
            default_profile = "pr"
            max_traversal_nodes = 5000
            [cache]
            directory = ".autopsy/cache"
        "#;
        let bad_config: AutopsyConfig = toml::from_str(invalid_toml).unwrap();
        assert!(bad_config.validate(Path::new("autopsy.toml")).is_err());
    }

    #[test]
    fn test_invariants_config_validation() {
        let valid_yaml = r#"
            version: "0.0.1"
            invariants:
              - id: ARCH_NO_CORE_TO_MCP
                description: Rust core must not depend on MCP
                kind: forbidden_dependency
                severity: error
                scope:
                  source: "crates/**"
                  target: "apps/**"
        "#;
        let config: InvariantsConfig = serde_yaml::from_str(valid_yaml).unwrap();
        assert!(config.validate(Path::new("invariants.yml")).is_ok());

        // Invalid severity
        let invalid_yaml = r#"
            version: "0.0.1"
            invariants:
              - id: BAD_INV
                description: test
                kind: test
                severity: fatal
        "#;
        let bad_config: InvariantsConfig = serde_yaml::from_str(invalid_yaml).unwrap();
        assert!(bad_config.validate(Path::new("invariants.yml")).is_err());
    }

    #[test]
    fn test_scan_repository_deterministic_discovery() {
        let temp_dir = std::env::temp_dir().join(format!("synevid_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(temp_dir.join("src")).unwrap();
        fs::create_dir_all(temp_dir.join("target")).unwrap();

        fs::write(temp_dir.join("src/main.ts"), "export const a = 1;").unwrap();
        fs::write(temp_dir.join("src/util.ts"), "export const b = 2;").unwrap();
        fs::write(
            temp_dir.join("src/gen.ts"),
            "// @generated\nexport const c = 3;",
        )
        .unwrap();
        fs::write(temp_dir.join("target/build.js"), "ignored output").unwrap();

        let config = AutopsyConfig {
            config_version: "0.0.1".to_string(),
            repository: RepositoryConfig {
                roots: vec![".".to_string()],
                exclude: vec!["target/**".to_string()],
            },
            analysis: AnalysisConfig {
                default_profile: "pr".to_string(),
                max_traversal_nodes: 1000,
                max_file_bytes: default_max_file_bytes(),
            },
            cache: CacheConfig {
                directory: ".autopsy/cache".to_string(),
            },
        };

        // Scan the directory
        let snapshot1 = scan_repository(&temp_dir, &config, "0.0.1", Some("main")).unwrap();

        // Target should be excluded
        assert!(!snapshot1.files.contains_key("target/build.js"));
        assert!(snapshot1.files.contains_key("src/main.ts"));
        assert!(snapshot1.files.contains_key("src/util.ts"));
        assert!(snapshot1.files["src/gen.ts"].is_generated);

        // 100 runs must produce exact same snapshot_id
        for _ in 0..100 {
            let rerun = scan_repository(&temp_dir, &config, "0.0.1", Some("main")).unwrap();
            assert_eq!(snapshot1.snapshot_id, rerun.snapshot_id);
            assert_eq!(snapshot1.file_set_digest, rerun.file_set_digest);
        }

        // Cleanup
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_cross_platform_path_separator_normalization() {
        let windows_path = "src\\nested\\module.ts";
        let normalized = windows_path.replace('\\', "/");
        assert_eq!(normalized, "src/nested/module.ts");

        let mut files = BTreeMap::new();
        files.insert(
            normalized.clone(),
            FileUnit {
                path: normalized,
                language: "typescript".to_string(),
                content_hash: "hash123".to_string(),
                is_generated: false,
            },
        );

        let digest = compute_file_set_digest(&files);
        assert!(!digest.is_empty());
    }

    #[test]
    fn test_cross_platform_crlf_lf_determinism() {
        let lf_content = b"export const x = 1;\nexport const y = 2;\n";
        let crlf_content = b"export const x = 1;\r\nexport const y = 2;\r\n";

        let norm_lf = normalize_line_endings(lf_content);
        let norm_crlf = normalize_line_endings(crlf_content);

        assert_eq!(norm_lf, norm_crlf);
        assert_eq!(
            blake3::hash(&norm_lf).to_hex(),
            blake3::hash(&norm_crlf).to_hex()
        );
    }

    #[test]
    fn test_path_traversal_sanitization_unit() {
        assert!(is_safe_relative_path("src/index.ts"));
        assert!(is_safe_relative_path("packages/core/src/index.ts"));
        assert!(!is_safe_relative_path("../secret.env"));
        assert!(!is_safe_relative_path("src/../../outside.ts"));
        assert!(!is_safe_relative_path("/etc/passwd"));
        assert!(!is_safe_relative_path("C:\\Windows\\System32"));

        assert!(sanitize_relative_path(Path::new("src/main.ts")).is_ok());
        assert!(sanitize_relative_path(Path::new("src/../main.ts")).is_err());
        assert!(sanitize_relative_path(Path::new("/root/main.ts")).is_err());
    }

    #[test]
    fn test_config_path_traversal_rejection() {
        let bad_config = AutopsyConfig {
            config_version: "0.0.1".to_string(),
            repository: RepositoryConfig {
                roots: vec!["../../outside".to_string()],
                exclude: vec![],
            },
            analysis: AnalysisConfig::default(),
            cache: CacheConfig::default(),
        };
        assert!(matches!(
            bad_config.validate(Path::new("autopsy.toml")),
            Err(RepoError::PathTraversal { .. })
        ));

        let bad_cache = AutopsyConfig {
            config_version: "0.0.1".to_string(),
            repository: RepositoryConfig::default(),
            analysis: AnalysisConfig::default(),
            cache: CacheConfig {
                directory: "/var/cache".to_string(),
            },
        };
        assert!(matches!(
            bad_cache.validate(Path::new("autopsy.toml")),
            Err(RepoError::PathTraversal { .. })
        ));
    }

    #[test]
    fn test_max_file_bytes_default_and_validation() {
        assert_eq!(default_max_file_bytes(), 10_485_760);

        // Zero cap is rejected: a bound of nothing is a misconfiguration.
        let mut config = AutopsyConfig::default();
        config.analysis.max_file_bytes = 0;
        assert!(matches!(
            config.validate(Path::new("autopsy.toml")),
            Err(RepoError::InvalidConfig { .. })
        ));

        // Legacy configs without the field parse via default (no churn).
        let legacy = r#"
config_version = "0.0.1"
[repository]
roots = ["src"]
exclude = []
[analysis]
default_profile = "default"
max_traversal_nodes = 50000
[cache]
directory = ".autopsy/cache"
"#;
        let parsed: AutopsyConfig = toml::from_str(legacy).unwrap();
        assert_eq!(parsed.analysis.max_file_bytes, default_max_file_bytes());
    }

    #[test]
    fn test_oversize_files_excluded_and_reported() {
        let temp_dir =
            std::env::temp_dir().join(format!("synevid_test_cap_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(temp_dir.join("src")).unwrap();

        fs::write(temp_dir.join("src/small.ts"), "export const a = 1;").unwrap();
        // Sparse 5 MiB file: size gate must trigger without reading it.
        let big_path = temp_dir.join("src/big.ts");
        let f = fs::File::create(&big_path).unwrap();
        f.set_len(5 * 1024 * 1024).unwrap();
        drop(f);

        let mut config = AutopsyConfig::default();
        config.analysis.max_file_bytes = 1024;

        let snapshot = scan_repository(&temp_dir, &config, "0.0.1", None).unwrap();
        assert!(snapshot.files.contains_key("src/small.ts"));
        assert!(!snapshot.files.contains_key("src/big.ts"));
        assert_eq!(
            snapshot.skipped_oversize_files,
            vec!["src/big.ts".to_string()]
        );

        // Deterministic: identical inputs skip identically.
        let rerun = scan_repository(&temp_dir, &config, "0.0.1", None).unwrap();
        assert_eq!(snapshot.snapshot_id, rerun.snapshot_id);
        assert_eq!(
            snapshot.skipped_oversize_files,
            rerun.skipped_oversize_files
        );

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_traversal_node_limit_is_deterministic_and_reported() {
        let temp_dir = std::env::temp_dir().join(format!(
            "synevid_test_traversal_limit_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();
        fs::write(temp_dir.join("a.ts"), "export const a = 1;").unwrap();
        fs::write(temp_dir.join("b.ts"), "export const b = 2;").unwrap();

        let mut config = AutopsyConfig::default();
        config.analysis.max_traversal_nodes = 2;

        let first = scan_repository(&temp_dir, &config, "0.0.1", None).unwrap();
        let second = scan_repository(&temp_dir, &config, "0.0.1", None).unwrap();

        assert!(first.traversal_limit_reached);
        assert_eq!(
            first.files.keys().cloned().collect::<Vec<_>>(),
            vec!["a.ts"]
        );
        assert_eq!(first.snapshot_id, second.snapshot_id);
        assert_eq!(first.files, second.files);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn scan_excludes_internal_autopsy_and_git_state() {
        let temp_dir = std::env::temp_dir().join(format!(
            "synevid_test_internal_excludes_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(temp_dir.join(".autopsy/cache")).unwrap();
        fs::create_dir_all(temp_dir.join(".git/objects")).unwrap();
        fs::write(temp_dir.join("main.ts"), "export const entry = 1;\n").unwrap();
        fs::write(temp_dir.join(".autopsy/cache/state.json"), "{}\n").unwrap();
        fs::write(temp_dir.join(".git/objects/metadata"), "private git data\n").unwrap();

        let snapshot =
            scan_repository(&temp_dir, &AutopsyConfig::default(), "0.0.1", None).unwrap();

        assert_eq!(
            snapshot.files.keys().cloned().collect::<Vec<_>>(),
            vec!["main.ts"]
        );
        let _ = fs::remove_dir_all(&temp_dir);
    }

    // ---- Mutation-killing tests (measured baseline: see mutants.out) ----

    #[test]
    fn test_load_from_file_missing_valid_and_parse_error() {
        // Missing file must be ConfigNotFound (not Ok(default), not Io).
        assert!(matches!(
            AutopsyConfig::load_from_file(Path::new("definitely_missing_autopsy_config.toml")),
            Err(RepoError::ConfigNotFound(_))
        ));
        assert!(matches!(
            InvariantsConfig::load_from_file(Path::new("definitely_missing_invariants.yml")),
            Err(RepoError::ConfigNotFound(_))
        ));

        let dir = std::env::temp_dir().join(format!("synevid_test_loadcfg_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("autopsy.toml");
        fs::write(
            &cfg_path,
            "config_version = \"0.0.1\"\n[repository]\nroots = [\".\"]\nexclude = []\n[analysis]\ndefault_profile = \"pr\"\nmax_traversal_nodes = 10\n[cache]\ndirectory = \".autopsy/cache\"\n",
        )
        .unwrap();
        let loaded = AutopsyConfig::load_from_file(&cfg_path).unwrap();
        assert_eq!(loaded.config_version, "0.0.1");

        let bad_path = dir.join("bad.toml");
        fs::write(&bad_path, "this is [not toml").unwrap();
        assert!(matches!(
            AutopsyConfig::load_from_file(&bad_path),
            Err(RepoError::ConfigParseError { .. })
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_validate_accepts_safe_relative_roots() {
        // Kills && -> || at the root-safety check: safe non-"." roots are Ok.
        let mut config = AutopsyConfig::default();
        config.repository.roots = vec!["src".to_string()];
        assert!(config.validate(Path::new("autopsy.toml")).is_ok());
        config.repository.roots = vec![".".to_string(), "packages/core".to_string()];
        assert!(config.validate(Path::new("autopsy.toml")).is_ok());
    }

    #[test]
    fn test_content_hash_stable_and_sensitive() {
        let base = AutopsyConfig::default();
        let hash = base.content_hash();
        assert_eq!(hash.len(), 64);
        assert_eq!(hash, base.content_hash());

        let mut other = base.clone();
        other.cache.directory = ".autopsy/other".to_string();
        assert_ne!(hash, other.content_hash());

        let mut other2 = base.clone();
        other2.analysis.max_file_bytes += 1;
        assert_ne!(hash, other2.content_hash());

        let mut other3 = base.clone();
        other3.analysis.max_traversal_nodes += 1;
        assert_ne!(hash, other3.content_hash());
    }

    #[test]
    fn test_invariants_validate_rejects_invalid_id_chars() {
        let bad_char = r#"
version: "0.0.1"
invariants:
  - id: bad.id
    description: test
    kind: test
    severity: error
"#;
        let config: InvariantsConfig = serde_yaml::from_str(bad_char).unwrap();
        assert!(config.validate(Path::new("invariants.yml")).is_err());

        let empty_id = r#"
version: "0.0.1"
invariants:
  - id: ""
    description: test
    kind: test
    severity: error
"#;
        let config: InvariantsConfig = serde_yaml::from_str(empty_id).unwrap();
        assert!(config.validate(Path::new("invariants.yml")).is_err());

        let good_ids = r#"
version: "0.0.1"
invariants:
  - id: ARCH_NO_CORE-TO_MCP_1
    description: test
    kind: test
    severity: warning
"#;
        let config: InvariantsConfig = serde_yaml::from_str(good_ids).unwrap();
        assert!(config.validate(Path::new("invariants.yml")).is_ok());
    }

    #[test]
    fn test_classify_language_table() {
        let cases: &[(&str, &str)] = &[
            ("a.ts", "typescript"),
            ("a.tsx", "typescript"),
            ("a.mts", "typescript"),
            ("a.cts", "typescript"),
            ("a.js", "javascript"),
            ("a.jsx", "javascript"),
            ("a.mjs", "javascript"),
            ("a.cjs", "javascript"),
            ("a.rs", "rust"),
            ("a.py", "python"),
            ("a.go", "go"),
            ("a.java", "java"),
            ("a.kt", "kotlin"),
            ("a.kts", "kotlin"),
            ("a.cs", "csharp"),
            ("a.c", "c"),
            ("a.h", "c"),
            ("a.cpp", "cpp"),
            ("a.cc", "cpp"),
            ("a.cxx", "cpp"),
            ("a.c++", "cpp"),
            ("a.hpp", "cpp"),
            ("a.hh", "cpp"),
            ("a.hxx", "cpp"),
            ("a.h++", "cpp"),
            ("a.json", "json"),
            ("a.toml", "toml"),
            ("a.yaml", "yaml"),
            ("a.yml", "yaml"),
            ("a.md", "markdown"),
            ("a.html", "html"),
            ("a.css", "css"),
            ("a.txt", "txt"),
            ("Makefile", "unknown"),
        ];
        for (path, expected) in cases {
            assert_eq!(classify_language(Path::new(path)), *expected, "path {path}");
        }
    }

    #[test]
    fn test_is_text_language_table() {
        for lang in [
            "typescript",
            "javascript",
            "rust",
            "go",
            "python",
            "java",
            "kotlin",
            "csharp",
            "c",
            "cpp",
            "json",
            "toml",
            "yaml",
            "markdown",
            "html",
            "css",
        ] {
            assert!(is_text_language(lang), "{lang} must be text");
        }
        for lang in ["", "unknown", "binary", "C", "CPP", "text"] {
            assert!(!is_text_language(lang), "{lang} must not be text");
        }
    }

    #[test]
    fn test_normalize_line_endings_cases() {
        assert_eq!(normalize_line_endings(b"a\nb\n"), b"a\nb\n".to_vec());
        assert_eq!(normalize_line_endings(b"a\r\nb\r\n"), b"a\nb\n".to_vec());
        assert_eq!(normalize_line_endings(b"a\r"), b"a\r".to_vec());
        assert_eq!(normalize_line_endings(b"\r"), b"\r".to_vec());
        assert_eq!(normalize_line_endings(b"a\rb"), b"a\rb".to_vec());
        assert_eq!(normalize_line_endings(b"\r\n"), b"\n".to_vec());
        assert_eq!(normalize_line_endings(b""), b"".to_vec());
        assert_eq!(normalize_line_endings(b"a\r\n\r\nb"), b"a\n\nb".to_vec());
        assert_eq!(normalize_line_endings(b"a\r\n\rb"), b"a\n\rb".to_vec());
    }

    #[test]
    fn test_is_generated_code_markers() {
        assert!(is_generated_code(b"// @generated\ncode"));
        assert!(is_generated_code(b"// @auto-generated by tool\ncode"));
        assert!(is_generated_code(b"// DO NOT EDIT\ncode"));
        assert!(is_generated_code(b"<auto-generated />"));
        assert!(!is_generated_code(b"export const x = 1;"));
        assert!(!is_generated_code(b"\xff\xfe binary \x00"));
        // Marker beyond the 4096-byte inspection window is not detected.
        let mut big = vec![b'x'; 5000];
        big.extend_from_slice(b"@generated");
        assert!(!is_generated_code(&big));
        assert!(!is_generated_code(b""));
    }

    #[test]
    fn test_file_set_digest_sensitivity() {
        let unit = |language: &str, hash: &str, generated: bool| FileUnit {
            path: "a.ts".to_string(),
            language: language.to_string(),
            content_hash: hash.to_string(),
            is_generated: generated,
        };
        let mut base = BTreeMap::new();
        base.insert("a.ts".to_string(), unit("typescript", "h1", false));
        let digest = compute_file_set_digest(&base);
        assert_eq!(digest.len(), 64);
        assert_ne!(digest, "xyzzy");

        let mut by_lang = BTreeMap::new();
        by_lang.insert("a.ts".to_string(), unit("javascript", "h1", false));
        assert_ne!(digest, compute_file_set_digest(&by_lang));

        let mut by_gen = BTreeMap::new();
        by_gen.insert("a.ts".to_string(), unit("typescript", "h1", true));
        assert_ne!(digest, compute_file_set_digest(&by_gen));

        assert_ne!(digest, compute_file_set_digest(&BTreeMap::new()));
    }

    #[test]
    fn test_scan_repository_subdir_root_only() {
        let temp_dir =
            std::env::temp_dir().join(format!("synevid_test_subroot_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(temp_dir.join("src")).unwrap();
        fs::write(temp_dir.join("src/a.ts"), "export const a = 1;").unwrap();
        fs::write(temp_dir.join("top.ts"), "export const t = 1;").unwrap();

        let mut config = AutopsyConfig::default();
        config.repository.roots = vec!["src".to_string()];
        config.repository.exclude = vec![];
        let snapshot = scan_repository(&temp_dir, &config, "0.0.1", None).unwrap();
        assert_eq!(
            snapshot.files.keys().cloned().collect::<Vec<_>>(),
            vec!["src/a.ts"]
        );
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_scan_repository_max_file_bytes_boundary() {
        let temp_dir =
            std::env::temp_dir().join(format!("synevid_test_cap_bound_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(temp_dir.join("src")).unwrap();
        fs::write(temp_dir.join("src/exact.ts"), "1234").unwrap(); // == cap: included
        fs::write(temp_dir.join("src/over.ts"), "12345").unwrap(); // cap+1: skipped

        let mut config = AutopsyConfig::default();
        config.analysis.max_file_bytes = 4;
        let snapshot = scan_repository(&temp_dir, &config, "0.0.1", None).unwrap();
        assert!(snapshot.files.contains_key("src/exact.ts"));
        assert!(!snapshot.files.contains_key("src/over.ts"));
        assert_eq!(
            snapshot.skipped_oversize_files,
            vec!["src/over.ts".to_string()]
        );
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[cfg(unix)]
    #[test]
    fn test_scan_repository_skips_symlink_entries() {
        let base =
            std::env::temp_dir().join(format!("synevid_test_symlink_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let outside = base.join("outside");
        let repo = base.join("repo");
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(&repo).unwrap();
        fs::write(outside.join("secret.ts"), "export const s = 1;").unwrap();
        fs::write(repo.join("real.ts"), "export const r = 1;").unwrap();
        std::os::unix::fs::symlink(outside.join("secret.ts"), repo.join("link.ts")).unwrap();

        let snapshot = scan_repository(&repo, &AutopsyConfig::default(), "0.0.1", None).unwrap();
        assert!(snapshot.files.contains_key("real.ts"));
        assert!(!snapshot.files.contains_key("link.ts"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_create_snapshot_and_with_skipped_helpers() {
        let s1 = create_snapshot(BTreeMap::new(), "rev1", "cfg1", "0.8.1");
        assert!(s1.skipped_oversize_files.is_empty());
        let s2 = create_snapshot_with_skipped(
            BTreeMap::new(),
            vec!["big.bin".to_string()],
            "rev2",
            "cfg1",
            "0.8.1",
        );
        assert_eq!(s2.skipped_oversize_files, vec!["big.bin".to_string()]);
    }
}
