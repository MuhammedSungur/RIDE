use ride_core::{Language, WorkspaceMatch};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandAction {
    ToggleSidebar,
    ToggleTerminal,
    ClearTerminal,
    NewFile,
    PromptNewFile,
    PromptNewFileIn(PathBuf),
    PromptNewFolder,
    PromptNewFolderIn(PathBuf),
    PromptRename(PathBuf),
    DeletePath(PathBuf),
    CopyPath(PathBuf),
    CopyRelativePath(PathBuf),
    OpenFolderDialog,
    SwitchWorkspace(PathBuf),
    NewWindow(Option<PathBuf>),
    OpenQuickFile,
    OpenCommands,
    OpenFind,
    OpenReplace,
    OpenWorkspaceSearch,
    OpenSettings,
    SaveFile,
    CloseTab,
    Undo,
    Redo,
    ToggleComment,
    TriggerCompletion,
    GotoDefinition,
    ShowHover,
    FormatDocument,
    // LSP
    RenameSymbol,
    FindReferences,
    CodeActions,
    DocumentSymbols,
    WorkspaceSymbols,
    SignatureHelp,
    ToggleInlayHints,
    // Multi-cursor
    AddNextOccurrence,
    AddCursorAbove,
    AddCursorBelow,
    ClearSecondaryCursors,
    // Folding & AST Selection
    ToggleFold,
    UnfoldAll,
    ExpandSelection,
    ShrinkSelection,
    // Split Panes
    SplitEditorVertical,
    SplitEditorHorizontal,
    CloseSplitPane,
    FocusOtherPane,
    // Git
    GitStageFile,
    GitUnstageFile,
    GitStageAll,
    GitCommitStaged,
    GitSwitchBranch,
    GitCheckoutBranch(String),
    GitDiscardFile,
    GitShowFileDiff,
    // Search
    SearchToggleRegex,
    SearchToggleCase,
    SearchToggleWholeWord,
    SearchReplaceInWorkspace,
    // Terminal
    NewTerminalTab,
    CloseTerminalTab,
    NextTerminalTab,
    PrevTerminalTab,
    // Debug
    DebugToggleBreakpoint,
    DebugStartOrContinue,
    DebugStepOver,
    DebugStepInto,
    DebugStepOut,
    DebugStop,
    // Plugins & Toolchains
    ReloadPlugins,
    RunPluginCommand(String),
    InstallPluginFromGit,
    ScaffoldNewPlugin,
    DetectToolchains,
    // Remote SSH
    ConnectRemoteSsh,
    // Run / Editor / Theme
    RunActiveFile,
    TestProject,
    CycleLanguageMode,
    SetLanguage(Language),
    ToggleWordWrap,
    ToggleFormatOnSave,
    StartOnboardingTour,
    RefreshExplorer,
    IncreaseFont,
    DecreaseFont,
    SelectTheme(String),
    ReloadThemes,
    OpenPath(PathBuf),
    OpenPathAt { path: PathBuf, line: usize, col: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteMode {
    Commands,
    QuickOpen,
    WorkspaceSearch,
    WorkspaceSymbols,
    GitSwitchBranch,
    NewFile,
    NewFolder,
    Rename(PathBuf),
    OpenFolder,
    InstallPluginGit,
    ScaffoldPlugin,
    RemoteConnect,
}

#[derive(Debug, Clone)]
pub struct PaletteItem {
    pub label: String,
    pub shortcut: String,
    pub action: CommandAction,
}

pub struct CommandPalette {
    pub open: bool,
    pub mode: PaletteMode,
    pub query: String,
    pub selected: usize,
    pub scroll_offset: usize,
    pub command_items: Vec<PaletteItem>,
    pub file_items: Vec<PaletteItem>,
    pub search_items: Vec<PaletteItem>,
    pub symbol_items: Vec<PaletteItem>,
    pub branch_items: Vec<PaletteItem>,
}

impl CommandPalette {
    pub fn new(theme_names: &[String]) -> Self {
        let mut palette = Self {
            open: false,
            mode: PaletteMode::Commands,
            query: String::new(),
            selected: 0,
            scroll_offset: 0,
            command_items: Vec::new(),
            file_items: Vec::new(),
            search_items: Vec::new(),
            symbol_items: Vec::new(),
            branch_items: Vec::new(),
        };
        palette.rebuild_commands(theme_names, &[]);
        palette
    }

    pub fn rebuild_commands(&mut self, theme_names: &[String], plugin_commands: &[(String, String)]) {
        let mut items = vec![
            PaletteItem {
                label: "File: Quick Open File".into(),
                shortcut: "Ctrl+P".into(),
                action: CommandAction::OpenQuickFile,
            },
            PaletteItem {
                label: "Search: Find in Workspace".into(),
                shortcut: "Ctrl+Shift+F".into(),
                action: CommandAction::OpenWorkspaceSearch,
            },
            PaletteItem {
                label: "Search: Toggle Regex".into(),
                shortcut: "".into(),
                action: CommandAction::SearchToggleRegex,
            },
            PaletteItem {
                label: "Search: Toggle Case Sensitive".into(),
                shortcut: "".into(),
                action: CommandAction::SearchToggleCase,
            },
            PaletteItem {
                label: "Search: Toggle Whole Word".into(),
                shortcut: "".into(),
                action: CommandAction::SearchToggleWholeWord,
            },
            PaletteItem {
                label: "Search: Replace in Workspace".into(),
                shortcut: "".into(),
                action: CommandAction::SearchReplaceInWorkspace,
            },
            PaletteItem {
                label: "File: Open Folder...".into(),
                shortcut: "Ctrl+K".into(),
                action: CommandAction::OpenFolderDialog,
            },
            PaletteItem {
                label: "File: New Window".into(),
                shortcut: "Ctrl+Shift+N".into(),
                action: CommandAction::NewWindow(None),
            },
            PaletteItem {
                label: "File: New File in Workspace...".into(),
                shortcut: "".into(),
                action: CommandAction::PromptNewFile,
            },
            PaletteItem {
                label: "File: New Folder in Workspace...".into(),
                shortcut: "".into(),
                action: CommandAction::PromptNewFolder,
            },
            PaletteItem {
                label: "File: New Untitled Tab".into(),
                shortcut: "Ctrl+N".into(),
                action: CommandAction::NewFile,
            },
            PaletteItem {
                label: "File: Save Active File".into(),
                shortcut: "Ctrl+S".into(),
                action: CommandAction::SaveFile,
            },
            PaletteItem {
                label: "File: Close Active Tab".into(),
                shortcut: "Ctrl+W".into(),
                action: CommandAction::CloseTab,
            },
            PaletteItem {
                label: "Preferences: Open Settings".into(),
                shortcut: "Ctrl+,".into(),
                action: CommandAction::OpenSettings,
            },
            // LSP
            PaletteItem {
                label: "LSP: Go to Definition".into(),
                shortcut: "F12".into(),
                action: CommandAction::GotoDefinition,
            },
            PaletteItem {
                label: "LSP: Rename Symbol".into(),
                shortcut: "F2".into(),
                action: CommandAction::RenameSymbol,
            },
            PaletteItem {
                label: "LSP: Find References".into(),
                shortcut: "Shift+F12".into(),
                action: CommandAction::FindReferences,
            },
            PaletteItem {
                label: "LSP: Code Actions / Quick Fix".into(),
                shortcut: "Ctrl+.".into(),
                action: CommandAction::CodeActions,
            },
            PaletteItem {
                label: "LSP: Document Symbols (Outline)".into(),
                shortcut: "Ctrl+Shift+O".into(),
                action: CommandAction::DocumentSymbols,
            },
            PaletteItem {
                label: "LSP: Workspace Symbols".into(),
                shortcut: "Ctrl+T".into(),
                action: CommandAction::WorkspaceSymbols,
            },
            PaletteItem {
                label: "LSP: Signature Help".into(),
                shortcut: "Ctrl+Shift+Space".into(),
                action: CommandAction::SignatureHelp,
            },
            PaletteItem {
                label: "LSP: Toggle Inlay Hints".into(),
                shortcut: "".into(),
                action: CommandAction::ToggleInlayHints,
            },
            PaletteItem {
                label: "LSP: Show Hover Documentation".into(),
                shortcut: "Ctrl+Shift+H".into(),
                action: CommandAction::ShowHover,
            },
            PaletteItem {
                label: "LSP: Trigger Autocomplete".into(),
                shortcut: "Ctrl+Space".into(),
                action: CommandAction::TriggerCompletion,
            },
            PaletteItem {
                label: "Edit: Format Document".into(),
                shortcut: "Ctrl+Shift+I".into(),
                action: CommandAction::FormatDocument,
            },
            // Multi-cursor
            PaletteItem {
                label: "Multi-Cursor: Add Next Occurrence".into(),
                shortcut: "Ctrl+D".into(),
                action: CommandAction::AddNextOccurrence,
            },
            PaletteItem {
                label: "Multi-Cursor: Add Cursor Above".into(),
                shortcut: "Ctrl+Alt+Up".into(),
                action: CommandAction::AddCursorAbove,
            },
            PaletteItem {
                label: "Multi-Cursor: Add Cursor Below".into(),
                shortcut: "Ctrl+Alt+Down".into(),
                action: CommandAction::AddCursorBelow,
            },
            PaletteItem {
                label: "Multi-Cursor: Clear Secondary Cursors".into(),
                shortcut: "Esc".into(),
                action: CommandAction::ClearSecondaryCursors,
            },
            // Folding & AST Selection
            PaletteItem {
                label: "Fold: Toggle Fold at Cursor".into(),
                shortcut: "".into(),
                action: CommandAction::ToggleFold,
            },
            PaletteItem {
                label: "Fold: Unfold All".into(),
                shortcut: "".into(),
                action: CommandAction::UnfoldAll,
            },
            PaletteItem {
                label: "Selection: Expand Selection (AST)".into(),
                shortcut: "Alt+Shift+Right".into(),
                action: CommandAction::ExpandSelection,
            },
            PaletteItem {
                label: "Selection: Shrink Selection (AST)".into(),
                shortcut: "Alt+Shift+Left".into(),
                action: CommandAction::ShrinkSelection,
            },
            // Split Panes
            PaletteItem {
                label: "View: Split Editor Vertically".into(),
                shortcut: "Ctrl+\\".into(),
                action: CommandAction::SplitEditorVertical,
            },
            PaletteItem {
                label: "View: Split Editor Horizontally".into(),
                shortcut: "".into(),
                action: CommandAction::SplitEditorHorizontal,
            },
            PaletteItem {
                label: "View: Close Split Pane".into(),
                shortcut: "".into(),
                action: CommandAction::CloseSplitPane,
            },
            PaletteItem {
                label: "View: Focus Other Split Pane".into(),
                shortcut: "".into(),
                action: CommandAction::FocusOtherPane,
            },
            // Git
            PaletteItem {
                label: "Git: Stage Active File".into(),
                shortcut: "".into(),
                action: CommandAction::GitStageFile,
            },
            PaletteItem {
                label: "Git: Unstage Active File".into(),
                shortcut: "".into(),
                action: CommandAction::GitUnstageFile,
            },
            PaletteItem {
                label: "Git: Stage All Changes".into(),
                shortcut: "".into(),
                action: CommandAction::GitStageAll,
            },
            PaletteItem {
                label: "Git: Commit Staged Changes".into(),
                shortcut: "".into(),
                action: CommandAction::GitCommitStaged,
            },
            PaletteItem {
                label: "Git: Switch Branch...".into(),
                shortcut: "".into(),
                action: CommandAction::GitSwitchBranch,
            },
            PaletteItem {
                label: "Git: Discard Active File Changes".into(),
                shortcut: "".into(),
                action: CommandAction::GitDiscardFile,
            },
            PaletteItem {
                label: "Git: Show Active File Diff".into(),
                shortcut: "".into(),
                action: CommandAction::GitShowFileDiff,
            },
            // Terminal
            PaletteItem {
                label: "Terminal: New Terminal Tab".into(),
                shortcut: "Ctrl+Shift+T".into(),
                action: CommandAction::NewTerminalTab,
            },
            PaletteItem {
                label: "Terminal: Close Terminal Tab".into(),
                shortcut: "".into(),
                action: CommandAction::CloseTerminalTab,
            },
            PaletteItem {
                label: "Terminal: Next Terminal Tab".into(),
                shortcut: "".into(),
                action: CommandAction::NextTerminalTab,
            },
            PaletteItem {
                label: "Terminal: Previous Terminal Tab".into(),
                shortcut: "".into(),
                action: CommandAction::PrevTerminalTab,
            },
            // Debug
            PaletteItem {
                label: "Debug: Toggle Breakpoint".into(),
                shortcut: "F9".into(),
                action: CommandAction::DebugToggleBreakpoint,
            },
            PaletteItem {
                label: "Debug: Start / Continue".into(),
                shortcut: "F5".into(),
                action: CommandAction::DebugStartOrContinue,
            },
            PaletteItem {
                label: "Debug: Step Over".into(),
                shortcut: "F10".into(),
                action: CommandAction::DebugStepOver,
            },
            PaletteItem {
                label: "Debug: Step Into".into(),
                shortcut: "F11".into(),
                action: CommandAction::DebugStepInto,
            },
            PaletteItem {
                label: "Debug: Step Out".into(),
                shortcut: "Shift+F11".into(),
                action: CommandAction::DebugStepOut,
            },
            PaletteItem {
                label: "Debug: Stop Session".into(),
                shortcut: "".into(),
                action: CommandAction::DebugStop,
            },
            // Plugins & Toolchains
            PaletteItem {
                label: "Plugins: Reload Plugins".into(),
                shortcut: "".into(),
                action: CommandAction::ReloadPlugins,
            },
            PaletteItem {
                label: "Plugins: Install Plugin from Git...".into(),
                shortcut: "".into(),
                action: CommandAction::InstallPluginFromGit,
            },
            PaletteItem {
                label: "Plugins: Scaffold New Plugin".into(),
                shortcut: "".into(),
                action: CommandAction::ScaffoldNewPlugin,
            },
            PaletteItem {
                label: "Toolchains: Detect LSP/DAP Toolchains".into(),
                shortcut: "".into(),
                action: CommandAction::DetectToolchains,
            },
            // Remote SSH
            PaletteItem {
                label: "Remote: Connect to SSH Workspace...".into(),
                shortcut: "".into(),
                action: CommandAction::ConnectRemoteSsh,
            },
            // Run / Editor / View
            PaletteItem {
                label: "Run: Run Active File in Terminal".into(),
                shortcut: "".into(),
                action: CommandAction::RunActiveFile,
            },
            PaletteItem {
                label: "Run: Test Project in Terminal".into(),
                shortcut: "".into(),
                action: CommandAction::TestProject,
            },
            PaletteItem {
                label: "Editor: Cycle Language Mode".into(),
                shortcut: "".into(),
                action: CommandAction::CycleLanguageMode,
            },
            PaletteItem {
                label: "View: Toggle Word Wrap".into(),
                shortcut: "Alt+Z".into(),
                action: CommandAction::ToggleWordWrap,
            },
            PaletteItem {
                label: "Editor: Toggle Format on Save".into(),
                shortcut: "".into(),
                action: CommandAction::ToggleFormatOnSave,
            },
            PaletteItem {
                label: "Edit: Find in File".into(),
                shortcut: "Ctrl+F".into(),
                action: CommandAction::OpenFind,
            },
            PaletteItem {
                label: "Edit: Find and Replace".into(),
                shortcut: "Ctrl+H".into(),
                action: CommandAction::OpenReplace,
            },
            PaletteItem {
                label: "View: Toggle Sidebar".into(),
                shortcut: "Ctrl+B".into(),
                action: CommandAction::ToggleSidebar,
            },
            PaletteItem {
                label: "View: Toggle Terminal".into(),
                shortcut: "Ctrl+`".into(),
                action: CommandAction::ToggleTerminal,
            },
            PaletteItem {
                label: "Help: Start Welcome Tour".into(),
                shortcut: "".into(),
                action: CommandAction::StartOnboardingTour,
            },
            PaletteItem {
                label: "Explorer: Refresh Workspace & Git".into(),
                shortcut: "".into(),
                action: CommandAction::RefreshExplorer,
            },
            PaletteItem {
                label: "Editor: Increase Font Size".into(),
                shortcut: "Ctrl+=".into(),
                action: CommandAction::IncreaseFont,
            },
            PaletteItem {
                label: "Editor: Decrease Font Size".into(),
                shortcut: "Ctrl+-".into(),
                action: CommandAction::DecreaseFont,
            },
            PaletteItem {
                label: "Theme: Reload Themes Folder".into(),
                shortcut: "".into(),
                action: CommandAction::ReloadThemes,
            },
        ];

        for (id, title) in plugin_commands {
            items.push(PaletteItem {
                label: format!("Plugin: {title}"),
                shortcut: "".into(),
                action: CommandAction::RunPluginCommand(id.clone()),
            });
        }

        for lang in Language::ALL {
            items.push(PaletteItem {
                label: format!("Language Mode: {}", lang.display_name()),
                shortcut: "".into(),
                action: CommandAction::SetLanguage(*lang),
            });
        }
        for name in theme_names {
            items.push(PaletteItem {
                label: format!("Theme: {name}"),
                shortcut: "".into(),
                action: CommandAction::SelectTheme(name.clone()),
            });
        }
        self.command_items = items;
    }

    pub fn open_commands(&mut self) {
        self.open = true;
        self.mode = PaletteMode::Commands;
        self.query.clear();
        self.selected = 0;
        self.scroll_offset = 0;
    }

    pub fn open_quick_open(&mut self, files: Vec<(String, PathBuf)>) {
        self.file_items = files
            .into_iter()
            .map(|(rel, path)| PaletteItem {
                label: rel,
                shortcut: String::new(),
                action: CommandAction::OpenPath(path),
            })
            .collect();
        self.open = true;
        self.mode = PaletteMode::QuickOpen;
        self.query.clear();
        self.selected = 0;
        self.scroll_offset = 0;
    }

    pub fn open_workspace_search(&mut self) {
        self.search_items.clear();
        self.open = true;
        self.mode = PaletteMode::WorkspaceSearch;
        self.query.clear();
        self.selected = 0;
        self.scroll_offset = 0;
    }

    pub fn open_workspace_symbols(&mut self) {
        self.symbol_items.clear();
        self.open = true;
        self.mode = PaletteMode::WorkspaceSymbols;
        self.query.clear();
        self.selected = 0;
        self.scroll_offset = 0;
    }

    pub fn set_workspace_symbols(&mut self, symbols: Vec<(String, PathBuf, usize, usize)>) {
        self.symbol_items = symbols
            .into_iter()
            .map(|(label, path, line, col)| PaletteItem {
                label,
                shortcut: format!("Ln {}", line + 1),
                action: CommandAction::OpenPathAt { path, line, col },
            })
            .collect();
        self.selected = 0;
        self.scroll_offset = 0;
    }

    pub fn open_branch_switcher(&mut self, branches: &[String]) {
        self.branch_items = branches
            .iter()
            .map(|b| PaletteItem {
                label: format!("⎇ {b}"),
                shortcut: String::new(),
                action: CommandAction::GitCheckoutBranch(b.clone()),
            })
            .collect();
        self.open = true;
        self.mode = PaletteMode::GitSwitchBranch;
        self.query.clear();
        self.selected = 0;
        self.scroll_offset = 0;
    }

    pub fn set_search_results(&mut self, matches: Vec<WorkspaceMatch>) {
        self.search_items = matches
            .into_iter()
            .map(|m| PaletteItem {
                label: format!("{}:{}  {}", m.rel_path, m.line + 1, m.preview),
                shortcut: String::new(),
                action: CommandAction::OpenPathAt {
                    path: m.path,
                    line: m.line,
                    col: m.col,
                },
            })
            .collect();
        self.selected = 0;
        self.scroll_offset = 0;
    }

    pub fn open_new_file_prompt(&mut self) {
        self.open = true;
        self.mode = PaletteMode::NewFile;
        self.query.clear();
        self.selected = 0;
        self.scroll_offset = 0;
    }

    pub fn open_new_folder_prompt(&mut self) {
        self.open = true;
        self.mode = PaletteMode::NewFolder;
        self.query.clear();
        self.selected = 0;
        self.scroll_offset = 0;
    }

    pub fn open_rename_prompt(&mut self, path: PathBuf) {
        let initial = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        self.open = true;
        self.mode = PaletteMode::Rename(path);
        self.query = initial;
        self.selected = 0;
        self.scroll_offset = 0;
    }

    pub fn open_folder_prompt(&mut self, current_root: &std::path::Path) {
        self.open = true;
        self.mode = PaletteMode::OpenFolder;
        self.query = current_root.to_string_lossy().to_string();
        self.selected = 0;
        self.scroll_offset = 0;
    }

    pub fn open_install_plugin_git_prompt(&mut self) {
        self.open = true;
        self.mode = PaletteMode::InstallPluginGit;
        self.query.clear();
        self.selected = 0;
        self.scroll_offset = 0;
    }

    pub fn open_scaffold_plugin_prompt(&mut self) {
        self.open = true;
        self.mode = PaletteMode::ScaffoldPlugin;
        self.query.clear();
        self.selected = 0;
        self.scroll_offset = 0;
    }

    pub fn open_remote_connect_prompt(&mut self) {
        self.open = true;
        self.mode = PaletteMode::RemoteConnect;
        self.query.clear();
        self.selected = 0;
        self.scroll_offset = 0;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.selected = 0;
        self.scroll_offset = 0;
    }

    pub fn is_text_prompt(&self) -> bool {
        matches!(
            self.mode,
            PaletteMode::NewFile
                | PaletteMode::NewFolder
                | PaletteMode::Rename(_)
                | PaletteMode::OpenFolder
                | PaletteMode::InstallPluginGit
                | PaletteMode::ScaffoldPlugin
                | PaletteMode::RemoteConnect
        )
    }

    pub fn filtered(&self) -> Vec<&PaletteItem> {
        let q = self.query.trim().to_lowercase();
        match &self.mode {
            PaletteMode::Commands => {
                if q.is_empty() {
                    self.command_items.iter().collect()
                } else {
                    self.command_items
                        .iter()
                        .filter(|item| item.label.to_lowercase().contains(&q))
                        .collect()
                }
            }
            PaletteMode::QuickOpen => {
                if q.is_empty() {
                    self.file_items.iter().collect()
                } else {
                    self.file_items
                        .iter()
                        .filter(|item| item.label.to_lowercase().contains(&q))
                        .collect()
                }
            }
            PaletteMode::WorkspaceSearch => self.search_items.iter().collect(),
            PaletteMode::WorkspaceSymbols => {
                if q.is_empty() {
                    self.symbol_items.iter().collect()
                } else {
                    self.symbol_items
                        .iter()
                        .filter(|item| item.label.to_lowercase().contains(&q))
                        .collect()
                }
            }
            PaletteMode::GitSwitchBranch => {
                if q.is_empty() {
                    self.branch_items.iter().collect()
                } else {
                    self.branch_items
                        .iter()
                        .filter(|item| item.label.to_lowercase().contains(&q))
                        .collect()
                }
            }
            _ => Vec::new(),
        }
    }

    pub fn move_up(&mut self) {
        let count = self.filtered().len();
        if count > 0 {
            self.selected = if self.selected == 0 {
                count - 1
            } else {
                self.selected - 1
            };
            self.ensure_selected_visible(10);
        }
    }

    pub fn move_down(&mut self) {
        let count = self.filtered().len();
        if count > 0 {
            self.selected = (self.selected + 1) % count;
            self.ensure_selected_visible(10);
        }
    }

    pub fn ensure_selected_visible(&mut self, max_visible: usize) {
        if self.selected < self.scroll_offset {
            self.scroll_offset = self.selected;
        } else if self.selected >= self.scroll_offset + max_visible {
            self.scroll_offset = self.selected + 1 - max_visible;
        }
    }

    pub fn scroll_by(&mut self, delta: isize, max_visible: usize) {
        let total = self.filtered().len();
        let max_offset = total.saturating_sub(max_visible);
        if delta > 0 {
            self.scroll_offset = self.scroll_offset.saturating_sub(delta as usize);
        } else {
            self.scroll_offset = (self.scroll_offset + (-delta) as usize).min(max_offset);
        }
    }

    pub fn confirm(&mut self) -> Option<CommandAction> {
        let filtered = self.filtered();
        let action = filtered
            .get(self.selected.min(filtered.len().saturating_sub(1)))
            .map(|item| item.action.clone());
        self.close();
        action
    }

    pub fn confirm_at(&mut self, index: usize) -> Option<CommandAction> {
        let filtered = self.filtered();
        let action = filtered.get(index).map(|item| item.action.clone());
        self.close();
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_contains_ide_commands_and_filters() {
        let mut pal = CommandPalette::new(&["Obsidian Orange".to_string()]);
        pal.open_commands();

        let cases = [
            ("rename symbol", CommandAction::RenameSymbol),
            ("find references", CommandAction::FindReferences),
            ("code actions", CommandAction::CodeActions),
            ("document symbols", CommandAction::DocumentSymbols),
            ("workspace symbols", CommandAction::WorkspaceSymbols),
            ("signature help", CommandAction::SignatureHelp),
            ("inlay hints", CommandAction::ToggleInlayHints),
            ("add next occurrence", CommandAction::AddNextOccurrence),
            ("add cursor above", CommandAction::AddCursorAbove),
            ("toggle fold", CommandAction::ToggleFold),
            ("expand selection", CommandAction::ExpandSelection),
            ("split editor vertically", CommandAction::SplitEditorVertical),
            ("stage active file", CommandAction::GitStageFile),
            ("new terminal tab", CommandAction::NewTerminalTab),
            ("toggle breakpoint", CommandAction::DebugToggleBreakpoint),
            ("reload plugins", CommandAction::ReloadPlugins),
            ("install plugin from git", CommandAction::InstallPluginFromGit),
            ("scaffold new plugin", CommandAction::ScaffoldNewPlugin),
            ("detect lsp/dap toolchains", CommandAction::DetectToolchains),
            ("connect to ssh workspace", CommandAction::ConnectRemoteSsh),
        ];

        for (query, expected) in cases {
            pal.open_commands();
            pal.query = query.to_string();
            let filtered = pal.filtered();
            assert!(
                filtered.iter().any(|i| i.action == expected),
                "expected query '{query}' to match {expected:?}"
            );
        }
    }

    #[test]
    fn palette_includes_and_dispatches_plugin_commands() {
        let mut pal = CommandPalette::new(&[]);
        pal.rebuild_commands(
            &[],
            &[("my-plugin.format".to_string(), "Format with Custom Tool".to_string())],
        );
        pal.open_commands();
        pal.query = "custom tool".to_string();
        assert_eq!(pal.filtered().len(), 1);
        let action = pal.confirm();
        assert_eq!(
            action,
            Some(CommandAction::RunPluginCommand("my-plugin.format".to_string()))
        );
    }

    #[test]
    fn palette_branch_switcher_and_workspace_symbols() {
        let mut pal = CommandPalette::new(&[]);
        pal.open_branch_switcher(&["main".to_string(), "feat/lsp".to_string()]);
        pal.query = "lsp".to_string();
        assert_eq!(pal.filtered().len(), 1);
        assert_eq!(
            pal.confirm(),
            Some(CommandAction::GitCheckoutBranch("feat/lsp".to_string()))
        );

        pal.open_workspace_symbols();
        pal.set_workspace_symbols(vec![(
            "fn main (main.rs)".to_string(),
            PathBuf::from("/tmp/main.rs"),
            10,
            4,
        )]);
        pal.query = "main".to_string();
        assert_eq!(
            pal.confirm(),
            Some(CommandAction::OpenPathAt {
                path: PathBuf::from("/tmp/main.rs"),
                line: 10,
                col: 4,
            })
        );
    }

    #[test]
    fn palette_remote_connect_and_plugin_prompts() {
        let mut pal = CommandPalette::new(&[]);

        pal.open_remote_connect_prompt();
        assert!(pal.open);
        assert_eq!(pal.mode, PaletteMode::RemoteConnect);
        assert!(pal.is_text_prompt());
        assert!(pal.query.is_empty());

        pal.open_install_plugin_git_prompt();
        assert_eq!(pal.mode, PaletteMode::InstallPluginGit);
        assert!(pal.is_text_prompt());

        pal.open_scaffold_plugin_prompt();
        assert_eq!(pal.mode, PaletteMode::ScaffoldPlugin);
        assert!(pal.is_text_prompt());
    }
}
