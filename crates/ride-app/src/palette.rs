use std::path::PathBuf;

#[derive(Debug, Clone)]
pub enum CommandAction {
    ToggleSidebar,
    ToggleTerminal,
    NewFile,
    PromptNewFile,
    PromptNewFolder,
    OpenQuickFile,
    OpenFind,
    SaveFile,
    CloseTab,
    RefreshExplorer,
    IncreaseFont,
    DecreaseFont,
    SelectTheme(String),
    ReloadThemes,
    OpenPath(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteMode {
    Commands,
    QuickOpen,
    NewFile,
    NewFolder,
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
        };
        palette.rebuild_commands(theme_names);
        palette
    }

    pub fn rebuild_commands(&mut self, theme_names: &[String]) {
        let mut items = vec![
            PaletteItem {
                label: "File: Quick Open File".into(),
                shortcut: "Ctrl+P".into(),
                action: CommandAction::OpenQuickFile,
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
                label: "Edit: Find in File".into(),
                shortcut: "Ctrl+F".into(),
                action: CommandAction::OpenFind,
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
                label: "Explorer: Refresh Workspace".into(),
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

    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.selected = 0;
        self.scroll_offset = 0;
    }

    pub fn filtered(&self) -> Vec<&PaletteItem> {
        let source = match self.mode {
            PaletteMode::Commands => &self.command_items,
            PaletteMode::QuickOpen => &self.file_items,
            PaletteMode::NewFile | PaletteMode::NewFolder => return Vec::new(),
        };
        let q = self.query.trim().to_lowercase();
        if q.is_empty() {
            return source.iter().collect();
        }
        source
            .iter()
            .filter(|item| item.label.to_lowercase().contains(&q))
            .collect()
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

    pub fn confirm_at(&mut self, index: usize) -> Option<CommandAction> {
        let filtered = self.filtered();
        let action = filtered.get(index).map(|item| item.action.clone());
        self.close();
        action
    }

    pub fn confirm(&mut self) -> Option<CommandAction> {
        let filtered = self.filtered();
        let action = filtered
            .get(self.selected.min(filtered.len().saturating_sub(1)))
            .map(|item| item.action.clone());
        self.close();
        action
    }
}
