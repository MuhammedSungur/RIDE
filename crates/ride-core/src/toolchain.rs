use serde::{Deserialize, Serialize};
use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ToolKind {
    Lsp,
    Dap,
    Formatter,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolStatus {
    Installed(PathBuf),
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolSpec {
    pub id: String,
    pub name: String,
    pub kind: ToolKind,
    pub languages: Vec<String>,
    pub binary_name: String,
    pub install_command: String,
    pub description: String,
}

#[derive(Debug, Clone)]
pub struct ToolchainManager {
    specs: Vec<ToolSpec>,
}

impl Default for ToolchainManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolchainManager {
    pub fn new() -> Self {
        Self {
            specs: Self::builtin_catalog(),
        }
    }

    fn builtin_catalog() -> Vec<ToolSpec> {
        vec![
            ToolSpec {
                id: "rust-analyzer".to_string(),
                name: "rust-analyzer".to_string(),
                kind: ToolKind::Lsp,
                languages: vec!["rust".to_string()],
                binary_name: "rust-analyzer".to_string(),
                install_command: "rustup component add rust-analyzer".to_string(),
                description: "Official Rust Language Server providing completions, diagnostics, and refactoring.".to_string(),
            },
            ToolSpec {
                id: "pyright-langserver".to_string(),
                name: "Pyright Language Server".to_string(),
                kind: ToolKind::Lsp,
                languages: vec!["python".to_string()],
                binary_name: "pyright-langserver".to_string(),
                install_command: "npm install -g pyright".to_string(),
                description: "Fast static type checker and LSP server for Python.".to_string(),
            },
            ToolSpec {
                id: "typescript-language-server".to_string(),
                name: "TypeScript Language Server".to_string(),
                kind: ToolKind::Lsp,
                languages: vec!["typescript".to_string(), "javascript".to_string()],
                binary_name: "typescript-language-server".to_string(),
                install_command: "npm install -g typescript-language-server typescript".to_string(),
                description: "Language server for TypeScript and JavaScript.".to_string(),
            },
            ToolSpec {
                id: "clangd".to_string(),
                name: "clangd".to_string(),
                kind: ToolKind::Lsp,
                languages: vec!["c".to_string(), "cpp".to_string()],
                binary_name: "clangd".to_string(),
                install_command: "command -v apt-get >/dev/null && sudo apt-get install -y clangd || brew install llvm".to_string(),
                description: "LLVM-based C and C++ language server.".to_string(),
            },
            ToolSpec {
                id: "gopls".to_string(),
                name: "gopls".to_string(),
                kind: ToolKind::Lsp,
                languages: vec!["go".to_string()],
                binary_name: "gopls".to_string(),
                install_command: "go install golang.org/x/tools/gopls@latest".to_string(),
                description: "Official Go language server.".to_string(),
            },
            ToolSpec {
                id: "codelldb".to_string(),
                name: "CodeLLDB".to_string(),
                kind: ToolKind::Dap,
                languages: vec!["rust".to_string(), "c".to_string(), "cpp".to_string()],
                binary_name: "codelldb".to_string(),
                install_command: "mkdir -p \"$HOME/.local/share/ride/bin\" && echo \"Download codelldb adapter into $HOME/.local/share/ride/bin\"".to_string(),
                description: "LLDB-based Debug Adapter Protocol server for Rust, C, and C++.".to_string(),
            },
            ToolSpec {
                id: "debugpy".to_string(),
                name: "debugpy".to_string(),
                kind: ToolKind::Dap,
                languages: vec!["python".to_string()],
                binary_name: "debugpy".to_string(),
                install_command: "python3 -m pip install --user debugpy".to_string(),
                description: "Python Debug Adapter Protocol server.".to_string(),
            },
        ]
    }

    pub fn catalog(&self) -> &[ToolSpec] {
        &self.specs
    }

    pub fn get(&self, id: &str) -> Option<&ToolSpec> {
        self.specs.iter().find(|s| s.id == id)
    }

    /// Returns the ordered list of local binary search directories:
    /// `PATH`, `~/.cargo/bin`, `~/.local/bin`, `~/.local/share/ride/bin`.
    pub fn search_dirs() -> Vec<PathBuf> {
        let mut dirs_out = Vec::new();
        if let Some(path_var) = env::var_os("PATH") {
            for p in env::split_paths(&path_var) {
                if !p.as_os_str().is_empty() && !dirs_out.contains(&p) {
                    dirs_out.push(p);
                }
            }
        }
        if let Some(home) = dirs::home_dir() {
            for extra in [
                home.join(".cargo").join("bin"),
                home.join(".local").join("bin"),
                home.join(".local").join("share").join("ride").join("bin"),
            ] {
                if !dirs_out.contains(&extra) {
                    dirs_out.push(extra);
                }
            }
        }
        dirs_out
    }

    fn is_executable_file(path: &Path) -> bool {
        let Ok(meta) = std::fs::metadata(path) else {
            return false;
        };
        if !meta.is_file() {
            return false;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            meta.permissions().mode() & 0o111 != 0
        }
        #[cfg(not(unix))]
        {
            true
        }
    }

    /// Resolves a binary locally across `PATH`, `~/.cargo/bin`, `~/.local/bin`,
    /// and `~/.local/share/ride/bin` without making any network calls.
    pub fn resolve_binary(binary_name: &str) -> Option<PathBuf> {
        let name = binary_name.trim();
        if name.is_empty() {
            return None;
        }
        let direct = Path::new(name);
        if (name.contains('/') || name.contains('\\')) && Self::is_executable_file(direct) {
            return Some(direct.to_path_buf());
        }

        let candidates: Vec<String> = {
            #[cfg(windows)]
            {
                vec![
                    name.to_string(),
                    format!("{name}.exe"),
                    format!("{name}.cmd"),
                    format!("{name}.bat"),
                ]
            }
            #[cfg(not(windows))]
            {
                vec![name.to_string()]
            }
        };

        for dir in Self::search_dirs() {
            for cand in &candidates {
                let full = dir.join(cand);
                if Self::is_executable_file(&full) {
                    return Some(full);
                }
            }
        }
        None
    }

    /// Detects the local installation status of every tool in the catalog.
    /// Never performs network calls.
    pub fn detect_all(&self) -> Vec<(&ToolSpec, ToolStatus)> {
        self.specs
            .iter()
            .map(|spec| {
                let status = match Self::resolve_binary(&spec.binary_name) {
                    Some(path) => ToolStatus::Installed(path),
                    None => ToolStatus::Missing,
                };
                (spec, status)
            })
            .collect()
    }

    /// Runs the configured install command for `id` via `sh -c` and returns combined output.
    pub fn install_tool(&self, id: &str) -> Result<String, String> {
        let Some(spec) = self.get(id) else {
            return Err(format!("Unknown toolchain tool: {id}"));
        };

        let output = {
            #[cfg(windows)]
            {
                Command::new("cmd")
                    .args(["/C", &spec.install_command])
                    .output()
            }
            #[cfg(not(windows))]
            {
                Command::new("sh")
                    .args(["-c", &spec.install_command])
                    .output()
            }
        }
        .map_err(|e| format!("Failed to execute installer for '{}': {e}", spec.id))?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let mut combined = String::new();
        if !stdout.trim().is_empty() {
            combined.push_str(stdout.trim());
        }
        if !stderr.trim().is_empty() {
            if !combined.is_empty() {
                combined.push('\n');
            }
            combined.push_str(stderr.trim());
        }

        if output.status.success() {
            Ok(combined)
        } else {
            let code = output.status.code().unwrap_or(-1);
            Err(format!(
                "Installer for '{}' exited with code {}: {}",
                spec.id, code, combined
            ))
        }
    }
}
