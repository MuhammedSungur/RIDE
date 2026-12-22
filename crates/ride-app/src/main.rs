mod palette;
mod terminal;
mod ui;

use palette::{CommandAction, CommandPalette, PaletteMode};
use ride_core::{FileTree, Language, RideConfig, SearchMatch, TextBuffer, Theme};
use ride_render::GpuRenderer;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use terminal::EmbeddedTerminal;
use ui::{build_scene, FocusTarget, Layout, UiSnapshot};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, ResizeDirection, Window, WindowAttributes, WindowId};

#[derive(Debug, Clone)]
enum AppEvent {
    TerminalOutput,
}

#[derive(Debug, Clone, PartialEq)]
enum DragMode {
    None,
    SidebarResize,
    TerminalResize,
    EditorSelect,
    FileTreePending {
        path: PathBuf,
        is_dir: bool,
        start_pos: (f32, f32),
    },
    FileTreeDragging(PathBuf),
}

const WELCOME_SNIPPET: &str = r#"// Welcome to R.Ide/ v0.2 — RIDE Is Definitely an Editor
// Pure Rust + Custom GPU Engine (winit + wgpu + glyphon + vt100)
//
// Shortcuts:
//   Ctrl+P        -> Quick Open any file in workspace
//   Ctrl+Shift+P  -> Command Palette (themes, new file/folder, view)
//   Ctrl+F        -> Find in active file (Enter = next, Shift+Enter = prev)
//   Ctrl+/        -> Toggle line comment
//   Ctrl+B        -> Toggle Explorer Sidebar
//   Ctrl+`        -> Toggle Embedded Terminal
//   Ctrl+S / N / W -> Save / New / Close tab

fn main() {
    let editor = "R.Ide/";
    let languages = ["Rust", "Python", "TypeScript", "C++", "Go", "HTML", "JSON"];
    println!("{editor} v0.2 ready for {}+ languages!", languages.len());
}
"#;

struct RideApp {
    window: Option<Arc<Window>>,
    renderer: Option<GpuRenderer>,
    workspace_root: PathBuf,
    config: RideConfig,
    themes: Vec<(String, Option<PathBuf>, Theme)>,
    theme: Theme,
    tabs: Vec<TextBuffer>,
    active_tab: usize,
    file_tree: FileTree,
    selected_dir: Option<PathBuf>,
    drop_target_dir: Option<PathBuf>,
    terminal: Option<EmbeddedTerminal>,
    palette: CommandPalette,
    focus: FocusTarget,
    modifiers: ModifiersState,
    cursor_pos: (f32, f32),
    drag_mode: DragMode,
    last_click_time: Instant,
    last_click_pos: (f32, f32),
    last_pty_resize: Instant,
    find_open: bool,
    find_query: String,
    find_matches: Vec<SearchMatch>,
    find_index: usize,
    status_message: String,
    clipboard: Option<arboard::Clipboard>,
}

impl RideApp {
    fn new(workspace_root: PathBuf, proxy: EventLoopProxy<AppEvent>) -> Self {
        let config = RideConfig::load();
        let themes_dir = workspace_root.join("themes");
        let themes = Theme::discover_themes(&themes_dir);
        let theme = themes
            .iter()
            .find(|(n, _, _)| n == &config.theme_name)
            .map(|(_, _, t)| t.clone())
            .or_else(|| themes.first().map(|(_, _, t)| t.clone()))
            .unwrap_or_else(Theme::obsidian_orange);
        let theme_names: Vec<String> = themes.iter().map(|(n, _, _)| n.clone()).collect();

        let file_tree = FileTree::new(workspace_root.clone());
        let welcome = TextBuffer::from_text(WELCOME_SNIPPET, Language::Rust);

        let terminal = EmbeddedTerminal::spawn(&workspace_root, move || {
            let _ = proxy.send_event(AppEvent::TerminalOutput);
        })
        .ok();

        Self {
            window: None,
            renderer: None,
            workspace_root,
            config,
            themes,
            theme,
            tabs: vec![welcome],
            active_tab: 0,
            file_tree,
            selected_dir: None,
            drop_target_dir: None,
            terminal,
            palette: CommandPalette::new(&theme_names),
            focus: FocusTarget::Editor,
            modifiers: ModifiersState::empty(),
            cursor_pos: (0.0, 0.0),
            drag_mode: DragMode::None,
            last_click_time: Instant::now(),
            last_click_pos: (0.0, 0.0),
            last_pty_resize: Instant::now(),
            find_open: false,
            find_query: String::new(),
            find_matches: Vec::new(),
            find_index: 0,
            status_message: "Ready — Ctrl+P to open files, Ctrl+Shift+P for commands".to_string(),
            clipboard: arboard::Clipboard::new().ok(),
        }
    }

    fn current_layout(&self) -> Layout {
        let (w, h, scale) = if let (Some(r), Some(win)) = (&self.renderer, &self.window) {
            (r.width as f32, r.height as f32, win.scale_factor() as f32)
        } else {
            (1320.0, 820.0, 1.0)
        };
        Layout::compute(
            w,
            h,
            scale,
            self.config.show_sidebar,
            self.config.show_terminal,
            self.config.sidebar_width,
            self.config.terminal_height,
            self.config.font_size,
            !self.tabs.is_empty(),
        )
    }

    fn request_redraw(&self) {
        if let Some(win) = &self.window {
            win.request_redraw();
        }
    }

    fn sync_terminal_size(&mut self) {
        if !self.config.show_terminal {
            return;
        }
        let layout = self.current_layout();
        let (rows, cols) = layout.terminal_grid_size();
        if let Some(term) = &mut self.terminal {
            term.resize(rows, cols);
        }
    }

    fn ensure_cursor_visible(&mut self) {
        let layout = self.current_layout();
        if let Some(buf) = self.tabs.get_mut(self.active_tab) {
            let cur_y = buf.cursor.line as f32 * layout.line_height;
            let view_h = (layout.editor.h - 24.0 * layout.scale).max(layout.line_height);
            if cur_y < buf.scroll_y {
                buf.scroll_y = cur_y;
            } else if cur_y + layout.line_height > buf.scroll_y + view_h {
                buf.scroll_y = (cur_y + layout.line_height - view_h).max(0.0);
            }
        }
    }

    fn update_find_matches(&mut self) {
        if let Some(buf) = self.tabs.get(self.active_tab) {
            self.find_matches = buf.find_all(&self.find_query);
            if self.find_index >= self.find_matches.len() {
                self.find_index = 0;
            }
            if let Some(m) = self.find_matches.get(self.find_index).copied() {
                if let Some(b) = self.tabs.get_mut(self.active_tab) {
                    b.set_cursor(m.line, m.start_col, false);
                }
                self.ensure_cursor_visible();
            }
        } else {
            self.find_matches.clear();
            self.find_index = 0;
        }
    }

    fn step_find(&mut self, forward: bool) {
        if self.find_matches.is_empty() {
            return;
        }
        let len = self.find_matches.len();
        self.find_index = if forward {
            (self.find_index + 1) % len
        } else if self.find_index == 0 {
            len - 1
        } else {
            self.find_index - 1
        };
        if let Some(m) = self.find_matches.get(self.find_index).copied() {
            if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                buf.set_cursor(m.line, m.start_col, false);
            }
            self.ensure_cursor_visible();
        }
    }

    fn active_target_dir(&self) -> PathBuf {
        self.selected_dir
            .clone()
            .filter(|d| d.is_dir())
            .unwrap_or_else(|| self.workspace_root.clone())
    }

    fn sidebar_row_at(&self, layout: &Layout, y: f32) -> Option<usize> {
        let list_top = layout.sidebar.y + 40.0 * layout.scale;
        if y < list_top {
            return None;
        }
        let row = ((y - list_top + self.file_tree.scroll_y) / layout.sidebar_row_h) as usize;
        if row < self.file_tree.entries.len() {
            Some(row)
        } else {
            None
        }
    }

    fn update_open_tab_paths_after_move(&mut self, old_path: &std::path::Path, new_path: &std::path::Path) {
        for buf in &mut self.tabs {
            if let Some(p) = &buf.path {
                if p == old_path {
                    buf.path = Some(new_path.to_path_buf());
                    buf.language = Language::from_path(new_path);
                } else if let Ok(rel) = p.strip_prefix(old_path) {
                    let updated = new_path.join(rel);
                    buf.language = Language::from_path(&updated);
                    buf.path = Some(updated);
                }
            }
        }
    }

    fn open_file(&mut self, path: PathBuf) {
        if let Some(existing) = self
            .tabs
            .iter()
            .position(|t| t.path.as_ref() == Some(&path))
        {
            self.active_tab = existing;
            self.focus = FocusTarget::Editor;
            if self.find_open {
                self.update_find_matches();
            }
            return;
        }
        match TextBuffer::open(&path) {
            Ok(buf) => {
                let name = buf.title();
                self.tabs.push(buf);
                self.active_tab = self.tabs.len() - 1;
                self.focus = FocusTarget::Editor;
                self.status_message = format!("Opened {name}");
                if self.find_open {
                    self.update_find_matches();
                }
            }
            Err(e) => {
                self.status_message = format!("Open error: {e}");
            }
        }
    }

    fn execute_action(&mut self, action: CommandAction) {
        match action {
            CommandAction::ToggleSidebar => {
                self.config.show_sidebar = !self.config.show_sidebar;
                self.config.save();
                self.sync_terminal_size();
            }
            CommandAction::ToggleTerminal => {
                self.config.show_terminal = !self.config.show_terminal;
                self.config.save();
                if self.config.show_terminal {
                    self.focus = FocusTarget::Terminal;
                    self.sync_terminal_size();
                } else {
                    self.focus = FocusTarget::Editor;
                }
            }
            CommandAction::NewFile => {
                self.tabs.push(TextBuffer::empty());
                self.active_tab = self.tabs.len() - 1;
                self.focus = FocusTarget::Editor;
                self.status_message = "Created untitled tab".to_string();
            }
            CommandAction::PromptNewFile => {
                self.palette.open_new_file_prompt();
                self.focus = FocusTarget::Palette;
            }
            CommandAction::PromptNewFolder => {
                self.palette.open_new_folder_prompt();
                self.focus = FocusTarget::Palette;
            }
            CommandAction::OpenQuickFile => {
                let files = self.file_tree.all_files();
                self.palette.open_quick_open(files);
                self.focus = FocusTarget::Palette;
            }
            CommandAction::OpenFind => {
                self.find_open = true;
                self.focus = FocusTarget::Find;
                self.update_find_matches();
            }
            CommandAction::SaveFile => {
                if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                    match buf.save() {
                        Ok(()) => {
                            self.status_message = format!("Saved {}", buf.title());
                        }
                        Err(e) => {
                            self.status_message = format!("Save failed: {e}");
                        }
                    }
                }
            }
            CommandAction::CloseTab => {
                if !self.tabs.is_empty() {
                    self.tabs.remove(self.active_tab);
                    if self.active_tab >= self.tabs.len() && !self.tabs.is_empty() {
                        self.active_tab = self.tabs.len() - 1;
                    }
                    if self.find_open {
                        self.update_find_matches();
                    }
                }
            }
            CommandAction::RefreshExplorer => {
                self.file_tree.refresh();
                self.status_message = "Explorer refreshed".to_string();
            }
            CommandAction::IncreaseFont => {
                self.config.font_size = (self.config.font_size + 1.0).min(28.0);
                self.config.save();
            }
            CommandAction::DecreaseFont => {
                self.config.font_size = (self.config.font_size - 1.0).max(10.0);
                self.config.save();
            }
            CommandAction::SelectTheme(name) => {
                if let Some((_, _, found)) = self.themes.iter().find(|(n, _, _)| n == &name) {
                    self.theme = found.clone();
                    self.config.theme_name = name.clone();
                    self.config.save();
                    self.status_message = format!("Theme: {name}");
                }
            }
            CommandAction::ReloadThemes => {
                let themes_dir = self.workspace_root.join("themes");
                self.themes = Theme::discover_themes(&themes_dir);
                let names: Vec<String> = self.themes.iter().map(|(n, _, _)| n.clone()).collect();
                self.palette.rebuild_commands(&names);
                self.status_message = format!("Loaded {} themes", self.themes.len());
            }
            CommandAction::OpenPath(path) => {
                self.open_file(path);
            }
        }
    }

    fn window_edge_resize_dir(&self, x: f32, y: f32) -> Option<ResizeDirection> {
        let r = self.renderer.as_ref()?;
        let w = r.width as f32;
        let h = r.height as f32;
        let m = 6.0 * self.current_layout().scale;
        let left = x <= m;
        let right = x >= w - m;
        let top = y <= m;
        let bottom = y >= h - m;
        match (left, right, top, bottom) {
            (true, _, true, _) => Some(ResizeDirection::NorthWest),
            (_, true, true, _) => Some(ResizeDirection::NorthEast),
            (true, _, _, true) => Some(ResizeDirection::SouthWest),
            (_, true, _, true) => Some(ResizeDirection::SouthEast),
            (true, _, _, _) => Some(ResizeDirection::West),
            (_, true, _, _) => Some(ResizeDirection::East),
            (_, _, true, _) => Some(ResizeDirection::North),
            (_, _, _, true) => Some(ResizeDirection::South),
            _ => None,
        }
    }

    fn editor_pos_from_mouse(&self, layout: &Layout, x: f32, y: f32) -> Option<(usize, usize)> {
        let buf = self.tabs.get(self.active_tab)?;
        let pad_top = 4.0 * layout.scale;
        let code_x = layout.editor.x + layout.gutter_w + 16.0 * layout.scale;
        let line = ((y - layout.editor.y - pad_top + buf.scroll_y).max(0.0) / layout.line_height)
            as usize;
        let col =
            (((x - code_x).max(0.0) + layout.char_width * 0.4) / layout.char_width) as usize;
        Some((line, col))
    }

    fn handle_mouse_press(&mut self, event_loop: &ActiveEventLoop, x: f32, y: f32) {
        let now = Instant::now();
        let is_double_click = now.duration_since(self.last_click_time).as_millis() < 350
            && (x - self.last_click_pos.0).abs() < 6.0
            && (y - self.last_click_pos.1).abs() < 6.0;
        self.last_click_time = now;
        self.last_click_pos = (x, y);

        let layout = self.current_layout();
        let s = layout.scale;

        // Window edge resize
        if let Some(dir) = self.window_edge_resize_dir(x, y) {
            if let Some(win) = &self.window {
                let _ = win.drag_resize_window(dir);
            }
            return;
        }

        // Custom Title Bar
        if layout.title_bar.contains(x, y) {
            if layout.btn_close.contains(x, y) {
                event_loop.exit();
                return;
            }
            if layout.btn_minimize.contains(x, y) {
                if let Some(win) = &self.window {
                    win.set_minimized(true);
                }
                return;
            }
            if layout.btn_maximize.contains(x, y) {
                if let Some(win) = &self.window {
                    win.set_maximized(!win.is_maximized());
                }
                return;
            }
            if layout.btn_quick_open.contains(x, y) {
                self.execute_action(CommandAction::OpenQuickFile);
                return;
            }
            if let Some(win) = &self.window {
                if is_double_click {
                    win.set_maximized(!win.is_maximized());
                } else {
                    let _ = win.drag_window();
                }
            }
            return;
        }

        if self.palette.open {
            let w = self.renderer.as_ref().map(|r| r.width as f32).unwrap_or(1320.0);
            let is_prompt = matches!(
                self.palette.mode,
                PaletteMode::NewFile | PaletteMode::NewFolder
            );
            let filtered_len = self.palette.filtered().len();
            let visible_rows = if is_prompt { 1 } else { filtered_len.min(10).max(1) };
            let (modal, input_h, row_h) = layout.palette_metrics(w, visible_rows);

            if !modal.contains(x, y) {
                self.palette.close();
                self.focus = FocusTarget::Editor;
                return;
            }
            if !is_prompt && filtered_len > 0 {
                let list_top = modal.y + input_h + 6.0 * s;
                if y >= list_top {
                    let vis_idx = ((y - list_top) / row_h) as usize;
                    let abs_idx = self.palette.scroll_offset + vis_idx;
                    if abs_idx < filtered_len {
                        if let Some(action) = self.palette.confirm_at(abs_idx) {
                            self.focus = FocusTarget::Editor;
                            self.execute_action(action);
                        }
                    }
                }
            }
            return;
        }

        // Panel splitters
        if layout.sidebar_resize_hit(x, y) {
            self.drag_mode = DragMode::SidebarResize;
            return;
        }
        if layout.terminal_resize_hit(x, y) {
            self.drag_mode = DragMode::TerminalResize;
            return;
        }

        // Activity Bar
        if layout.activity_bar.contains(x, y) {
            let rel_y = y - layout.activity_bar.y;
            if (10.0 * s..48.0 * s).contains(&rel_y) {
                self.execute_action(CommandAction::ToggleSidebar);
            } else if (54.0 * s..92.0 * s).contains(&rel_y) {
                self.execute_action(CommandAction::OpenQuickFile);
            } else if (98.0 * s..136.0 * s).contains(&rel_y) {
                self.execute_action(CommandAction::ToggleTerminal);
            } else if (142.0 * s..180.0 * s).contains(&rel_y) {
                self.palette.open_commands();
                self.focus = FocusTarget::Palette;
            }
            return;
        }

        // Sidebar
        if self.config.show_sidebar && layout.sidebar.contains(x, y) {
            if layout.sidebar_btn_new_file.contains(x, y) {
                self.execute_action(CommandAction::PromptNewFile);
                return;
            }
            if layout.sidebar_btn_new_dir.contains(x, y) {
                self.execute_action(CommandAction::PromptNewFolder);
                return;
            }
            if let Some(row) = self.sidebar_row_at(&layout, y) {
                if let Some(entry) = self.file_tree.entries.get(row).cloned() {
                    self.drag_mode = DragMode::FileTreePending {
                        path: entry.path,
                        is_dir: entry.is_dir,
                        start_pos: (x, y),
                    };
                }
            } else {
                // Clicked empty area in Explorer -> target root workspace folder
                self.selected_dir = None;
            }
            return;
        }

        // Tab Bar
        if layout.tab_bar.contains(x, y) {
            let rel_x = x - layout.tab_bar.x;
            let idx = (rel_x / layout.tab_width) as usize;
            if idx < self.tabs.len() {
                let in_tab_x = rel_x - idx as f32 * layout.tab_width;
                if in_tab_x >= layout.tab_width - 26.0 * s {
                    self.active_tab = idx;
                    self.execute_action(CommandAction::CloseTab);
                } else {
                    self.active_tab = idx;
                    self.focus = FocusTarget::Editor;
                    if self.find_open {
                        self.update_find_matches();
                    }
                }
            }
            return;
        }

        // Terminal
        if self.config.show_terminal && layout.terminal.contains(x, y) {
            self.focus = FocusTarget::Terminal;
            return;
        }

        // Editor click / double-click / start drag-select
        if layout.editor.contains(x, y) {
            self.focus = FocusTarget::Editor;
            if let Some((line, col)) = self.editor_pos_from_mouse(&layout, x, y) {
                if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                    if is_double_click {
                        buf.select_word_at(line, col);
                    } else {
                        buf.set_cursor(line, col, self.modifiers.shift_key());
                        self.drag_mode = DragMode::EditorSelect;
                    }
                }
            }
        }
    }

    fn handle_mouse_move(&mut self, x: f32, y: f32) -> bool {
        self.cursor_pos = (x, y);
        let layout = self.current_layout();

        // Palette modal hover highlight & pointer cursor
        if self.palette.open {
            let w = self.renderer.as_ref().map(|r| r.width as f32).unwrap_or(1320.0);
            let is_prompt = matches!(
                self.palette.mode,
                PaletteMode::NewFile | PaletteMode::NewFolder
            );
            let filtered_len = self.palette.filtered().len();
            let visible_rows = if is_prompt { 1 } else { filtered_len.min(10).max(1) };
            let (modal, input_h, row_h) = layout.palette_metrics(w, visible_rows);
            let list_top = modal.y + input_h + 6.0 * layout.scale;

            if modal.contains(x, y) && !is_prompt && filtered_len > 0 && y >= list_top {
                let vis_idx = ((y - list_top) / row_h) as usize;
                let abs_idx = self.palette.scroll_offset + vis_idx;
                if abs_idx < filtered_len {
                    if let Some(win) = &self.window {
                        win.set_cursor(CursorIcon::Pointer);
                    }
                    if self.palette.selected != abs_idx {
                        self.palette.selected = abs_idx;
                        return true;
                    }
                }
            } else if let Some(win) = &self.window {
                win.set_cursor(CursorIcon::Default);
            }
            return false;
        }

        // Update cursor icon
        if let Some(win) = &self.window {
            let icon = if let Some(dir) = self.window_edge_resize_dir(x, y) {
                match dir {
                    ResizeDirection::East | ResizeDirection::West => CursorIcon::EwResize,
                    ResizeDirection::North | ResizeDirection::South => CursorIcon::NsResize,
                    ResizeDirection::NorthEast | ResizeDirection::SouthWest => {
                        CursorIcon::NeswResize
                    }
                    ResizeDirection::NorthWest | ResizeDirection::SouthEast => {
                        CursorIcon::NwseResize
                    }
                }
            } else if layout.sidebar_resize_hit(x, y) || self.drag_mode == DragMode::SidebarResize {
                CursorIcon::EwResize
            } else if layout.terminal_resize_hit(x, y) || self.drag_mode == DragMode::TerminalResize
            {
                CursorIcon::NsResize
            } else if layout.editor.contains(x, y) && !self.tabs.is_empty() && !self.palette.open {
                CursorIcon::Text
            } else {
                CursorIcon::Default
            };
            win.set_cursor(icon);
        }

        match self.drag_mode.clone() {
            DragMode::SidebarResize => {
                let new_w = ((x - layout.activity_bar.w) / layout.scale).clamp(160.0, 520.0);
                self.config.sidebar_width = new_w;
                self.sync_terminal_size();
                return true;
            }
            DragMode::TerminalResize => {
                let new_h = ((layout.status_bar.y - y) / layout.scale).clamp(90.0, 520.0);
                self.config.terminal_height = new_h;
                self.sync_terminal_size();
                return true;
            }
            DragMode::EditorSelect => {
                if let Some((line, col)) = self.editor_pos_from_mouse(&layout, x, y) {
                    if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                        buf.set_cursor(line, col, true);
                    }
                }
                return true;
            }
            DragMode::FileTreePending {
                path,
                start_pos,
                ..
            } => {
                let dist = ((x - start_pos.0).powi(2) + (y - start_pos.1).powi(2)).sqrt();
                if dist > 6.0 * layout.scale {
                    self.drag_mode = DragMode::FileTreeDragging(path);
                    self.drop_target_dir = Some(self.workspace_root.clone());
                    return true;
                }
                return false;
            }
            DragMode::FileTreeDragging(_) => {
                if self.config.show_sidebar && layout.sidebar.contains(x, y) {
                    if let Some(row) = self.sidebar_row_at(&layout, y) {
                        if let Some(entry) = self.file_tree.entries.get(row) {
                            let target = if entry.is_dir {
                                entry.path.clone()
                            } else {
                                entry
                                    .path
                                    .parent()
                                    .map(PathBuf::from)
                                    .unwrap_or_else(|| self.workspace_root.clone())
                            };
                            self.drop_target_dir = Some(target);
                        }
                    } else {
                        self.drop_target_dir = Some(self.workspace_root.clone());
                    }
                } else {
                    self.drop_target_dir = None;
                }
                return true;
            }
            DragMode::None => {}
        }

        // Only redraw on hover inside interactive chrome areas (keeps idle CPU/GPU near 0%)
        layout.title_bar.contains(x, y)
            || layout.activity_bar.contains(x, y)
            || (self.config.show_sidebar && layout.sidebar.contains(x, y))
            || layout.tab_bar.contains(x, y)
            || layout.sidebar_resize_hit(x, y)
            || layout.terminal_resize_hit(x, y)
    }

    fn handle_mouse_release(&mut self) -> bool {
        let prev = std::mem::replace(&mut self.drag_mode, DragMode::None);
        let drop_target = self.drop_target_dir.take();
        match prev {
            DragMode::SidebarResize | DragMode::TerminalResize => {
                self.config.save();
                false
            }
            DragMode::FileTreePending { path, is_dir, .. } => {
                if is_dir {
                    self.selected_dir = Some(path.clone());
                    self.file_tree.toggle_dir(&path);
                } else {
                    self.selected_dir = path.parent().map(PathBuf::from);
                    self.open_file(path);
                }
                true
            }
            DragMode::FileTreeDragging(src) => {
                if let Some(target_dir) = drop_target {
                    match self.file_tree.move_entry(&src, &target_dir) {
                        Ok(dest) => {
                            if dest != src {
                                self.update_open_tab_paths_after_move(&src, &dest);
                                self.selected_dir = Some(target_dir.clone());
                                let name = dest
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("item");
                                let dir_name = target_dir
                                    .strip_prefix(&self.workspace_root)
                                    .ok()
                                    .map(|p| p.to_string_lossy().to_string())
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or_else(|| "root".to_string());
                                self.status_message = format!("Moved {name} → {dir_name}/");
                            }
                        }
                        Err(e) => {
                            self.status_message = format!("Move failed: {e}");
                        }
                    }
                }
                true
            }
            _ => false,
        }
    }

    fn handle_scroll(&mut self, delta_y: f32) {
        if self.palette.open {
            let step = if delta_y > 0.0 { 2 } else { -2 };
            self.palette.scroll_by(step, 10);
            return;
        }
        let layout = self.current_layout();
        let (mx, my) = self.cursor_pos;
        if self.config.show_sidebar && layout.sidebar.contains(mx, my) {
            let max_s = (self.file_tree.entries.len() as f32 * layout.sidebar_row_h
                - layout.sidebar.h * 0.6)
                .max(0.0);
            self.file_tree.scroll_y = (self.file_tree.scroll_y - delta_y).clamp(0.0, max_s);
        } else if self.config.show_terminal && layout.terminal.contains(mx, my) {
            if let Some(term) = &self.terminal {
                if delta_y > 0.0 {
                    term.scroll_lines(3);
                } else {
                    term.scroll_lines(-3);
                }
            }
        } else if let Some(buf) = self.tabs.get_mut(self.active_tab) {
            let max_scroll = (buf.line_count() as f32 * layout.line_height - layout.editor.h * 0.5)
                .max(0.0);
            buf.scroll_y = (buf.scroll_y - delta_y).clamp(0.0, max_scroll);
        }
    }

    fn handle_key(&mut self, logical_key: Key, text: Option<&str>) {
        let ctrl = self.modifiers.control_key();
        let shift = self.modifiers.shift_key();

        // Global shortcuts
        if ctrl && shift {
            if let Key::Character(c) = &logical_key {
                if c.eq_ignore_ascii_case("p") {
                    if self.palette.open && self.palette.mode == PaletteMode::Commands {
                        self.palette.close();
                        self.focus = FocusTarget::Editor;
                    } else {
                        self.palette.open_commands();
                        self.focus = FocusTarget::Palette;
                    }
                    return;
                }
            }
        }

        if ctrl {
            if let Key::Character(c) = &logical_key {
                match c.to_ascii_lowercase().as_str() {
                    "p" => {
                        self.execute_action(CommandAction::OpenQuickFile);
                        return;
                    }
                    "f" => {
                        self.execute_action(CommandAction::OpenFind);
                        return;
                    }
                    "b" => {
                        self.execute_action(CommandAction::ToggleSidebar);
                        return;
                    }
                    "`" => {
                        self.execute_action(CommandAction::ToggleTerminal);
                        return;
                    }
                    "s" => {
                        self.execute_action(CommandAction::SaveFile);
                        return;
                    }
                    "n" => {
                        self.execute_action(CommandAction::NewFile);
                        return;
                    }
                    "w" => {
                        self.execute_action(CommandAction::CloseTab);
                        return;
                    }
                    "=" | "+" => {
                        self.execute_action(CommandAction::IncreaseFont);
                        return;
                    }
                    "-" => {
                        self.execute_action(CommandAction::DecreaseFont);
                        return;
                    }
                    _ => {}
                }
            }
        }

        // Palette / Quick Open / New File-Folder Prompt
        if self.palette.open {
            match logical_key {
                Key::Named(NamedKey::Escape) => {
                    self.palette.close();
                    self.focus = FocusTarget::Editor;
                }
                Key::Named(NamedKey::ArrowUp) => self.palette.move_up(),
                Key::Named(NamedKey::ArrowDown) => self.palette.move_down(),
                Key::Named(NamedKey::Enter) => match self.palette.mode {
                    PaletteMode::NewFile => {
                        let q = self.palette.query.clone();
                        let base_dir = self.active_target_dir();
                        self.palette.close();
                        self.focus = FocusTarget::Editor;
                        match self.file_tree.create_file_in(&base_dir, &q) {
                            Ok(path) => {
                                self.selected_dir = path.parent().map(PathBuf::from);
                                self.open_file(path);
                            }
                            Err(e) => self.status_message = format!("Create file failed: {e}"),
                        }
                    }
                    PaletteMode::NewFolder => {
                        let q = self.palette.query.clone();
                        let base_dir = self.active_target_dir();
                        self.palette.close();
                        self.focus = FocusTarget::Editor;
                        match self.file_tree.create_dir_in(&base_dir, &q) {
                            Ok(dir) => {
                                self.selected_dir = Some(dir);
                                self.status_message = format!("Created folder {q}");
                            }
                            Err(e) => self.status_message = format!("Create folder failed: {e}"),
                        }
                    }
                    _ => {
                        if let Some(action) = self.palette.confirm() {
                            self.focus = FocusTarget::Editor;
                            self.execute_action(action);
                        }
                    }
                },
                Key::Named(NamedKey::Backspace) => {
                    self.palette.query.pop();
                    self.palette.selected = 0;
                    self.palette.scroll_offset = 0;
                }
                _ => {
                    if !ctrl {
                        if let Some(t) = text {
                            for ch in t.chars() {
                                if !ch.is_control() {
                                    self.palette.query.push(ch);
                                    self.palette.selected = 0;
                                    self.palette.scroll_offset = 0;
                                }
                            }
                        }
                    }
                }
            }
            return;
        }

        // Find Bar input (Ctrl+F)
        if self.focus == FocusTarget::Find && self.find_open {
            match logical_key {
                Key::Named(NamedKey::Escape) => {
                    self.find_open = false;
                    self.focus = FocusTarget::Editor;
                }
                Key::Named(NamedKey::Enter) => {
                    self.step_find(!shift);
                }
                Key::Named(NamedKey::Backspace) => {
                    self.find_query.pop();
                    self.update_find_matches();
                }
                _ => {
                    if !ctrl {
                        if let Some(t) = text {
                            for ch in t.chars() {
                                if !ch.is_control() {
                                    self.find_query.push(ch);
                                }
                            }
                            self.update_find_matches();
                        }
                    }
                }
            }
            return;
        }

        // Terminal input
        if self.focus == FocusTarget::Terminal {
            if let Some(term) = &mut self.terminal {
                if ctrl {
                    if let Key::Character(c) = &logical_key {
                        match c.to_ascii_lowercase().as_str() {
                            "c" => {
                                term.send_bytes(&[0x03]);
                                return;
                            }
                            "d" => {
                                term.send_bytes(&[0x04]);
                                return;
                            }
                            "l" => {
                                term.send_bytes(&[0x0c]);
                                return;
                            }
                            "v" => {
                                if let Some(cb) = self.clipboard.as_mut() {
                                    if let Ok(clip) = cb.get_text() {
                                        term.send_bytes(clip.as_bytes());
                                    }
                                }
                                return;
                            }
                            _ => {}
                        }
                    }
                }
                match logical_key {
                    Key::Named(NamedKey::Enter) => term.send_bytes(b"\r"),
                    Key::Named(NamedKey::Backspace) => term.send_bytes(&[0x7f]),
                    Key::Named(NamedKey::Delete) => term.send_bytes(b"\x1b[3~"),
                    Key::Named(NamedKey::Tab) => term.send_bytes(b"\t"),
                    Key::Named(NamedKey::Home) => term.send_bytes(b"\x1b[H"),
                    Key::Named(NamedKey::End) => term.send_bytes(b"\x1b[F"),
                    Key::Named(NamedKey::ArrowUp) => term.send_bytes(b"\x1b[A"),
                    Key::Named(NamedKey::ArrowDown) => term.send_bytes(b"\x1b[B"),
                    Key::Named(NamedKey::ArrowRight) => term.send_bytes(b"\x1b[C"),
                    Key::Named(NamedKey::ArrowLeft) => term.send_bytes(b"\x1b[D"),
                    Key::Named(NamedKey::Escape) => {
                        self.focus = FocusTarget::Editor;
                    }
                    _ => {
                        if !ctrl {
                            if let Some(t) = text {
                                term.send_bytes(t.as_bytes());
                            }
                        }
                    }
                }
            }
            return;
        }

        // Editor input
        if let Some(buf) = self.tabs.get_mut(self.active_tab) {
            if ctrl {
                if let Key::Character(c) = &logical_key {
                    match c.to_ascii_lowercase().as_str() {
                        "/" => {
                            buf.toggle_line_comment();
                            return;
                        }
                        "z" => {
                            buf.undo();
                            self.ensure_cursor_visible();
                            return;
                        }
                        "y" => {
                            buf.redo();
                            self.ensure_cursor_visible();
                            return;
                        }
                        "a" => {
                            buf.select_all();
                            return;
                        }
                        "c" => {
                            if let (Some(sel), Some(cb)) =
                                (buf.selected_text(), self.clipboard.as_mut())
                            {
                                let _ = cb.set_text(sel);
                                self.status_message = "Copied selection".to_string();
                            }
                            return;
                        }
                        "v" => {
                            if let Some(cb) = self.clipboard.as_mut() {
                                if let Ok(clip) = cb.get_text() {
                                    buf.insert_str(&clip);
                                    self.ensure_cursor_visible();
                                }
                            }
                            return;
                        }
                        _ => {}
                    }
                }
            }

            match logical_key {
                Key::Named(NamedKey::Escape) => {
                    if self.find_open {
                        self.find_open = false;
                    } else {
                        buf.selection_anchor = None;
                    }
                }
                Key::Named(NamedKey::ArrowLeft) => buf.move_left(shift),
                Key::Named(NamedKey::ArrowRight) => buf.move_right(shift),
                Key::Named(NamedKey::ArrowUp) => buf.move_up(shift),
                Key::Named(NamedKey::ArrowDown) => buf.move_down(shift),
                Key::Named(NamedKey::Home) => buf.move_home(shift),
                Key::Named(NamedKey::End) => buf.move_end(shift),
                Key::Named(NamedKey::Enter) => buf.insert_newline(),
                Key::Named(NamedKey::Tab) => buf.insert_tab(),
                Key::Named(NamedKey::Backspace) => buf.backspace(),
                Key::Named(NamedKey::Delete) => buf.delete(),
                _ => {
                    if !ctrl {
                        if let Some(t) = text {
                            let clean: String =
                                t.chars().filter(|ch| !ch.is_control()).collect();
                            if !clean.is_empty() {
                                buf.insert_text_smart(&clean);
                            }
                        }
                    }
                }
            }
            self.ensure_cursor_visible();
            if self.find_open {
                self.update_find_matches();
            }
        }
    }
}

impl ApplicationHandler<AppEvent> for RideApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            let attrs = WindowAttributes::default()
                .with_title("R.IDE — RIDE Is Definitely an Editor")
                .with_decorations(false)
                .with_inner_size(LogicalSize::new(1320.0, 820.0));
            let win = Arc::new(
                event_loop
                    .create_window(attrs)
                    .expect("Failed to create RIDE window"),
            );
            match GpuRenderer::new(Arc::clone(&win)) {
                Ok(renderer) => {
                    self.renderer = Some(renderer);
                }
                Err(e) => {
                    eprintln!("RIDE GPU init error: {e}");
                    event_loop.exit();
                    return;
                }
            }
            win.request_redraw();
            self.window = Some(win);
            self.sync_terminal_size();
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::TerminalOutput => self.request_redraw(),
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(r) = &mut self.renderer {
                    r.resize(size.width, size.height);
                }
                if self.last_pty_resize.elapsed().as_millis() >= 60 {
                    self.last_pty_resize = Instant::now();
                    self.sync_terminal_size();
                }
                self.request_redraw();
            }
            WindowEvent::ModifiersChanged(mods) => {
                self.modifiers = mods.state();
            }
            WindowEvent::CursorMoved { position, .. } => {
                if self.handle_mouse_move(position.x as f32, position.y as f32) {
                    self.request_redraw();
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let (x, y) = self.cursor_pos;
                self.handle_mouse_press(event_loop, x, y);
                self.request_redraw();
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => {
                if self.handle_mouse_release() {
                    self.request_redraw();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y * 42.0,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32,
                };
                self.handle_scroll(dy);
                self.request_redraw();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed {
                    let text_str = event.text.as_deref();
                    self.handle_key(event.logical_key, text_str);
                    self.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                let layout = self.current_layout();
                if let Some(renderer) = &mut self.renderer {
                    let w = renderer.width as f32;
                    let h = renderer.height as f32;
                    let snapshot = UiSnapshot {
                        theme: &self.theme,
                        tabs: &self.tabs,
                        active_tab: self.active_tab,
                        file_tree: &self.file_tree,
                        terminal: self.terminal.as_ref(),
                        palette: &self.palette,
                        focus: self.focus,
                        show_sidebar: self.config.show_sidebar,
                        show_terminal: self.config.show_terminal,
                        status_message: &self.status_message,
                        mouse_pos: self.cursor_pos,
                        selected_dir: self.selected_dir.as_deref(),
                        dragging_file: match &self.drag_mode {
                            DragMode::FileTreeDragging(p) => Some(p.as_path()),
                            _ => None,
                        },
                        drop_target_dir: self.drop_target_dir.as_deref(),
                        find_open: self.find_open,
                        find_query: &self.find_query,
                        find_matches: &self.find_matches,
                        find_index: self.find_index,
                    };
                    let scene = build_scene(&layout, &snapshot, w, h);
                    match renderer.render(&scene) {
                        Ok(()) => {}
                        Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::OutOfMemory) => {
                            event_loop.exit()
                        }
                        Err(wgpu::SurfaceError::Outdated) => {
                            renderer.resize(renderer.width, renderer.height);
                        }
                        Err(e) => eprintln!("Render error: {e:?}"),
                    }
                }
            }
            _ => {}
        }
    }
}

fn main() {
    let workspace_root = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .build()
        .expect("Failed to create event loop");
    event_loop.set_control_flow(ControlFlow::Wait);

    let proxy = event_loop.create_proxy();
    let mut app = RideApp::new(workspace_root, proxy);
    let _ = event_loop.run_app(&mut app);
}
