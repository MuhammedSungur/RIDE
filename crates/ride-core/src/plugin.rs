use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

pub const PLUGIN_MANIFEST_FILE: &str = "ride-plugin.toml";

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginCommand {
    pub id: String,
    pub title: String,
    pub executable: String,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginKeybinding {
    pub key: String,
    pub command: String,
    #[serde(default)]
    pub when: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginLspServer {
    pub language: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub root_markers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginTheme {
    pub name: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginLanguage {
    pub name: String,
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub comment_prefix: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub commands: Vec<PluginCommand>,
    #[serde(default)]
    pub keybindings: Vec<PluginKeybinding>,
    #[serde(default)]
    pub lsp_servers: Vec<PluginLspServer>,
    #[serde(default)]
    pub themes: Vec<PluginTheme>,
    #[serde(default)]
    pub languages: Vec<PluginLanguage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginRegistryEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub source_path: Option<String>,
    #[serde(default)]
    pub repo_url: Option<String>,
    #[serde(default)]
    pub min_ride_version: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginRegistry {
    #[serde(default)]
    pub plugins: Vec<PluginRegistryEntry>,
}

impl PluginRegistry {
    /// Loads a plugin registry JSON file from disk.
    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("Failed to read plugin registry {}: {e}", path.display()))?;
        serde_json::from_str(&raw)
            .map_err(|e| format!("Failed to parse plugin registry {}: {e}", path.display()))
    }

    /// Loads the bundled plugin registry at `<workspace_root>/plugins/registry.json`.
    pub fn load_bundled(workspace_root: &Path) -> Result<Self, String> {
        let registry_path = workspace_root.join("plugins").join("registry.json");
        Self::load_from_file(&registry_path)
    }

    /// Searches registry entries by case-insensitive substring across id, name, description, author, and tags.
    pub fn search(&self, query: &str) -> Vec<&PluginRegistryEntry> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return self.plugins.iter().collect();
        }
        self.plugins
            .iter()
            .filter(|entry| {
                entry.id.to_lowercase().contains(&needle)
                    || entry.name.to_lowercase().contains(&needle)
                    || entry.description.to_lowercase().contains(&needle)
                    || entry.author.to_lowercase().contains(&needle)
                    || entry
                        .tags
                        .iter()
                        .any(|tag| tag.to_lowercase().contains(&needle))
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedPlugin {
    pub manifest: PluginManifest,
    pub root_dir: PathBuf,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommandOutput {
    pub stdout: String,
    pub stderr: String,
    pub json: Option<Value>,
    pub exit_code: i32,
}

#[derive(Debug, Default)]
pub struct PluginManager {
    plugins: Vec<LoadedPlugin>,
    scan_dirs: Vec<PathBuf>,
}

fn validate_plugin_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.contains("..")
        || id.contains('/')
        || id.contains('\\')
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        return Err(format!(
            "Invalid plugin id '{id}': must be non-empty ASCII alphanumeric, '-', '_', or '.'"
        ));
    }
    Ok(())
}

fn load_manifest_from_dir(dir: &Path) -> Result<PluginManifest, String> {
    let manifest_path = dir.join(PLUGIN_MANIFEST_FILE);
    if !manifest_path.is_file() {
        return Err(format!(
            "Missing {} in {}",
            PLUGIN_MANIFEST_FILE,
            dir.display()
        ));
    }
    let raw = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("Failed to read {}: {e}", manifest_path.display()))?;
    let manifest: PluginManifest = toml::from_str(&raw)
        .map_err(|e| format!("Failed to parse {}: {e}", manifest_path.display()))?;
    validate_plugin_id(&manifest.id)?;
    Ok(manifest)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst)
        .map_err(|e| format!("Failed to create directory {}: {e}", dst.display()))?;
    let entries = fs::read_dir(src)
        .map_err(|e| format!("Failed to read directory {}: {e}", src.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("Failed to read dir entry: {e}"))?;
        let src_path = entry.path();
        let file_name = entry.file_name();
        if file_name == ".git" {
            continue;
        }
        let dst_path = dst.join(file_name);
        let file_type = entry
            .file_type()
            .map_err(|e| format!("Failed to inspect {}: {e}", src_path.display()))?;
        if file_type.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else if file_type.is_file() {
            fs::copy(&src_path, &dst_path).map_err(|e| {
                format!(
                    "Failed to copy {} to {}: {e}",
                    src_path.display(),
                    dst_path.display()
                )
            })?;
            #[cfg(unix)]
            {
                if let Ok(meta) = fs::metadata(&src_path) {
                    let _ = fs::set_permissions(&dst_path, meta.permissions());
                }
            }
        }
    }
    Ok(())
}

impl PluginManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the default global plugin directory (`~/.config/ride/plugins`).
    pub fn global_plugins_dir() -> Option<PathBuf> {
        dirs::config_dir()
            .or_else(|| dirs::home_dir().map(|h| h.join(".config")))
            .map(|d| d.join("ride").join("plugins"))
    }

    /// Discovers plugins from `~/.config/ride/plugins/` and `<workspace>/.ride/plugins/`.
    /// Workspace plugins override global plugins with the same `id`.
    /// Returns any non-fatal discovery/parse warnings.
    pub fn discover(&mut self, workspace_root: Option<&Path>) -> Vec<String> {
        let mut dirs_to_scan = Vec::new();
        if let Some(global) = Self::global_plugins_dir() {
            dirs_to_scan.push(global);
        }
        if let Some(ws) = workspace_root {
            dirs_to_scan.push(ws.join(".ride").join("plugins"));
        }
        self.discover_in_dirs(&dirs_to_scan)
    }

    /// Discovers plugins from an explicit ordered list of plugin root directories.
    /// Later directories override earlier ones when plugin `id`s match.
    pub fn discover_in_dirs(&mut self, dirs: &[PathBuf]) -> Vec<String> {
        self.scan_dirs = dirs.to_vec();
        self.plugins.clear();
        let mut warnings = Vec::new();

        for dir in dirs {
            if !dir.is_dir() {
                continue;
            }
            let Ok(entries) = fs::read_dir(dir) else {
                continue;
            };
            let mut subdirs: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            subdirs.sort();

            for plugin_dir in subdirs {
                let manifest_path = plugin_dir.join(PLUGIN_MANIFEST_FILE);
                if !manifest_path.is_file() {
                    continue;
                }
                match fs::read_to_string(&manifest_path) {
                    Ok(raw) => match toml::from_str::<PluginManifest>(&raw) {
                        Ok(manifest) => {
                            let enabled = manifest.enabled;
                            let loaded = LoadedPlugin {
                                manifest,
                                root_dir: plugin_dir,
                                enabled,
                            };
                            if let Some(existing) = self
                                .plugins
                                .iter_mut()
                                .find(|p| p.manifest.id == loaded.manifest.id)
                            {
                                *existing = loaded;
                            } else {
                                self.plugins.push(loaded);
                            }
                        }
                        Err(e) => warnings.push(format!(
                            "Failed to parse {}: {e}",
                            manifest_path.display()
                        )),
                    },
                    Err(e) => warnings.push(format!(
                        "Failed to read {}: {e}",
                        manifest_path.display()
                    )),
                }
            }
        }

        warnings
    }

    fn reload_with_dir(&mut self, extra_dir: Option<&Path>) {
        if let Some(dir) = extra_dir {
            let dir_buf = dir.to_path_buf();
            if !self.scan_dirs.contains(&dir_buf) {
                self.scan_dirs.push(dir_buf);
            }
        }
        if !self.scan_dirs.is_empty() {
            let dirs = self.scan_dirs.clone();
            let _ = self.discover_in_dirs(&dirs);
        }
    }

    /// Installs a plugin by copying `src_dir` into `target_plugins_dir/<plugin_id>`,
    /// validating `ride-plugin.toml`, and reloading plugins.
    pub fn install_from_path(
        &mut self,
        src_dir: &Path,
        target_plugins_dir: &Path,
    ) -> Result<LoadedPlugin, String> {
        if !src_dir.is_dir() {
            return Err(format!(
                "Plugin source directory does not exist: {}",
                src_dir.display()
            ));
        }
        let manifest = load_manifest_from_dir(src_dir)?;
        fs::create_dir_all(target_plugins_dir).map_err(|e| {
            format!(
                "Failed to create plugins directory {}: {e}",
                target_plugins_dir.display()
            )
        })?;

        let dest_dir = target_plugins_dir.join(&manifest.id);
        let same_dir = fs::canonicalize(src_dir)
            .ok()
            .zip(fs::canonicalize(&dest_dir).ok())
            .is_some_and(|(a, b)| a == b);

        if !same_dir {
            if dest_dir.exists() {
                fs::remove_dir_all(&dest_dir).map_err(|e| {
                    format!(
                        "Failed to replace existing plugin directory {}: {e}",
                        dest_dir.display()
                    )
                })?;
            }
            copy_dir_recursive(src_dir, &dest_dir)?;
        }

        let validated = load_manifest_from_dir(&dest_dir)?;
        self.reload_with_dir(Some(target_plugins_dir));
        Ok(self
            .get(&validated.id)
            .cloned()
            .unwrap_or(LoadedPlugin {
                enabled: validated.enabled,
                manifest: validated,
                root_dir: dest_dir,
            }))
    }

    /// Installs a plugin by cloning `repo_url` (`git clone --depth 1`) into `target_plugins_dir`,
    /// validating `ride-plugin.toml`, and reloading plugins.
    pub fn install_from_git(
        &mut self,
        repo_url: &str,
        target_plugins_dir: &Path,
    ) -> Result<LoadedPlugin, String> {
        let url = repo_url.trim();
        if url.is_empty() || url.starts_with('-') {
            return Err(format!("Invalid git repository URL: '{repo_url}'"));
        }
        fs::create_dir_all(target_plugins_dir).map_err(|e| {
            format!(
                "Failed to create plugins directory {}: {e}",
                target_plugins_dir.display()
            )
        })?;

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let staging_dir = target_plugins_dir.join(format!(".ride-clone-{}-{nonce}", std::process::id()));

        let output = Command::new("git")
            .args(["clone", "--depth", "1", "--", url])
            .arg(&staging_dir)
            .output()
            .map_err(|e| format!("Failed to run git clone: {e}"))?;

        if !output.status.success() {
            let _ = fs::remove_dir_all(&staging_dir);
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("git clone failed: {}", stderr.trim()));
        }

        let manifest = match load_manifest_from_dir(&staging_dir) {
            Ok(m) => m,
            Err(e) => {
                let _ = fs::remove_dir_all(&staging_dir);
                return Err(e);
            }
        };

        let dest_dir = target_plugins_dir.join(&manifest.id);
        if dest_dir.exists() {
            if let Err(e) = fs::remove_dir_all(&dest_dir) {
                let _ = fs::remove_dir_all(&staging_dir);
                return Err(format!(
                    "Failed to replace existing plugin directory {}: {e}",
                    dest_dir.display()
                ));
            }
        }
        if let Err(e) = fs::rename(&staging_dir, &dest_dir) {
            let _ = fs::remove_dir_all(&staging_dir);
            return Err(format!(
                "Failed to move cloned plugin into {}: {e}",
                dest_dir.display()
            ));
        }

        self.reload_with_dir(Some(target_plugins_dir));
        Ok(self
            .get(&manifest.id)
            .cloned()
            .unwrap_or(LoadedPlugin {
                enabled: manifest.enabled,
                manifest,
                root_dir: dest_dir,
            }))
    }

    /// Safely uninstalls an installed plugin by ID (removing its directory and reloading).
    pub fn uninstall(&mut self, id: &str) -> Result<(), String> {
        validate_plugin_id(id)?;
        let Some(plugin) = self.plugins.iter().find(|p| p.manifest.id == id).cloned() else {
            return Err(format!("Plugin not installed: {id}"));
        };
        let manifest_path = plugin.root_dir.join(PLUGIN_MANIFEST_FILE);
        if !manifest_path.is_file() {
            return Err(format!(
                "Refusing to remove {}: missing {}",
                plugin.root_dir.display(),
                PLUGIN_MANIFEST_FILE
            ));
        }
        fs::remove_dir_all(&plugin.root_dir).map_err(|e| {
            format!(
                "Failed to remove plugin directory {}: {e}",
                plugin.root_dir.display()
            )
        })?;
        if !self.scan_dirs.is_empty() {
            let dirs = self.scan_dirs.clone();
            let _ = self.discover_in_dirs(&dirs);
        } else {
            self.plugins.retain(|p| p.manifest.id != id);
        }
        Ok(())
    }

    /// Scaffolds a new working starter plugin under `<target_dir>/<id>` with `ride-plugin.toml`
    /// and an executable `run.sh` script.
    pub fn scaffold_plugin(target_dir: &Path, id: &str, name: &str) -> Result<PathBuf, String> {
        validate_plugin_id(id)?;
        if name.trim().is_empty() {
            return Err("Plugin name must not be empty".to_string());
        }
        let plugin_dir = target_dir.join(id);
        fs::create_dir_all(&plugin_dir).map_err(|e| {
            format!(
                "Failed to create plugin directory {}: {e}",
                plugin_dir.display()
            )
        })?;

        let manifest = PluginManifest {
            id: id.to_string(),
            name: name.to_string(),
            version: "0.1.0".to_string(),
            description: format!("Starter RIDE plugin: {name}"),
            enabled: true,
            commands: vec![PluginCommand {
                id: format!("{id}.hello"),
                title: format!("{name}: Hello"),
                executable: "./run.sh".to_string(),
                args: Vec::new(),
            }],
            keybindings: Vec::new(),
            lsp_servers: Vec::new(),
            themes: Vec::new(),
            languages: Vec::new(),
        };

        let toml_text = toml::to_string_pretty(&manifest)
            .map_err(|e| format!("Failed to serialize starter manifest: {e}"))?;
        fs::write(plugin_dir.join(PLUGIN_MANIFEST_FILE), toml_text)
            .map_err(|e| format!("Failed to write {}: {e}", PLUGIN_MANIFEST_FILE))?;

        let escaped_name = name.replace('\\', "\\\\").replace('"', "\\\"");
        let script = format!(
            "#!/usr/bin/env sh\nset -eu\nprintf '{{\"ok\":true,\"plugin\":\"{id}\",\"message\":\"Hello from {escaped_name}!\"}}\\n'\n"
        );
        let script_path = plugin_dir.join("run.sh");
        fs::write(&script_path, script)
            .map_err(|e| format!("Failed to write {}: {e}", script_path.display()))?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&script_path)
                .map_err(|e| format!("Failed to stat {}: {e}", script_path.display()))?
                .permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&script_path, perms)
                .map_err(|e| format!("Failed to chmod {}: {e}", script_path.display()))?;
        }

        Ok(plugin_dir)
    }

    pub fn list(&self) -> &[LoadedPlugin] {
        &self.plugins
    }

    pub fn get(&self, id: &str) -> Option<&LoadedPlugin> {
        self.plugins.iter().find(|p| p.manifest.id == id)
    }

    pub fn enable(&mut self, id: &str) -> bool {
        if let Some(p) = self.plugins.iter_mut().find(|p| p.manifest.id == id) {
            p.enabled = true;
            true
        } else {
            false
        }
    }

    pub fn disable(&mut self, id: &str) -> bool {
        if let Some(p) = self.plugins.iter_mut().find(|p| p.manifest.id == id) {
            p.enabled = false;
            true
        } else {
            false
        }
    }

    /// Returns all custom commands from currently enabled plugins.
    pub fn custom_commands(&self) -> Vec<(&LoadedPlugin, &PluginCommand)> {
        self.plugins
            .iter()
            .filter(|p| p.enabled)
            .flat_map(|p| p.manifest.commands.iter().map(move |c| (p, c)))
            .collect()
    }

    /// Returns all custom keybindings from currently enabled plugins.
    pub fn keybindings(&self) -> Vec<&PluginKeybinding> {
        self.plugins
            .iter()
            .filter(|p| p.enabled)
            .flat_map(|p| p.manifest.keybindings.iter())
            .collect()
    }

    /// Returns all custom LSP server registrations from currently enabled plugins.
    pub fn lsp_overrides(&self) -> Vec<&PluginLspServer> {
        self.plugins
            .iter()
            .filter(|p| p.enabled)
            .flat_map(|p| p.manifest.lsp_servers.iter())
            .collect()
    }

    /// Returns `(theme_name, resolved_path)` for all themes declared by enabled plugins.
    pub fn theme_files(&self) -> Vec<(String, PathBuf)> {
        self.plugins
            .iter()
            .filter(|p| p.enabled)
            .flat_map(|p| {
                p.manifest
                    .themes
                    .iter()
                    .map(|t| (t.name.clone(), p.root_dir.join(&t.path)))
            })
            .collect()
    }

    /// Returns all custom language associations declared by enabled plugins.
    pub fn language_associations(&self) -> Vec<&PluginLanguage> {
        self.plugins
            .iter()
            .filter(|p| p.enabled)
            .flat_map(|p| p.manifest.languages.iter())
            .collect()
    }

    /// Executes a plugin command by ID, passing `context_json` on stdin and capturing stdout/stderr.
    pub fn execute_command(
        &self,
        command_id: &str,
        context_json: &Value,
    ) -> Result<CommandOutput, String> {
        let Some((plugin, cmd_def)) = self
            .custom_commands()
            .into_iter()
            .find(|(_, c)| c.id == command_id)
        else {
            return Err(format!("Plugin command not found or disabled: {command_id}"));
        };

        let exec_candidate = plugin.root_dir.join(&cmd_def.executable);
        let program = if (cmd_def.executable.starts_with('.')
            || cmd_def.executable.contains('/')
            || cmd_def.executable.contains('\\'))
            && exec_candidate.exists()
        {
            exec_candidate
        } else {
            PathBuf::from(&cmd_def.executable)
        };

        let mut child = Command::new(&program)
            .args(&cmd_def.args)
            .current_dir(&plugin.root_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                format!(
                    "Failed to spawn command '{}' ({}): {e}",
                    command_id,
                    program.display()
                )
            })?;

        if let Some(mut stdin) = child.stdin.take() {
            let payload = serde_json::to_string(context_json)
                .map_err(|e| format!("Failed to serialize command context: {e}"))?;
            let _ = stdin.write_all(payload.as_bytes());
        }

        let output = child
            .wait_with_output()
            .map_err(|e| format!("Failed waiting for command '{command_id}': {e}"))?;

        let exit_code = output.status.code().unwrap_or(-1);
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        let json = serde_json::from_str::<Value>(stdout.trim()).ok();

        if !output.status.success() {
            return Err(format!(
                "Command '{}' exited with code {}: {}",
                command_id,
                exit_code,
                stderr.trim()
            ));
        }

        Ok(CommandOutput {
            stdout,
            stderr,
            json,
            exit_code,
        })
    }
}
