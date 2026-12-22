#[derive(Debug, Clone)]
pub enum CommandAction {
    ToggleSidebar,
    ToggleTerminal,
    NewFile,
    SaveFile,
    CloseTab,
    RefreshExplorer,
    IncreaseFont,
    DecreaseFont,
    SelectTheme(String),
    ReloadThemes,
}

#[derive(Debug, Clone)]
pub struct PaletteItem {
    pub label: String,
    pub shortcut: String,
    pub action: CommandAction,
}

pub struct CommandPalette {
    pub open: bool,
    pub query: String,
    pub selected: usize,
    pub items: Vec<PaletteItem>,
}

impl CommandPalette {
    pub fn new(theme_names: &[String]) -> Self {
        let mut palette = Self {
            open: false,
            query: String::new(),
            selected: 0,
            items: Vec::new(),
        };
        palette.rebuild_items(theme_names);
        palette
    }

    pub fn rebuild_items(&mut self, theme_names: &[String]) {
        let mut items = vec![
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
                label: "File: New Untitled File".into(),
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
        self.items = items;
    }

    pub fn open(&mut self) {
        self.open = true;
        self.query.clear();
        self.selected = 0;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.selected = 0;
    }

    pub fn filtered(&self) -> Vec<&PaletteItem> {
        let q = self.query.trim().to_lowercase();
        if q.is_empty() {
            return self.items.iter().collect();
        }
        self.items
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
        }
    }

    pub fn move_down(&mut self) {
        let count = self.filtered().len();
        if count > 0 {
            self.selected = (self.selected + 1) % count;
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
}
