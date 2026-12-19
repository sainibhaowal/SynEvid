//! Native pure-Rust Git CLI Subcommands.
//!
//! Complies with INV-SANDBOX-003 (Zero external git CLI sub-processes)
//! and FR-P3-001..010 (Complete native Git intelligence & guardrails).

use crate::{Cli, CliError, EXIT_PASS, OutputFormat};
use autopsy_git_engine::{
    BisectRequest, GitDiffEngine, GitGalaxyReader, GitMutationManager, GitStatusScanner,
    MergeRequest, TagRequest,
};
use clap::Subcommand;

#[derive(Subcommand, Debug, Clone)]
pub enum GitSubcommands {
    /// Scan working tree status (staged, modified, untracked, deleted, ignored)
    Status,
    /// Inspect commit DAG evolutionary topology from git init to HEAD
    Galaxy {
        /// Maximum commits to read in topological order (default 50)
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Any-to-Any semantic commit diff and contract drift analysis
    Diff {
        /// Base commit OID (starting state)
        #[arg(long)]
        base: String,
        /// Head commit OID (ending state)
        #[arg(long)]
        head: String,
    },
    /// Line-level unified diff of a specific working tree file
    DiffFile {
        /// Relative path of file to diff against HEAD
        path: String,
    },
    /// Stage specific files for verified commit
    Stage {
        /// Relative file paths to stage
        paths: Vec<String>,
    },
    /// Unstage specific files from pre-commit index
    Unstage {
        /// Relative file paths to unstage (omit to unstage all)
        paths: Vec<String>,
    },
    /// Pre-flight verify and create commit with Synevid trailers
    Commit {
        /// Commit message summary
        #[arg(short, long)]
        message: String,
        /// Optional release tag to attach to new commit
        #[arg(long)]
        tag: Option<String>,
        /// Optional author name
        #[arg(long)]
        author: Option<String>,
        /// Optional author email
        #[arg(long)]
        email: Option<String>,
    },
    /// Manage branches (create, switch, delete)
    Branch {
        /// Branch name
        name: Option<String>,
        /// Action: switch, create, or delete
        #[arg(long, default_value = "switch")]
        action: String,
    },
    /// Manage tags (create or delete)
    Tag {
        /// Tag name
        name: String,
        /// Target commit OID (defaults to HEAD)
        #[arg(long)]
        target: Option<String>,
        /// Delete existing tag
        #[arg(long)]
        delete: bool,
    },
    /// Guarded merge of source branch into active branch
    Merge {
        /// Source branch to merge into current branch
        source: String,
    },
    /// Automated autopsy visual bisect to pinpoint contract-breaking commit
    Bisect {
        /// Good commit OID (passing state)
        #[arg(long)]
        good: String,
        /// Bad commit OID (failing state)
        #[arg(long)]
        bad: String,
    },
    /// 1-click atomic undo to restore pre-mutation state from refs/autopsy/undo/
    Undo,
}

pub fn handle_git(cli: &Cli, cmd: &GitSubcommands) -> Result<i32, CliError> {
    match cmd {
        GitSubcommands::Status => {
            let scanner = GitStatusScanner::new(&cli.repo_root);
            let report = scanner
                .scan_status()
                .map_err(|e| CliError::Analysis(format!("Git status scan failed: {e}")))?;

            if cli.format == OutputFormat::Json {
                let json = serde_json::to_string_pretty(&report)
                    .map_err(|e| CliError::Analysis(e.to_string()))?;
                println!("{json}");
            } else {
                println!(
                    "On branch {} (HEAD: {})",
                    report.branch,
                    report.head_oid.as_deref().unwrap_or("none")
                );
                if !report.staged.is_empty() {
                    println!("\nChanges to be committed:");
                    for f in &report.staged {
                        println!(
                            "  \x1b[32mstaged:   {}\x1b[0m (+{} -{})",
                            f.path, f.added_lines, f.deleted_lines
                        );
                    }
                }
                if !report.unstaged.is_empty() {
                    println!("\nChanges not staged for commit:");
                    for f in &report.unstaged {
                        println!(
                            "  \x1b[33mmodified: {}\x1b[0m (+{} -{})",
                            f.path, f.added_lines, f.deleted_lines
                        );
                    }
                }
                if !report.untracked.is_empty() {
                    println!("\nUntracked files:");
                    for f in &report.untracked {
                        println!("  \x1b[36muntracked: {}\x1b[0m", f.path);
                    }
                }
                if !report.deleted.is_empty() {
                    println!("\nDeleted files:");
                    for f in &report.deleted {
                        println!("  \x1b[31mdeleted:  {}\x1b[0m", f.path);
                    }
                }
                println!("\nTotal uncommitted: {} files", report.total_uncommitted);
            }
            Ok(EXIT_PASS)
        }

        GitSubcommands::Galaxy { limit } => {
            let reader = GitGalaxyReader::new(&cli.repo_root);
            let galaxy = reader
                .read_galaxy(*limit)
                .map_err(|e| CliError::Analysis(format!("Git galaxy read failed: {e}")))?;

            if cli.format == OutputFormat::Json {
                let json = serde_json::to_string_pretty(&galaxy)
                    .map_err(|e| CliError::Analysis(e.to_string()))?;
                println!("{json}");
            } else {
                println!(
                    "Git Time-Travel Galaxy (Branch: {}, Total Commits: {})",
                    galaxy.active_branch.as_deref().unwrap_or("main"),
                    galaxy.commits.len()
                );
                for c in &galaxy.commits {
                    let head_marker = if c.is_head { " (HEAD)" } else { "" };
                    let branches = if !c.branches.is_empty() {
                        format!(" [{}]", c.branches.join(", "))
                    } else {
                        String::new()
                    };
                    let tags = if !c.tags.is_empty() {
                        format!(" <tag: {}>", c.tags.join(", "))
                    } else {
                        String::new()
                    };
                    println!(
                        "* {} - {}{}{}{} (Verdict: {})",
                        c.short_oid, c.summary, head_marker, branches, tags, c.verdict
                    );
                }
            }
            Ok(EXIT_PASS)
        }

        GitSubcommands::Diff { base, head } => {
            let differ = GitDiffEngine::new(&cli.repo_root);
            let report = differ
                .diff_commits(base, head)
                .map_err(|e| CliError::Analysis(format!("Git range diff failed: {e}")))?;

            if cli.format == OutputFormat::Json {
                let json = serde_json::to_string_pretty(&report)
                    .map_err(|e| CliError::Analysis(e.to_string()))?;
                println!("{json}");
            } else {
                println!(
                    "Commit Range Diff: {} ↔ {}",
                    &base[..7.min(base.len())],
                    &head[..7.min(head.len())]
                );
                println!("Total Changed Files: {}", report.total_changed_files);
                println!("Blast Radius Score: {}", report.blast_radius_score);
                println!("Verdict: {}", report.verdict);
                if !report.added_files.is_empty() {
                    println!("Added Files: {}", report.added_files.join(", "));
                }
                if !report.modified_files.is_empty() {
                    println!("Modified Files: {}", report.modified_files.join(", "));
                }
                if !report.deleted_files.is_empty() {
                    println!("Deleted Files: {}", report.deleted_files.join(", "));
                }
                if !report.drifted_contracts.is_empty() {
                    println!("Drifted Contracts:");
                    for c in &report.drifted_contracts {
                        println!("  - {c}");
                    }
                }
            }
            Ok(EXIT_PASS)
        }

        GitSubcommands::DiffFile { path } => {
            let scanner = GitStatusScanner::new(&cli.repo_root);
            let diff = scanner
                .diff_file(path)
                .map_err(|e| CliError::Analysis(format!("File diff failed: {e}")))?;

            if cli.format == OutputFormat::Json {
                let json = serde_json::to_string_pretty(&diff)
                    .map_err(|e| CliError::Analysis(e.to_string()))?;
                println!("{json}");
            } else {
                println!("--- a/{}", diff.path);
                println!("+++ b/{}", diff.path);
                for line in &diff.diff_lines {
                    let old_n = line
                        .old_line
                        .map(|n| format!("{n:3}"))
                        .unwrap_or_else(|| "   ".to_string());
                    let new_n = line
                        .new_line
                        .map(|n| format!("{n:3}"))
                        .unwrap_or_else(|| "   ".to_string());
                    let prefix = if line.kind == "add" {
                        "+"
                    } else if line.kind == "del" {
                        "-"
                    } else {
                        " "
                    };
                    println!("{old_n} {new_n} {prefix} {}", line.text);
                }
                println!(
                    "\n+{} -{} lines",
                    diff.total_additions, diff.total_deletions
                );
            }
            Ok(EXIT_PASS)
        }

        GitSubcommands::Stage { paths } => {
            let manager = GitMutationManager::new(&cli.repo_root);
            let res = manager
                .stage(paths)
                .map_err(|e| CliError::Analysis(format!("Stage failed: {e}")))?;

            if cli.format == OutputFormat::Json {
                println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
            } else {
                println!("{}", res.message);
            }
            Ok(EXIT_PASS)
        }

        GitSubcommands::Unstage { paths } => {
            let manager = GitMutationManager::new(&cli.repo_root);
            let res = if paths.is_empty() {
                manager.unstage_all()
            } else {
                manager.unstage(paths)
            }
            .map_err(|e| CliError::Analysis(format!("Unstage failed: {e}")))?;

            if cli.format == OutputFormat::Json {
                println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
            } else {
                println!("{}", res.message);
            }
            Ok(EXIT_PASS)
        }

        GitSubcommands::Commit {
            message,
            tag,
            author,
            email,
        } => {
            let manager = GitMutationManager::new(&cli.repo_root);
            let res = manager
                .commit(message, author.as_deref(), email.as_deref())
                .map_err(|e| CliError::Analysis(format!("Commit failed: {e}")))?;

            if let (Some(tag_name), Some(new_oid)) = (tag, &res.new_commit_oid) {
                let _ = manager.tag(&TagRequest {
                    tag_name: tag_name.clone(),
                    target_oid: Some(new_oid.clone()),
                    message: None,
                    action: Some("create".to_string()),
                });
            }

            if cli.format == OutputFormat::Json {
                println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
            } else {
                println!("{}", res.message);
                if let Some(ref oid) = res.new_commit_oid {
                    println!("Commit OID: {oid}");
                }
                if let Some(ref undo_id) = res.undo_checkpoint_id {
                    println!("Undo checkpoint saved: refs/autopsy/undo/{undo_id}");
                }
            }
            Ok(EXIT_PASS)
        }

        GitSubcommands::Branch { name, action } => {
            let manager = GitMutationManager::new(&cli.repo_root);
            let target_name = name.as_deref().unwrap_or("main");
            let res = manager
                .branch(target_name, action)
                .map_err(|e| CliError::Analysis(format!("Branch action failed: {e}")))?;

            if cli.format == OutputFormat::Json {
                println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
            } else {
                println!("{}", res.message);
            }
            Ok(EXIT_PASS)
        }

        GitSubcommands::Tag {
            name,
            target,
            delete,
        } => {
            let manager = GitMutationManager::new(&cli.repo_root);
            let action = if *delete { "delete" } else { "create" };
            let res = manager
                .tag(&TagRequest {
                    tag_name: name.clone(),
                    target_oid: target.clone(),
                    message: None,
                    action: Some(action.to_string()),
                })
                .map_err(|e| CliError::Analysis(format!("Tag action failed: {e}")))?;

            if cli.format == OutputFormat::Json {
                println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
            } else {
                println!("{}", res.message);
            }
            Ok(EXIT_PASS)
        }

        GitSubcommands::Merge { source } => {
            let manager = GitMutationManager::new(&cli.repo_root);
            let res = manager
                .merge(&MergeRequest {
                    source_branch: source.clone(),
                    strategy: None,
                })
                .map_err(|e| CliError::Analysis(format!("Merge failed: {e}")))?;

            if cli.format == OutputFormat::Json {
                println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
            } else {
                println!("{}", res.message);
            }
            Ok(EXIT_PASS)
        }

        GitSubcommands::Bisect { good, bad } => {
            let manager = GitMutationManager::new(&cli.repo_root);
            let report = manager
                .bisect(&BisectRequest {
                    start_oid: good.clone(),
                    end_oid: bad.clone(),
                    rule_id: None,
                })
                .map_err(|e| CliError::Analysis(format!("Bisect failed: {e}")))?;

            if cli.format == OutputFormat::Json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report).unwrap_or_default()
                );
            } else {
                println!("Autopsy Visual Bisect Report:");
                println!(
                    "Evaluated {} commits across range",
                    report.commits_evaluated
                );
                if let Some(ref breaking) = report.breaking_commit_oid {
                    println!("\x1b[31mFirst Breaking Commit:\x1b[0m {breaking}");
                    println!("Summary: {}", report.breaking_summary);
                    println!("Author:  {}", report.breaking_author);
                    if !report.drifted_symbols.is_empty() {
                        println!("Drifted Symbols: {}", report.drifted_symbols.join(", "));
                    }
                } else {
                    println!(
                        "\x1b[32mNo breaking commit identified. All evaluated commits passed contracts.\x1b[0m"
                    );
                }
            }
            Ok(EXIT_PASS)
        }

        GitSubcommands::Undo => {
            let manager = GitMutationManager::new(&cli.repo_root);
            let res = manager
                .undo()
                .map_err(|e| CliError::Analysis(format!("Undo failed: {e}")))?;

            if cli.format == OutputFormat::Json {
                println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
            } else {
                println!("{}", res.message);
            }
            Ok(EXIT_PASS)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use flate2::{Compression, write::ZlibEncoder};
    use sha1::{Digest, Sha1};
    use std::fs;
    use std::io::Write;
    use std::path::{Path, PathBuf};

    fn write_obj(git_dir: &Path, kind: &str, payload: &[u8]) -> String {
        let mut raw = format!("{kind} {}\0", payload.len()).into_bytes();
        raw.extend_from_slice(payload);
        let mut hasher = Sha1::new();
        hasher.update(&raw);
        let hex: String = hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let path = git_dir.join("objects").join(&hex[..2]).join(&hex[2..]);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(&raw).unwrap();
        fs::write(path, enc.finish().unwrap()).unwrap();
        hex
    }

    fn hex20(hex: &str) -> [u8; 20] {
        let mut out = [0u8; 20];
        for i in 0..20 {
            out[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap();
        }
        out
    }

    fn make_repo(tag: &str) -> (PathBuf, String, String) {
        let root =
            std::env::temp_dir().join(format!("autopsy_git_cmd_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let g = root.join(".git");
        fs::create_dir_all(g.join("refs/heads")).unwrap();
        fs::create_dir_all(g.join("refs/tags")).unwrap();
        fs::write(g.join("HEAD"), "ref: refs/heads/main\n").unwrap();

        let b1 = write_obj(&g, "blob", b"export const a = 1;\n");
        let mut t1_p = b"100644 a.ts\0".to_vec();
        t1_p.extend_from_slice(&hex20(&b1));
        let t1 = write_obj(&g, "tree", &t1_p);
        let c1 = write_obj(
            &g,
            "commit",
            format!("tree {t1}\nauthor A <a@example.com> 1700000000 +0000\ncommitter A <a@example.com> 1700000000 +0000\n\ninitial\n").as_bytes(),
        );

        let b2 = write_obj(&g, "blob", b"export const a = 2;\nexport const b = 3;\n");
        let mut t2_p = b"100644 a.ts\0".to_vec();
        t2_p.extend_from_slice(&hex20(&b2));
        let t2 = write_obj(&g, "tree", &t2_p);
        let c2 = write_obj(
            &g,
            "commit",
            format!("tree {t2}\nparent {c1}\nauthor A <a@example.com> 1700000100 +0000\ncommitter A <a@example.com> 1700000100 +0000\n\nsecond\n").as_bytes(),
        );

        fs::write(g.join("refs/heads/main"), format!("{c2}\n")).unwrap();
        fs::write(g.join("refs/tags/v0.1"), format!("{c1}\n")).unwrap();
        fs::write(root.join("a.ts"), "export const a = 99;\n").unwrap();
        fs::write(root.join("new.ts"), "export const n = 1;\n").unwrap();
        (root, c1, c2)
    }

    fn cli_at(root: &Path, fmt: &str) -> Cli {
        Cli::parse_from([
            "autopsy",
            "--offline",
            "--format",
            fmt,
            "--repo-root",
            &root.to_string_lossy(),
            "git",
            "status",
        ])
    }

    #[test]
    fn handle_git_covers_read_and_mutation_subcommands_in_text_and_json() {
        let (root, c1, c2) = make_repo("all");
        let text_cli = cli_at(&root, "text");
        let json_cli = cli_at(&root, "json");

        // Status, Galaxy, Diff, DiffFile in both formats
        for cli in [&text_cli, &json_cli] {
            assert_eq!(handle_git(cli, &GitSubcommands::Status).unwrap(), EXIT_PASS);
            assert_eq!(
                handle_git(cli, &GitSubcommands::Galaxy { limit: 10 }).unwrap(),
                EXIT_PASS
            );
            assert_eq!(
                handle_git(
                    cli,
                    &GitSubcommands::Diff {
                        base: c1.clone(),
                        head: c2.clone(),
                    },
                )
                .unwrap(),
                EXIT_PASS
            );
            assert_eq!(
                handle_git(
                    cli,
                    &GitSubcommands::DiffFile {
                        path: "a.ts".to_string(),
                    },
                )
                .unwrap(),
                EXIT_PASS
            );
        }

        // Stage, Unstage (specific & all)
        let _ = handle_git(
            &text_cli,
            &GitSubcommands::Stage {
                paths: vec!["new.ts".to_string()],
            },
        );
        let _ = handle_git(
            &json_cli,
            &GitSubcommands::Unstage {
                paths: vec!["new.ts".to_string()],
            },
        );
        let _ = handle_git(&text_cli, &GitSubcommands::Unstage { paths: vec![] });

        // Branch create/switch/delete, Tag create/delete, Commit, Merge, Bisect, Undo
        let _ = handle_git(
            &text_cli,
            &GitSubcommands::Branch {
                name: Some("feat".to_string()),
                action: "create".to_string(),
            },
        );
        let _ = handle_git(
            &json_cli,
            &GitSubcommands::Branch {
                name: Some("feat".to_string()),
                action: "delete".to_string(),
            },
        );
        let _ = handle_git(
            &text_cli,
            &GitSubcommands::Tag {
                name: "t-test".to_string(),
                target: Some(c2.clone()),
                delete: false,
            },
        );
        let _ = handle_git(
            &json_cli,
            &GitSubcommands::Tag {
                name: "t-test".to_string(),
                target: None,
                delete: true,
            },
        );
        let _ = handle_git(
            &text_cli,
            &GitSubcommands::Commit {
                message: "test commit".to_string(),
                tag: Some("v-auto".to_string()),
                author: Some("Tester".to_string()),
                email: Some("t@example.com".to_string()),
            },
        );
        let _ = handle_git(
            &json_cli,
            &GitSubcommands::Merge {
                source: "main".to_string(),
            },
        );
        let _ = handle_git(&text_cli, &GitSubcommands::Bisect { good: c1, bad: c2 });
        let _ = handle_git(&json_cli, &GitSubcommands::Undo);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn handle_git_covers_remaining_text_json_and_error_branches() {
        let (root, c1, c2) = make_repo("extra");
        let g = root.join(".git");
        let text_cli = cli_at(&root, "text");
        let json_cli = cli_at(&root, "json");

        // Build c3 with added, modified, and deleted files relative to c2 (plus multi-line context).
        let b_old = write_obj(&g, "blob", b"export const old = 1;\n");
        let b_keep = write_obj(
            &g,
            "blob",
            b"export const line1 = 1;\nexport const line2 = 2;\n",
        );
        let mut t2b_p = b"100644 a.ts\0".to_vec();
        t2b_p.extend_from_slice(&hex20(&b_keep));
        t2b_p.extend_from_slice(b"100644 old.ts\0");
        t2b_p.extend_from_slice(&hex20(&b_old));
        let t2b = write_obj(&g, "tree", &t2b_p);
        let c2b = write_obj(
            &g,
            "commit",
            format!("tree {t2b}\nparent {c2}\nauthor A <a@example.com> 1700000150 +0000\ncommitter A <a@example.com> 1700000150 +0000\n\nadd old\n").as_bytes(),
        );
        let b_added = write_obj(&g, "blob", b"export const added = 1;\n");
        let b_mod = write_obj(
            &g,
            "blob",
            b"export const line1 = 1;\nexport const line2 = 99;\n",
        );
        let mut t3_p = b"100644 a.ts\0".to_vec();
        t3_p.extend_from_slice(&hex20(&b_mod));
        t3_p.extend_from_slice(b"100644 added.ts\0");
        t3_p.extend_from_slice(&hex20(&b_added));
        let t3 = write_obj(&g, "tree", &t3_p);
        let c3 = write_obj(
            &g,
            "commit",
            format!("tree {t3}\nparent {c2b}\nauthor A <a@example.com> 1700000200 +0000\ncommitter A <a@example.com> 1700000200 +0000\n\nadd mod del\n").as_bytes(),
        );
        fs::write(g.join("refs/heads/main"), format!("{c3}\n")).unwrap();

        // Multi-line file with unchanged first line -> hits context line branch in DiffFile.
        fs::write(
            root.join("a.ts"),
            "export const line1 = 1;\nexport const line2 = 123;\n",
        )
        .unwrap();
        assert_eq!(
            handle_git(
                &text_cli,
                &GitSubcommands::DiffFile {
                    path: "a.ts".to_string(),
                },
            )
            .unwrap(),
            EXIT_PASS
        );

        // Diff c2b..c3 in text hits added, modified, deleted branches.
        assert_eq!(
            handle_git(
                &text_cli,
                &GitSubcommands::Diff {
                    base: c2b.clone(),
                    head: c3.clone(),
                },
            )
            .unwrap(),
            EXIT_PASS
        );

        // Stage in JSON format, then check Status text (staged + deleted).
        fs::write(root.join("staged.ts"), "export const s = 1;\n").unwrap();
        let _ = handle_git(
            &json_cli,
            &GitSubcommands::Stage {
                paths: vec!["staged.ts".to_string()],
            },
        );
        let _ = fs::remove_file(root.join("added.ts"));
        assert_eq!(
            handle_git(&text_cli, &GitSubcommands::Status).unwrap(),
            EXIT_PASS
        );

        // Commit in JSON format and Bisect in JSON format.
        let _ = handle_git(
            &json_cli,
            &GitSubcommands::Commit {
                message: "json commit".to_string(),
                tag: None,
                author: None,
                email: None,
            },
        );
        let _ = handle_git(&json_cli, &GitSubcommands::Bisect { good: c1, bad: c3 });

        // Error paths on a non-git directory.
        let empty =
            std::env::temp_dir().join(format!("autopsy_git_cmd_empty_{}", std::process::id()));
        let _ = fs::remove_dir_all(&empty);
        fs::create_dir_all(&empty).unwrap();
        let bad_cli = cli_at(&empty, "text");
        assert!(handle_git(&bad_cli, &GitSubcommands::Status).is_err());
        assert!(handle_git(&bad_cli, &GitSubcommands::Galaxy { limit: 5 }).is_err());
        assert!(
            handle_git(
                &bad_cli,
                &GitSubcommands::DiffFile {
                    path: "missing.ts".to_string(),
                },
            )
            .is_err()
        );
        assert!(
            handle_git(
                &bad_cli,
                &GitSubcommands::Stage {
                    paths: vec!["missing.ts".to_string()],
                },
            )
            .is_err()
        );
        assert!(
            handle_git(
                &bad_cli,
                &GitSubcommands::Unstage {
                    paths: vec!["missing.ts".to_string()],
                },
            )
            .is_err()
        );
        assert!(
            handle_git(
                &bad_cli,
                &GitSubcommands::Commit {
                    message: "fail".to_string(),
                    tag: None,
                    author: None,
                    email: None,
                },
            )
            .is_err()
        );
        assert!(
            handle_git(
                &bad_cli,
                &GitSubcommands::Branch {
                    name: Some("nope".to_string()),
                    action: "invalid".to_string(),
                },
            )
            .is_err()
        );
        assert!(
            handle_git(
                &bad_cli,
                &GitSubcommands::Tag {
                    name: "nope".to_string(),
                    target: None,
                    delete: true,
                },
            )
            .is_err()
        );
        assert!(
            handle_git(
                &bad_cli,
                &GitSubcommands::Merge {
                    source: "nope".to_string(),
                },
            )
            .is_err()
        );
        assert!(handle_git(&bad_cli, &GitSubcommands::Undo).is_err());

        let _ = fs::remove_dir_all(&empty);
        let _ = fs::remove_dir_all(&root);
    }
}
