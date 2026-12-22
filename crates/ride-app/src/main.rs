mod palette;
mod terminal;
mod ui;

use palette::{CommandAction, CommandPalette};
use ride_core::{FileTree, Language, TextBuffer, Theme};
use ride_render::GpuRenderer;
use std::path::PathBuf;
use std::sync::Arc;
use terminal::EmbeddedTerminal;
use ui::{build_scene, FocusTarget, Layout, UiSnapshot};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowAttributes, WindowId};

#[derive(Debug, Clone)]
enum AppEvent {
    TerminalOutput,
}

const WELCOME_SNIPPET: &str = r#"// Welcome to R.Ide/ — RIDE Is Definitely an Editor
// Pure Rust + Custom GPU Engine (winit + wgpu + glyphon)
//
// Shortcuts:
//   Ctrl+Shift+P  -> Command Palette (switch themes, commands)
//   Ctrl+B        -> Toggle Explorer Sidebar
//   Ctrl+`        -> Toggle Embedded Terminal
//   Ctrl+S        -> Save active file
//   Ctrl+N / W    -> New / Close tab
//   Ctrl+Z / Y    -> Undo / Redo
//   Ctrl+= / -    -> Zoom font size

fn main() {
    let editor = "R.Ide/";
    let languages = ["Rust", "Python", "TypeScript", "C++", "Go", "HTML", "JSON"];
    println!("{editor} supports {}+ languages out of the box!", languages.len());
}
"#;

struct RideApp {
    window: Option<Arc<Window>>,
    renderer: Option<GpuRenderer>,
    workspace_root: PathBuf,
    themes: Vec<(String, Option<PathBuf>, Theme)>,
    theme: Theme,
    tabs: Vec<TextBuffer>,
    active_tab: usize,
    file_tree: FileTree,
    terminal: Option<EmbeddedTerminal>,
    palette: CommandPalette,
    focus: FocusTarget,
    show_sidebar: bool,
    show_terminal: bool,
    base_font_size: f32,
    modifiers: ModifiersState,
    cursor_pos: (f32, f32),
    status_message: String,
    clipboard: Option<arboard::Clipboard>,
}

impl RideApp {
    fn new(workspace_root: PathBuf, proxy: EventLoopProxy<AppEvent>) -> Self {
        let themes_dir = workspace_root.join("themes");
        let themes = Theme::discover_themes(&themes_dir);
        let theme = themes
            .first()
            .map(|(_, _, t)| t.clone())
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
            themes,
            theme,
            tabs: vec![welcome],
            active_tab: 0,
            file_tree,
            terminal,
            palette: CommandPalette::new(&theme_names),
            focus: FocusTarget::Editor,
            show_sidebar: true,
            show_terminal: true,
            base_font_size: 14.0,
            modifiers: ModifiersState::empty(),
            cursor_pos: (0.0, 0.0),
            status_message: "Ready — Ctrl+Shift+P for Command Palette".to_string(),
            clipboard: arboard::Clipboard::new().ok(),
        }
    }

    fn current_layout(&self) -> Layout {
        let (w, h, scale) = if let (Some(r), Some(win)) = (&self.renderer, &self.window) {
            (r.width as f32, r.height as f32, win.scale_factor() as f32)
        } else {
            (1280.0, 800.0, 1.0)
        };
        Layout::compute(
            w,
            h,
            scale,
            self.show_sidebar,
            self.show_terminal,
            self.base_font_size,
        )
    }

    fn request_redraw(&self) {
        if let Some(win) = &self.window {
            win.request_redraw();
        }
    }

    fn sync_terminal_size(&mut self) {
        if !self.show_terminal {
            return;
        }
        let layout = self.current_layout();
        let (rows, cols) = layout.terminal_grid_size();
        if let Some(term) = &mut self.terminal {
            term.resize(rows, cols);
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
            return;
        }
        match TextBuffer::open(&path) {
            Ok(buf) => {
                let name = buf.title();
                self.tabs.push(buf);
                self.active_tab = self.tabs.len() - 1;
                self.focus = FocusTarget::Editor;
                self.status_message = format!("Opened {name}");
            }
            Err(e) => {
                self.status_message = format!("Open error: {e}");
            }
        }
    }

    fn execute_action(&mut self, action: CommandAction) {
        match action {
            CommandAction::ToggleSidebar => {
                self.show_sidebar = !self.show_sidebar;
                self.sync_terminal_size();
            }
            CommandAction::ToggleTerminal => {
                self.show_terminal = !self.show_terminal;
                if self.show_terminal {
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
                self.status_message = "Created new untitled file".to_string();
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
                if self.tabs.len() > 1 {
                    self.tabs.remove(self.active_tab);
                    if self.active_tab >= self.tabs.len() {
                        self.active_tab = self.tabs.len() - 1;
                    }
                } else {
                    self.tabs[0] = TextBuffer::empty();
                }
            }
            CommandAction::RefreshExplorer => {
                self.file_tree.refresh();
                self.status_message = "Explorer refreshed".to_string();
            }
            CommandAction::IncreaseFont => {
                self.base_font_size = (self.base_font_size + 1.0).min(28.0);
            }
            CommandAction::DecreaseFont => {
                self.base_font_size = (self.base_font_size - 1.0).max(10.0);
            }
            CommandAction::SelectTheme(name) => {
                if let Some((_, _, found)) = self.themes.iter().find(|(n, _, _)| n == &name) {
                    self.theme = found.clone();
                    self.status_message = format!("Theme switched to {name}");
                }
            }
            CommandAction::ReloadThemes => {
                let themes_dir = self.workspace_root.join("themes");
                self.themes = Theme::discover_themes(&themes_dir);
                let names: Vec<String> = self.themes.iter().map(|(n, _, _)| n.clone()).collect();
                self.palette.rebuild_items(&names);
                self.status_message = format!("Loaded {} themes", self.themes.len());
            }
        }
    }

    fn handle_click(&mut self, x: f32, y: f32) {
        let layout = self.current_layout();
        let s = layout.scale;

        if self.palette.open {
            self.palette.close();
            self.focus = FocusTarget::Editor;
            return;
        }

        // Activity Bar clicks
        if layout.activity_bar.contains(x, y) {
            if (52.0 * s..92.0 * s).contains(&y) {
                self.execute_action(CommandAction::ToggleSidebar);
            } else if (96.0 * s..136.0 * s).contains(&y) {
                self.execute_action(CommandAction::ToggleTerminal);
            } else if (140.0 * s..180.0 * s).contains(&y) {
                self.palette.open();
                self.focus = FocusTarget::Palette;
            }
            return;
        }

        // Sidebar clicks
        if self.show_sidebar && layout.sidebar.contains(x, y) {
            let list_top = layout.sidebar.y + 42.0 * s;
            if y >= list_top {
                let row = ((y - list_top + self.file_tree.scroll_y) / layout.sidebar_row_h) as usize;
                if let Some(entry) = self.file_tree.entries.get(row).cloned() {
                    if entry.is_dir {
                        self.file_tree.toggle_dir(&entry.path);
                    } else {
                        self.open_file(entry.path);
                    }
                }
            }
            return;
        }

        // Tab bar clicks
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
                }
            }
            return;
        }

        // Terminal click
        if self.show_terminal && layout.terminal.contains(x, y) {
            self.focus = FocusTarget::Terminal;
            return;
        }

        // Editor click -> place cursor
        if layout.editor.contains(x, y) {
            self.focus = FocusTarget::Editor;
            if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                let pad_top = 8.0 * s;
                let code_x = layout.editor.x + layout.gutter_w + 10.0 * s;
                let line = ((y - layout.editor.y - pad_top + buf.scroll_y).max(0.0)
                    / layout.line_height) as usize;
                let col = (((x - code_x).max(0.0) + layout.char_width * 0.4) / layout.char_width)
                    as usize;
                buf.set_cursor(line, col, self.modifiers.shift_key());
            }
        }
    }

    fn handle_scroll(&mut self, delta_y: f32) {
        let layout = self.current_layout();
        let (mx, my) = self.cursor_pos;
        if self.show_sidebar && layout.sidebar.contains(mx, my) {
            self.file_tree.scroll_y = (self.file_tree.scroll_y - delta_y).max(0.0);
        } else if self.show_terminal && layout.terminal.contains(mx, my) {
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
                    if self.palette.open {
                        self.palette.close();
                        self.focus = FocusTarget::Editor;
                    } else {
                        self.palette.open();
                        self.focus = FocusTarget::Palette;
                    }
                    return;
                }
            }
        }

        if ctrl {
            if let Key::Character(c) = &logical_key {
                match c.to_ascii_lowercase().as_str() {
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

        // Palette input
        if self.palette.open {
            match logical_key {
                Key::Named(NamedKey::Escape) => {
                    self.palette.close();
                    self.focus = FocusTarget::Editor;
                }
                Key::Named(NamedKey::ArrowUp) => self.palette.move_up(),
                Key::Named(NamedKey::ArrowDown) => self.palette.move_down(),
                Key::Named(NamedKey::Enter) => {
                    if let Some(action) = self.palette.confirm() {
                        self.focus = FocusTarget::Editor;
                        self.execute_action(action);
                    }
                }
                Key::Named(NamedKey::Backspace) => {
                    self.palette.query.pop();
                    self.palette.selected = 0;
                }
                _ => {
                    if !ctrl {
                        if let Some(t) = text {
                            for ch in t.chars() {
                                if !ch.is_control() {
                                    self.palette.query.push(ch);
                                    self.palette.selected = 0;
                                }
                            }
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
                        "z" => {
                            buf.undo();
                            return;
                        }
                        "y" => {
                            buf.redo();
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
                                }
                            }
                            return;
                        }
                        _ => {}
                    }
                }
            }

            match logical_key {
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
                                buf.insert_str(&clean);
                            }
                        }
                    }
                }
            }
        }
    }
}

impl ApplicationHandler<AppEvent> for RideApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            let attrs = WindowAttributes::default()
                .with_title("R.Ide/ — RIDE Is Definitely an Editor")
                .with_inner_size(LogicalSize::new(1280.0, 800.0));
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
                self.sync_terminal_size();
                self.request_redraw();
            }
            WindowEvent::ModifiersChanged(mods) => {
                self.modifiers = mods.state();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_pos = (position.x as f32, position.y as f32);
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let (x, y) = self.cursor_pos;
                self.handle_click(x, y);
                self.request_redraw();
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
                        show_sidebar: self.show_sidebar,
                        show_terminal: self.show_terminal,
                        status_message: &self.status_message,
                    };
                    let scene = build_scene(&layout, &snapshot, w, h);
                    match renderer.render(&scene) {
                        Ok(()) => {}
                        Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                            renderer.resize(renderer.width, renderer.height);
                        }
                        Err(wgpu::SurfaceError::OutOfMemory) => event_loop.exit(),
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
