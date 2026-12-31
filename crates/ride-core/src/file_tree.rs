use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct FileEntry {
    pub path: PathBuf,
    pub name: String,
    pub depth: usize,
    pub is_dir: bool,
    pub expanded: bool,
}

#[derive(Debug, Clone)]
pub struct FileTree {
    pub root: PathBuf,
    pub expanded_dirs: HashSet<PathBuf>,
    pub entries: Vec<FileEntry>,
    pub scroll_y: f32,
}

const IGNORED_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    "__pycache__",
    ".venv",
    "dist",
    "build",
    "cmake-build-debug",
    "cmake-build-release",
    "CMakeFiles",
    "out",
    ".cache",
    ".next",
    ".nuxt",
    ".turbo",
    ".svelte-kit",
    "coverage",
    ".mypy_cache",
    ".pytest_cache",
    ".ruff_cache",
];

impl FileTree {
    pub fn new(root: PathBuf) -> Self {
        let mut expanded = HashSet::new();
        expanded.insert(root.clone());
        let mut tree = Self {
            root,
            expanded_dirs: expanded,
            entries: Vec::new(),
            scroll_y: 0.0,
        };
        tree.refresh();
        tree
    }

    pub fn root_name(&self) -> String {
        self.root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("WORKSPACE")
            .to_uppercase()
    }

    pub fn refresh(&mut self) {
        self.entries.clear();
        self.walk_dir(&self.root.clone(), 0);
    }

    fn walk_dir(&mut self, dir: &Path, depth: usize) {
        let Ok(read_dir) = fs::read_dir(dir) else {
            return;
        };

        let mut dirs = Vec::new();
        let mut files = Vec::new();

        for item in read_dir.flatten() {
            let path = item.path();
            let name = item.file_name().to_string_lossy().to_string();
            let is_dir = path.is_dir();

            if is_dir && IGNORED_DIRS.contains(&name.as_str()) {
                continue;
            }
            if is_dir {
                dirs.push((name, path));
            } else {
                files.push((name, path));
            }
        }

        dirs.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
        files.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));

        for (name, path) in dirs {
            let expanded = self.expanded_dirs.contains(&path);
            self.entries.push(FileEntry {
                path: path.clone(),
                name,
                depth,
                is_dir: true,
                expanded,
            });
            if expanded && depth < 8 {
                self.walk_dir(&path, depth + 1);
            }
        }

        for (name, path) in files {
            self.entries.push(FileEntry {
                path,
                name,
                depth,
                is_dir: false,
                expanded: false,
            });
        }
    }

    pub fn toggle_dir(&mut self, path: &Path) {
        if self.expanded_dirs.contains(path) {
            self.expanded_dirs.remove(path);
        } else {
            self.expanded_dirs.insert(path.to_path_buf());
        }
        self.refresh();
    }

    /// Collects all files in the workspace recursively for Ctrl+P Quick Open.
    pub fn all_files(&self) -> Vec<(String, PathBuf)> {
        let mut out = Vec::new();
        self.collect_files(&self.root, 0, &mut out);
        out.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
        out
    }

    fn collect_files(&self, dir: &Path, depth: usize, out: &mut Vec<(String, PathBuf)>) {
        if depth > 8 || out.len() >= 2000 {
            return;
        }
        let Ok(read_dir) = fs::read_dir(dir) else {
            return;
        };
        for item in read_dir.flatten() {
            let path = item.path();
            let name = item.file_name().to_string_lossy().to_string();
            if path.is_dir() {
                if IGNORED_DIRS.contains(&name.as_str()) {
                    continue;
                }
                self.collect_files(&path, depth + 1, out);
            } else {
                let rel = path
                    .strip_prefix(&self.root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .to_string();
                out.push((rel, path));
            }
        }
    }

    pub fn create_file_in(&mut self, base_dir: &Path, rel_path: &str) -> Result<PathBuf, String> {
        let trimmed = rel_path.trim().trim_start_matches('/');
        if trimmed.is_empty() {
            return Err("Empty file name".to_string());
        }
        let full = base_dir.join(trimmed);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            self.expanded_dirs.insert(parent.to_path_buf());
        }
        if !full.exists() {
            fs::write(&full, "").map_err(|e| e.to_string())?;
        }
        self.refresh();
        Ok(full)
    }

    pub fn create_dir_in(&mut self, base_dir: &Path, rel_path: &str) -> Result<PathBuf, String> {
        let trimmed = rel_path.trim().trim_start_matches('/');
        if trimmed.is_empty() {
            return Err("Empty folder name".to_string());
        }
        let full = base_dir.join(trimmed);
        fs::create_dir_all(&full).map_err(|e| e.to_string())?;
        self.expanded_dirs.insert(base_dir.to_path_buf());
        self.expanded_dirs.insert(full.clone());
        self.refresh();
        Ok(full)
    }

    pub fn move_entry(&mut self, src: &Path, target_dir: &Path) -> Result<PathBuf, String> {
        if !src.exists() {
            return Err("Source does not exist".to_string());
        }
        if !target_dir.is_dir() {
            return Err("Target is not a directory".to_string());
        }
        if src == target_dir || target_dir.starts_with(src) {
            return Err("Cannot move a folder into itself".to_string());
        }
        let Some(file_name) = src.file_name() else {
            return Err("Invalid source name".to_string());
        };
        let dest = target_dir.join(file_name);
        if dest == src {
            return Ok(dest);
        }
        if dest.exists() {
            return Err(format!("Target already exists: {}", dest.display()));
        }
        fs::rename(src, &dest).map_err(|e| e.to_string())?;
        if self.expanded_dirs.remove(src) {
            self.expanded_dirs.insert(dest.clone());
        }
        self.expanded_dirs.insert(target_dir.to_path_buf());
        self.refresh();
        Ok(dest)
    }

    pub fn rename_entry(&mut self, src: &Path, new_name: &str) -> Result<PathBuf, String> {
        let trimmed = new_name.trim();
        if trimmed.is_empty() || trimmed.contains('/') || trimmed.contains('\\') {
            return Err("Invalid new name".to_string());
        }
        let Some(parent) = src.parent() else {
            return Err("Cannot rename root".to_string());
        };
        let dest = parent.join(trimmed);
        if dest == src {
            return Ok(dest);
        }
        if dest.exists() {
            return Err(format!("Already exists: {trimmed}"));
        }
        fs::rename(src, &dest).map_err(|e| e.to_string())?;
        if self.expanded_dirs.remove(src) {
            self.expanded_dirs.insert(dest.clone());
        }
        self.refresh();
        Ok(dest)
    }

    pub fn delete_entry(&mut self, target: &Path) -> Result<(), String> {
        if target == self.root {
            return Err("Cannot delete workspace root".to_string());
        }
        if target.is_dir() {
            fs::remove_dir_all(target).map_err(|e| e.to_string())?;
            self.expanded_dirs.remove(target);
        } else if target.exists() {
            fs::remove_file(target).map_err(|e| e.to_string())?;
        }
        self.refresh();
        Ok(())
    }
}
