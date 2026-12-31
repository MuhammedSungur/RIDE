#![allow(dead_code)]

use ride_core::{
    blame_line, checkout_branch, commit as git_commit, diff_file, discard_file, file_line_diffs,
    list_branches, replace_in_workspace, search_workspace_with_options, stage_all, stage_file,
    unstage_file, BlameInfo, BreakpointManager, CommandOutput, DapClient, DapEvent, Language,
    LineDiffKind, LoadedPlugin, PluginManager, PluginRegistry, PluginRegistryEntry, ReplaceReport,
    SearchOptions, StackFrame, ToolSpec, ToolStatus, ToolchainManager, Variable, WorkspaceMatch,
};
use ride_lsp::{
    CodeAction, DocumentSymbol, InlayHint, LspPosition, LspRange, SignatureHelp,
    SymbolKind as LspSymbolKind, WorkspaceSymbol,
};
pub use ride_lsp::Location as LspLocation;
use ride_syntax::{extract_symbols, SymbolKind as SyntaxSymbolKind, SyntaxSymbol};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

// ---------------------------------------------------------------------------
// Git Panel State
// ---------------------------------------------------------------------------

/// UI state and git operations for the Source Control panel, gutter diff markers,
/// and inline blame display.
#[derive(Debug, Clone, Default)]
pub struct GitPanelState {
    pub commit_message: String,
    pub commit_input_active: bool,
    pub branches: Vec<String>,
    pub selected_diff_path: Option<PathBuf>,
    pub selected_diff_text: String,
    pub gutter_diffs: HashMap<PathBuf, HashMap<usize, LineDiffKind>>,
    pub current_blame: Option<BlameInfo>,
    pub status_notice: Option<String>,
}

impl GitPanelState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn refresh_branches(&mut self, root: &Path) -> Result<&[String], String> {
        match list_branches(root) {
            Ok(branches) => {
                self.branches = branches;
                Ok(&self.branches)
            }
            Err(e) => {
                self.status_notice = Some(e.clone());
                Err(e)
            }
        }
    }

    pub fn refresh_gutter_diff(&mut self, root: &Path, path: &Path) {
        let diffs = file_line_diffs(root, path);
        self.gutter_diffs.insert(path.to_path_buf(), diffs);
    }

    pub fn refresh_blame(
        &mut self,
        root: &Path,
        path: &Path,
        line_1based: usize,
    ) -> Result<&BlameInfo, String> {
        match blame_line(root, path, line_1based) {
            Ok(info) => {
                self.current_blame = Some(info);
                Ok(self.current_blame.as_ref().expect("just set"))
            }
            Err(e) => {
                self.current_blame = None;
                self.status_notice = Some(e.clone());
                Err(e)
            }
        }
    }

    pub fn stage(&mut self, root: &Path, path: &Path) -> Result<(), String> {
        match stage_file(root, path) {
            Ok(()) => {
                self.status_notice = Some(format!("Staged {}", path.display()));
                Ok(())
            }
            Err(e) => {
                self.status_notice = Some(e.clone());
                Err(e)
            }
        }
    }

    pub fn unstage(&mut self, root: &Path, path: &Path) -> Result<(), String> {
        match unstage_file(root, path) {
            Ok(()) => {
                self.status_notice = Some(format!("Unstaged {}", path.display()));
                Ok(())
            }
            Err(e) => {
                self.status_notice = Some(e.clone());
                Err(e)
            }
        }
    }

    pub fn stage_all(&mut self, root: &Path) -> Result<(), String> {
        match stage_all(root) {
            Ok(()) => {
                self.status_notice = Some("Staged all changes".to_string());
                Ok(())
            }
            Err(e) => {
                self.status_notice = Some(e.clone());
                Err(e)
            }
        }
    }

    pub fn commit(&mut self, root: &Path) -> Result<String, String> {
        match git_commit(root, &self.commit_message) {
            Ok(summary) => {
                self.commit_message.clear();
                self.commit_input_active = false;
                let first_line = summary.lines().next().unwrap_or("Committed").to_string();
                self.status_notice = Some(first_line);
                Ok(summary)
            }
            Err(e) => {
                self.status_notice = Some(e.clone());
                Err(e)
            }
        }
    }

    pub fn discard(&mut self, root: &Path, path: &Path) -> Result<(), String> {
        match discard_file(root, path) {
            Ok(()) => {
                self.gutter_diffs.remove(path);
                if self.selected_diff_path.as_deref() == Some(path) {
                    self.selected_diff_text.clear();
                }
                self.status_notice = Some(format!("Discarded {}", path.display()));
                Ok(())
            }
            Err(e) => {
                self.status_notice = Some(e.clone());
                Err(e)
            }
        }
    }

    pub fn checkout(&mut self, root: &Path, branch: &str) -> Result<(), String> {
        match checkout_branch(root, branch) {
            Ok(()) => {
                let _ = self.refresh_branches(root);
                self.status_notice = Some(format!("Switched to branch {branch}"));
                Ok(())
            }
            Err(e) => {
                self.status_notice = Some(e.clone());
                Err(e)
            }
        }
    }

    pub fn load_diff(&mut self, root: &Path, path: &Path, staged: bool) -> Result<&str, String> {
        let rel = path.strip_prefix(root).unwrap_or(path);
        let rel_str = rel.to_string_lossy();
        match diff_file(root, &rel_str, staged) {
            Ok(text) => {
                self.selected_diff_path = Some(path.to_path_buf());
                self.selected_diff_text = text;
                Ok(&self.selected_diff_text)
            }
            Err(e) => {
                self.status_notice = Some(e.clone());
                Err(e)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Search & Replace Panel State
// ---------------------------------------------------------------------------

/// UI state for Workspace Search & Replace.
#[derive(Debug, Clone, Default)]
pub struct SearchPanelState {
    pub query: String,
    pub replacement: String,
    pub replace_mode: bool,
    pub options: SearchOptions,
    pub results: Vec<WorkspaceMatch>,
    pub last_replace_report: Option<ReplaceReport>,
    pub last_error: Option<String>,
}

impl SearchPanelState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn toggle_regex(&mut self) {
        self.options.regex = !self.options.regex;
    }

    pub fn toggle_case(&mut self) {
        self.options.case_sensitive = !self.options.case_sensitive;
    }

    pub fn toggle_whole_word(&mut self) {
        self.options.whole_word = !self.options.whole_word;
    }

    pub fn run_search(&mut self, root: &Path) -> Result<&[WorkspaceMatch], String> {
        match search_workspace_with_options(root, &self.query, &self.options) {
            Ok(matches) => {
                self.results = matches;
                self.last_error = None;
                Ok(&self.results)
            }
            Err(e) => {
                self.results.clear();
                self.last_error = Some(e.clone());
                Err(e)
            }
        }
    }

    pub fn preview_replace(&mut self, root: &Path) -> Result<&ReplaceReport, String> {
        match replace_in_workspace(root, &self.query, &self.replacement, &self.options, true) {
            Ok(report) => {
                self.last_replace_report = Some(report);
                self.last_error = None;
                Ok(self.last_replace_report.as_ref().expect("just set"))
            }
            Err(e) => {
                self.last_error = Some(e.clone());
                Err(e)
            }
        }
    }

    pub fn apply_replace(&mut self, root: &Path) -> Result<&ReplaceReport, String> {
        match replace_in_workspace(root, &self.query, &self.replacement, &self.options, false) {
            Ok(report) => {
                self.last_replace_report = Some(report);
                self.last_error = None;
                if !self.query.is_empty() {
                    let _ = self.run_search(root);
                }
                Ok(self.last_replace_report.as_ref().expect("just set"))
            }
            Err(e) => {
                self.last_error = Some(e.clone());
                Err(e)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Debug Panel State (DAP)
// ---------------------------------------------------------------------------

/// UI state and DAP session controller for the Debug panel.
pub struct DebugPanelState {
    pub breakpoints: BreakpointManager,
    pub client: Option<DapClient>,
    pub is_running: bool,
    pub is_paused: bool,
    pub current_thread_id: i64,
    pub stack_frames: Vec<StackFrame>,
    pub variables: Vec<Variable>,
    pub output_lines: Vec<String>,
    pub selected_frame_idx: usize,
}

impl Default for DebugPanelState {
    fn default() -> Self {
        Self::new()
    }
}

impl DebugPanelState {
    pub fn new() -> Self {
        Self {
            breakpoints: BreakpointManager::new(),
            client: None,
            is_running: false,
            is_paused: false,
            current_thread_id: 1,
            stack_frames: Vec::new(),
            variables: Vec::new(),
            output_lines: Vec::new(),
            selected_frame_idx: 0,
        }
    }

    /// Toggles a 1-based breakpoint at `(path, line)`. Returns `true` if added, `false` if removed.
    pub fn toggle_breakpoint(&mut self, path: &Path, line: usize) -> bool {
        let added = self.breakpoints.toggle(path, line);
        if self.is_running {
            if let Some(ref client) = self.client {
                let lines = self.breakpoints_in_file(path);
                let _ = client.set_breakpoints(path, &lines);
            }
        }
        added
    }

    /// Returns sorted 1-based breakpoint line numbers for `path`.
    pub fn breakpoints_in_file(&self, path: &Path) -> Vec<usize> {
        self.breakpoints
            .list_for_file(path)
            .into_iter()
            .map(|bp| bp.line)
            .collect()
    }

    /// Spawns a DAP adapter, initializes it, syncs existing breakpoints, and launches the target.
    pub fn launch_adapter(
        &mut self,
        program: &str,
        args: &[&str],
        launch_args: Value,
    ) -> Result<(), String> {
        self.stop();

        let client = DapClient::spawn(program, args, None)?;
        client.initialize(program)?;

        // Sync existing breakpoints grouped by file
        let mut by_file: BTreeMap<PathBuf, Vec<usize>> = BTreeMap::new();
        for (path, bp) in self.breakpoints.list_all() {
            by_file.entry(path).or_default().push(bp.line);
        }
        for (path, lines) in by_file {
            let _ = client.set_breakpoints(&path, &lines);
        }

        client.launch(launch_args)?;
        let _ = client.configuration_done();

        self.client = Some(client);
        self.is_running = true;
        self.is_paused = false;
        self.stack_frames.clear();
        self.variables.clear();
        self.output_lines.clear();
        self.selected_frame_idx = 0;
        Ok(())
    }

    /// Drains pending DAP events without blocking and updates panel state.
    pub fn poll_events(&mut self) -> Vec<DapEvent> {
        let events = match &self.client {
            Some(client) => client.poll_events(),
            None => return Vec::new(),
        };

        for ev in &events {
            match ev {
                DapEvent::Stopped {
                    reason,
                    thread_id,
                    description,
                    ..
                } => {
                    self.is_paused = true;
                    if let Some(tid) = thread_id {
                        self.current_thread_id = *tid;
                    }
                    let msg = match description {
                        Some(d) => format!("[stopped: {reason}] {d}"),
                        None => format!("[stopped: {reason}]"),
                    };
                    self.output_lines.push(msg);
                }
                DapEvent::Continued { thread_id, .. } => {
                    self.is_paused = false;
                    self.current_thread_id = *thread_id;
                    self.stack_frames.clear();
                    self.variables.clear();
                    self.selected_frame_idx = 0;
                }
                DapEvent::Output { output, .. } => {
                    for line in output.lines() {
                        self.output_lines.push(line.to_string());
                    }
                }
                DapEvent::Terminated { .. } => {
                    self.is_running = false;
                    self.is_paused = false;
                    self.stack_frames.clear();
                    self.variables.clear();
                    self.output_lines.push("[debug session terminated]".to_string());
                }
                DapEvent::Exited { exit_code } => {
                    self.is_running = false;
                    self.is_paused = false;
                    self.output_lines
                        .push(format!("[debuggee exited with code {exit_code}]"));
                }
                DapEvent::StackFrames { thread_id, frames } => {
                    self.current_thread_id = *thread_id;
                    self.stack_frames = frames.clone();
                    if self.selected_frame_idx >= self.stack_frames.len() {
                        self.selected_frame_idx = 0;
                    }
                }
                DapEvent::Variables { variables, .. } => {
                    self.variables = variables.clone();
                }
                DapEvent::Error(err) => {
                    self.output_lines.push(format!("[dap error] {err}"));
                }
                DapEvent::Thread { .. } | DapEvent::Breakpoint { .. } => {}
            }
        }

        events
    }

    pub fn continue_exec(&mut self) -> Result<(), String> {
        let client = self
            .client
            .as_ref()
            .ok_or_else(|| "No active debug session".to_string())?;
        client.continue_exec(self.current_thread_id)?;
        self.is_paused = false;
        Ok(())
    }

    pub fn step_over(&mut self) -> Result<(), String> {
        let client = self
            .client
            .as_ref()
            .ok_or_else(|| "No active debug session".to_string())?;
        client.next(self.current_thread_id)?;
        self.is_paused = false;
        Ok(())
    }

    pub fn step_in(&mut self) -> Result<(), String> {
        let client = self
            .client
            .as_ref()
            .ok_or_else(|| "No active debug session".to_string())?;
        client.step_in(self.current_thread_id)?;
        self.is_paused = false;
        Ok(())
    }

    pub fn step_out(&mut self) -> Result<(), String> {
        let client = self
            .client
            .as_ref()
            .ok_or_else(|| "No active debug session".to_string())?;
        client.step_out(self.current_thread_id)?;
        self.is_paused = false;
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Some(client) = self.client.take() {
            let _ = client.disconnect(true);
        }
        self.is_running = false;
        self.is_paused = false;
        self.stack_frames.clear();
        self.variables.clear();
        self.selected_frame_idx = 0;
    }
}

// ---------------------------------------------------------------------------
// LSP Panel State
// ---------------------------------------------------------------------------

/// Which LSP result list is currently shown in the bottom panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LspBottomView {
    References,
    Symbols,
    CodeActions,
}

/// UI state for LSP navigation, symbols, code actions, signature help, inlay hints, and rename.
#[derive(Debug, Clone, Default)]
pub struct LspPanelState {
    pub references: Vec<LspLocation>,
    pub document_symbols: Vec<DocumentSymbol>,
    pub workspace_symbols: Vec<WorkspaceSymbol>,
    pub code_actions: Vec<CodeAction>,
    pub signature_help: Option<SignatureHelp>,
    pub inlay_hints: HashMap<PathBuf, Vec<InlayHint>>,
    pub rename_active: bool,
    pub rename_input: String,
    pub rename_target_pos: Option<(PathBuf, usize, usize)>,
    pub active_panel: Option<LspBottomView>,
    pub selected_index: usize,
}

impl LspPanelState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_references(&mut self, references: Vec<LspLocation>) {
        self.references = references;
        self.selected_index = 0;
        self.active_panel = Some(LspBottomView::References);
    }

    pub fn set_document_symbols(&mut self, symbols: Vec<DocumentSymbol>) {
        self.document_symbols = symbols;
        self.selected_index = 0;
        self.active_panel = Some(LspBottomView::Symbols);
    }

    /// Populates `document_symbols` from Tree-sitter/lexer `SyntaxSymbol`s (fallback when LSP
    /// has no active server for the file).
    pub fn set_symbols_from_syntax(&mut self, symbols: &[SyntaxSymbol]) {
        let converted = symbols
            .iter()
            .map(|s| {
                let range = LspRange::new(
                    LspPosition::new(s.start_line, 0),
                    LspPosition::new(s.end_line, 0),
                );
                DocumentSymbol {
                    name: s.name.clone(),
                    detail: None,
                    kind: syntax_kind_to_lsp(s.kind),
                    range,
                    selection_range: range,
                    children: Vec::new(),
                }
            })
            .collect();
        self.set_document_symbols(converted);
    }

    /// Extracts symbols directly from source text via `ride_syntax::extract_symbols`.
    pub fn populate_symbols_from_source(&mut self, source: &str, lang: Language) {
        let extracted = extract_symbols(source, lang);
        self.set_symbols_from_syntax(&extracted);
    }

    pub fn set_workspace_symbols(&mut self, symbols: Vec<WorkspaceSymbol>) {
        self.workspace_symbols = symbols;
    }

    pub fn set_code_actions(&mut self, actions: Vec<CodeAction>) {
        self.code_actions = actions;
        self.selected_index = 0;
        self.active_panel = Some(LspBottomView::CodeActions);
    }

    pub fn set_signature_help(&mut self, help: Option<SignatureHelp>) {
        self.signature_help = help;
    }

    pub fn set_inlay_hints(&mut self, path: PathBuf, hints: Vec<InlayHint>) {
        self.inlay_hints.insert(path, hints);
    }

    pub fn inlay_hints_for(&self, path: &Path) -> &[InlayHint] {
        self.inlay_hints
            .get(path)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn begin_rename(
        &mut self,
        path: PathBuf,
        line: usize,
        col: usize,
        initial_name: impl Into<String>,
    ) {
        self.rename_active = true;
        self.rename_input = initial_name.into();
        self.rename_target_pos = Some((path, line, col));
    }

    pub fn cancel_rename(&mut self) {
        self.rename_active = false;
        self.rename_input.clear();
        self.rename_target_pos = None;
    }

    pub fn active_list_len(&self) -> usize {
        match self.active_panel {
            Some(LspBottomView::References) => self.references.len(),
            Some(LspBottomView::Symbols) => self.document_symbols.len(),
            Some(LspBottomView::CodeActions) => self.code_actions.len(),
            None => 0,
        }
    }

    pub fn select_next(&mut self) {
        let len = self.active_list_len();
        if len > 0 {
            self.selected_index = (self.selected_index + 1) % len;
        }
    }

    pub fn select_prev(&mut self) {
        let len = self.active_list_len();
        if len > 0 {
            self.selected_index = if self.selected_index == 0 {
                len - 1
            } else {
                self.selected_index - 1
            };
        }
    }

    pub fn clear_panel(&mut self) {
        self.active_panel = None;
        self.selected_index = 0;
    }

    pub fn clear_all(&mut self) {
        *self = Self::default();
    }
}

fn syntax_kind_to_lsp(kind: SyntaxSymbolKind) -> LspSymbolKind {
    match kind {
        SyntaxSymbolKind::Function => LspSymbolKind::Function,
        SyntaxSymbolKind::Method => LspSymbolKind::Method,
        SyntaxSymbolKind::Struct => LspSymbolKind::Struct,
        SyntaxSymbolKind::Enum => LspSymbolKind::Enum,
        SyntaxSymbolKind::Trait | SyntaxSymbolKind::Interface => LspSymbolKind::Interface,
        SyntaxSymbolKind::Impl | SyntaxSymbolKind::Class => LspSymbolKind::Class,
        SyntaxSymbolKind::TypeAlias => LspSymbolKind::TypeParameter,
        SyntaxSymbolKind::Module => LspSymbolKind::Module,
        SyntaxSymbolKind::Constant => LspSymbolKind::Constant,
        SyntaxSymbolKind::Variable => LspSymbolKind::Variable,
        SyntaxSymbolKind::Key => LspSymbolKind::Key,
        SyntaxSymbolKind::Rule | SyntaxSymbolKind::Element => LspSymbolKind::Object,
    }
}

// ---------------------------------------------------------------------------
// Plugin Panel State (Installed + Marketplace)
// ---------------------------------------------------------------------------

/// UI state for managing, installing, scaffolding, and invoking RIDE plugins.
#[derive(Debug, Default)]
pub struct PluginPanelState {
    pub manager: PluginManager,
    pub registry: PluginRegistry,
    pub registry_error: Option<String>,
    pub workspace_root: Option<PathBuf>,
    pub last_output: Option<String>,
    pub last_warnings: Vec<String>,
}

impl PluginPanelState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reload(&mut self, workspace_root: Option<&Path>) -> Vec<String> {
        if let Some(ws) = workspace_root {
            self.workspace_root = Some(ws.to_path_buf());
            self.load_registry(ws);
        }
        let warnings = self.manager.discover(workspace_root);
        self.last_warnings = warnings.clone();
        warnings
    }

    pub fn load_registry(&mut self, workspace_root: &Path) {
        self.workspace_root = Some(workspace_root.to_path_buf());
        match PluginRegistry::load_bundled(workspace_root) {
            Ok(reg) => {
                self.registry = reg;
                self.registry_error = None;
            }
            Err(e) => {
                self.registry = PluginRegistry::default();
                self.registry_error = Some(e);
            }
        }
    }

    pub fn is_installed(&self, id: &str) -> bool {
        self.manager.get(id).is_some()
    }

    /// Returns bundled marketplace entries that are not yet installed.
    pub fn available_plugins(&self) -> Vec<&PluginRegistryEntry> {
        self.registry
            .plugins
            .iter()
            .filter(|entry| !self.is_installed(&entry.id))
            .collect()
    }

    fn default_install_dir(&self) -> Result<PathBuf, String> {
        if let Some(ws) = &self.workspace_root {
            Ok(ws.join(".ride").join("plugins"))
        } else {
            PluginManager::global_plugins_dir()
                .ok_or_else(|| "Unable to determine plugin installation directory".to_string())
        }
    }

    /// Installs a plugin from a marketplace registry entry into `<workspace_root>/.ride/plugins`.
    pub fn install_from_registry(
        &mut self,
        entry: &PluginRegistryEntry,
        workspace_root: &Path,
    ) -> Result<LoadedPlugin, String> {
        self.workspace_root = Some(workspace_root.to_path_buf());
        let target_dir = workspace_root.join(".ride").join("plugins");
        let res = if let Some(rel) = &entry.source_path {
            let src = workspace_root.join(rel);
            self.manager.install_from_path(&src, &target_dir)
        } else if let Some(url) = &entry.repo_url {
            self.manager.install_from_git(url, &target_dir)
        } else {
            Err(format!("Registry entry '{}' has no source_path or repo_url", entry.id))
        };
        match &res {
            Ok(loaded) => {
                self.last_output = Some(format!("Installed {}", loaded.manifest.name));
            }
            Err(e) => {
                self.last_output = Some(format!("Install error: {e}"));
            }
        }
        res
    }

    /// Installs a plugin by cloning a Git repository URL into the active plugins directory.
    pub fn install_from_git(&mut self, url: &str) -> Result<LoadedPlugin, String> {
        let target_dir = self.default_install_dir()?;
        let res = self.manager.install_from_git(url, &target_dir);
        match &res {
            Ok(loaded) => {
                self.last_output = Some(format!("Installed {} from Git", loaded.manifest.name));
            }
            Err(e) => {
                self.last_output = Some(format!("Git install error: {e}"));
            }
        }
        res
    }

    /// Uninstalls an installed plugin by ID and removes its directory.
    pub fn uninstall(&mut self, id: &str) -> Result<(), String> {
        let res = self.manager.uninstall(id);
        match &res {
            Ok(()) => {
                self.last_output = Some(format!("Uninstalled '{id}'"));
            }
            Err(e) => {
                self.last_output = Some(format!("Uninstall error: {e}"));
            }
        }
        res
    }

    /// Scaffolds a new starter plugin under the active plugins directory and reloads plugins.
    pub fn scaffold_new(&mut self, id: &str, name: &str) -> Result<PathBuf, String> {
        let target_dir = self.default_install_dir()?;
        let res = PluginManager::scaffold_plugin(&target_dir, id, name);
        match &res {
            Ok(path) => {
                let ws = self.workspace_root.clone();
                let _ = self.manager.discover(ws.as_deref());
                self.last_output = Some(format!("Scaffolded plugin '{id}' at {}", path.display()));
            }
            Err(e) => {
                self.last_output = Some(format!("Scaffold error: {e}"));
            }
        }
        res
    }

    /// Toggles a plugin's enabled state by `id`, returning `Some(new_enabled)` if found.
    pub fn toggle_enabled(&mut self, id: &str) -> Option<bool> {
        let currently_enabled = self.manager.get(id)?.enabled;
        if currently_enabled {
            self.manager.disable(id);
            Some(false)
        } else {
            self.manager.enable(id);
            Some(true)
        }
    }

    pub fn run_command(&mut self, id: &str, ctx: &Value) -> Result<CommandOutput, String> {
        match self.manager.execute_command(id, ctx) {
            Ok(out) => {
                let summary = if !out.stdout.trim().is_empty() {
                    out.stdout.trim().to_string()
                } else {
                    format!("Command '{id}' completed (exit {})", out.exit_code)
                };
                self.last_output = Some(summary);
                Ok(out)
            }
            Err(e) => {
                self.last_output = Some(format!("Error: {e}"));
                Err(e)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Toolchain Panel State (LSP / DAP Auto-Detect & Background Installer)
// ---------------------------------------------------------------------------

/// UI state wrapping `ToolchainManager` with non-blocking background tool installation.
pub struct ToolchainPanelState {
    pub manager: ToolchainManager,
    pub detected: Vec<(ToolSpec, ToolStatus)>,
    pub installing_id: Option<String>,
    pub status_message: Option<String>,
    install_rx: Option<Receiver<(String, Result<String, String>)>>,
}

impl Default for ToolchainPanelState {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolchainPanelState {
    pub fn new() -> Self {
        let manager = ToolchainManager::new();
        let detected = manager
            .detect_all()
            .into_iter()
            .map(|(spec, st)| (spec.clone(), st))
            .collect();
        Self {
            manager,
            detected,
            installing_id: None,
            status_message: None,
            install_rx: None,
        }
    }

    /// Re-runs local binary detection for all cataloged LSP/DAP toolchains (no network calls).
    pub fn refresh(&mut self) {
        self.detected = self
            .manager
            .detect_all()
            .into_iter()
            .map(|(spec, st)| (spec.clone(), st))
            .collect();
    }

    pub fn installed_count(&self) -> usize {
        self.detected
            .iter()
            .filter(|(_, st)| matches!(st, ToolStatus::Installed(_)))
            .count()
    }

    /// Starts installing `id` on a background thread so the UI never blocks.
    pub fn start_install(&mut self, id: &str) -> Result<(), String> {
        if self.installing_id.is_some() {
            return Err("Another toolchain installation is already in progress".to_string());
        }
        let Some(spec) = self.manager.get(id) else {
            let err = format!("Unknown toolchain tool: {id}");
            self.status_message = Some(err.clone());
            return Err(err);
        };
        let tool_id = spec.id.clone();
        let tool_name = spec.name.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mgr = ToolchainManager::new();
            let result = mgr.install_tool(&tool_id);
            let _ = tx.send((tool_id, result));
        });
        self.installing_id = Some(id.to_string());
        self.status_message = Some(format!("Installing {tool_name}..."));
        self.install_rx = Some(rx);
        Ok(())
    }

    /// Non-blocking poll for background install completion. Returns `true` if state updated.
    pub fn poll_install(&mut self) -> bool {
        let Some(rx) = &self.install_rx else {
            return false;
        };
        match rx.try_recv() {
            Ok((id, result)) => {
                self.installing_id = None;
                self.install_rx = None;
                match result {
                    Ok(out) => {
                        let first = out.lines().next().unwrap_or("done").trim();
                        self.status_message = if first.is_empty() {
                            Some(format!("Installed {id}"))
                        } else {
                            Some(format!("Installed {id}: {first}"))
                        };
                    }
                    Err(e) => {
                        self.status_message = Some(e);
                    }
                }
                self.refresh();
                true
            }
            Err(mpsc::TryRecvError::Empty) => false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.installing_id = None;
                self.install_rx = None;
                self.status_message = Some("Toolchain installer thread exited unexpectedly".to_string());
                self.refresh();
                true
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(prefix: &str) -> Self {
            let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "ride_ide_panels_{prefix}_{}_{n}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn git_cmd(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .args(args)
            .current_dir(dir)
            .status()
            .expect("invoke git");
        assert!(status.success(), "git {:?} failed", args);
    }

    #[test]
    fn git_panel_state_workflow() {
        let tmp = TempDir::new("git");
        let root = &tmp.path;

        git_cmd(root, &["init", "-b", "main"]);
        git_cmd(root, &["config", "user.email", "test@ride.dev"]);
        git_cmd(root, &["config", "user.name", "Ride Tester"]);

        let file = root.join("hello.txt");
        fs::write(&file, "line1\nline2\n").unwrap();

        let mut git = GitPanelState::new();
        git.stage(root, &file).unwrap();
        git.commit_message = "Initial commit".to_string();
        git.commit_input_active = true;
        git.commit(root).unwrap();
        assert!(git.commit_message.is_empty());
        assert!(!git.commit_input_active);

        let branches = git.refresh_branches(root).unwrap();
        assert!(branches.iter().any(|b| b == "main"));

        // Modify file and check gutter diff + diff text + blame + discard
        fs::write(&file, "line1\nline2_mod\nline3_new\n").unwrap();
        git.refresh_gutter_diff(root, &file);
        let markers = git.gutter_diffs.get(&file).expect("gutter markers");
        assert_eq!(markers.get(&1), Some(&LineDiffKind::Modified));
        assert_eq!(markers.get(&2), Some(&LineDiffKind::Added));

        let diff_text = git.load_diff(root, &file, false).unwrap();
        assert!(diff_text.contains("line2_mod"));
        assert_eq!(git.selected_diff_path.as_deref(), Some(file.as_path()));

        let blame = git.refresh_blame(root, &file, 1).unwrap();
        assert_eq!(blame.author, "Ride Tester");
        assert_eq!(blame.summary, "Initial commit");

        git.discard(root, &file).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "line1\nline2\n");
    }

    #[test]
    fn search_panel_state_search_and_replace() {
        let tmp = TempDir::new("search");
        let root = &tmp.path;
        let file = root.join("sample.rs");
        fs::write(&file, "let foo = 1;\nlet FooBar = 2;\nlet foo = 3;\n").unwrap();

        let mut search = SearchPanelState::new();
        search.query = "foo".to_string();
        search.replacement = "baz".to_string();

        // Default case-insensitive substring matches all 3 lines
        let matches = search.run_search(root).unwrap();
        assert_eq!(matches.len(), 3);

        // Toggle case-sensitive + whole-word -> matches only the 2 exact `foo` lines
        search.toggle_case();
        search.toggle_whole_word();
        assert!(search.options.case_sensitive);
        assert!(search.options.whole_word);
        let matches = search.run_search(root).unwrap();
        assert_eq!(matches.len(), 2);

        // Preview replace (dry run) does not modify file
        let preview = search.preview_replace(root).unwrap();
        assert!(preview.dry_run);
        assert_eq!(preview.total_replacements, 2);
        assert!(fs::read_to_string(&file).unwrap().contains("let foo = 1;"));

        // Apply replace updates file
        let report = search.apply_replace(root).unwrap();
        assert!(!report.dry_run);
        assert_eq!(report.total_replacements, 2);
        let updated = fs::read_to_string(&file).unwrap();
        assert!(updated.contains("let baz = 1;"));
        assert!(updated.contains("let FooBar = 2;"));
        assert!(updated.contains("let baz = 3;"));

        // Toggle regex on/off
        search.toggle_regex();
        assert!(search.options.regex);
        search.toggle_regex();
        assert!(!search.options.regex);
    }

    #[test]
    fn debug_panel_state_breakpoints_and_controls() {
        let mut dbg = DebugPanelState::new();
        let file = PathBuf::from("/tmp/main.rs");

        assert!(dbg.toggle_breakpoint(&file, 42));
        assert!(dbg.toggle_breakpoint(&file, 10));
        assert_eq!(dbg.breakpoints_in_file(&file), vec![10, 42]);

        // Toggling existing line removes it
        assert!(!dbg.toggle_breakpoint(&file, 10));
        assert_eq!(dbg.breakpoints_in_file(&file), vec![42]);

        // Control methods return clean errors when no session is active
        assert!(dbg.continue_exec().is_err());
        assert!(dbg.step_over().is_err());
        assert!(dbg.step_in().is_err());
        assert!(dbg.step_out().is_err());
        assert!(dbg.poll_events().is_empty());

        dbg.stop();
        assert!(!dbg.is_running);
        assert!(!dbg.is_paused);
    }

    #[test]
    fn lsp_panel_state_navigation_and_helpers() {
        let mut lsp = LspPanelState::new();
        let path = PathBuf::from("src/lib.rs");

        lsp.set_references(vec![
            LspLocation {
                path: path.clone(),
                range: LspRange::new(LspPosition::new(1, 0), LspPosition::new(1, 4)),
            },
            LspLocation {
                path: path.clone(),
                range: LspRange::new(LspPosition::new(5, 2), LspPosition::new(5, 6)),
            },
        ]);
        assert_eq!(lsp.active_panel, Some(LspBottomView::References));
        assert_eq!(lsp.selected_index, 0);
        lsp.select_next();
        assert_eq!(lsp.selected_index, 1);
        lsp.select_next();
        assert_eq!(lsp.selected_index, 0);
        lsp.select_prev();
        assert_eq!(lsp.selected_index, 1);

        // Fallback symbol extraction from ride-syntax
        lsp.populate_symbols_from_source("fn alpha() {}\nstruct Beta;\n", Language::Rust);
        assert_eq!(lsp.active_panel, Some(LspBottomView::Symbols));
        assert!(lsp.document_symbols.len() >= 2);

        // Inlay hints
        lsp.set_inlay_hints(
            path.clone(),
            vec![InlayHint {
                position: LspPosition::new(0, 10),
                label: ": i32".to_string(),
                kind: None,
                padding_left: false,
                padding_right: false,
            }],
        );
        assert_eq!(lsp.inlay_hints_for(&path).len(), 1);

        // Rename flow
        lsp.begin_rename(path.clone(), 3, 4, "old_name");
        assert!(lsp.rename_active);
        assert_eq!(lsp.rename_input, "old_name");
        assert_eq!(lsp.rename_target_pos, Some((path, 3, 4)));
        lsp.cancel_rename();
        assert!(!lsp.rename_active);
        assert!(lsp.rename_target_pos.is_none());

        lsp.clear_panel();
        assert_eq!(lsp.active_panel, None);
        lsp.clear_all();
        assert!(lsp.references.is_empty());
        assert!(lsp.inlay_hints.is_empty());
    }

    #[test]
    fn plugin_panel_state_reload_toggle_and_run() {
        let tmp = TempDir::new("plugins");
        let plugin_dir = tmp
            .path
            .join(".ride")
            .join("plugins")
            .join("hello-plugin");
        fs::create_dir_all(&plugin_dir).unwrap();

        let manifest = r#"
id = "hello.plugin"
name = "Hello Plugin"
version = "0.1.0"
description = "Test plugin"

[[commands]]
id = "hello.echo"
title = "Echo"
executable = "sh"
args = ["-c", "echo plugin_ok"]
"#;
        fs::write(plugin_dir.join("ride-plugin.toml"), manifest).unwrap();

        let mut panel = PluginPanelState::new();
        let warnings = panel.reload(Some(&tmp.path));
        assert!(warnings.is_empty());
        assert!(panel.manager.get("hello.plugin").is_some());

        // Run command while enabled
        let out = panel.run_command("hello.echo", &json!({})).unwrap();
        assert_eq!(out.stdout.trim(), "plugin_ok");
        assert_eq!(panel.last_output.as_deref(), Some("plugin_ok"));

        // Disable plugin -> command should fail
        assert_eq!(panel.toggle_enabled("hello.plugin"), Some(false));
        assert!(panel.run_command("hello.echo", &json!({})).is_err());

        // Re-enable plugin
        assert_eq!(panel.toggle_enabled("hello.plugin"), Some(true));
        assert_eq!(panel.toggle_enabled("missing.plugin"), None);
    }

    #[test]
    fn plugin_panel_marketplace_install_uninstall_and_scaffold() {
        let tmp = TempDir::new("marketplace");
        let root = &tmp.path;

        // Create a bundled plugin source and registry.json
        let src_dir = root.join("plugins").join("sample-tool");
        fs::create_dir_all(&src_dir).unwrap();
        fs::write(
            src_dir.join("ride-plugin.toml"),
            r#"
id = "sample-tool"
name = "Sample Tool"
version = "0.2.0"
description = "Bundled sample plugin"
"#,
        )
        .unwrap();
        let registry_json = r#"{
  "plugins": [
    {
      "id": "sample-tool",
      "name": "Sample Tool",
      "version": "0.2.0",
      "description": "Bundled sample plugin",
      "author": "RIDE",
      "source_path": "plugins/sample-tool"
    }
  ]
}"#;
        fs::write(root.join("plugins").join("registry.json"), registry_json).unwrap();

        let mut panel = PluginPanelState::new();
        panel.reload(Some(root));
        assert!(panel.registry_error.is_none());
        assert_eq!(panel.available_plugins().len(), 1);
        assert!(!panel.is_installed("sample-tool"));

        // Install from bundled registry entry
        let entry = panel.registry.plugins[0].clone();
        let installed = panel.install_from_registry(&entry, root).unwrap();
        assert_eq!(installed.manifest.id, "sample-tool");
        assert!(panel.is_installed("sample-tool"));
        assert!(panel.available_plugins().is_empty());

        // Uninstall removes it and makes it available in marketplace again
        panel.uninstall("sample-tool").unwrap();
        assert!(!panel.is_installed("sample-tool"));
        assert_eq!(panel.available_plugins().len(), 1);

        // Scaffold new plugin creates manifest + script and auto-discovers it
        let scaffolded_dir = panel.scaffold_new("my-custom", "My Custom").unwrap();
        assert!(scaffolded_dir.join("ride-plugin.toml").is_file());
        assert!(panel.is_installed("my-custom"));
    }

    #[test]
    fn toolchain_panel_state_detects_and_validates_install() {
        let mut tc = ToolchainPanelState::new();
        assert!(!tc.detected.is_empty());
        assert!(tc.installed_count() <= tc.detected.len());

        // Refresh keeps catalog intact without panicking
        let count_before = tc.detected.len();
        tc.refresh();
        assert_eq!(tc.detected.len(), count_before);

        // Unknown tool ID returns an error and records status message
        let err = tc.start_install("nonexistent-lsp-tool").unwrap_err();
        assert!(err.contains("Unknown toolchain tool"));
        assert!(tc.installing_id.is_none());
        assert!(!tc.poll_install());
    }
}
