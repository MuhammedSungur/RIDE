use crate::palette::CommandAction;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct MenuItem {
    pub label: String,
    pub shortcut: String,
    pub action: CommandAction,
    pub danger: bool,
    pub separator_after: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopMenuKind {
    File,
    Edit,
    View,
    Go,
    Terminal,
}

impl TopMenuKind {
    pub const ALL: [TopMenuKind; 5] = [
        TopMenuKind::File,
        TopMenuKind::Edit,
        TopMenuKind::View,
        TopMenuKind::Go,
        TopMenuKind::Terminal,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::File => "File",
            Self::Edit => "Edit",
            Self::View => "View",
            Self::Go => "Go",
            Self::Terminal => "Terminal",
        }
    }

    pub fn items(self) -> Vec<MenuItem> {
        match self {
            Self::File => vec![
                item("New Untitled Tab", "Ctrl+N", CommandAction::NewFile, false, false),
                item("New File in Explorer...", "", CommandAction::PromptNewFile, false, false),
                item("New Folder in Explorer...", "", CommandAction::PromptNewFolder, false, true),
                item("Open Folder...", "Ctrl+K", CommandAction::OpenFolderDialog, false, false),
                item("Connect Remote SSH...", "", CommandAction::ConnectRemoteSsh, false, false),
                item("New Window", "Ctrl+Shift+N", CommandAction::NewWindow(None), false, true),
                item("Save", "Ctrl+S", CommandAction::SaveFile, false, false),
                item("Close Tab", "Ctrl+W", CommandAction::CloseTab, false, true),
                item("Settings", "Ctrl+,", CommandAction::OpenSettings, false, false),
            ],
            Self::Edit => vec![
                item("Undo", "Ctrl+Z", CommandAction::Undo, false, false),
                item("Redo", "Ctrl+Y", CommandAction::Redo, false, true),
                item("Find in File", "Ctrl+F", CommandAction::OpenFind, false, false),
                item("Find and Replace", "Ctrl+H", CommandAction::OpenReplace, false, false),
                item("Search in Workspace", "Ctrl+Shift+F", CommandAction::OpenWorkspaceSearch, false, true),
                item("Add Next Occurrence", "Ctrl+D", CommandAction::AddNextOccurrence, false, false),
                item("Add Cursor Above", "Ctrl+Alt+Up", CommandAction::AddCursorAbove, false, false),
                item("Add Cursor Below", "Ctrl+Alt+Down", CommandAction::AddCursorBelow, false, false),
                item("Expand Selection", "Alt+Shift+Right", CommandAction::ExpandSelection, false, false),
                item("Shrink Selection", "Alt+Shift+Left", CommandAction::ShrinkSelection, false, true),
                item("Toggle Line Comment", "Ctrl+/", CommandAction::ToggleComment, false, false),
                item("Toggle Fold", "", CommandAction::ToggleFold, false, false),
                item("Unfold All", "", CommandAction::UnfoldAll, false, true),
                item("Rename Symbol", "F2", CommandAction::RenameSymbol, false, false),
                item("Code Actions / Quick Fix", "Ctrl+.", CommandAction::CodeActions, false, false),
                item("Format Document", "Ctrl+Shift+I", CommandAction::FormatDocument, false, false),
            ],
            Self::View => vec![
                item("Command Palette", "Ctrl+Shift+P", CommandAction::OpenCommands, false, true),
                item("Split Editor Vertically", "Ctrl+\\", CommandAction::SplitEditorVertical, false, false),
                item("Split Editor Horizontally", "", CommandAction::SplitEditorHorizontal, false, false),
                item("Close Split Pane", "", CommandAction::CloseSplitPane, false, false),
                item("Focus Other Pane", "", CommandAction::FocusOtherPane, false, true),
                item("Toggle Sidebar", "Ctrl+B", CommandAction::ToggleSidebar, false, false),
                item("Toggle Terminal", "Ctrl+`", CommandAction::ToggleTerminal, false, false),
                item("Toggle Word Wrap", "Alt+Z", CommandAction::ToggleWordWrap, false, false),
                item("Toggle Inlay Hints", "", CommandAction::ToggleInlayHints, false, true),
                item("Zoom In", "Ctrl+=", CommandAction::IncreaseFont, false, false),
                item("Zoom Out", "Ctrl+-", CommandAction::DecreaseFont, false, true),
                item("Reload Plugins", "", CommandAction::ReloadPlugins, false, false),
                item("Install Plugin from Git...", "", CommandAction::InstallPluginFromGit, false, false),
                item("Scaffold New Plugin", "", CommandAction::ScaffoldNewPlugin, false, false),
                item("Detect LSP/DAP Toolchains", "", CommandAction::DetectToolchains, false, true),
                item("Refresh Explorer & Git", "", CommandAction::RefreshExplorer, false, false),
            ],
            Self::Go => vec![
                item("Quick Open File...", "Ctrl+P", CommandAction::OpenQuickFile, false, false),
                item("Workspace Symbols...", "Ctrl+T", CommandAction::WorkspaceSymbols, false, false),
                item("Document Symbols (Outline)", "Ctrl+Shift+O", CommandAction::DocumentSymbols, false, true),
                item("Go to Definition (LSP)", "F12", CommandAction::GotoDefinition, false, false),
                item("Find References (LSP)", "Shift+F12", CommandAction::FindReferences, false, false),
                item("Signature Help (LSP)", "Ctrl+Shift+Space", CommandAction::SignatureHelp, false, false),
                item("Show Hover Info (LSP)", "Ctrl+Shift+H", CommandAction::ShowHover, false, true),
                item("Git: Switch Branch...", "", CommandAction::GitSwitchBranch, false, false),
                item("Git: Show File Diff", "", CommandAction::GitShowFileDiff, false, false),
            ],
            Self::Terminal => vec![
                item("New Terminal Tab", "Ctrl+Shift+T", CommandAction::NewTerminalTab, false, false),
                item("Close Terminal Tab", "", CommandAction::CloseTerminalTab, false, false),
                item("Next Terminal Tab", "", CommandAction::NextTerminalTab, false, false),
                item("Toggle Terminal", "Ctrl+`", CommandAction::ToggleTerminal, false, false),
                item("Clear Terminal", "Ctrl+L", CommandAction::ClearTerminal, false, true),
                item("Debug: Start / Continue", "F5", CommandAction::DebugStartOrContinue, false, false),
                item("Debug: Toggle Breakpoint", "F9", CommandAction::DebugToggleBreakpoint, false, false),
                item("Debug: Step Over", "F10", CommandAction::DebugStepOver, false, false),
                item("Debug: Step Into", "F11", CommandAction::DebugStepInto, false, false),
                item("Debug: Step Out", "Shift+F11", CommandAction::DebugStepOut, false, false),
                item("Debug: Stop", "", CommandAction::DebugStop, false, true),
                item("Run Active File", "", CommandAction::RunActiveFile, false, false),
                item("Test Project", "", CommandAction::TestProject, false, false),
            ],
        }
    }
}

#[derive(Debug, Clone)]
pub struct ContextMenuState {
    pub x: f32,
    pub y: f32,
    pub items: Vec<MenuItem>,
}

impl ContextMenuState {
    pub fn for_explorer(x: f32, y: f32, path: &Path, is_dir: bool) -> Self {
        let dir_for_new = if is_dir {
            path.to_path_buf()
        } else {
            path.parent().map(PathBuf::from).unwrap_or_else(|| path.to_path_buf())
        };

        let items = vec![
            item("New File...", "", CommandAction::PromptNewFileIn(dir_for_new.clone()), false, false),
            item("New Folder...", "", CommandAction::PromptNewFolderIn(dir_for_new.clone()), false, true),
            item("Rename", "F2", CommandAction::PromptRename(path.to_path_buf()), false, false),
            item("Copy Path", "", CommandAction::CopyPath(path.to_path_buf()), false, false),
            item("Copy Relative Path", "", CommandAction::CopyRelativePath(path.to_path_buf()), false, true),
            item("Open Folder as Workspace", "", CommandAction::SwitchWorkspace(dir_for_new.clone()), false, false),
            item("Open in New Window", "", CommandAction::NewWindow(Some(dir_for_new)), false, true),
            item("Delete", "Del", CommandAction::DeletePath(path.to_path_buf()), true, false),
        ];
        Self { x, y, items }
    }
}

fn item(
    label: &str,
    shortcut: &str,
    action: CommandAction,
    danger: bool,
    separator_after: bool,
) -> MenuItem {
    MenuItem {
        label: label.to_string(),
        shortcut: shortcut.to_string(),
        action,
        danger,
        separator_after,
    }
}
