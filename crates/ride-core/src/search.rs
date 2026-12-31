use ignore::overrides::OverrideBuilder;
use ignore::{WalkBuilder, WalkState};
use regex::{NoExpand, Regex, RegexBuilder};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceMatch {
    pub path: PathBuf,
    pub rel_path: String,
    pub line: usize,
    pub col: usize,
    pub preview: String,
}

#[derive(Debug, Clone)]
pub struct SearchOptions {
    pub case_sensitive: bool,
    pub regex: bool,
    pub whole_word: bool,
    pub include_glob: Option<String>,
    pub exclude_glob: Option<String>,
    pub respect_gitignore: bool,
    pub max_results: usize,
    pub max_file_size_bytes: u64,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            case_sensitive: false,
            regex: false,
            whole_word: false,
            include_glob: None,
            exclude_glob: None,
            respect_gitignore: true,
            max_results: 500,
            max_file_size_bytes: 512 * 1024,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileReplaceSummary {
    pub path: PathBuf,
    pub rel_path: String,
    pub match_count: usize,
    pub replaced_count: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplaceReport {
    pub dry_run: bool,
    pub files_matched: usize,
    pub files_modified: usize,
    pub total_matches: usize,
    pub total_replacements: usize,
    pub files: Vec<FileReplaceSummary>,
}

const DEFAULT_EXCLUDES: &[&str] = &[
    "!.git/**",
    "!target/**",
    "!node_modules/**",
    "!__pycache__/**",
    "!.venv/**",
    "!dist/**",
    "!build/**",
    "!cmake-build-debug/**",
    "!cmake-build-release/**",
    "!CMakeFiles/**",
    "!out/**",
    "!.cache/**",
    "!.next/**",
    "!.nuxt/**",
    "!.turbo/**",
    "!.svelte-kit/**",
    "!coverage/**",
    "!.mypy_cache/**",
    "!.pytest_cache/**",
    "!.ruff_cache/**",
];

fn build_regex(query: &str, options: &SearchOptions) -> Result<Regex, String> {
    let base = if options.regex {
        query.to_string()
    } else {
        regex::escape(query)
    };
    let pattern = if options.whole_word {
        format!(r"\b(?:{base})\b")
    } else {
        base
    };
    RegexBuilder::new(&pattern)
        .case_insensitive(!options.case_sensitive)
        .build()
        .map_err(|e| format!("Invalid search pattern: {e}"))
}

fn build_walker(root: &Path, options: &SearchOptions) -> Result<WalkBuilder, String> {
    let mut overrides = OverrideBuilder::new(root);
    // Always skip .git internals; skip common build dirs when not explicitly overridden
    overrides
        .add("!.git/**")
        .map_err(|e| format!("Override error: {e}"))?;
    if options.respect_gitignore {
        for pat in &DEFAULT_EXCLUDES[1..] {
            let _ = overrides.add(pat);
        }
    }
    if let Some(inc) = &options.include_glob {
        for glob in inc.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            overrides
                .add(glob)
                .map_err(|e| format!("Invalid include glob '{glob}': {e}"))?;
        }
    }
    if let Some(exc) = &options.exclude_glob {
        for glob in exc.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let negated = if glob.starts_with('!') {
                glob.to_string()
            } else {
                format!("!{glob}")
            };
            overrides
                .add(&negated)
                .map_err(|e| format!("Invalid exclude glob '{glob}': {e}"))?;
        }
    }
    let built_overrides = overrides
        .build()
        .map_err(|e| format!("Failed to compile glob overrides: {e}"))?;

    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(false)
        .git_ignore(options.respect_gitignore)
        .git_global(options.respect_gitignore)
        .git_exclude(options.respect_gitignore)
        .ignore(options.respect_gitignore)
        .parents(options.respect_gitignore)
        .overrides(built_overrides);
    Ok(builder)
}

/// Backwards-compatible workspace search (case-insensitive substring search).
pub fn search_workspace(root: &Path, query: &str, max_results: usize) -> Vec<WorkspaceMatch> {
    let q = query.trim();
    if q.is_empty() || max_results == 0 {
        return Vec::new();
    }
    let options = SearchOptions {
        max_results,
        ..SearchOptions::default()
    };
    search_workspace_with_options(root, q, &options).unwrap_or_default()
}

/// Parallel, `.gitignore`-aware workspace search supporting regex, case sensitivity,
/// whole-word matching, include/exclude globs, and file size limits.
pub fn search_workspace_with_options(
    root: &Path,
    query: &str,
    options: &SearchOptions,
) -> Result<Vec<WorkspaceMatch>, String> {
    if query.is_empty() || options.max_results == 0 {
        return Ok(Vec::new());
    }
    let re = Arc::new(build_regex(query, options)?);
    let walker = build_walker(root, options)?;
    let max_results = options.max_results;
    let max_file_size = options.max_file_size_bytes;
    let root_buf = root.to_path_buf();

    let results = Arc::new(Mutex::new(Vec::<WorkspaceMatch>::new()));
    let found_count = Arc::new(AtomicUsize::new(0));

    walker.build_parallel().run(|| {
        let re = Arc::clone(&re);
        let results = Arc::clone(&results);
        let found_count = Arc::clone(&found_count);
        let root_buf = root_buf.clone();

        Box::new(move |entry_res| {
            if found_count.load(Ordering::Relaxed) >= max_results {
                return WalkState::Quit;
            }
            let Ok(entry) = entry_res else {
                return WalkState::Continue;
            };
            if !entry.file_type().is_some_and(|ft| ft.is_file()) {
                return WalkState::Continue;
            }
            let path = entry.path();
            if let Ok(meta) = fs::metadata(path) {
                if meta.len() > max_file_size {
                    return WalkState::Continue;
                }
            }
            let Ok(content) = fs::read_to_string(path) else {
                return WalkState::Continue;
            };
            let rel = path
                .strip_prefix(&root_buf)
                .unwrap_or(path)
                .to_string_lossy()
                .to_string();

            let mut local_matches = Vec::new();
            for (line_idx, line) in content.lines().enumerate() {
                if let Some(m) = re.find(line) {
                    let col = line[..m.start()].chars().count();
                    let preview = line.trim().chars().take(72).collect::<String>();
                    local_matches.push(WorkspaceMatch {
                        path: path.to_path_buf(),
                        rel_path: rel.clone(),
                        line: line_idx,
                        col,
                        preview,
                    });
                    if found_count.fetch_add(1, Ordering::Relaxed) + 1 >= max_results {
                        break;
                    }
                }
            }

            if !local_matches.is_empty() {
                if let Ok(mut guard) = results.lock() {
                    guard.extend(local_matches);
                }
            }

            if found_count.load(Ordering::Relaxed) >= max_results {
                WalkState::Quit
            } else {
                WalkState::Continue
            }
        })
    });

    let mut out = Arc::try_unwrap(results)
        .map(|m| m.into_inner().unwrap_or_default())
        .unwrap_or_else(|arc| arc.lock().map(|g| g.clone()).unwrap_or_default());
    out.sort_by(|a, b| {
        a.rel_path
            .cmp(&b.rel_path)
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.col.cmp(&b.col))
    });
    out.truncate(max_results);
    Ok(out)
}

/// Searches and optionally replaces all occurrences across the workspace.
/// When `dry_run` is `true`, no files are modified and `replaced_count` reflects
/// how many replacements would be applied.
pub fn replace_in_workspace(
    root: &Path,
    query: &str,
    replacement: &str,
    options: &SearchOptions,
    dry_run: bool,
) -> Result<ReplaceReport, String> {
    if query.is_empty() {
        return Ok(ReplaceReport {
            dry_run,
            ..ReplaceReport::default()
        });
    }
    let re = build_regex(query, options)?;
    let walker = build_walker(root, options)?;

    let mut report = ReplaceReport {
        dry_run,
        ..ReplaceReport::default()
    };

    for entry_res in walker.build() {
        let Ok(entry) = entry_res else {
            continue;
        };
        if !entry.file_type().is_some_and(|ft| ft.is_file()) {
            continue;
        }
        let path = entry.path();
        if let Ok(meta) = fs::metadata(path) {
            if meta.len() > options.max_file_size_bytes {
                continue;
            }
        }
        let Ok(content) = fs::read_to_string(path) else {
            continue;
        };

        let match_count = re.find_iter(&content).count();
        if match_count == 0 {
            continue;
        }

        let replaced_text = if options.regex {
            re.replace_all(&content, replacement)
        } else {
            re.replace_all(&content, NoExpand(replacement))
        };

        let mut modified = false;
        if !dry_run && replaced_text.as_ref() != content.as_str() {
            fs::write(path, replaced_text.as_bytes())
                .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
            modified = true;
        }

        let rel_path = path
            .strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .to_string();
        let replaced_count = if dry_run || modified { match_count } else { 0 };

        report.files_matched += 1;
        if modified {
            report.files_modified += 1;
        }
        report.total_matches += match_count;
        report.total_replacements += replaced_count;
        report.files.push(FileReplaceSummary {
            path: path.to_path_buf(),
            rel_path,
            match_count,
            replaced_count,
        });
    }

    report.files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(report)
}
