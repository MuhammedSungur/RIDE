use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitFileState {
    Modified,
    Untracked,
    Added,
    Deleted,
}

impl GitFileState {
    pub fn badge(self) -> &'static str {
        match self {
            Self::Modified => "M",
            Self::Untracked => "U",
            Self::Added => "A",
            Self::Deleted => "D",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineDiffKind {
    Added,
    Modified,
    Deleted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlameInfo {
    pub commit: String,
    pub author: String,
    pub date: String,
    pub summary: String,
}

#[derive(Debug, Clone, Default)]
pub struct GitStatus {
    pub branch: Option<String>,
    pub files: HashMap<PathBuf, GitFileState>,
}

impl GitStatus {
    pub fn query(workspace_root: &Path) -> Self {
        let branch = Command::new("git")
            .args(["rev-parse", "--abbrev-ref", "HEAD"])
            .current_dir(workspace_root)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                Command::new("git")
                    .args(["symbolic-ref", "--short", "HEAD"])
                    .current_dir(workspace_root)
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                    .filter(|s| !s.is_empty())
            });

        let mut files = HashMap::new();
        if branch.is_some() {
            if let Ok(out) = Command::new("git")
                .args(["status", "--porcelain"])
                .current_dir(workspace_root)
                .output()
            {
                if out.status.success() {
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    for line in stdout.lines() {
                        if line.len() < 4 {
                            continue;
                        }
                        let status_code = &line[0..2];
                        let rel = line[3..].trim().trim_matches('"');
                        let state = if status_code == "??" {
                            GitFileState::Untracked
                        } else if status_code.contains('A') {
                            GitFileState::Added
                        } else if status_code.contains('D') {
                            GitFileState::Deleted
                        } else {
                            GitFileState::Modified
                        };
                        files.insert(workspace_root.join(rel), state);
                    }
                }
            }
        }

        Self { branch, files }
    }
}

fn run_git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|e| format!("Failed to invoke git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let msg = if !stderr.is_empty() { stderr } else { stdout };
        Err(if msg.is_empty() {
            format!("git {} failed with status {}", args.join(" "), out.status)
        } else {
            msg
        })
    }
}

fn to_rel_str(root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    rel.to_string_lossy().to_string()
}

/// Stages a single file (relative or absolute path inside `root`).
pub fn stage_file(root: &Path, path: &Path) -> Result<(), String> {
    let rel = to_rel_str(root, path);
    run_git(root, &["add", "--", &rel])?;
    Ok(())
}

/// Unstages a single file from the index without losing working tree changes.
pub fn unstage_file(root: &Path, path: &Path) -> Result<(), String> {
    let rel = to_rel_str(root, path);
    if run_git(root, &["reset", "HEAD", "--", &rel]).is_ok() {
        return Ok(());
    }
    // Fallback for unborn HEAD (no commits yet)
    run_git(root, &["rm", "--cached", "--", &rel])?;
    Ok(())
}

/// Stages all modified, added, and deleted files in the workspace.
pub fn stage_all(root: &Path) -> Result<(), String> {
    run_git(root, &["add", "-A"])?;
    Ok(())
}

/// Creates a git commit with the provided message. Returns git's stdout summary.
pub fn commit(root: &Path, message: &str) -> Result<String, String> {
    let msg = message.trim();
    if msg.is_empty() {
        return Err("Commit message cannot be empty".to_string());
    }
    run_git(root, &["commit", "-m", msg])
}

/// Discards unstaged changes to a tracked file, or removes an untracked file.
pub fn discard_file(root: &Path, path: &Path) -> Result<(), String> {
    let rel = to_rel_str(root, path);
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    // Check if the file is tracked in the index
    let is_tracked = Command::new("git")
        .args(["ls-files", "--error-unmatch", "--", &rel])
        .current_dir(root)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    if is_tracked {
        run_git(root, &["checkout", "--", &rel])?;
    } else if abs.exists() {
        if abs.is_dir() {
            std::fs::remove_dir_all(&abs).map_err(|e| e.to_string())?;
        } else {
            std::fs::remove_file(&abs).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Returns the unified diff text for `rel_path` (either staged against HEAD or working tree).
pub fn diff_file(root: &Path, rel_path: &str, staged: bool) -> Result<String, String> {
    if staged {
        run_git(root, &["diff", "--cached", "--no-color", "--", rel_path])
    } else {
        run_git(root, &["diff", "--no-color", "--", rel_path])
    }
}

/// Computes 0-based per-line gutter diff markers for a file against HEAD (or index).
pub fn file_line_diffs(root: &Path, path: &Path) -> HashMap<usize, LineDiffKind> {
    let rel = to_rel_str(root, path);
    // Prefer diff against HEAD so both staged and unstaged changes show up in the gutter;
    // fall back to working tree diff if HEAD does not exist yet.
    let diff = run_git(root, &["diff", "HEAD", "-U0", "--no-color", "--", &rel])
        .or_else(|_| run_git(root, &["diff", "-U0", "--no-color", "--", &rel]))
        .unwrap_or_default();
    parse_unified_diff_line_markers(&diff)
}

/// Parses a unified diff (ideally generated with `-U0`) into 0-based line gutter markers.
pub fn parse_unified_diff_line_markers(diff: &str) -> HashMap<usize, LineDiffKind> {
    let mut markers = HashMap::new();
    for line in diff.lines() {
        let Some(rest) = line.strip_prefix("@@ ") else {
            continue;
        };
        let Some(end_idx) = rest.find(" @@") else {
            continue;
        };
        let header = &rest[..end_idx];
        let mut parts = header.split_whitespace();
        let (Some(old_part), Some(new_part)) = (parts.next(), parts.next()) else {
            continue;
        };
        let Some((_, old_count)) = parse_hunk_range(old_part.strip_prefix('-').unwrap_or(old_part))
        else {
            continue;
        };
        let Some((new_start, new_count)) =
            parse_hunk_range(new_part.strip_prefix('+').unwrap_or(new_part))
        else {
            continue;
        };

        if old_count == 0 && new_count > 0 {
            // Pure insertion
            let base = new_start.saturating_sub(1);
            for i in 0..new_count {
                markers.insert(base + i, LineDiffKind::Added);
            }
        } else if new_count == 0 && old_count > 0 {
            // Pure deletion: mark the line immediately before/at the deletion site
            let anchor = new_start.saturating_sub(1);
            markers.entry(anchor).or_insert(LineDiffKind::Deleted);
        } else if old_count > 0 && new_count > 0 {
            // Replacement (and possibly extra added lines)
            let base = new_start.saturating_sub(1);
            let modified = old_count.min(new_count);
            for i in 0..modified {
                markers.insert(base + i, LineDiffKind::Modified);
            }
            for i in modified..new_count {
                markers.insert(base + i, LineDiffKind::Added);
            }
        }
    }
    markers
}

fn parse_hunk_range(spec: &str) -> Option<(usize, usize)> {
    if let Some((start_s, count_s)) = spec.split_once(',') {
        Some((start_s.parse().ok()?, count_s.parse().ok()?))
    } else {
        Some((spec.parse().ok()?, 1))
    }
}

/// Returns git blame metadata for a 1-based line number in `path`.
pub fn blame_line(root: &Path, path: &Path, line_1based: usize) -> Result<BlameInfo, String> {
    if line_1based == 0 {
        return Err("Line number must be 1-based (>= 1)".to_string());
    }
    let rel = to_rel_str(root, path);
    let range = format!("{line_1based},{line_1based}");
    let out = run_git(root, &["blame", "-L", &range, "--porcelain", "--", &rel])?;

    let mut commit = String::new();
    let mut author = String::new();
    let mut author_time: Option<i64> = None;
    let mut summary = String::new();

    for (idx, line) in out.lines().enumerate() {
        if idx == 0 {
            if let Some(hash) = line.split_whitespace().next() {
                commit = hash.to_string();
            }
            continue;
        }
        if let Some(v) = line.strip_prefix("author ") {
            author = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("author-time ") {
            author_time = v.trim().parse::<i64>().ok();
        } else if let Some(v) = line.strip_prefix("summary ") {
            summary = v.trim().to_string();
        }
    }

    if commit.is_empty() {
        return Err(format!("No blame information found for {rel}:{line_1based}"));
    }

    let date = author_time
        .map(format_unix_date)
        .unwrap_or_else(|| "unknown".to_string());

    Ok(BlameInfo {
        commit,
        author,
        date,
        summary,
    })
}

/// Converts a Unix timestamp (seconds since 1970-01-01 UTC) into `YYYY-MM-DD`.
fn format_unix_date(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    // Howard Hinnant's civil-from-days algorithm
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02}")
}

/// Lists local git branch names in `root`.
pub fn list_branches(root: &Path) -> Result<Vec<String>, String> {
    let out = run_git(root, &["branch", "--format=%(refname:short)"])?;
    let branches = out
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect();
    Ok(branches)
}

/// Checks out an existing git branch in `root`.
pub fn checkout_branch(root: &Path, branch: &str) -> Result<(), String> {
    let b = branch.trim();
    if b.is_empty() {
        return Err("Branch name cannot be empty".to_string());
    }
    run_git(root, &["checkout", b])?;
    Ok(())
}
