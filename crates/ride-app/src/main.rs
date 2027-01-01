#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod anim;
mod ide_panels;
mod media;
mod media_ui;
mod menus;
mod onboarding;
mod palette;
mod settings_ui;
mod sidebar_ui;
mod splash_ui;
mod split_pane;
mod terminal;
mod ui;

use anim::{anim_key, AnimEngine, AnimSettings};
use ide_panels::{
    DebugPanelState, GitPanelState, LspBottomView, LspPanelState, PluginPanelState,
    SearchPanelState, ToolchainPanelState,
};
use media::{classify_media, MediaKind, MediaPreview};
use media_ui::{MediaControlAction, MediaHitRegion};
use menus::{ContextMenuState, TopMenuKind};
use onboarding::{OnboardingAction, OnboardingHitRegion, TOTAL_TOUR_STEPS};
use palette::{CommandAction, CommandPalette, PaletteMode};
use ride_core::{
    search_workspace, AutoSaveMode, CursorDirection, FileTree, GitStatus, Language,
    RemoteWorkspace, RideConfig, SearchMatch, SshTarget, TextBuffer, Theme,
};
use ride_lsp::{
    apply_workspace_edit, apply_workspace_edit_to_disk, CompletionItem, LspEvent, LspManager,
    LspPosition, LspRange, WorkspaceEdit,
};
use ride_render::GpuRenderer;
use ride_syntax::{
    compute_fold_ranges, expand_selection_lines, has_tree_sitter_grammar, highlight_document_ast,
    shrink_selection_lines, FoldRange, HighlightSpan, TextPoint,
};
use settings_ui::{SettingsCategory, SettingsControlAction, SettingsHitRegion};
use split_pane::{PaneRect, SplitDirection, SplitLayout};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};
use terminal::TerminalManager;
use ui::{
    build_scene, BottomPanelTab, FocusTarget, IdeHitAction, IdeHitRegion, Layout, Rect,
    SidebarView, UiSnapshot,
};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};
use winit::window::{CursorIcon, ResizeDirection, Window, WindowAttributes, WindowId};

#[derive(Debug, Clone)]
enum AppEvent {
    TerminalOutput,
    Lsp(LspEvent),
    MediaUpdated,
}

#[derive(Debug, Clone, PartialEq)]
enum DragMode {
    None,
    SidebarResize,
    TerminalResize,
    EditorSelect,
    MinimapDrag,
    MediaSeek(Rect),
    MediaVolume(Rect),
    MediaPan {
        start_pos: (f32, f32),
        start_pan: (f32, f32),
    },
    FileTreePending {
        path: PathBuf,
        is_dir: bool,
        start_pos: (f32, f32),
    },
    FileTreeDragging(PathBuf),
}

const WELCOME_SNIPPET: &str = r#"// R.Ide/ — Rust GPU Code Editor (winit + wgpu + Tree-sitter + LSP + DAP)
//
// Key Shortcuts:
//   Files & Search  -> Ctrl+P (Quick Open), Ctrl+Shift+F (Workspace Search & Replace)
//   LSP             -> Ctrl+Space (Complete), F12 (Definition), Shift+F12 (References),
//                      F2 (Rename), Ctrl+. (Code Actions), Ctrl+Shift+O / Ctrl+T (Symbols)
//   Editing         -> Ctrl+D (Next Occurrence), Ctrl+\ (Split Pane), Alt+Shift+Right (Expand)
//   Terminal & DAP  -> Ctrl+` (Terminal), Ctrl+Shift+T (New Tab), F9 (Breakpoint), F5 (Debug)
//   Settings        -> Ctrl+,

fn main() {
    println!("R.Ide/ ready.");
}
"#;

struct RideApp {
    proxy: EventLoopProxy<AppEvent>,
    window: Option<Arc<Window>>,
    renderer: Option<GpuRenderer>,
    workspace_root: PathBuf,
    config: RideConfig,
    themes: Vec<(String, Option<PathBuf>, Theme)>,
    theme: Theme,
    tabs: Vec<TextBuffer>,
    active_tab: usize,
    media_previews: HashMap<PathBuf, MediaPreview>,
    media_hits: Vec<MediaHitRegion>,
    file_tree: FileTree,
    git_status: GitStatus,
    lsp: LspManager,
    completions: Vec<CompletionItem>,
    completion_selected: usize,
    completion_scroll: usize,
    selected_dir: Option<PathBuf>,
    drop_target_dir: Option<PathBuf>,
    terminal_mgr: TerminalManager,
    split_layout: SplitLayout,
    sidebar_view: SidebarView,
    git_panel: GitPanelState,
    search_panel: SearchPanelState,
    debug_panel: DebugPanelState,
    lsp_panel: LspPanelState,
    plugin_panel: PluginPanelState,
    toolchain_panel: ToolchainPanelState,
    remote_workspace: Option<RemoteWorkspace>,
    show_inlay_hints: bool,
    ast_highlights: HashMap<usize, Vec<Vec<HighlightSpan>>>,
    ast_folds: HashMap<usize, Vec<FoldRange>>,
    ide_hits: Vec<IdeHitRegion>,
    palette: CommandPalette,
    active_top_menu: Option<TopMenuKind>,
    context_menu: Option<ContextMenuState>,
    settings_open: bool,
    settings_category: SettingsCategory,
    settings_scroll_y: f32,
    editing_font_input: bool,
    font_input_buf: String,
    settings_hits: Vec<SettingsHitRegion>,
    onboarding_step: Option<usize>,
    onboarding_hits: Vec<OnboardingHitRegion>,
    focus: FocusTarget,
    modifiers: ModifiersState,
    cursor_pos: (f32, f32),
    drag_mode: DragMode,
    last_click_time: Instant,
    last_click_pos: (f32, f32),
    last_pty_resize: Instant,
    pending_autosave_at: Option<Instant>,
    pending_diag_at: Option<Instant>,
    suppress_line_diag: Option<usize>,
    find_open: bool,
    replace_open: bool,
    find_query: String,
    replace_query: String,
    find_matches: Vec<SearchMatch>,
    find_index: usize,
    bottom_tab: BottomPanelTab,
    status_message: String,
    clipboard: Option<arboard::Clipboard>,
    anim: AnimEngine,
    next_anim_frame_at: Option<Instant>,
}

impl RideApp {
    fn new(workspace_root: PathBuf, proxy: EventLoopProxy<AppEvent>) -> Self {
        let mut config = RideConfig::load();
        let workspace_root = workspace_root
            .canonicalize()
            .unwrap_or(workspace_root);
        if config.last_workspace.as_ref() != Some(&workspace_root) {
            config.last_workspace = Some(workspace_root.clone());
            config.save();
        }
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
        let git_status = if config.git_enabled {
            GitStatus::query(&workspace_root)
        } else {
            GitStatus::default()
        };
        let welcome = TextBuffer::from_text(WELCOME_SNIPPET, Language::Rust);

        let mut terminal_mgr = TerminalManager::new(&workspace_root);
        let proxy_term = proxy.clone();
        let _ = terminal_mgr.new_tab(move || {
            let _ = proxy_term.send_event(AppEvent::TerminalOutput);
        });

        let proxy_lsp = proxy.clone();
        let lsp = LspManager::new(workspace_root.clone(), move |ev| {
            let _ = proxy_lsp.send_event(AppEvent::Lsp(ev));
        });

        let initial_onboarding_step = if !config.onboarding_completed {
            Some(0)
        } else {
            None
        };
        let mut app = Self {
            proxy,
            window: None,
            renderer: None,
            workspace_root,
            config,
            themes,
            theme,
            tabs: vec![welcome],
            active_tab: 0,
            media_previews: HashMap::new(),
            media_hits: Vec::new(),
            file_tree,
            git_status,
            lsp,
            completions: Vec::new(),
            completion_selected: 0,
            completion_scroll: 0,
            selected_dir: None,
            drop_target_dir: None,
            terminal_mgr,
            split_layout: SplitLayout::new(),
            sidebar_view: SidebarView::Explorer,
            git_panel: GitPanelState::new(),
            search_panel: SearchPanelState::new(),
            debug_panel: DebugPanelState::new(),
            lsp_panel: LspPanelState::new(),
            plugin_panel: PluginPanelState::new(),
            toolchain_panel: ToolchainPanelState::new(),
            remote_workspace: None,
            show_inlay_hints: true,
            ast_highlights: HashMap::new(),
            ast_folds: HashMap::new(),
            ide_hits: Vec::new(),
            palette: CommandPalette::new(&theme_names),
            active_top_menu: None,
            context_menu: None,
            settings_open: false,
            settings_category: SettingsCategory::Appearance,
            settings_scroll_y: 0.0,
            editing_font_input: false,
            font_input_buf: String::new(),
            settings_hits: Vec::new(),
            onboarding_step: initial_onboarding_step,
            onboarding_hits: Vec::new(),
            focus: FocusTarget::Editor,
            modifiers: ModifiersState::empty(),
            cursor_pos: (0.0, 0.0),
            drag_mode: DragMode::None,
            last_click_time: Instant::now(),
            last_click_pos: (0.0, 0.0),
            last_pty_resize: Instant::now(),
            pending_autosave_at: None,
            pending_diag_at: None,
            suppress_line_diag: None,
            find_open: false,
            replace_open: false,
            find_query: String::new(),
            replace_query: String::new(),
            find_matches: Vec::new(),
            find_index: 0,
            bottom_tab: BottomPanelTab::Terminal,
            status_message: "Ready — Ctrl+P files, Ctrl+, settings".to_string(),
            clipboard: arboard::Clipboard::new().ok(),
            anim: AnimEngine::new(),
            next_anim_frame_at: None,
        };
        app.reload_plugins_and_lsp();
        if app.config.git_enabled {
            let _ = app.git_panel.refresh_branches(&app.workspace_root);
        }
        app.refresh_ast_for_tab(0);
        app
    }

    fn spawn_terminal_tab(&mut self) {
        let proxy_term = self.proxy.clone();
        match self.terminal_mgr.new_tab(move || {
            let _ = proxy_term.send_event(AppEvent::TerminalOutput);
        }) {
            Ok(_) => {
                self.sync_terminal_size();
                self.status_message = format!("Terminal tabs: {}", self.terminal_mgr.tab_count());
            }
            Err(e) => {
                self.status_message = format!("Terminal error: {e}");
            }
        }
    }

    fn rebuild_palette_commands(&mut self) {
        let theme_names: Vec<String> = self.themes.iter().map(|(n, _, _)| n.clone()).collect();
        let plugin_cmds: Vec<(String, String)> = self
            .plugin_panel
            .manager
            .custom_commands()
            .into_iter()
            .map(|(_, c)| (c.id.clone(), c.title.clone()))
            .collect();
        self.palette.rebuild_commands(&theme_names, &plugin_cmds);
    }

    fn parse_plugin_language(name: &str) -> Option<Language> {
        match name.trim().to_ascii_lowercase().as_str() {
            "rust" | "rs" => Some(Language::Rust),
            "python" | "py" => Some(Language::Python),
            "javascript" | "js" => Some(Language::JavaScript),
            "typescript" | "ts" => Some(Language::TypeScript),
            "c" => Some(Language::C),
            "cpp" | "c++" => Some(Language::Cpp),
            "go" | "golang" => Some(Language::Go),
            "java" => Some(Language::Java),
            "html" => Some(Language::Html),
            "css" => Some(Language::Css),
            "json" => Some(Language::Json),
            "toml" => Some(Language::Toml),
            "markdown" | "md" => Some(Language::Markdown),
            "shell" | "bash" | "sh" => Some(Language::Shell),
            _ => None,
        }
    }

    fn reload_plugins_and_lsp(&mut self) {
        let warnings = self.plugin_panel.reload(Some(&self.workspace_root));
        for srv in self.plugin_panel.manager.lsp_overrides() {
            if let Some(lang) = Self::parse_plugin_language(&srv.language) {
                self.lsp
                    .register_server(lang, srv.command.clone(), srv.args.clone());
            }
        }
        self.rebuild_palette_commands();
        let count = self.plugin_panel.manager.list().len();
        if count > 0 || !warnings.is_empty() {
            self.status_message = if warnings.is_empty() {
                format!("Loaded {count} plugins")
            } else {
                format!("Loaded {count} plugins ({} warnings)", warnings.len())
            };
        }
    }

    fn refresh_ast_for_tab(&mut self, tab_idx: usize) {
        let Some(buf) = self.tabs.get(tab_idx) else {
            self.ast_highlights.remove(&tab_idx);
            self.ast_folds.remove(&tab_idx);
            return;
        };
        if buf.is_large_file() {
            // Large File Mode: skip full-document Tree-sitter AST parsing & folding;
            // visible viewport lines are highlighted on the fly via ride_syntax::highlight_line.
            self.ast_highlights.remove(&tab_idx);
            self.ast_folds.remove(&tab_idx);
            return;
        }
        let text = buf.rope.to_string();
        let lang = buf.language;
        let folds = compute_fold_ranges(&text, lang);
        self.ast_folds.insert(tab_idx, folds);
        if has_tree_sitter_grammar(lang) {
            let hl = highlight_document_ast(&text, lang);
            self.ast_highlights.insert(tab_idx, hl);
        } else {
            self.ast_highlights.remove(&tab_idx);
        }
    }

    fn refresh_all_ast(&mut self) {
        self.ast_highlights.clear();
        self.ast_folds.clear();
        for i in 0..self.tabs.len() {
            self.refresh_ast_for_tab(i);
        }
    }

    fn request_inlay_hints_for_active(&mut self) {
        if !self.show_inlay_hints || !self.config.lsp_enabled {
            return;
        }
        if let Some(buf) = self.tabs.get(self.active_tab) {
            if let Some(path) = &buf.path {
                let end_line = buf.line_count().saturating_sub(1);
                let range = LspRange::new(LspPosition::new(0, 0), LspPosition::new(end_line, 0));
                self.lsp.request_inlay_hints(path, buf.language, range);
            }
        }
    }

    fn apply_lsp_workspace_edit(&mut self, edit: &WorkspaceEdit) {
        let mut open_buffers: HashMap<PathBuf, String> = HashMap::new();
        for buf in &self.tabs {
            if let Some(p) = &buf.path {
                open_buffers.insert(p.clone(), buf.rope.to_string());
                if let Ok(canon) = p.canonicalize() {
                    open_buffers.insert(canon, buf.rope.to_string());
                }
            }
        }
        let mut disk_only = WorkspaceEdit::default();
        for (p, edits) in &edit.changes {
            let canon = p.canonicalize().unwrap_or_else(|_| p.clone());
            if !open_buffers.contains_key(p) && !open_buffers.contains_key(&canon) {
                disk_only.changes.insert(p.clone(), edits.clone());
            }
        }
        let mut modified_open = 0usize;
        if let Ok(updated) = apply_workspace_edit(edit, &open_buffers) {
            for (idx, buf) in self.tabs.iter_mut().enumerate() {
                if let Some(p) = &buf.path {
                    let canon = p.canonicalize().unwrap_or_else(|_| p.clone());
                    if let Some(new_text) = updated.get(p).or_else(|| updated.get(&canon)) {
                        let saved = buf.cursor;
                        buf.select_all();
                        buf.insert_str(new_text);
                        buf.set_cursor(saved.line, saved.col, false);
                        modified_open += 1;
                        let _ = idx;
                    }
                }
            }
        }
        let modified_disk = if !disk_only.changes.is_empty() {
            apply_workspace_edit_to_disk(&disk_only)
                .map(|v| v.len())
                .unwrap_or(0)
        } else {
            0
        };
        self.refresh_all_ast();
        self.flush_diagnostics_now();
        self.refresh_git();
        self.status_message = format!(
            "Applied workspace edit ({modified_open} open, {modified_disk} on disk)"
        );
    }

    fn sync_active_tab_to_split(&mut self) {
        self.split_layout.active_pane_mut().active_tab = self.active_tab;
    }

    fn current_layout(&self) -> Layout {
        let (w, h, scale) = if let (Some(r), Some(win)) = (&self.renderer, &self.window) {
            (r.width as f32, r.height as f32, win.scale_factor() as f32)
        } else {
            (1340.0, 840.0, 1.0)
        };
        let sw = if self.config.animations_enabled && !self.anim.splash.is_active() {
            self.anim.sidebar_w.value()
        } else if self.config.show_sidebar {
            self.config.sidebar_width
        } else {
            0.0
        };
        let th = if self.config.animations_enabled && !self.anim.splash.is_active() {
            self.anim.terminal_h.value()
        } else if self.config.show_terminal {
            self.config.terminal_height
        } else {
            0.0
        };
        Layout::compute_with_panels(w, h, scale, &self.config, !self.tabs.is_empty(), sw, th)
    }

    fn request_redraw(&self) {
        if let Some(win) = &self.window {
            win.request_redraw();
        }
    }

    fn sync_anim_targets(&mut self, layout: &Layout) {
        let enabled = self.config.animations_enabled;
        let s = layout.scale;
        let ed = layout.editor;

        // 1. Sidebar & Terminal smooth open/close (snaps during splitter drag)
        let target_sw = if self.config.show_sidebar {
            self.config.sidebar_width
        } else {
            0.0
        };
        let target_th = if self.config.show_terminal {
            self.config.terminal_height
        } else {
            0.0
        };
        let dragging_splitter = matches!(
            self.drag_mode,
            DragMode::SidebarResize | DragMode::TerminalResize
        );
        self.anim
            .sync_panels(target_sw, target_th, dragging_splitter, enabled);

        // 2. Hybrid smooth vertical scroll step
        if let Some((tab_idx, target_y)) = self.anim.scroll_y_target {
            if tab_idx == self.active_tab {
                if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                    if !enabled {
                        buf.scroll_y = target_y;
                        self.anim.scroll_y_target = None;
                    } else {
                        let dt = self.anim.dt().clamp(0.002, 0.05);
                        let alpha = 1.0 - (-20.0 * dt).exp();
                        buf.scroll_y += (target_y - buf.scroll_y) * alpha;
                        if (target_y - buf.scroll_y).abs() <= 0.35 {
                            buf.scroll_y = target_y;
                            self.anim.scroll_y_target = None;
                        } else {
                            self.anim.mark_active();
                        }
                    }
                } else {
                    self.anim.scroll_y_target = None;
                }
            } else {
                self.anim.scroll_y_target = None;
            }
        }

        // 3. Editor Caret + Active Line Y + Scrollbar hover/auto-fade
        if let Some(buf) = self.tabs.get(self.active_tab) {
            let code_x = ed.x + layout.gutter_w + 12.0 * s;
            let pad_top = 4.0 * s;
            let tab_w = self.config.tab_size.max(2);
            let h_offset_cols = (buf.scroll_x / layout.char_width).floor().max(0.0) as usize;
            let cur_vis = buf.visual_col(buf.cursor.line, buf.cursor.col, tab_w);
            let target_cx = code_x + (cur_vis as f32 - h_offset_cols as f32) * layout.char_width;
            let target_cy =
                ed.y + pad_top + (buf.cursor.line as f32 * layout.line_height) - buf.scroll_y;

            let (prev_cx, prev_cy) = self.anim.caret.position();
            if (target_cx - prev_cx).abs() > 0.5 || (target_cy - prev_cy).abs() > 0.5 {
                self.anim.reset_caret_blink();
            }

            if self.anim.caret.sync_target(
                self.active_tab,
                target_cx,
                target_cy,
                buf.scroll_y,
                h_offset_cols,
                layout.char_width,
                (ed.x, ed.y),
                s,
                enabled && self.config.typing_effect_enabled,
            ) {
                self.anim.mark_active();
            }

            self.anim.sync_active_line_y(
                self.active_tab,
                target_cy,
                buf.scroll_y,
                ed.y,
                s,
                enabled,
            );
        }

        let (mx, my) = self.cursor_pos;
        let sb_hovered = !self.settings_open
            && mx >= ed.x + ed.w - 18.0 * s
            && mx <= ed.x + ed.w + 2.0 * s
            && my >= ed.y
            && my <= ed.y + ed.h;
        self.anim.sync_scrollbar(sb_hovered, enabled);

        // 4. Tab Bar sliding active indicator
        if !self.tabs.is_empty() {
            let tab_x = layout.tab_bar.x + self.active_tab as f32 * layout.tab_width;
            self.anim
                .sync_tab_indicator(tab_x, layout.tab_width, enabled);
        }

        // 5. Bottom Panel (TERMINAL | PROBLEMS | LSP) sliding underline
        if layout.terminal.h > 20.0 {
            let (term_r, prob_r, lsp_r) = layout.bottom_tab_rects();
            let (bx, bw) = match self.bottom_tab {
                BottomPanelTab::Terminal => (term_r.x + 4.0 * s, term_r.w - 8.0 * s),
                BottomPanelTab::Problems => (prob_r.x + 4.0 * s, prob_r.w - 8.0 * s),
                BottomPanelTab::Lsp => (lsp_r.x + 4.0 * s, lsp_r.w - 8.0 * s),
            };
            self.anim.sync_bottom_tab_indicator(bx, bw, enabled);
        }

        // 6. Command Palette open/close & sliding selection
        let pal_sel_y = (self.palette.selected.saturating_sub(self.palette.scroll_offset)) as f32;
        self.anim.sync_palette(self.palette.open, pal_sel_y, enabled);

        // 7. Autocomplete popup & sliding selection
        let ac_open = !self.completions.is_empty() && self.focus == FocusTarget::Editor;
        let ac_sel_y = self
            .completion_selected
            .saturating_sub(self.completion_scroll) as f32;
        self.anim.sync_autocomplete(ac_open, ac_sel_y, enabled);

        // 8. Top Menu & Context Menu unfold
        let menu_id: u64 = if let Some(kind) = self.active_top_menu {
            100 + kind as u64
        } else if let Some(cm) = &self.context_menu {
            200 + (cm.x as u64).wrapping_mul(31) + cm.y as u64
        } else {
            0
        };
        self.anim.sync_menu(menu_id, enabled);

        // 9. Find / Replace bar slide-in & height
        let find_target_h = if self.replace_open { 74.0 * s } else { 36.0 * s };
        self.anim
            .sync_find_bar(self.find_open, find_target_h, enabled);

        // 10. Settings category sliding indicator & animated toggle switches
        if self.settings_open {
            let cat_idx = SettingsCategory::ALL
                .iter()
                .position(|c| *c == self.settings_category)
                .unwrap_or(0);
            self.anim.sync_settings_cat(cat_idx as f32, enabled);

            const NS_SWITCH: u64 = 0x5357_4954;
            let switches = [
                (1u64, self.config.line_numbers),
                (2, self.config.indent_guides),
                (3, self.config.animations_enabled),
                (4, self.config.splash_animation),
                (5, self.config.typing_effect_enabled),
                (6, self.config.auto_pairs),
                (7, self.config.lsp_enabled),
                (8, self.config.git_enabled),
            ];
            for (id, on) in switches {
                let target = if on { 1.0 } else { 0.0 };
                self.anim.smooth_to(anim_key(NS_SWITCH, id), target, 24.0);
            }
        }
    }

    fn refresh_git(&mut self) {
        if self.config.git_enabled {
            self.git_status = GitStatus::query(&self.workspace_root);
            let _ = self.git_panel.refresh_branches(&self.workspace_root);
            if let Some(path) = self
                .tabs
                .get(self.active_tab)
                .and_then(|b| b.path.clone())
            {
                self.git_panel
                    .refresh_gutter_diff(&self.workspace_root, &path);
            }
        } else {
            self.git_status = GitStatus::default();
        }
    }

    fn sync_terminal_size(&mut self) {
        if !self.config.show_terminal {
            return;
        }
        let layout = self.current_layout();
        let (rows, cols) = layout.terminal_grid_size();
        self.terminal_mgr.resize_all(rows, cols);
    }

    fn switch_workspace(&mut self, new_root: PathBuf) {
        if !new_root.is_dir() {
            self.status_message = format!("Not a directory: {}", new_root.display());
            return;
        }
        let new_root = new_root.canonicalize().unwrap_or(new_root);
        self.workspace_root = new_root.clone();
        self.config.last_workspace = Some(new_root.clone());
        self.config.save();
        self.file_tree = FileTree::new(new_root.clone());
        self.selected_dir = None;
        self.refresh_git();
        self.lsp.set_root(new_root.clone());
        self.reload_plugins_and_lsp();

        self.terminal_mgr = TerminalManager::new(&new_root);
        self.spawn_terminal_tab();
        self.status_message = format!("Workspace: {}", self.file_tree.root_name());
    }

    fn spawn_new_window(&mut self, dir: Option<PathBuf>) {
        let target = dir.unwrap_or_else(|| self.workspace_root.clone());
        if let Ok(exe) = std::env::current_exe() {
            match Command::new(exe).arg(&target).spawn() {
                Ok(_) => {
                    self.status_message = format!("Opened new window at {}", target.display());
                }
                Err(e) => {
                    self.status_message = format!("New window failed: {e}");
                }
            }
        }
    }

    fn open_folder_dialog(&mut self) {
        // Try native Linux folder picker (kdialog / zenity), fallback to OpenFolder prompt modal
        let picked = Command::new("kdialog")
            .args([
                "--getexistingdirectory",
                &self.workspace_root.to_string_lossy(),
                "--title",
                "R.IDE — Open Folder",
            ])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .or_else(|| {
                Command::new("zenity")
                    .args([
                        "--file-selection",
                        "--directory",
                        "--title=R.IDE — Open Folder",
                    ])
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
            })
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty());

        if let Some(dir) = picked {
            self.switch_workspace(PathBuf::from(dir));
        } else {
            self.palette.open_folder_prompt(&self.workspace_root);
            self.focus = FocusTarget::Palette;
        }
    }

    fn maybe_autosave_all(&mut self, reason: &str) {
        let mut saved_count = 0;
        for buf in &mut self.tabs {
            if buf.dirty && buf.path.is_some() && buf.save().is_ok() {
                saved_count += 1;
            }
        }
        if saved_count > 0 {
            self.refresh_git();
            self.status_message = format!("Auto-saved ({reason})");
        }
    }

    fn maybe_autosave_active(&mut self, reason: &str) {
        if let Some(buf) = self.tabs.get_mut(self.active_tab) {
            if buf.dirty && buf.path.is_some() && buf.save().is_ok() {
                let name = buf.title();
                self.refresh_git();
                self.status_message = format!("Auto-saved {name} ({reason})");
                self.anim.trigger_status_toast();
            }
        }
    }

    fn flush_diagnostics_now(&mut self) {
        self.pending_diag_at = None;
        self.suppress_line_diag = None;
        if self.config.lsp_enabled {
            if let Some(buf) = self.tabs.get(self.active_tab) {
                if let Some(path) = &buf.path {
                    self.lsp
                        .notify_change(path, buf.language, &buf.rope.to_string());
                }
            }
        }
    }

    fn current_word_prefix(&self) -> String {
        let Some(buf) = self.tabs.get(self.active_tab) else {
            return String::new();
        };
        let line = buf.line_text(buf.cursor.line);
        let chars: Vec<char> = line.chars().collect();
        let col = buf.cursor.col.min(chars.len());
        let mut start = col;
        while start > 0
            && (buf.language.is_word_char(chars[start - 1])
                || (buf.language == ride_core::Language::Html
                    && matches!(chars[start - 1], ':' | '!' | '>' | '*')))
        {
            start -= 1;
        }
        // Include leading `@` for CSS at-rules / Python decorators / Java annotations
        if start > 0 && chars[start - 1] == '@' {
            start -= 1;
        }
        chars[start..col].iter().collect()
    }

    fn update_live_completions(&mut self) {
        if !self.config.lsp_enabled {
            self.completions.clear();
            return;
        }
        let Some(buf) = self.tabs.get(self.active_tab) else {
            self.completions.clear();
            return;
        };
        let prefix = self.current_word_prefix();
        let html_empty_bang = buf.language == ride_core::Language::Html
            && prefix == "!"
            && buf.rope.to_string().trim() == "!";
        let html_instant = html_empty_bang
            || (buf.language == ride_core::Language::Html && {
                let line = buf.line_text(buf.cursor.line);
                let chars: Vec<char> = line.chars().collect();
                let col = buf.cursor.col.min(chars.len());
                let p_len = prefix.chars().count();
                p_len == 1
                    && col >= 2
                    && chars.get(col.saturating_sub(2)) == Some(&'<')
                    && prefix.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            });
        let normal_trigger = prefix.len() >= 2
            && prefix
                .chars()
                .next()
                .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '-' || c == '@' || c == '$');
        if html_instant || normal_trigger {
            let items =
                LspManager::local_completions(buf.language, &prefix, &buf.rope.to_string(), false);
            self.completions = items;
            self.completion_selected = 0;
            self.completion_scroll = 0;
        } else {
            self.completions.clear();
        }
    }

    fn apply_quick_fix_on_current_line(&mut self) -> bool {
        let Some(buf) = self.tabs.get(self.active_tab) else {
            return false;
        };
        let Some(path) = buf.path.clone() else {
            return false;
        };
        let cur_line = buf.cursor.line;
        let diags = self.lsp.diagnostics_for(&path);
        let Some(diag) = diags
            .into_iter()
            .find(|d| d.line == cur_line && d.suggestion.is_some())
        else {
            self.status_message = "No quick fix available on this line".to_string();
            return false;
        };
        let Some(sug) = diag.suggestion else {
            return false;
        };
        if let Some(buf_mut) = self.tabs.get_mut(self.active_tab) {
            buf_mut.selection_anchor = Some(ride_core::Cursor {
                line: diag.line,
                col: diag.start_col,
            });
            buf_mut.cursor = ride_core::Cursor {
                line: diag.line,
                col: diag.end_col,
            };
            buf_mut.insert_str(&sug);
            self.status_message = format!("Quick Fix: replaced with '{sug}'");
            self.flush_diagnostics_now();
            return true;
        }
        false
    }

    fn on_buffer_edited(&mut self, completed_line: bool) {
        self.refresh_ast_for_tab(self.active_tab);
        if self.config.lsp_enabled {
            if completed_line {
                self.flush_diagnostics_now();
            } else if let Some(buf) = self.tabs.get(self.active_tab) {
                // Suppress red underline on the active line while typing; run check after 800ms pause
                self.suppress_line_diag = Some(buf.cursor.line);
                self.pending_diag_at = Some(Instant::now() + Duration::from_millis(800));
            }
        }
        match self.config.auto_save {
            AutoSaveMode::Off | AutoSaveMode::OnFocusChange => {}
            AutoSaveMode::AfterDelay => {
                self.pending_autosave_at = Some(Instant::now() + Duration::from_millis(1500));
            }
            AutoSaveMode::OnLineComplete => {
                if completed_line {
                    self.maybe_autosave_active("line");
                }
            }
            AutoSaveMode::Smart => {
                if completed_line {
                    self.maybe_autosave_active("smart");
                    self.pending_autosave_at = None;
                } else {
                    self.pending_autosave_at = Some(Instant::now() + Duration::from_millis(1500));
                }
            }
        }
    }

    fn on_focus_lost_or_tab_switch(&mut self) {
        if matches!(
            self.config.auto_save,
            AutoSaveMode::OnFocusChange | AutoSaveMode::Smart
        ) {
            self.maybe_autosave_all("focus");
            self.pending_autosave_at = None;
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

            let tab_w = self.config.tab_size.max(2);
            let cur_x = buf.visual_col(buf.cursor.line, buf.cursor.col, tab_w) as f32 * layout.char_width;
            let view_w = (layout.editor.w - layout.gutter_w - 48.0 * layout.scale)
                .max(layout.char_width * 8.0);
            if cur_x < buf.scroll_x {
                buf.scroll_x = cur_x;
            } else if cur_x + layout.char_width * 2.0 > buf.scroll_x + view_w {
                buf.scroll_x = (cur_x + layout.char_width * 4.0 - view_w).max(0.0);
            }
        }
    }

    fn replace_current_match(&mut self) {
        if self.find_matches.is_empty() {
            return;
        }
        let m = self.find_matches[self.find_index.min(self.find_matches.len() - 1)];
        let rep = self.replace_query.clone();
        if let Some(buf) = self.tabs.get_mut(self.active_tab) {
            buf.replace_match(m, &rep);
        }
        self.on_buffer_edited(false);
        self.update_find_matches();
    }

    fn replace_all_matches(&mut self) {
        let q = self.find_query.clone();
        let rep = self.replace_query.clone();
        if q.is_empty() {
            return;
        }
        let count = if let Some(buf) = self.tabs.get_mut(self.active_tab) {
            buf.replace_all(&q, &rep)
        } else {
            0
        };
        if count > 0 {
            self.status_message = format!("Replaced {count} occurrences");
            self.on_buffer_edited(false);
            self.update_find_matches();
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
        let list_top = layout.sidebar.y + 35.0 * layout.scale;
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

    fn active_media_path(&self) -> Option<PathBuf> {
        let p = self.tabs.get(self.active_tab)?.path.as_ref()?;
        if self.media_previews.contains_key(p) {
            Some(p.clone())
        } else {
            None
        }
    }

    fn active_media(&self) -> Option<&MediaPreview> {
        let p = self.tabs.get(self.active_tab)?.path.as_ref()?;
        self.media_previews.get(p)
    }

    fn active_media_mut(&mut self) -> Option<&mut MediaPreview> {
        let p = self.tabs.get(self.active_tab)?.path.clone()?;
        self.media_previews.get_mut(&p)
    }

    fn pause_background_videos(&mut self) {
        let active = self.active_media_path();
        for (path, media) in &mut self.media_previews {
            if media.kind == MediaKind::Video && active.as_ref() != Some(path) && media.is_playing()
            {
                media.pause();
            }
        }
    }

    fn tick_media(&mut self) -> bool {
        let mut need_continuous = false;
        let mut uploads: Vec<(u64, u32, u32, Vec<u8>)> = Vec::new();
        for media in self.media_previews.values_mut() {
            if let Some(frame) = media.tick() {
                uploads.push((media.id, frame.width, frame.height, frame.rgba));
            }
            if media.needs_continuous_ticks() {
                need_continuous = true;
            }
        }
        if let Some(renderer) = &mut self.renderer {
            for (id, w, h, rgba) in uploads {
                renderer.upload_texture(id, w, h, &rgba);
            }
        }
        need_continuous
    }

    fn apply_media_action(&mut self, action: MediaControlAction) {
        if matches!(action, MediaControlAction::EditAsText) {
            if let Some(path) = self.active_media_path() {
                if let Some(removed) = self.media_previews.remove(&path) {
                    if let Some(r) = &mut self.renderer {
                        r.remove_texture(removed.id);
                    }
                }
                if let Ok(buf) = TextBuffer::open(&path) {
                    let name = buf.title();
                    if let Some(slot) = self.tabs.get_mut(self.active_tab) {
                        *slot = buf;
                    }
                    self.status_message = format!("Editing {name} as text");
                }
            }
            return;
        }

        let Some(media) = self.active_media_mut() else {
            return;
        };
        match action {
            MediaControlAction::TogglePlay => media.toggle_play(),
            MediaControlAction::SeekRatio(r) => {
                let dur = media.metadata.duration_secs;
                if dur > 0.0 {
                    media.seek(dur * r.clamp(0.0, 1.0));
                }
            }
            MediaControlAction::SeekDelta(d) => media.seek_relative(d),
            MediaControlAction::ToggleMute => media.toggle_mute(),
            MediaControlAction::SetVolumeRatio(v) => media.set_volume(v),
            MediaControlAction::ToggleLoop => media.toggle_loop(),
            MediaControlAction::CycleSpeed => media.cycle_speed(),
            MediaControlAction::ZoomIn => media.zoom_in(),
            MediaControlAction::ZoomOut => media.zoom_out(),
            MediaControlAction::ZoomActual => media.set_actual_size(),
            MediaControlAction::ZoomFit => media.set_fit(),
            MediaControlAction::RotateCw => media.rotate_cw(),
            MediaControlAction::ToggleCheckerboard => {
                media.show_checkerboard = !media.show_checkerboard;
            }
            MediaControlAction::EditAsText => {}
        }
    }

    fn update_open_tab_paths_after_move(&mut self, old_path: &Path, new_path: &Path) {
        let mut media_moves = Vec::new();
        for p in self.media_previews.keys() {
            if p == old_path {
                media_moves.push((p.clone(), new_path.to_path_buf()));
            } else if let Ok(rel) = p.strip_prefix(old_path) {
                media_moves.push((p.clone(), new_path.join(rel)));
            }
        }
        for (old_p, new_p) in media_moves {
            if let Some(mut m) = self.media_previews.remove(&old_p) {
                m.path = new_p.clone();
                self.media_previews.insert(new_p, m);
            }
        }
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
        self.on_focus_lost_or_tab_switch();
        self.completions.clear();
        if let Some(existing) = self
            .tabs
            .iter()
            .position(|t| t.path.as_ref() == Some(&path))
        {
            self.active_tab = existing;
            self.sync_active_tab_to_split();
            self.focus = FocusTarget::Editor;
            self.pause_background_videos();
            if self.config.git_enabled {
                self.git_panel
                    .refresh_gutter_diff(&self.workspace_root, &path);
            }
            if self.find_open {
                self.update_find_matches();
            }
            return;
        }

        if let Some(kind) = classify_media(&path) {
            let mut placeholder = TextBuffer::empty();
            placeholder.path = Some(path.clone());
            let name = placeholder.title();
            let proxy_media = self.proxy.clone();
            let preview = MediaPreview::open(
                path.clone(),
                kind,
                Arc::new(move || {
                    let _ = proxy_media.send_event(AppEvent::MediaUpdated);
                }),
            );
            self.media_previews.insert(path, preview);
            self.tabs.push(placeholder);
            self.active_tab = self.tabs.len() - 1;
            self.focus = FocusTarget::Editor;
            self.find_open = false;
            self.pause_background_videos();
            self.status_message = format!("Previewing {name} ({})", kind.label());
            return;
        }
        match TextBuffer::open(&path) {
            Ok(buf) => {
                let name = buf.title();
                let lang = buf.language;
                let text = buf.rope.to_string();
                self.tabs.push(buf);
                self.active_tab = self.tabs.len() - 1;
                self.sync_active_tab_to_split();
                self.refresh_ast_for_tab(self.active_tab);
                self.focus = FocusTarget::Editor;
                self.status_message = format!("Opened {name}");
                if self.config.git_enabled {
                    self.git_panel
                        .refresh_gutter_diff(&self.workspace_root, &path);
                    let _ = self.git_panel.refresh_blame(&self.workspace_root, &path, 1);
                }
                if self.config.lsp_enabled {
                    self.lsp.notify_open(&path, lang, &text);
                    self.request_inlay_hints_for_active();
                }
                if self.find_open {
                    self.update_find_matches();
                }
            }
            Err(e) => {
                self.status_message = format!("Open error: {e}");
            }
        }
    }

    fn accept_completion(&mut self, index: usize) {
        let tab_size = self.config.tab_size.max(2);
        if let Some(item) = self.completions.get(index).cloned() {
            if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                // Replace current partial identifier prefix (language-aware for CSS `-`, HTML `-`:`!`, JS/TS `$`, `@`)
                let line = buf.line_text(buf.cursor.line);
                let chars: Vec<char> = line.chars().collect();
                let col = buf.cursor.col.min(chars.len());
                let mut start = col;
                while start > 0
                    && (buf.language.is_word_char(chars[start - 1])
                        || (buf.language == ride_core::Language::Html
                            && matches!(chars[start - 1], ':' | '!' | '>' | '*')))
                {
                    start -= 1;
                }
                if start > 0 && chars[start - 1] == '@' {
                    start -= 1;
                }
                let preceded_by_lt = start > 0 && chars[start - 1] == '<';
                let followed_by_eq = chars.get(col) == Some(&'=');
                let base_indent: String = line
                    .chars()
                    .take_while(|c| *c == ' ' || *c == '\t')
                    .collect();
                let start_line = buf.cursor.line;
                if start < buf.cursor.col {
                    buf.selection_anchor = Some(ride_core::Cursor {
                        line: start_line,
                        col: start,
                    });
                }

                if buf.language == ride_core::Language::Html {
                    if let Some((text, line_off, col_off)) = ride_core::expand_html_completion(
                        &item.label,
                        &item.detail,
                        preceded_by_lt,
                        followed_by_eq,
                        &base_indent,
                        tab_size,
                    ) {
                        buf.insert_str(&text);
                        let target_col = if line_off == 0 {
                            start + col_off
                        } else {
                            col_off
                        };
                        buf.set_cursor(start_line + line_off, target_col, false);
                    } else {
                        buf.insert_str(&item.label);
                    }
                } else {
                    buf.insert_str(&item.label);
                }
            }
            self.completions.clear();
            self.on_buffer_edited(false);
        }
    }

    fn apply_onboarding_action(&mut self, action: OnboardingAction) {
        match action {
            OnboardingAction::NextStep => {
                if let Some(step) = self.onboarding_step {
                    if step + 1 >= TOTAL_TOUR_STEPS {
                        self.onboarding_step = None;
                        self.config.onboarding_completed = true;
                        self.config.save();
                        self.status_message = "R.Ide/'ye hoş geldin! Hazırsın.".to_string();
                    } else {
                        let next = step + 1;
                        if next == 1 {
                            self.config.show_sidebar = true;
                        } else if next == 4 {
                            self.config.show_terminal = true;
                        }
                        self.onboarding_step = Some(next);
                    }
                }
            }
            OnboardingAction::PrevStep => {
                if let Some(step) = self.onboarding_step {
                    self.onboarding_step = Some(step.saturating_sub(1));
                }
            }
            OnboardingAction::Finish => {
                self.onboarding_step = None;
                self.config.onboarding_completed = true;
                self.config.save();
                self.status_message = "R.Ide/'ye hoş geldin! Hazırsın.".to_string();
            }
            OnboardingAction::RunCommand(cmd) => {
                self.execute_action(cmd);
            }
        }
    }

    fn apply_settings_action(&mut self, action: SettingsControlAction) {
        if !matches!(action, SettingsControlAction::FocusFontInput) {
            self.commit_font_input();
        }
        match action {
            SettingsControlAction::BackToEditor => {
                self.settings_open = false;
                self.focus = FocusTarget::Editor;
                return;
            }
            SettingsControlAction::SelectCategory(cat) => {
                self.settings_category = cat;
                self.settings_scroll_y = 0.0;
                return;
            }
            SettingsControlAction::SelectTheme(name) => {
                if let Some((_, _, th)) = self.themes.iter().find(|(n, _, _)| n == &name) {
                    self.theme = th.clone();
                    self.config.theme_name = name;
                }
            }
            SettingsControlAction::FontDec => {
                self.config.font_size = (self.config.font_size - 1.0).max(10.0);
            }
            SettingsControlAction::FontInc => {
                self.config.font_size = (self.config.font_size + 1.0).min(28.0);
            }
            SettingsControlAction::FocusFontInput => {
                self.editing_font_input = true;
                self.font_input_buf = format!("{}", self.config.font_size as i32);
                return;
            }
            SettingsControlAction::SetTabSize(sz) => {
                self.config.tab_size = sz;
            }
            SettingsControlAction::SetAutoSave(mode) => {
                self.config.auto_save = mode;
            }
            SettingsControlAction::ToggleAutoPairs => {
                self.config.auto_pairs = !self.config.auto_pairs;
            }
            SettingsControlAction::ToggleLineNumbers => {
                self.config.line_numbers = !self.config.line_numbers;
            }
            SettingsControlAction::ToggleIndentGuides => {
                self.config.indent_guides = !self.config.indent_guides;
            }
            SettingsControlAction::ToggleAnimations => {
                self.config.animations_enabled = !self.config.animations_enabled;
            }
            SettingsControlAction::ToggleSplashAnimation => {
                self.config.splash_animation = !self.config.splash_animation;
            }
            SettingsControlAction::ToggleTypingEffect => {
                self.config.typing_effect_enabled = !self.config.typing_effect_enabled;
                if !self.config.typing_effect_enabled {
                    self.anim.clear_typed_glyphs_for_tab(self.active_tab);
                }
            }
            SettingsControlAction::TypingSpeedDec => {
                self.config.typing_effect_speed =
                    ((self.config.typing_effect_speed - 0.25) * 4.0).round() / 4.0;
                self.config.typing_effect_speed = self.config.typing_effect_speed.clamp(0.25, 3.0);
            }
            SettingsControlAction::TypingSpeedInc => {
                self.config.typing_effect_speed =
                    ((self.config.typing_effect_speed + 0.25) * 4.0).round() / 4.0;
                self.config.typing_effect_speed = self.config.typing_effect_speed.clamp(0.25, 3.0);
            }
            SettingsControlAction::SetTypingSpeed(v) => {
                self.config.typing_effect_speed = v.clamp(0.25, 3.0);
            }
            SettingsControlAction::ToggleLsp => {
                self.config.lsp_enabled = !self.config.lsp_enabled;
            }
            SettingsControlAction::ToggleGit => {
                self.config.git_enabled = !self.config.git_enabled;
                self.refresh_git();
            }
        }
        self.config.save();
    }

    fn commit_font_input(&mut self) {
        if self.editing_font_input {
            if let Ok(v) = self.font_input_buf.trim().parse::<f32>() {
                self.config.font_size = v.clamp(10.0, 28.0);
                self.config.save();
            }
            self.editing_font_input = false;
            self.font_input_buf.clear();
        }
    }

    fn execute_action(&mut self, action: CommandAction) {
        self.active_top_menu = None;
        self.context_menu = None;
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
            CommandAction::ClearTerminal => {
                if let Some(tab) = self.terminal_mgr.active_tab_mut() {
                    tab.terminal.send_bytes(&[0x0c]);
                }
            }
            CommandAction::NewFile => {
                self.on_focus_lost_or_tab_switch();
                self.tabs.push(TextBuffer::empty());
                self.active_tab = self.tabs.len() - 1;
                self.sync_active_tab_to_split();
                self.refresh_ast_for_tab(self.active_tab);
                self.focus = FocusTarget::Editor;
                self.status_message = "Created untitled tab".to_string();
            }
            CommandAction::PromptNewFile => {
                self.palette.open_new_file_prompt();
                self.focus = FocusTarget::Palette;
            }
            CommandAction::PromptNewFileIn(dir) => {
                self.selected_dir = Some(dir);
                self.palette.open_new_file_prompt();
                self.focus = FocusTarget::Palette;
            }
            CommandAction::PromptNewFolder => {
                self.palette.open_new_folder_prompt();
                self.focus = FocusTarget::Palette;
            }
            CommandAction::PromptNewFolderIn(dir) => {
                self.selected_dir = Some(dir);
                self.palette.open_new_folder_prompt();
                self.focus = FocusTarget::Palette;
            }
            CommandAction::PromptRename(path) => {
                self.palette.open_rename_prompt(path);
                self.focus = FocusTarget::Palette;
            }
            CommandAction::DeletePath(path) => match self.file_tree.delete_entry(&path) {
                Ok(()) => {
                    let to_remove: Vec<PathBuf> = self
                        .media_previews
                        .keys()
                        .filter(|p| *p == &path || p.starts_with(&path))
                        .cloned()
                        .collect();
                    for p in to_remove {
                        if let Some(m) = self.media_previews.remove(&p) {
                            if let Some(r) = &mut self.renderer {
                                r.remove_texture(m.id);
                            }
                        }
                    }
                    self.tabs
                        .retain(|t| t.path.as_ref().is_none_or(|p| p != &path && !p.starts_with(&path)));
                    if self.active_tab >= self.tabs.len() && !self.tabs.is_empty() {
                        self.active_tab = self.tabs.len() - 1;
                    }
                    self.refresh_git();
                    self.status_message = format!("Deleted {}", path.display());
                }
                Err(e) => self.status_message = format!("Delete failed: {e}"),
            },
            CommandAction::CopyPath(path) => {
                if let Some(cb) = self.clipboard.as_mut() {
                    let _ = cb.set_text(path.to_string_lossy().to_string());
                    self.status_message = "Copied full path".to_string();
                }
            }
            CommandAction::CopyRelativePath(path) => {
                if let Some(cb) = self.clipboard.as_mut() {
                    let rel = path
                        .strip_prefix(&self.workspace_root)
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .to_string();
                    let _ = cb.set_text(rel);
                    self.status_message = "Copied relative path".to_string();
                }
            }
            CommandAction::OpenFolderDialog => self.open_folder_dialog(),
            CommandAction::SwitchWorkspace(dir) => self.switch_workspace(dir),
            CommandAction::NewWindow(dir) => self.spawn_new_window(dir),
            CommandAction::OpenQuickFile => {
                let files = self.file_tree.all_files();
                self.palette.open_quick_open(files);
                self.focus = FocusTarget::Palette;
            }
            CommandAction::OpenCommands => {
                self.palette.open_commands();
                self.focus = FocusTarget::Palette;
            }
            CommandAction::OpenFind => {
                self.find_open = true;
                self.replace_open = false;
                self.focus = FocusTarget::Find;
                self.update_find_matches();
            }
            CommandAction::OpenReplace => {
                self.find_open = true;
                self.replace_open = true;
                self.focus = FocusTarget::Find;
                self.update_find_matches();
            }
            CommandAction::OpenWorkspaceSearch => {
                self.palette.open_workspace_search();
                self.focus = FocusTarget::Palette;
            }
            CommandAction::OpenSettings => {
                self.settings_open = !self.settings_open;
                self.settings_scroll_y = 0.0;
                self.focus = if self.settings_open {
                    FocusTarget::Settings
                } else {
                    FocusTarget::Editor
                };
            }
            CommandAction::SaveFile => {
                if self.active_media().is_some() {
                    self.status_message = "Media preview is read-only".to_string();
                    return;
                }
                if self.config.format_on_save {
                    self.execute_action(CommandAction::FormatDocument);
                }
                if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                    match buf.save() {
                        Ok(()) => {
                            let name = buf.title();
                            let saved_path = buf.path.clone();
                            let saved_lang = buf.language;
                            let saved_text = buf.rope.to_string();
                            self.refresh_git();
                            if self.config.lsp_enabled {
                                if let Some(path) = saved_path {
                                    self.lsp.notify_save(&path, saved_lang, &saved_text);
                                }
                            }
                            self.status_message = format!("Saved {name}");
                            self.anim.trigger_status_toast();
                        }
                        Err(e) => {
                            self.status_message = format!("Save failed: {e}");
                        }
                    }
                }
            }
            CommandAction::CloseTab => {
                if !self.tabs.is_empty() {
                    let closed_idx = self.active_tab;
                    let removed = self.tabs.remove(closed_idx);
                    if let Some(path) = &removed.path {
                        if let Some(m) = self.media_previews.remove(path) {
                            if let Some(r) = &mut self.renderer {
                                r.remove_texture(m.id);
                            }
                        } else if self.config.lsp_enabled {
                            self.lsp.notify_close(path, removed.language);
                        }
                    }
                    self.split_layout.on_tab_closed(closed_idx, self.tabs.len());
                    if self.active_tab >= self.tabs.len() && !self.tabs.is_empty() {
                        self.active_tab = self.tabs.len() - 1;
                    }
                    self.refresh_all_ast();
                    self.pause_background_videos();
                    if self.find_open {
                        self.update_find_matches();
                    }
                }
            }
            CommandAction::Undo => {
                if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                    buf.undo();
                    self.ensure_cursor_visible();
                    self.on_buffer_edited(false);
                }
            }
            CommandAction::Redo => {
                if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                    buf.redo();
                    self.ensure_cursor_visible();
                    self.on_buffer_edited(false);
                }
            }
            CommandAction::ToggleComment => {
                if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                    buf.toggle_line_comment();
                    self.on_buffer_edited(false);
                }
            }
            CommandAction::TriggerCompletion => {
                if self.config.lsp_enabled {
                    let prefix = self.current_word_prefix();
                    if let Some(buf) = self.tabs.get(self.active_tab) {
                        let text = buf.rope.to_string();
                        if let Some(path) = &buf.path {
                            self.lsp.request_completion(
                                path,
                                buf.language,
                                buf.cursor.line,
                                buf.cursor.col,
                                &prefix,
                                &text,
                            );
                        } else {
                            self.completions =
                                LspManager::local_completions(buf.language, &prefix, &text, true);
                            self.completion_selected = 0;
                            self.completion_scroll = 0;
                        }
                    }
                }
            }
            CommandAction::GotoDefinition => {
                if self.config.lsp_enabled {
                    if let Some(buf) = self.tabs.get(self.active_tab) {
                        if let Some(path) = &buf.path {
                            self.lsp.request_definition(
                                path,
                                buf.language,
                                buf.cursor.line,
                                buf.cursor.col,
                            );
                        }
                    }
                }
            }
            CommandAction::ShowHover => {
                if self.config.lsp_enabled {
                    if let Some(buf) = self.tabs.get(self.active_tab) {
                        if let Some(path) = &buf.path {
                            self.lsp.request_hover(
                                path,
                                buf.language,
                                buf.cursor.line,
                                buf.cursor.col,
                            );
                            self.status_message = "Requesting hover info...".to_string();
                        }
                    }
                }
            }
            CommandAction::FormatDocument => {
                if self.active_media().is_some() {
                    return;
                }
                if let Some(buf) = self.tabs.get(self.active_tab) {
                    let path = buf
                        .path
                        .clone()
                        .unwrap_or_else(|| self.workspace_root.join("untitled"));
                    let lang = buf.language;
                    let text = buf.rope.to_string();
                    let tab_size = self.config.tab_size.max(2);
                    let insert_spaces = !lang.uses_tabs();
                    self.lsp
                        .request_formatting(&path, lang, &text, tab_size, insert_spaces);
                    self.status_message = format!("Formatting {}...", buf.title());
                }
            }
            CommandAction::RunActiveFile => {
                if let Some(buf) = self.tabs.get(self.active_tab) {
                    let lang = buf.language;
                    let cmd = if let Some(path) = &buf.path {
                        let p = path.to_string_lossy();
                        match lang {
                            ride_core::Language::Rust => "cargo run\n".to_string(),
                            ride_core::Language::Python => format!("python3 \"{p}\"\n"),
                            ride_core::Language::JavaScript => format!("node \"{p}\"\n"),
                            ride_core::Language::TypeScript => format!("npx tsx \"{p}\"\n"),
                            ride_core::Language::Go => format!("go run \"{p}\"\n"),
                            ride_core::Language::C => {
                                format!("gcc \"{p}\" -o /tmp/ride_run && /tmp/ride_run\n")
                            }
                            ride_core::Language::Cpp => {
                                format!("g++ -std=c++20 \"{p}\" -o /tmp/ride_run && /tmp/ride_run\n")
                            }
                            ride_core::Language::Java => format!("java \"{p}\"\n"),
                            ride_core::Language::Shell => format!("bash \"{p}\"\n"),
                            _ => String::new(),
                        }
                    } else {
                        String::new()
                    };
                    if !cmd.is_empty() {
                        self.config.show_terminal = true;
                        self.bottom_tab = BottomPanelTab::Terminal;
                        if self.terminal_mgr.is_empty() {
                            self.spawn_terminal_tab();
                        }
                        self.sync_terminal_size();
                        if let Some(tab) = self.terminal_mgr.active_tab_mut() {
                            tab.terminal.send_bytes(cmd.as_bytes());
                        }
                        self.status_message = format!("Running {}", cmd.trim());
                    } else {
                        self.status_message = "Save file or select a runnable language".to_string();
                    }
                }
            }
            CommandAction::TestProject => {
                let lang = self
                    .tabs
                    .get(self.active_tab)
                    .map(|b| b.language)
                    .unwrap_or(ride_core::Language::PlainText);
                let cmd = match lang {
                    ride_core::Language::Rust => "cargo test\n",
                    ride_core::Language::Python => "pytest\n",
                    ride_core::Language::Go => "go test ./...\n",
                    ride_core::Language::JavaScript | ride_core::Language::TypeScript => {
                        "npm test\n"
                    }
                    ride_core::Language::C | ride_core::Language::Cpp => "ctest --output-on-failure\n",
                    _ => "cargo test\n",
                };
                self.config.show_terminal = true;
                self.bottom_tab = BottomPanelTab::Terminal;
                if self.terminal_mgr.is_empty() {
                    self.spawn_terminal_tab();
                }
                self.sync_terminal_size();
                if let Some(tab) = self.terminal_mgr.active_tab_mut() {
                    tab.terminal.send_bytes(cmd.as_bytes());
                }
                self.status_message = format!("Running tests: {}", cmd.trim());
            }
            // --- LSP ---
            CommandAction::RenameSymbol => {
                let prefix = self.current_word_prefix();
                if let Some(buf) = self.tabs.get(self.active_tab) {
                    if let Some(path) = buf.path.clone() {
                        self.lsp_panel.begin_rename(
                            path,
                            buf.cursor.line,
                            buf.cursor.col,
                            prefix,
                        );
                        self.focus = FocusTarget::Rename;
                    } else {
                        self.status_message = "Save file before renaming symbol".to_string();
                    }
                }
            }
            CommandAction::FindReferences => {
                if let Some(buf) = self.tabs.get(self.active_tab) {
                    if let Some(path) = &buf.path {
                        self.lsp.request_references(
                            path,
                            buf.language,
                            buf.cursor.line,
                            buf.cursor.col,
                            true,
                        );
                        self.status_message = "Finding references...".to_string();
                    }
                }
            }
            CommandAction::CodeActions => {
                if let Some(buf) = self.tabs.get(self.active_tab) {
                    if let Some(path) = &buf.path {
                        let range = LspRange::new(
                            LspPosition::new(buf.cursor.line, buf.cursor.col),
                            LspPosition::new(buf.cursor.line, buf.cursor.col),
                        );
                        self.lsp.request_code_actions(path, buf.language, range);
                    } else {
                        self.apply_quick_fix_on_current_line();
                    }
                }
            }
            CommandAction::DocumentSymbols => {
                if let Some(buf) = self.tabs.get(self.active_tab) {
                    if let Some(path) = &buf.path {
                        if self.config.lsp_enabled {
                            self.lsp.request_document_symbols(path, buf.language);
                        } else {
                            self.lsp_panel
                                .populate_symbols_from_source(&buf.rope.to_string(), buf.language);
                            self.config.show_terminal = true;
                            self.bottom_tab = BottomPanelTab::Lsp;
                        }
                    } else {
                        self.lsp_panel
                            .populate_symbols_from_source(&buf.rope.to_string(), buf.language);
                        self.config.show_terminal = true;
                        self.bottom_tab = BottomPanelTab::Lsp;
                    }
                }
            }
            CommandAction::WorkspaceSymbols => {
                self.palette.open_workspace_symbols();
                self.focus = FocusTarget::Palette;
                let lang = self
                    .tabs
                    .get(self.active_tab)
                    .map(|b| b.language)
                    .unwrap_or(Language::Rust);
                self.lsp.request_workspace_symbols(lang, "");
            }
            CommandAction::SignatureHelp => {
                if let Some(buf) = self.tabs.get(self.active_tab) {
                    if let Some(path) = &buf.path {
                        self.lsp.request_signature_help(
                            path,
                            buf.language,
                            buf.cursor.line,
                            buf.cursor.col,
                        );
                    }
                }
            }
            CommandAction::ToggleInlayHints => {
                self.show_inlay_hints = !self.show_inlay_hints;
                if self.show_inlay_hints {
                    self.request_inlay_hints_for_active();
                    self.status_message = "Inlay Hints: ON".to_string();
                } else {
                    self.status_message = "Inlay Hints: OFF".to_string();
                }
            }
            // --- Multi-cursor ---
            CommandAction::AddNextOccurrence => {
                if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                    if buf.add_next_occurrence() {
                        self.status_message = format!("{} cursors active", buf.cursor_count());
                    }
                }
            }
            CommandAction::AddCursorAbove => {
                if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                    buf.add_cursor_above();
                    self.status_message = format!("{} cursors active", buf.cursor_count());
                }
            }
            CommandAction::AddCursorBelow => {
                if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                    buf.add_cursor_below();
                    self.status_message = format!("{} cursors active", buf.cursor_count());
                }
            }
            CommandAction::ClearSecondaryCursors => {
                if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                    buf.clear_secondary_cursors();
                    self.status_message = "Cleared secondary cursors".to_string();
                }
            }
            // --- Folding & AST Selection ---
            CommandAction::ToggleFold => {
                if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                    let cur_line = buf.cursor.line;
                    if let Some(range) = self
                        .ast_folds
                        .get(&self.active_tab)
                        .and_then(|v| {
                            v.iter()
                                .find(|r| r.start_line == cur_line)
                                .or_else(|| {
                                    v.iter()
                                        .filter(|r| r.start_line <= cur_line && r.end_line >= cur_line)
                                        .min_by_key(|r| r.end_line - r.start_line)
                                })
                        })
                        .copied()
                    {
                        let folded = buf.toggle_fold(range.start_line, range.end_line);
                        self.status_message = if folded {
                            format!("Folded lines {}-{}", range.start_line + 1, range.end_line + 1)
                        } else {
                            format!("Unfolded lines {}-{}", range.start_line + 1, range.end_line + 1)
                        };
                    }
                }
            }
            CommandAction::UnfoldAll => {
                if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                    buf.unfold_all();
                    self.status_message = "Unfolded all ranges".to_string();
                }
            }
            CommandAction::ExpandSelection => {
                if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                    let source = buf.rope.to_string();
                    let (s_pos, e_pos) = buf
                        .selection_range()
                        .unwrap_or((buf.cursor, buf.cursor));
                    if let Some((ns, ne)) = expand_selection_lines(
                        &source,
                        buf.language,
                        TextPoint::new(s_pos.line, s_pos.col),
                        TextPoint::new(e_pos.line, e_pos.col),
                    ) {
                        buf.selection_anchor = Some(ride_core::Cursor {
                            line: ns.line,
                            col: ns.column,
                        });
                        buf.cursor = ride_core::Cursor {
                            line: ne.line,
                            col: ne.column,
                        };
                    }
                }
            }
            CommandAction::ShrinkSelection => {
                if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                    let source = buf.rope.to_string();
                    let (s_pos, e_pos) = buf
                        .selection_range()
                        .unwrap_or((buf.cursor, buf.cursor));
                    if let Some((ns, ne)) = shrink_selection_lines(
                        &source,
                        buf.language,
                        TextPoint::new(s_pos.line, s_pos.col),
                        TextPoint::new(e_pos.line, e_pos.col),
                    ) {
                        buf.selection_anchor = Some(ride_core::Cursor {
                            line: ns.line,
                            col: ns.column,
                        });
                        buf.cursor = ride_core::Cursor {
                            line: ne.line,
                            col: ne.column,
                        };
                    }
                }
            }
            // --- Split Panes ---
            CommandAction::SplitEditorVertical => {
                self.split_layout
                    .split(SplitDirection::Vertical, self.active_tab);
                self.status_message = "Split editor vertically".to_string();
            }
            CommandAction::SplitEditorHorizontal => {
                self.split_layout
                    .split(SplitDirection::Horizontal, self.active_tab);
                self.status_message = "Split editor horizontally".to_string();
            }
            CommandAction::CloseSplitPane => {
                if self.split_layout.close_active_pane() {
                    self.active_tab = self
                        .split_layout
                        .active_pane()
                        .active_tab
                        .min(self.tabs.len().saturating_sub(1));
                    self.status_message = "Closed split pane".to_string();
                }
            }
            CommandAction::FocusOtherPane => {
                if self.split_layout.is_split() {
                    self.split_layout.focus_next();
                    self.active_tab = self
                        .split_layout
                        .active_pane()
                        .active_tab
                        .min(self.tabs.len().saturating_sub(1));
                    self.status_message =
                        format!("Focused pane {}", self.split_layout.active_pane_index() + 1);
                }
            }
            // --- Git ---
            CommandAction::GitStageFile => {
                if let Some(path) = self.tabs.get(self.active_tab).and_then(|b| b.path.clone()) {
                    let _ = self.git_panel.stage(&self.workspace_root, &path);
                    self.refresh_git();
                    if let Some(msg) = self.git_panel.status_notice.clone() {
                        self.status_message = msg;
                    }
                }
            }
            CommandAction::GitUnstageFile => {
                if let Some(path) = self.tabs.get(self.active_tab).and_then(|b| b.path.clone()) {
                    let _ = self.git_panel.unstage(&self.workspace_root, &path);
                    self.refresh_git();
                    if let Some(msg) = self.git_panel.status_notice.clone() {
                        self.status_message = msg;
                    }
                }
            }
            CommandAction::GitStageAll => {
                let _ = self.git_panel.stage_all(&self.workspace_root);
                self.refresh_git();
                if let Some(msg) = self.git_panel.status_notice.clone() {
                    self.status_message = msg;
                }
            }
            CommandAction::GitCommitStaged => {
                self.config.show_sidebar = true;
                self.sidebar_view = SidebarView::Git;
                if self.git_panel.commit_message.trim().is_empty() {
                    self.git_panel.commit_input_active = true;
                    self.focus = FocusTarget::GitCommit;
                    self.status_message = "Enter commit message in Git panel".to_string();
                } else {
                    let _ = self.git_panel.commit(&self.workspace_root);
                    self.refresh_git();
                    if let Some(msg) = self.git_panel.status_notice.clone() {
                        self.status_message = msg;
                    }
                }
            }
            CommandAction::GitSwitchBranch => {
                let _ = self.git_panel.refresh_branches(&self.workspace_root);
                let branches = self.git_panel.branches.clone();
                self.palette.open_branch_switcher(&branches);
                self.focus = FocusTarget::Palette;
            }
            CommandAction::GitCheckoutBranch(branch) => {
                let _ = self.git_panel.checkout(&self.workspace_root, &branch);
                self.refresh_git();
                if let Some(msg) = self.git_panel.status_notice.clone() {
                    self.status_message = msg;
                }
            }
            CommandAction::GitDiscardFile => {
                if let Some(path) = self.tabs.get(self.active_tab).and_then(|b| b.path.clone()) {
                    if self.git_panel.discard(&self.workspace_root, &path).is_ok() {
                        if let Ok(reloaded) = TextBuffer::open(&path) {
                            if let Some(slot) = self.tabs.get_mut(self.active_tab) {
                                *slot = reloaded;
                            }
                            self.refresh_ast_for_tab(self.active_tab);
                        }
                    }
                    self.refresh_git();
                    if let Some(msg) = self.git_panel.status_notice.clone() {
                        self.status_message = msg;
                    }
                }
            }
            CommandAction::GitShowFileDiff => {
                self.config.show_sidebar = true;
                self.sidebar_view = SidebarView::Git;
                if let Some(path) = self.tabs.get(self.active_tab).and_then(|b| b.path.clone()) {
                    let _ = self.git_panel.load_diff(&self.workspace_root, &path, false);
                }
            }
            // --- Search ---
            CommandAction::SearchToggleRegex => {
                self.search_panel.toggle_regex();
                let _ = self.search_panel.run_search(&self.workspace_root);
            }
            CommandAction::SearchToggleCase => {
                self.search_panel.toggle_case();
                let _ = self.search_panel.run_search(&self.workspace_root);
            }
            CommandAction::SearchToggleWholeWord => {
                self.search_panel.toggle_whole_word();
                let _ = self.search_panel.run_search(&self.workspace_root);
            }
            CommandAction::SearchReplaceInWorkspace => {
                self.config.show_sidebar = true;
                self.sidebar_view = SidebarView::Search;
                if !self.search_panel.query.is_empty() {
                    if let Ok(rep) = self.search_panel.apply_replace(&self.workspace_root) {
                        self.status_message = format!(
                            "Replaced {} matches across {} files",
                            rep.total_replacements, rep.files_modified
                        );
                    }
                } else {
                    self.focus = FocusTarget::SearchQuery;
                }
            }
            // --- Terminal Tabs ---
            CommandAction::NewTerminalTab => {
                self.config.show_terminal = true;
                self.bottom_tab = BottomPanelTab::Terminal;
                self.focus = FocusTarget::Terminal;
                self.spawn_terminal_tab();
            }
            CommandAction::CloseTerminalTab => {
                if let Some(id) = self.terminal_mgr.active_tab().map(|t| t.id) {
                    self.terminal_mgr.close_tab(id);
                }
            }
            CommandAction::NextTerminalTab => {
                self.terminal_mgr.next_tab();
            }
            CommandAction::PrevTerminalTab => {
                self.terminal_mgr.prev_tab();
            }
            // --- Debug ---
            CommandAction::DebugToggleBreakpoint => {
                if let Some(buf) = self.tabs.get(self.active_tab) {
                    if let Some(path) = &buf.path {
                        let line_1 = buf.cursor.line + 1;
                        let added = self.debug_panel.toggle_breakpoint(path, line_1);
                        self.status_message = if added {
                            format!("Breakpoint set at line {line_1}")
                        } else {
                            format!("Breakpoint removed at line {line_1}")
                        };
                    }
                }
            }
            CommandAction::DebugStartOrContinue => {
                if self.debug_panel.is_running {
                    if let Err(e) = self.debug_panel.continue_exec() {
                        self.status_message = format!("Debug continue: {e}");
                    }
                } else {
                    self.config.show_sidebar = true;
                    self.sidebar_view = SidebarView::Debug;
                    let program = self
                        .tabs
                        .get(self.active_tab)
                        .and_then(|b| b.path.clone())
                        .map(|p| p.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let launch_args = serde_json::json!({
                        "program": program,
                        "cwd": self.workspace_root.to_string_lossy(),
                    });
                    if let Err(e) = self.debug_panel.launch_adapter("lldb-dap", &[], launch_args) {
                        self.debug_panel
                            .output_lines
                            .push(format!("[launch failed] {e}"));
                        self.status_message = format!("Debug adapter: {e}");
                    } else {
                        self.status_message = "Debug session started".to_string();
                    }
                }
            }
            CommandAction::DebugStepOver => {
                if let Err(e) = self.debug_panel.step_over() {
                    self.status_message = e;
                }
            }
            CommandAction::DebugStepInto => {
                if let Err(e) = self.debug_panel.step_in() {
                    self.status_message = e;
                }
            }
            CommandAction::DebugStepOut => {
                if let Err(e) = self.debug_panel.step_out() {
                    self.status_message = e;
                }
            }
            CommandAction::DebugStop => {
                self.debug_panel.stop();
                self.status_message = "Debug session stopped".to_string();
            }
            // --- Plugins & Toolchains ---
            CommandAction::ReloadPlugins => {
                self.reload_plugins_and_lsp();
            }
            CommandAction::RunPluginCommand(id) => {
                let ctx = serde_json::json!({
                    "workspace": self.workspace_root.to_string_lossy(),
                    "file": self.tabs.get(self.active_tab).and_then(|b| b.path.as_ref()).map(|p| p.to_string_lossy().to_string()),
                });
                match self.plugin_panel.run_command(&id, &ctx) {
                    Ok(_) => {
                        if let Some(out) = self.plugin_panel.last_output.clone() {
                            self.status_message = out;
                        }
                    }
                    Err(e) => self.status_message = format!("Plugin command error: {e}"),
                }
            }
            CommandAction::InstallPluginFromGit => {
                self.palette.open_install_plugin_git_prompt();
                self.focus = FocusTarget::Palette;
            }
            CommandAction::ScaffoldNewPlugin => {
                self.palette.open_scaffold_plugin_prompt();
                self.focus = FocusTarget::Palette;
            }
            CommandAction::DetectToolchains => {
                self.config.show_sidebar = true;
                self.sidebar_view = SidebarView::Plugins;
                self.toolchain_panel.refresh();
                let found = self.toolchain_panel.installed_count();
                let total = self.toolchain_panel.detected.len();
                self.status_message = format!("Detected {found}/{total} LSP/DAP toolchains");
            }
            // --- Remote SSH ---
            CommandAction::ConnectRemoteSsh => {
                self.palette.open_remote_connect_prompt();
                self.focus = FocusTarget::Palette;
            }
            CommandAction::CycleLanguageMode => {
                if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                    let next = buf.language.next();
                    buf.language = next;
                    self.status_message = format!("Language Mode: {}", next.display_name());
                    self.refresh_ast_for_tab(self.active_tab);
                    self.flush_diagnostics_now();
                }
            }
            CommandAction::SetLanguage(lang) => {
                if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                    buf.language = lang;
                    self.status_message = format!("Language Mode: {}", lang.display_name());
                    self.refresh_ast_for_tab(self.active_tab);
                    self.flush_diagnostics_now();
                }
            }
            CommandAction::ToggleWordWrap => {
                self.config.word_wrap = !self.config.word_wrap;
                self.config.save();
                self.status_message = if self.config.word_wrap {
                    "Word Wrap: ON".to_string()
                } else {
                    "Word Wrap: OFF".to_string()
                };
            }
            CommandAction::ToggleFormatOnSave => {
                self.config.format_on_save = !self.config.format_on_save;
                self.config.save();
                self.status_message = if self.config.format_on_save {
                    "Format on Save: ON".to_string()
                } else {
                    "Format on Save: OFF".to_string()
                };
            }
            CommandAction::StartOnboardingTour => {
                self.settings_open = false;
                self.palette.close();
                self.active_top_menu = None;
                self.context_menu = None;
                self.config.show_sidebar = true;
                self.config.show_terminal = true;
                self.onboarding_step = Some(0);
                self.status_message = "R.Ide/ Rehber Turu başlatıldı".to_string();
            }
            CommandAction::RefreshExplorer => {
                self.file_tree.refresh();
                self.refresh_git();
                self.status_message = "Explorer & Git refreshed".to_string();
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
                self.rebuild_palette_commands();
                self.status_message = format!("Loaded {} themes", self.themes.len());
            }
            CommandAction::OpenPath(path) => self.open_file(path),
            CommandAction::OpenPathAt { path, line, col } => {
                self.open_file(path);
                if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                    buf.set_cursor(line, col, false);
                }
                self.ensure_cursor_visible();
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

    fn apply_ide_hit_action(&mut self, action: IdeHitAction) {
        match action {
            IdeHitAction::SelectSidebarView(view) => {
                if self.config.show_sidebar && self.sidebar_view == view {
                    self.config.show_sidebar = false;
                } else {
                    self.config.show_sidebar = true;
                    self.sidebar_view = view;
                    if view == SidebarView::Git {
                        self.refresh_git();
                    }
                }
                self.config.save();
                self.sync_terminal_size();
            }
            IdeHitAction::SelectBottomTab(tab) => {
                self.bottom_tab = tab;
                if tab == BottomPanelTab::Terminal {
                    self.focus = FocusTarget::Terminal;
                }
            }
            IdeHitAction::TerminalNewTab => {
                self.execute_action(CommandAction::NewTerminalTab);
            }
            IdeHitAction::TerminalSelectTab(id) => {
                self.terminal_mgr.switch_tab(id);
                self.focus = FocusTarget::Terminal;
            }
            IdeHitAction::TerminalCloseTab(id) => {
                self.terminal_mgr.close_tab(id);
            }
            IdeHitAction::ToggleBreakpoint(line_1based) => {
                if let Some(path) = self.tabs.get(self.active_tab).and_then(|b| b.path.clone()) {
                    let added = self.debug_panel.toggle_breakpoint(&path, line_1based);
                    self.status_message = if added {
                        format!("Breakpoint set at line {line_1based}")
                    } else {
                        format!("Breakpoint removed at line {line_1based}")
                    };
                }
            }
            IdeHitAction::ToggleFold(start_line, end_line) => {
                if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                    buf.toggle_fold(start_line, end_line);
                }
            }
            IdeHitAction::GitStage(path) => {
                let _ = self.git_panel.stage(&self.workspace_root, &path);
                self.refresh_git();
            }
            IdeHitAction::GitUnstage(path) => {
                let _ = self.git_panel.unstage(&self.workspace_root, &path);
                self.refresh_git();
            }
            IdeHitAction::GitDiscard(path) => {
                if self.git_panel.discard(&self.workspace_root, &path).is_ok() {
                    if let Some(idx) = self.tabs.iter().position(|t| t.path.as_ref() == Some(&path)) {
                        if let Ok(reloaded) = TextBuffer::open(&path) {
                            self.tabs[idx] = reloaded;
                            self.refresh_ast_for_tab(idx);
                        }
                    }
                }
                self.refresh_git();
            }
            IdeHitAction::GitShowDiff(path) => {
                let _ = self.git_panel.load_diff(&self.workspace_root, &path, false);
            }
            IdeHitAction::GitStageAll => {
                self.execute_action(CommandAction::GitStageAll);
            }
            IdeHitAction::GitFocusCommitInput => {
                self.git_panel.commit_input_active = true;
                self.focus = FocusTarget::GitCommit;
            }
            IdeHitAction::GitCommit => {
                self.execute_action(CommandAction::GitCommitStaged);
            }
            IdeHitAction::GitCheckoutBranch(branch) => {
                self.execute_action(CommandAction::GitCheckoutBranch(branch));
            }
            IdeHitAction::SearchFocusQuery => {
                self.focus = FocusTarget::SearchQuery;
            }
            IdeHitAction::SearchFocusReplace => {
                self.search_panel.replace_mode = true;
                self.focus = FocusTarget::SearchReplace;
            }
            IdeHitAction::SearchToggleRegex => {
                self.execute_action(CommandAction::SearchToggleRegex);
            }
            IdeHitAction::SearchToggleCase => {
                self.execute_action(CommandAction::SearchToggleCase);
            }
            IdeHitAction::SearchToggleWholeWord => {
                self.execute_action(CommandAction::SearchToggleWholeWord);
            }
            IdeHitAction::SearchRun => {
                let _ = self.search_panel.run_search(&self.workspace_root);
            }
            IdeHitAction::SearchApplyReplace => {
                self.execute_action(CommandAction::SearchReplaceInWorkspace);
            }
            IdeHitAction::SearchOpenResult(path, line, col) => {
                self.execute_action(CommandAction::OpenPathAt { path, line, col });
            }
            IdeHitAction::DebugStartContinue => {
                self.execute_action(CommandAction::DebugStartOrContinue);
            }
            IdeHitAction::DebugStepOver => {
                self.execute_action(CommandAction::DebugStepOver);
            }
            IdeHitAction::DebugStepInto => {
                self.execute_action(CommandAction::DebugStepInto);
            }
            IdeHitAction::DebugStepOut => {
                self.execute_action(CommandAction::DebugStepOut);
            }
            IdeHitAction::DebugStop => {
                self.execute_action(CommandAction::DebugStop);
            }
            IdeHitAction::DebugSelectFrame(idx) => {
                self.debug_panel.selected_frame_idx = idx;
                if let Some(frame) = self.debug_panel.stack_frames.get(idx).cloned() {
                    if let Some(src) = frame.source {
                        self.execute_action(CommandAction::OpenPathAt {
                            path: PathBuf::from(src),
                            line: frame.line.saturating_sub(1),
                            col: frame.column.saturating_sub(1),
                        });
                    }
                }
            }
            IdeHitAction::DebugJumpBreakpoint(path, line_1) => {
                self.execute_action(CommandAction::OpenPathAt {
                    path,
                    line: line_1.saturating_sub(1),
                    col: 0,
                });
            }
            IdeHitAction::PluginToggle(id) => {
                if let Some(enabled) = self.plugin_panel.toggle_enabled(&id) {
                    self.rebuild_palette_commands();
                    self.status_message = format!(
                        "Plugin '{id}' {}",
                        if enabled { "enabled" } else { "disabled" }
                    );
                }
            }
            IdeHitAction::PluginReload => {
                self.execute_action(CommandAction::ReloadPlugins);
            }
            IdeHitAction::PluginRunCommand(id) => {
                self.execute_action(CommandAction::RunPluginCommand(id));
            }
            IdeHitAction::PluginInstallRegistry(id) => {
                if let Some(entry) = self
                    .plugin_panel
                    .registry
                    .plugins
                    .iter()
                    .find(|e| e.id == id)
                    .cloned()
                {
                    let ws = self.workspace_root.clone();
                    match self.plugin_panel.install_from_registry(&entry, &ws) {
                        Ok(loaded) => {
                            self.reload_plugins_and_lsp();
                            self.status_message =
                                format!("Installed plugin '{}'", loaded.manifest.name);
                        }
                        Err(e) => {
                            self.status_message = format!("Plugin install failed: {e}");
                        }
                    }
                }
            }
            IdeHitAction::PluginUninstall(id) => {
                match self.plugin_panel.uninstall(&id) {
                    Ok(()) => {
                        self.reload_plugins_and_lsp();
                        self.status_message = format!("Uninstalled plugin '{id}'");
                    }
                    Err(e) => {
                        self.status_message = format!("Plugin uninstall failed: {e}");
                    }
                }
            }
            IdeHitAction::PluginPromptGit => {
                self.execute_action(CommandAction::InstallPluginFromGit);
            }
            IdeHitAction::PluginPromptScaffold => {
                self.execute_action(CommandAction::ScaffoldNewPlugin);
            }
            IdeHitAction::ToolchainDetect => {
                self.execute_action(CommandAction::DetectToolchains);
            }
            IdeHitAction::ToolchainInstall(id) => {
                match self.toolchain_panel.start_install(&id) {
                    Ok(()) => {
                        self.status_message = format!("Installing toolchain '{id}'...");
                    }
                    Err(e) => {
                        self.status_message = e;
                    }
                }
            }
            IdeHitAction::LspSelectReference(idx) => {
                self.lsp_panel.selected_index = idx;
                if let Some(loc) = self.lsp_panel.references.get(idx).cloned() {
                    self.execute_action(CommandAction::OpenPathAt {
                        path: loc.path,
                        line: loc.range.start.line,
                        col: loc.range.start.character,
                    });
                }
            }
            IdeHitAction::LspSelectSymbol(idx) => {
                self.lsp_panel.selected_index = idx;
                if let Some(sym) = self.lsp_panel.document_symbols.get(idx).cloned() {
                    if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                        buf.set_cursor(
                            sym.selection_range.start.line,
                            sym.selection_range.start.character,
                            false,
                        );
                    }
                    self.focus = FocusTarget::Editor;
                    self.ensure_cursor_visible();
                }
            }
            IdeHitAction::LspApplyCodeAction(idx) => {
                if let Some(action) = self.lsp_panel.code_actions.get(idx).cloned() {
                    self.lsp_panel.clear_panel();
                    if let Some(edit) = action.edit {
                        self.apply_lsp_workspace_edit(&edit);
                    } else {
                        self.status_message = format!("Code action: {}", action.title);
                    }
                }
            }
        }
    }

    fn editor_pos_from_mouse(&self, layout: &Layout, x: f32, y: f32) -> Option<(usize, usize)> {
        let buf = self.tabs.get(self.active_tab)?;
        let ed = if self.split_layout.is_split() {
            let rects = self.split_layout.compute_rects(PaneRect::new(
                layout.editor.x,
                layout.editor.y,
                layout.editor.w,
                layout.editor.h,
            ));
            let active_idx = self.split_layout.active_pane_index();
            rects
                .into_iter()
                .find(|(i, _)| *i == active_idx)
                .map(|(_, r)| Rect {
                    x: r.x,
                    y: r.y,
                    w: r.w,
                    h: r.h,
                })
                .unwrap_or(layout.editor)
        } else {
            layout.editor
        };
        let pad_top = 4.0 * layout.scale;
        let code_x = ed.x + layout.gutter_w + 12.0 * layout.scale;
        let vis_row = ((y - ed.y - pad_top + buf.scroll_y).max(0.0) / layout.line_height) as usize;
        let vis_lines = buf.visible_lines();
        let line = vis_lines
            .get(vis_row)
            .copied()
            .unwrap_or_else(|| buf.line_count().saturating_sub(1));
        let h_offset_cols = (buf.scroll_x / layout.char_width).floor().max(0.0) as usize;
        let vis_col = h_offset_cols
            + (((x - code_x).max(0.0) + layout.char_width * 0.4) / layout.char_width) as usize;
        let col = buf.char_col_from_visual(line, vis_col, self.config.tab_size.max(2));
        Some((line, col))
    }

    fn handle_right_click(&mut self, x: f32, y: f32) {
        self.active_top_menu = None;
        let layout = self.current_layout();
        if self.config.show_sidebar && layout.sidebar.contains(x, y) {
            if let Some(row) = self.sidebar_row_at(&layout, y) {
                if let Some(entry) = self.file_tree.entries.get(row).cloned() {
                    self.selected_dir = if entry.is_dir {
                        Some(entry.path.clone())
                    } else {
                        entry.path.parent().map(PathBuf::from)
                    };
                    self.context_menu = Some(ContextMenuState::for_explorer(
                        x,
                        y,
                        &entry.path,
                        entry.is_dir,
                    ));
                    return;
                }
            } else {
                let root = self.workspace_root.clone();
                self.context_menu = Some(ContextMenuState::for_explorer(x, y, &root, true));
                return;
            }
        }
        self.context_menu = None;
    }

    fn scroll_from_minimap(&mut self, layout: &Layout, y: f32) {
        if let Some(buf) = self.tabs.get_mut(self.active_tab) {
            let frac = ((y - layout.minimap.y) / layout.minimap.h.max(1.0)).clamp(0.0, 1.0);
            let max_scroll = (buf.line_count() as f32 * layout.line_height - layout.editor.h * 0.5)
                .max(0.0);
            buf.scroll_y = frac * max_scroll;
        }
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
        let (w, h) = self
            .renderer
            .as_ref()
            .map(|r| (r.width as f32, r.height as f32))
            .unwrap_or((1340.0, 840.0));

        // 0. Guided Onboarding Tour overlay click (intercepts clicks while tour is active)
        if self.onboarding_step.is_some() && !self.anim.splash.is_active() {
            let hit = self
                .onboarding_hits
                .iter()
                .find(|h| h.rect.contains(x, y))
                .map(|h| h.action.clone());
            if let Some(action) = hit {
                self.apply_onboarding_action(action);
            }
            return;
        }

        // 1. Explorer Context Menu click
        if let Some(ctx) = self.context_menu.clone() {
            let (rect, row_h) = layout.context_menu_rect(&ctx, w, h);
            self.context_menu = None;
            if rect.contains(x, y) {
                let idx = ((y - rect.y - 6.0 * s) / row_h) as usize;
                if let Some(item) = ctx.items.get(idx) {
                    self.execute_action(item.action.clone());
                }
                return;
            }
        }

        // 2. Global Menu Dropdown click
        if let Some(kind) = self.active_top_menu {
            let items = kind.items();
            let (rect, row_h) = layout.dropdown_rect(kind, items.len());
            if rect.contains(x, y) {
                let idx = ((y - rect.y - 6.0 * s) / row_h) as usize;
                self.active_top_menu = None;
                if let Some(item) = items.get(idx) {
                    self.execute_action(item.action.clone());
                }
                return;
            }
            // Clicking another top menu item switches it; otherwise close
            for (i, k) in TopMenuKind::ALL.iter().enumerate() {
                if layout.top_menu_rects[i].contains(x, y) {
                    self.active_top_menu = if Some(*k) == self.active_top_menu {
                        None
                    } else {
                        Some(*k)
                    };
                    return;
                }
            }
            self.active_top_menu = None;
        }

        // 3. Full-Page Settings View click (inside main editor area)
        if self.settings_open {
            let page = layout.settings_page_rect();
            if page.contains(x, y) {
                let hit_action = self
                    .settings_hits
                    .iter()
                    .find(|h| h.rect.contains(x, y))
                    .map(|h| h.action.clone());
                if let Some(action) = hit_action {
                    self.apply_settings_action(action);
                } else {
                    self.commit_font_input();
                }
                return;
            }
        }

        // 4. Palette Modal click
        if self.palette.open {
            let is_prompt = self.palette.is_text_prompt();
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

        // 5. Autocomplete Popup click
        if !self.completions.is_empty() {
            if let Some(buf) = self.tabs.get(self.active_tab) {
                let (popup, row_h) = layout.completion_rect(buf, self.completions.len(), w, h);
                if popup.contains(x, y) {
                    let vis_idx = ((y - popup.y - 4.0 * s) / row_h) as usize;
                    let abs_idx = self.completion_scroll + vis_idx;
                    if abs_idx < self.completions.len() {
                        self.accept_completion(abs_idx);
                    }
                    return;
                }
            }
            self.completions.clear();
        }

        // 5b. Find & Replace floating bar clicks
        if self.find_open && !self.settings_open {
            let (box_rect, find_in, rep_in, btn_rep, btn_all) =
                layout.find_bar_rects(self.replace_open);
            if box_rect.contains(x, y) {
                if find_in.contains(x, y) {
                    self.focus = FocusTarget::Find;
                } else if self.replace_open && rep_in.contains(x, y) {
                    self.focus = FocusTarget::Replace;
                } else if self.replace_open && btn_rep.contains(x, y) {
                    self.replace_current_match();
                } else if self.replace_open && btn_all.contains(x, y) {
                    self.replace_all_matches();
                }
                return;
            }
        }

        // 5c. IDE Panel / Overlay / Gutter / Terminal Tab Bar hit regions
        if let Some(hit_action) = self
            .ide_hits
            .iter()
            .rev()
            .find(|h| h.rect.contains(x, y))
            .map(|h| h.action.clone())
        {
            self.apply_ide_hit_action(hit_action);
            return;
        }

        // 6. Window edge resize
        if let Some(dir) = self.window_edge_resize_dir(x, y) {
            if let Some(win) = &self.window {
                let _ = win.drag_resize_window(dir);
            }
            return;
        }

        // 7. Custom Title Bar
        if layout.title_bar.contains(x, y) {
            for (i, kind) in TopMenuKind::ALL.iter().enumerate() {
                if layout.top_menu_rects[i].contains(x, y) {
                    self.active_top_menu = Some(*kind);
                    return;
                }
            }
            if layout.btn_close.contains(x, y) {
                self.on_focus_lost_or_tab_switch();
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
            if layout.btn_workspace_pill.w > 10.0 && layout.btn_workspace_pill.contains(x, y) {
                self.execute_action(CommandAction::OpenFolderDialog);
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

        // 8. Panel splitters
        if layout.sidebar_resize_hit(x, y) {
            self.drag_mode = DragMode::SidebarResize;
            return;
        }
        if layout.terminal_resize_hit(x, y) {
            self.drag_mode = DragMode::TerminalResize;
            return;
        }

        // 9. Activity Bar
        if layout.activity_bar.contains(x, y) {
            if layout.btn_settings_activity.contains(x, y) {
                self.execute_action(CommandAction::OpenSettings);
                return;
            }
            return;
        }

        // 10. Sidebar
        if self.config.show_sidebar && layout.sidebar.contains(x, y) {
            if self.sidebar_view != SidebarView::Explorer {
                return;
            }
            if layout.sidebar_btn_new_file.contains(x, y) {
                self.execute_action(CommandAction::PromptNewFile);
                return;
            }
            if layout.sidebar_btn_new_dir.contains(x, y) {
                self.execute_action(CommandAction::PromptNewFolder);
                return;
            }
            if layout.sidebar_btn_refresh.contains(x, y) {
                self.execute_action(CommandAction::RefreshExplorer);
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
                self.selected_dir = None;
            }
            return;
        }

        // 11. Tab Bar (+ New Tab button)
        if layout.tab_bar.contains(x, y) {
            if layout.new_tab_btn_rect(self.tabs.len()).contains(x, y) {
                self.execute_action(CommandAction::NewFile);
                return;
            }
            let rel_x = x - layout.tab_bar.x;
            let idx = (rel_x / layout.tab_width) as usize;
            if idx < self.tabs.len() {
                let in_tab_x = rel_x - idx as f32 * layout.tab_width;
                if in_tab_x >= layout.tab_width - 26.0 * s {
                    self.active_tab = idx;
                    self.execute_action(CommandAction::CloseTab);
                } else {
                    if self.active_tab != idx {
                        self.on_focus_lost_or_tab_switch();
                    }
                    self.active_tab = idx;
                    self.sync_active_tab_to_split();
                    self.focus = FocusTarget::Editor;
                    self.pause_background_videos();
                    if self.find_open {
                        self.update_find_matches();
                    }
                }
            }
            return;
        }

        // 11b. Breadcrumb search button
        if layout.breadcrumb.h > 1.0 && layout.btn_breadcrumb_find.contains(x, y) {
            self.execute_action(CommandAction::OpenFind);
            return;
        }

        // 11c. GPU Minimap click & drag (only for text tabs)
        if self.active_media().is_none()
            && layout.minimap.w > 10.0
            && layout.minimap.contains(x, y)
        {
            self.scroll_from_minimap(&layout, y);
            self.drag_mode = DragMode::MinimapDrag;
            return;
        }

        // 12. Bottom Panel (TERMINAL | PROBLEMS tabs + Clear/Close buttons + click-to-jump)
        if self.config.show_terminal && layout.terminal.contains(x, y) {
            if layout.btn_term_close.contains(x, y) {
                self.execute_action(CommandAction::ToggleTerminal);
                return;
            }
            if self.bottom_tab == BottomPanelTab::Terminal && layout.btn_term_clear.contains(x, y) {
                self.execute_action(CommandAction::ClearTerminal);
                return;
            }
            let (term_tab_r, prob_tab_r, lsp_tab_r) = layout.bottom_tab_rects();
            if term_tab_r.contains(x, y) {
                self.bottom_tab = BottomPanelTab::Terminal;
                self.focus = FocusTarget::Terminal;
                return;
            }
            if prob_tab_r.contains(x, y) {
                self.bottom_tab = BottomPanelTab::Problems;
                return;
            }
            if lsp_tab_r.contains(x, y) {
                self.bottom_tab = BottomPanelTab::Lsp;
                return;
            }
            if self.bottom_tab == BottomPanelTab::Problems {
                let body_y = layout.terminal.y + 34.0 * s;
                if y >= body_y {
                    let row = ((y - body_y) / (26.0 * s)) as usize;
                    let diag = self
                        .tabs
                        .get(self.active_tab)
                        .and_then(|b| b.path.as_deref())
                        .and_then(|p| self.lsp.diagnostics_for(p).into_iter().nth(row));
                    if let Some(d) = diag {
                        if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                            buf.set_cursor(d.line, d.start_col, false);
                        }
                        self.focus = FocusTarget::Editor;
                        self.ensure_cursor_visible();
                    }
                }
                return;
            }
            if self.focus == FocusTarget::Editor {
                self.on_focus_lost_or_tab_switch();
            }
            self.focus = FocusTarget::Terminal;
            return;
        }

        // 12b. Status Bar interactive clicks (Problems pill & Tab Size toggle)
        if layout.status_bar.contains(x, y) {
            if layout.btn_status_problems.contains(x, y) {
                self.config.show_terminal = true;
                self.bottom_tab = BottomPanelTab::Problems;
                self.config.save();
                return;
            }
            if layout.btn_status_tab_size.contains(x, y) {
                self.config.tab_size = if self.config.tab_size == 4 { 2 } else { 4 };
                self.config.save();
                self.status_message = format!("Tab Size: {} spaces", self.config.tab_size);
                return;
            }
            return;
        }

        // 13. Media Preview interaction OR Editor click
        let media_area = Rect {
            x: layout.editor.x,
            y: layout.editor.y,
            w: layout.editor.w + layout.minimap.w,
            h: layout.editor.h,
        };
        if self.active_media().is_some() && media_area.contains(x, y) {
            self.focus = FocusTarget::Editor;
            // Reverse iterate so toolbar/transport buttons & sliders win over canvas click
            if let Some(hit) = self
                .media_hits
                .iter()
                .rev()
                .find(|h| h.rect.contains(x, y))
                .cloned()
            {
                if hit.is_seek_bar {
                    let ratio = ((x - hit.rect.x) / hit.rect.w.max(1.0)).clamp(0.0, 1.0) as f64;
                    self.apply_media_action(MediaControlAction::SeekRatio(ratio));
                    self.drag_mode = DragMode::MediaSeek(hit.rect);
                } else if hit.is_volume_bar {
                    let ratio = ((x - hit.rect.x) / hit.rect.w.max(1.0)).clamp(0.0, 1.0);
                    self.apply_media_action(MediaControlAction::SetVolumeRatio(ratio));
                    self.drag_mode = DragMode::MediaVolume(hit.rect);
                } else {
                    self.apply_media_action(hit.action);
                }
                return;
            }
            if let Some(media) = self.active_media_mut() {
                if media.kind == MediaKind::Image {
                    if is_double_click {
                        if media.fit_mode {
                            media.set_actual_size();
                        } else {
                            media.set_fit();
                        }
                    } else {
                        let start_pan = (media.pan_x, media.pan_y);
                        self.drag_mode = DragMode::MediaPan {
                            start_pos: (x, y),
                            start_pan,
                        };
                    }
                }
            }
            return;
        }

        if layout.editor.contains(x, y) {
            if self.split_layout.is_split() {
                let total = PaneRect::new(
                    layout.editor.x,
                    layout.editor.y,
                    layout.editor.w,
                    layout.editor.h,
                );
                if let Some(pane_idx) = self.split_layout.pane_at_point(total, x, y) {
                    if pane_idx != self.split_layout.active_pane_index() {
                        self.split_layout.focus_pane(pane_idx);
                        self.active_tab = self
                            .split_layout
                            .active_pane()
                            .active_tab
                            .min(self.tabs.len().saturating_sub(1));
                    }
                }
            }
            if self.tabs.is_empty() && !self.settings_open {
                let hit = self
                    .onboarding_hits
                    .iter()
                    .find(|h| h.rect.contains(x, y))
                    .map(|h| h.action.clone());
                if let Some(action) = hit {
                    self.apply_onboarding_action(action);
                    return;
                }
            }
            self.focus = FocusTarget::Editor;
            if let Some((line, col)) = self.editor_pos_from_mouse(&layout, x, y) {
                if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                    if self.modifiers.control_key() {
                        buf.set_cursor(line, col, false);
                        let line_text = buf.line_text(line);
                        let lang = buf.language;
                        let current_file = buf.path.clone();
                        if let Some(link) = ride_core::resolve_file_link(
                            &line_text,
                            col,
                            lang,
                            current_file.as_deref(),
                            &self.workspace_root,
                        ) {
                            if link.exists {
                                if let Some(target_line) = link.line {
                                    self.execute_action(CommandAction::OpenPathAt {
                                        path: link.path,
                                        line: target_line,
                                        col: 0,
                                    });
                                } else {
                                    self.execute_action(CommandAction::OpenPath(link.path));
                                }
                                return;
                            } else {
                                self.status_message =
                                    format!("File not found: {}", link.raw_target);
                                return;
                            }
                        }
                        if self.config.lsp_enabled {
                            self.execute_action(CommandAction::GotoDefinition);
                        }
                        return;
                    }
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
        let (w, h) = self
            .renderer
            .as_ref()
            .map(|r| (r.width as f32, r.height as f32))
            .unwrap_or((1340.0, 840.0));

        // Hover switching between open global menus
        if self.active_top_menu.is_some() {
            for (i, k) in TopMenuKind::ALL.iter().enumerate() {
                if layout.top_menu_rects[i].contains(x, y) {
                    self.active_top_menu = Some(*k);
                }
            }
            return true;
        }

        if self.context_menu.is_some() {
            if let Some(win) = &self.window {
                win.set_cursor(CursorIcon::Pointer);
            }
            return true;
        }

        if self.settings_open {
            let page = layout.settings_page_rect();
            if page.contains(x, y) {
                let over_item = self.settings_hits.iter().any(|h| h.rect.contains(x, y));
                if let Some(win) = &self.window {
                    win.set_cursor(if over_item {
                        CursorIcon::Pointer
                    } else {
                        CursorIcon::Default
                    });
                }
                return true;
            }
        }

        // Palette modal hover
        if self.palette.open {
            let is_prompt = self.palette.is_text_prompt();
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

        // Onboarding Tour / Welcome Hub button hover
        if self.onboarding_step.is_some() || (self.tabs.is_empty() && !self.settings_open && !self.palette.open) {
            let over_btn = self.onboarding_hits.iter().any(|h| h.rect.contains(x, y));
            if let Some(win) = &self.window {
                win.set_cursor(if over_btn {
                    CursorIcon::Pointer
                } else {
                    CursorIcon::Default
                });
            }
            if self.onboarding_step.is_some() || over_btn {
                return true;
            }
        }

        // Autocomplete popup hover
        if !self.completions.is_empty() {
            if let Some(buf) = self.tabs.get(self.active_tab) {
                let (popup, row_h) = layout.completion_rect(buf, self.completions.len(), w, h);
                if popup.contains(x, y) {
                    let vis_idx = ((y - popup.y - 4.0 * layout.scale) / row_h) as usize;
                    let abs_idx = self.completion_scroll + vis_idx;
                    if abs_idx < self.completions.len() && self.completion_selected != abs_idx {
                        self.completion_selected = abs_idx;
                        return true;
                    }
                }
            }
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
            } else if self.active_media().is_some()
                && x >= layout.editor.x
                && x <= layout.editor.x + layout.editor.w + layout.minimap.w
                && y >= layout.editor.y
                && y <= layout.editor.y + layout.editor.h
            {
                if self.media_hits.iter().any(|h| h.rect.contains(x, y)) {
                    CursorIcon::Pointer
                } else if self.active_media().is_some_and(|m| m.kind == MediaKind::Image) {
                    CursorIcon::Grab
                } else {
                    CursorIcon::Default
                }
            } else if layout.editor.contains(x, y) && !self.tabs.is_empty() {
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
            DragMode::MinimapDrag => {
                self.scroll_from_minimap(&layout, y);
                return true;
            }
            DragMode::MediaSeek(rect) => {
                let ratio = ((x - rect.x) / rect.w.max(1.0)).clamp(0.0, 1.0) as f64;
                self.apply_media_action(MediaControlAction::SeekRatio(ratio));
                return true;
            }
            DragMode::MediaVolume(rect) => {
                let ratio = ((x - rect.x) / rect.w.max(1.0)).clamp(0.0, 1.0);
                self.apply_media_action(MediaControlAction::SetVolumeRatio(ratio));
                return true;
            }
            DragMode::MediaPan {
                start_pos,
                start_pan,
            } => {
                if let Some(media) = self.active_media_mut() {
                    media.pan_x = start_pan.0 + (x - start_pos.0);
                    media.pan_y = start_pan.1 + (y - start_pos.1);
                }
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

        let over_editor_diag = !self.settings_open
            && self.config.lsp_enabled
            && layout.editor.contains(x, y)
            && self
                .tabs
                .get(self.active_tab)
                .and_then(|b| b.path.as_deref())
                .is_some_and(|p| !self.lsp.diagnostics_for(p).is_empty());

        let over_media = !self.settings_open
            && self.active_media().is_some()
            && x >= layout.editor.x
            && x <= layout.editor.x + layout.editor.w + layout.minimap.w
            && y >= layout.editor.y
            && y <= layout.editor.y + layout.editor.h;

        let over_scrollbar_or_minimap = !self.settings_open
            && ((x >= layout.editor.x + layout.editor.w - 18.0 * layout.scale
                && x <= layout.editor.x + layout.editor.w + 2.0 * layout.scale
                && y >= layout.editor.y
                && y <= layout.editor.y + layout.editor.h)
                || layout.minimap.contains(x, y));

        layout.title_bar.contains(x, y)
            || layout.activity_bar.contains(x, y)
            || (self.config.show_sidebar && layout.sidebar.contains(x, y))
            || layout.tab_bar.contains(x, y)
            || layout.sidebar_resize_hit(x, y)
            || layout.terminal_resize_hit(x, y)
            || over_editor_diag
            || over_media
            || over_scrollbar_or_minimap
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
                                self.refresh_git();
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

    fn handle_scroll(&mut self, delta_x: f32, delta_y: f32, is_line_delta: bool) {
        if self.palette.open {
            let step = if delta_y > 0.0 { 2 } else { -2 };
            self.palette.scroll_by(step, 10);
            return;
        }
        if !self.completions.is_empty() && self.focus == FocusTarget::Editor {
            let total = self.completions.len();
            let max_off = total.saturating_sub(10);
            if delta_y > 0.0 {
                self.completion_scroll = self.completion_scroll.saturating_sub(2);
            } else {
                self.completion_scroll = (self.completion_scroll + 2).min(max_off);
            }
            return;
        }
        let layout = self.current_layout();
        let (mx, my) = self.cursor_pos;
        if self.settings_open
            && mx >= layout.tab_bar.x
            && my >= layout.tab_bar.y
            && my <= layout.editor.y + layout.editor.h
        {
            self.settings_scroll_y = (self.settings_scroll_y - delta_y).clamp(0.0, 420.0 * layout.scale);
            return;
        }
        if self.config.show_sidebar && layout.sidebar.contains(mx, my) {
            let max_s = (self.file_tree.entries.len() as f32 * layout.sidebar_row_h
                - layout.sidebar.h * 0.6)
                .max(0.0);
            self.file_tree.scroll_y = (self.file_tree.scroll_y - delta_y).clamp(0.0, max_s);
        } else if self.config.show_terminal && layout.terminal.contains(mx, my) {
            if self.bottom_tab == BottomPanelTab::Terminal {
                if let Some(tab) = self.terminal_mgr.active_tab() {
                    if delta_y > 0.0 {
                        tab.terminal.scroll_lines(3);
                    } else {
                        tab.terminal.scroll_lines(-3);
                    }
                }
            }
        } else if self.active_media().is_some()
            && mx >= layout.editor.x
            && mx <= layout.editor.x + layout.editor.w + layout.minimap.w
            && my >= layout.editor.y
            && my <= layout.editor.y + layout.editor.h
        {
            if let Some(media) = self.active_media_mut() {
                match media.kind {
                    MediaKind::Image => {
                        if delta_y > 0.0 {
                            media.zoom_in();
                        } else if delta_y < 0.0 {
                            media.zoom_out();
                        }
                    }
                    MediaKind::Audio | MediaKind::Video => {
                        let step = if delta_y > 0.0 { 0.05 } else { -0.05 };
                        let v = media.volume() + step;
                        media.set_volume(v);
                    }
                }
            }
        } else if let Some(buf) = self.tabs.get_mut(self.active_tab) {
            let horiz_delta = if self.modifiers.shift_key() {
                delta_y
            } else {
                delta_x
            };
            if horiz_delta.abs() > 0.1 {
                let code_w = (layout.editor.w - layout.gutter_w - 28.0 * layout.scale).max(40.0);
                let max_sx = (buf.max_line_chars() as f32 * layout.char_width + 80.0 * layout.scale
                    - code_w)
                    .max(0.0);
                buf.scroll_x = (buf.scroll_x - horiz_delta).clamp(0.0, max_sx);
            }
            if !self.modifiers.shift_key() && delta_y.abs() > 0.1 {
                let max_scroll =
                    (buf.line_count() as f32 * layout.line_height - layout.editor.h * 0.5).max(0.0);
                self.anim.notify_editor_scroll();
                if is_line_delta && self.config.animations_enabled {
                    let base = match self.anim.scroll_y_target {
                        Some((ti, ty)) if ti == self.active_tab => ty,
                        _ => buf.scroll_y,
                    };
                    let next_target = (base - delta_y).clamp(0.0, max_scroll);
                    self.anim.scroll_y_target = Some((self.active_tab, next_target));
                    self.anim.mark_active();
                } else {
                    self.anim.scroll_y_target = None;
                    buf.scroll_y = (buf.scroll_y - delta_y).clamp(0.0, max_scroll);
                }
            }
        }
    }

    fn handle_key(&mut self, physical_key: PhysicalKey, logical_key: Key, text: Option<&str>) {
        let ctrl = self.modifiers.control_key();
        let shift = self.modifiers.shift_key();
        let alt = self.modifiers.alt_key();
        let code = match physical_key {
            PhysicalKey::Code(c) => Some(c),
            _ => None,
        };

        // Guided Onboarding Tour keyboard navigation (Enter/Right = Next, Left = Prev, Esc = Skip)
        if self.onboarding_step.is_some() && !self.anim.splash.is_active() {
            match logical_key {
                Key::Named(NamedKey::Escape) => {
                    self.apply_onboarding_action(OnboardingAction::Finish);
                }
                Key::Named(NamedKey::Enter | NamedKey::ArrowRight | NamedKey::Space) => {
                    let is_last = self.onboarding_step.is_some_and(|st| st + 1 >= TOTAL_TOUR_STEPS);
                    self.apply_onboarding_action(if is_last {
                        OnboardingAction::Finish
                    } else {
                        OnboardingAction::NextStep
                    });
                }
                Key::Named(NamedKey::ArrowLeft) => {
                    self.apply_onboarding_action(OnboardingAction::PrevStep);
                }
                _ => {}
            }
            return;
        }

        // Dismiss popups on Escape
        if logical_key == Key::Named(NamedKey::Escape) {
            if self.lsp_panel.rename_active {
                self.lsp_panel.cancel_rename();
                self.focus = FocusTarget::Editor;
                return;
            }
            if self.lsp_panel.active_panel == Some(LspBottomView::CodeActions) {
                self.lsp_panel.clear_panel();
                return;
            }
            if self.lsp_panel.signature_help.is_some() {
                self.lsp_panel.set_signature_help(None);
                return;
            }
            if self.active_top_menu.is_some() || self.context_menu.is_some() {
                self.active_top_menu = None;
                self.context_menu = None;
                return;
            }
            if self.settings_open {
                self.settings_open = false;
                self.focus = FocusTarget::Editor;
                return;
            }
            if !self.completions.is_empty() {
                self.completions.clear();
                return;
            }
        }

        // Rename Symbol input handling
        if self.focus == FocusTarget::Rename && self.lsp_panel.rename_active {
            match logical_key {
                Key::Named(NamedKey::Enter) => {
                    let new_name = self.lsp_panel.rename_input.trim().to_string();
                    let target = self.lsp_panel.rename_target_pos.clone();
                    self.lsp_panel.cancel_rename();
                    self.focus = FocusTarget::Editor;
                    if !new_name.is_empty() {
                        if let Some((path, line, col)) = target {
                            let lang = self
                                .tabs
                                .get(self.active_tab)
                                .map(|b| b.language)
                                .unwrap_or(Language::from_path(&path));
                            self.lsp.request_rename(&path, lang, line, col, &new_name);
                        }
                    }
                }
                Key::Named(NamedKey::Backspace) => {
                    self.lsp_panel.rename_input.pop();
                }
                _ => {
                    if !ctrl {
                        if let Some(t) = text {
                            for ch in t.chars() {
                                if !ch.is_control() {
                                    self.lsp_panel.rename_input.push(ch);
                                }
                            }
                        }
                    }
                }
            }
            return;
        }

        // Sidebar Git Commit / Search / Replace text inputs
        if matches!(
            self.focus,
            FocusTarget::GitCommit | FocusTarget::SearchQuery | FocusTarget::SearchReplace
        ) {
            match logical_key {
                Key::Named(NamedKey::Escape) => {
                    self.git_panel.commit_input_active = false;
                    self.focus = FocusTarget::Editor;
                }
                Key::Named(NamedKey::Enter) => match self.focus {
                    FocusTarget::GitCommit => {
                        self.execute_action(CommandAction::GitCommitStaged);
                        self.focus = FocusTarget::Editor;
                    }
                    FocusTarget::SearchQuery => {
                        let _ = self.search_panel.run_search(&self.workspace_root);
                    }
                    FocusTarget::SearchReplace => {
                        self.execute_action(CommandAction::SearchReplaceInWorkspace);
                    }
                    _ => {}
                },
                Key::Named(NamedKey::Backspace) => match self.focus {
                    FocusTarget::GitCommit => {
                        self.git_panel.commit_message.pop();
                    }
                    FocusTarget::SearchQuery => {
                        self.search_panel.query.pop();
                        let _ = self.search_panel.run_search(&self.workspace_root);
                    }
                    FocusTarget::SearchReplace => {
                        self.search_panel.replacement.pop();
                    }
                    _ => {}
                },
                _ => {
                    if !ctrl {
                        if let Some(t) = text {
                            for ch in t.chars() {
                                if !ch.is_control() {
                                    match self.focus {
                                        FocusTarget::GitCommit => {
                                            self.git_panel.commit_message.push(ch);
                                        }
                                        FocusTarget::SearchQuery => {
                                            self.search_panel.query.push(ch);
                                        }
                                        FocusTarget::SearchReplace => {
                                            self.search_panel.replacement.push(ch);
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            if self.focus == FocusTarget::SearchQuery {
                                let _ = self.search_panel.run_search(&self.workspace_root);
                            }
                        }
                    }
                }
            }
            return;
        }

        // Code Actions popup keyboard navigation
        if self.lsp_panel.active_panel == Some(LspBottomView::CodeActions)
            && !self.lsp_panel.code_actions.is_empty()
            && !ctrl
            && !alt
        {
            match logical_key {
                Key::Named(NamedKey::ArrowUp) => {
                    self.lsp_panel.select_prev();
                    return;
                }
                Key::Named(NamedKey::ArrowDown) => {
                    self.lsp_panel.select_next();
                    return;
                }
                Key::Named(NamedKey::Enter) => {
                    let idx = self.lsp_panel.selected_index;
                    self.apply_ide_hit_action(IdeHitAction::LspApplyCodeAction(idx));
                    return;
                }
                _ => {}
            }
        }

        // Global shortcuts (checked via PhysicalKey so they work on Turkish-Q/F and English layouts alike)
        if ctrl && shift {
            if logical_key == Key::Named(NamedKey::Space) || code == Some(KeyCode::Space) {
                self.execute_action(CommandAction::SignatureHelp);
                return;
            }
            match code {
                Some(KeyCode::KeyP) => {
                    if self.palette.open && self.palette.mode == PaletteMode::Commands {
                        self.palette.close();
                        self.focus = FocusTarget::Editor;
                    } else {
                        self.palette.open_commands();
                        self.focus = FocusTarget::Palette;
                    }
                    return;
                }
                Some(KeyCode::KeyF) => {
                    self.execute_action(CommandAction::OpenWorkspaceSearch);
                    return;
                }
                Some(KeyCode::KeyO) => {
                    self.execute_action(CommandAction::DocumentSymbols);
                    return;
                }
                Some(KeyCode::KeyN) => {
                    self.execute_action(CommandAction::NewWindow(None));
                    return;
                }
                Some(KeyCode::KeyZ) if self.focus == FocusTarget::Editor => {
                    self.execute_action(CommandAction::Redo);
                    return;
                }
                Some(KeyCode::KeyI) => {
                    self.execute_action(CommandAction::FormatDocument);
                    return;
                }
                Some(KeyCode::KeyH) => {
                    self.execute_action(CommandAction::ShowHover);
                    return;
                }
                Some(KeyCode::KeyT) => {
                    self.execute_action(CommandAction::NewTerminalTab);
                    return;
                }
                _ => {}
            }
        }

        if ctrl && alt {
            match logical_key {
                Key::Named(NamedKey::ArrowUp) => {
                    self.execute_action(CommandAction::AddCursorAbove);
                    return;
                }
                Key::Named(NamedKey::ArrowDown) => {
                    self.execute_action(CommandAction::AddCursorBelow);
                    return;
                }
                _ => {}
            }
        }

        if alt && shift && !ctrl {
            match logical_key {
                Key::Named(NamedKey::ArrowRight) => {
                    self.execute_action(CommandAction::ExpandSelection);
                    return;
                }
                Key::Named(NamedKey::ArrowLeft) => {
                    self.execute_action(CommandAction::ShrinkSelection);
                    return;
                }
                _ => {}
            }
        }

        if alt && !ctrl && !shift && code == Some(KeyCode::KeyZ) {
            self.execute_action(CommandAction::ToggleWordWrap);
            return;
        }
        if logical_key == Key::Named(NamedKey::F5) {
            self.execute_action(CommandAction::DebugStartOrContinue);
            return;
        }
        if logical_key == Key::Named(NamedKey::F9) {
            self.execute_action(CommandAction::DebugToggleBreakpoint);
            return;
        }
        if logical_key == Key::Named(NamedKey::F10) {
            self.execute_action(CommandAction::DebugStepOver);
            return;
        }
        if logical_key == Key::Named(NamedKey::F11) {
            if shift {
                self.execute_action(CommandAction::DebugStepOut);
            } else {
                self.execute_action(CommandAction::DebugStepInto);
            }
            return;
        }

        if ctrl && !alt {
            if logical_key == Key::Named(NamedKey::Space) || code == Some(KeyCode::Space) {
                self.execute_action(CommandAction::TriggerCompletion);
                return;
            }
            match code {
                Some(KeyCode::Period) => {
                    self.execute_action(CommandAction::CodeActions);
                    return;
                }
                Some(KeyCode::Backslash) => {
                    self.execute_action(CommandAction::SplitEditorVertical);
                    return;
                }
                Some(KeyCode::KeyT) if !shift => {
                    self.execute_action(CommandAction::WorkspaceSymbols);
                    return;
                }
                Some(KeyCode::Comma) => {
                    self.execute_action(CommandAction::OpenSettings);
                    return;
                }
                Some(KeyCode::KeyK) => {
                    self.execute_action(CommandAction::OpenFolderDialog);
                    return;
                }
                Some(KeyCode::KeyP) => {
                    self.execute_action(CommandAction::OpenQuickFile);
                    return;
                }
                Some(KeyCode::KeyF) => {
                    self.execute_action(CommandAction::OpenFind);
                    return;
                }
                Some(KeyCode::KeyH) => {
                    self.execute_action(CommandAction::OpenReplace);
                    return;
                }
                Some(KeyCode::KeyB) => {
                    self.execute_action(CommandAction::ToggleSidebar);
                    return;
                }
                Some(KeyCode::Backquote) => {
                    self.execute_action(CommandAction::ToggleTerminal);
                    return;
                }
                Some(KeyCode::KeyS) => {
                    self.execute_action(CommandAction::SaveFile);
                    return;
                }
                Some(KeyCode::KeyN) => {
                    self.execute_action(CommandAction::NewFile);
                    return;
                }
                Some(KeyCode::KeyW) => {
                    self.execute_action(CommandAction::CloseTab);
                    return;
                }
                Some(KeyCode::Equal | KeyCode::NumpadAdd) => {
                    self.execute_action(CommandAction::IncreaseFont);
                    return;
                }
                Some(KeyCode::Minus | KeyCode::NumpadSubtract) => {
                    self.execute_action(CommandAction::DecreaseFont);
                    return;
                }
                _ => {
                    if let Key::Character(c) = &logical_key {
                        if c == "`" {
                            self.execute_action(CommandAction::ToggleTerminal);
                            return;
                        }
                    }
                }
            }
        }

        if logical_key == Key::Named(NamedKey::F12) {
            if shift {
                self.execute_action(CommandAction::FindReferences);
            } else {
                self.execute_action(CommandAction::GotoDefinition);
            }
            return;
        }
        if logical_key == Key::Named(NamedKey::F2) {
            self.execute_action(CommandAction::RenameSymbol);
            return;
        }

        // Settings page keyboard input (for direct Font Size numeric input)
        if self.settings_open {
            if self.editing_font_input {
                match logical_key {
                    Key::Named(NamedKey::Enter) => self.commit_font_input(),
                    Key::Named(NamedKey::Escape) => {
                        self.editing_font_input = false;
                        self.font_input_buf.clear();
                    }
                    Key::Named(NamedKey::Backspace) => {
                        self.font_input_buf.pop();
                    }
                    _ => {
                        if let Some(t) = text {
                            for ch in t.chars() {
                                if ch.is_ascii_digit() && self.font_input_buf.len() < 2 {
                                    self.font_input_buf.push(ch);
                                }
                            }
                        }
                    }
                }
            }
            return;
        }

        // Palette / Quick Open / Workspace Search / Prompts
        if self.palette.open {
            match logical_key {
                Key::Named(NamedKey::Escape) => {
                    self.palette.close();
                    self.focus = FocusTarget::Editor;
                }
                Key::Named(NamedKey::ArrowUp) => self.palette.move_up(),
                Key::Named(NamedKey::ArrowDown) => self.palette.move_down(),
                Key::Named(NamedKey::Enter) => match self.palette.mode.clone() {
                    PaletteMode::NewFile => {
                        let q = self.palette.query.clone();
                        let base_dir = self.active_target_dir();
                        self.palette.close();
                        self.focus = FocusTarget::Editor;
                        match self.file_tree.create_file_in(&base_dir, &q) {
                            Ok(path) => {
                                self.selected_dir = path.parent().map(PathBuf::from);
                                self.refresh_git();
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
                    PaletteMode::Rename(old_path) => {
                        let new_name = self.palette.query.clone();
                        self.palette.close();
                        self.focus = FocusTarget::Editor;
                        match self.file_tree.rename_entry(&old_path, &new_name) {
                            Ok(new_path) => {
                                self.update_open_tab_paths_after_move(&old_path, &new_path);
                                self.refresh_git();
                                self.status_message = format!("Renamed to {new_name}");
                            }
                            Err(e) => self.status_message = format!("Rename failed: {e}"),
                        }
                    }
                    PaletteMode::OpenFolder => {
                        let dir = self.palette.query.clone();
                        self.palette.close();
                        self.focus = FocusTarget::Editor;
                        self.switch_workspace(PathBuf::from(dir.trim()));
                    }
                    PaletteMode::InstallPluginGit => {
                        let url = self.palette.query.trim().to_string();
                        self.palette.close();
                        self.focus = FocusTarget::Editor;
                        if !url.is_empty() {
                            match self.plugin_panel.install_from_git(&url) {
                                Ok(loaded) => {
                                    self.reload_plugins_and_lsp();
                                    self.status_message = format!(
                                        "Installed plugin '{}' from Git",
                                        loaded.manifest.name
                                    );
                                }
                                Err(e) => {
                                    self.status_message = format!("Git plugin install failed: {e}");
                                }
                            }
                        }
                    }
                    PaletteMode::ScaffoldPlugin => {
                        let raw = self.palette.query.trim().to_string();
                        self.palette.close();
                        self.focus = FocusTarget::Editor;
                        if !raw.is_empty() {
                            let (id, name) = match raw.split_once(':') {
                                Some((i, n)) => (i.trim(), n.trim()),
                                None => (raw.as_str(), raw.as_str()),
                            };
                            match self.plugin_panel.scaffold_new(id, name) {
                                Ok(path) => {
                                    self.reload_plugins_and_lsp();
                                    self.file_tree.refresh();
                                    self.status_message =
                                        format!("Scaffolded plugin '{id}' at {}", path.display());
                                }
                                Err(e) => {
                                    self.status_message = format!("Scaffold failed: {e}");
                                }
                            }
                        }
                    }
                    PaletteMode::RemoteConnect => {
                        let spec = self.palette.query.trim().to_string();
                        self.palette.close();
                        self.focus = FocusTarget::Editor;
                        if !spec.is_empty() {
                            match SshTarget::parse(&spec) {
                                Ok(target) => {
                                    let display = target.display_spec();
                                    self.remote_workspace = Some(RemoteWorkspace::new(target));
                                    self.status_message =
                                        format!("Connected remote SSH workspace: {display}");
                                }
                                Err(e) => {
                                    self.status_message = format!("SSH connect error: {e}");
                                }
                            }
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
                    if self.palette.mode == PaletteMode::WorkspaceSearch {
                        let res = search_workspace(&self.workspace_root, &self.palette.query, 80);
                        self.palette.set_search_results(res);
                    } else if self.palette.mode == PaletteMode::WorkspaceSymbols {
                        let lang = self
                            .tabs
                            .get(self.active_tab)
                            .map(|b| b.language)
                            .unwrap_or(Language::Rust);
                        self.lsp.request_workspace_symbols(lang, &self.palette.query);
                    }
                }
                _ => {
                    if !ctrl {
                        if let Some(t) = text {
                            let mut changed = false;
                            for ch in t.chars() {
                                if !ch.is_control() {
                                    self.palette.query.push(ch);
                                    changed = true;
                                }
                            }
                            if changed {
                                self.palette.selected = 0;
                                self.palette.scroll_offset = 0;
                                if self.palette.mode == PaletteMode::WorkspaceSearch {
                                    let res = search_workspace(
                                        &self.workspace_root,
                                        &self.palette.query,
                                        80,
                                    );
                                    self.palette.set_search_results(res);
                                } else if self.palette.mode == PaletteMode::WorkspaceSymbols {
                                    let lang = self
                                        .tabs
                                        .get(self.active_tab)
                                        .map(|b| b.language)
                                        .unwrap_or(Language::Rust);
                                    self.lsp
                                        .request_workspace_symbols(lang, &self.palette.query);
                                }
                            }
                        }
                    }
                }
            }
            return;
        }

        // Find & Replace Bar input (Ctrl+F / Ctrl+H)
        if matches!(self.focus, FocusTarget::Find | FocusTarget::Replace) && self.find_open {
            match logical_key {
                Key::Named(NamedKey::Escape) => {
                    self.find_open = false;
                    self.replace_open = false;
                    self.focus = FocusTarget::Editor;
                }
                Key::Named(NamedKey::Tab) if self.replace_open => {
                    self.focus = if self.focus == FocusTarget::Find {
                        FocusTarget::Replace
                    } else {
                        FocusTarget::Find
                    };
                }
                Key::Named(NamedKey::Enter) => {
                    if self.focus == FocusTarget::Replace {
                        if ctrl {
                            self.replace_all_matches();
                        } else {
                            self.replace_current_match();
                        }
                    } else {
                        self.step_find(!shift);
                    }
                }
                Key::Named(NamedKey::Backspace) => {
                    if self.focus == FocusTarget::Replace {
                        self.replace_query.pop();
                    } else {
                        self.find_query.pop();
                        self.update_find_matches();
                    }
                }
                _ => {
                    if !ctrl {
                        if let Some(t) = text {
                            for ch in t.chars() {
                                if !ch.is_control() {
                                    if self.focus == FocusTarget::Replace {
                                        self.replace_query.push(ch);
                                    } else {
                                        self.find_query.push(ch);
                                    }
                                }
                            }
                            if self.focus == FocusTarget::Find {
                                self.update_find_matches();
                            }
                        }
                    }
                }
            }
            return;
        }

        // Terminal input
        if self.focus == FocusTarget::Terminal {
            if let Some(tab) = self.terminal_mgr.active_tab_mut() {
                let term = &mut tab.terminal;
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

        // Autocomplete keyboard navigation (supports scrolling through 100+ ranked items)
        if !self.completions.is_empty() && !shift && !ctrl && !alt {
            match logical_key {
                Key::Named(NamedKey::ArrowUp) => {
                    let n = self.completions.len();
                    self.completion_selected = if self.completion_selected == 0 {
                        n - 1
                    } else {
                        self.completion_selected - 1
                    };
                    if self.completion_selected < self.completion_scroll {
                        self.completion_scroll = self.completion_selected;
                    } else if self.completion_selected >= self.completion_scroll + 10 {
                        self.completion_scroll = self.completion_selected + 1 - 10;
                    }
                    return;
                }
                Key::Named(NamedKey::ArrowDown) => {
                    let n = self.completions.len();
                    self.completion_selected = (self.completion_selected + 1) % n;
                    if self.completion_selected < self.completion_scroll {
                        self.completion_scroll = self.completion_selected;
                    } else if self.completion_selected >= self.completion_scroll + 10 {
                        self.completion_scroll = self.completion_selected + 1 - 10;
                    }
                    return;
                }
                Key::Named(NamedKey::Enter | NamedKey::Tab) => {
                    self.accept_completion(self.completion_selected);
                    return;
                }
                Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowRight) => {
                    self.completions.clear();
                }
                _ => {}
            }
        } else if shift || ctrl || alt {
            self.completions.clear();
        }

        // Media preview keyboard shortcuts (Space, Arrows, M, L, R, 0, 1, +/-)
        if self.active_media().is_some() {
            if !ctrl && !alt {
                match logical_key {
                    Key::Named(NamedKey::Space) => {
                        self.apply_media_action(MediaControlAction::TogglePlay);
                    }
                    Key::Named(NamedKey::ArrowLeft) => {
                        self.apply_media_action(MediaControlAction::SeekDelta(-5.0));
                    }
                    Key::Named(NamedKey::ArrowRight) => {
                        self.apply_media_action(MediaControlAction::SeekDelta(5.0));
                    }
                    Key::Named(NamedKey::ArrowUp) => {
                        if let Some(m) = self.active_media_mut() {
                            if m.kind == MediaKind::Image {
                                m.zoom_in();
                            } else {
                                let v = m.volume() + 0.1;
                                m.set_volume(v);
                            }
                        }
                    }
                    Key::Named(NamedKey::ArrowDown) => {
                        if let Some(m) = self.active_media_mut() {
                            if m.kind == MediaKind::Image {
                                m.zoom_out();
                            } else {
                                let v = m.volume() - 0.1;
                                m.set_volume(v);
                            }
                        }
                    }
                    _ => match code {
                        Some(KeyCode::KeyM) => {
                            self.apply_media_action(MediaControlAction::ToggleMute);
                        }
                        Some(KeyCode::KeyL) => {
                            self.apply_media_action(MediaControlAction::ToggleLoop);
                        }
                        Some(KeyCode::KeyR) => {
                            self.apply_media_action(MediaControlAction::RotateCw);
                        }
                        Some(KeyCode::Digit0) => {
                            self.apply_media_action(MediaControlAction::ZoomFit);
                        }
                        Some(KeyCode::Digit1) => {
                            self.apply_media_action(MediaControlAction::ZoomActual);
                        }
                        Some(KeyCode::Equal | KeyCode::NumpadAdd) => {
                            self.apply_media_action(MediaControlAction::ZoomIn);
                        }
                        Some(KeyCode::Minus | KeyCode::NumpadSubtract) => {
                            self.apply_media_action(MediaControlAction::ZoomOut);
                        }
                        _ => {}
                    },
                }
            }
            return;
        }

        // Editor input
        let mut edited = false;
        let mut completed_line = false;
        let auto_pairs = self.config.auto_pairs;
        let tab_size = self.config.tab_size.max(2);
        let page_lines = ((self.current_layout().editor.h / self.current_layout().line_height)
            .floor()
            .max(5.0)) as usize;

        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }

        if let Some(buf) = self.tabs.get_mut(self.active_tab) {
            if ctrl && !alt {
                match code {
                    Some(KeyCode::Slash) => {
                        buf.toggle_line_comment();
                        self.on_buffer_edited(false);
                        return;
                    }
                    Some(KeyCode::KeyZ) => {
                        if shift {
                            buf.redo();
                        } else {
                            buf.undo();
                        }
                        self.ensure_cursor_visible();
                        self.on_buffer_edited(false);
                        return;
                    }
                    Some(KeyCode::KeyY) => {
                        buf.redo();
                        self.ensure_cursor_visible();
                        self.on_buffer_edited(false);
                        return;
                    }
                    Some(KeyCode::KeyA) => {
                        buf.select_all();
                        return;
                    }
                    Some(KeyCode::KeyD) => {
                        if buf.add_next_occurrence() {
                            self.status_message = format!("{} cursors active", buf.cursor_count());
                        } else {
                            buf.duplicate_line();
                            self.ensure_cursor_visible();
                            self.on_buffer_edited(true);
                        }
                        return;
                    }
                    Some(KeyCode::KeyC) => {
                        let copied = buf.copy_selection_or_line();
                        if let Some(cb) = self.clipboard.as_mut() {
                            let _ = cb.set_text(copied);
                            self.status_message = "Copied".to_string();
                        }
                        return;
                    }
                    Some(KeyCode::KeyX) => {
                        let cut = buf.cut_selection_or_line();
                        if let Some(cb) = self.clipboard.as_mut() {
                            let _ = cb.set_text(cut);
                            self.status_message = "Cut".to_string();
                        }
                        self.ensure_cursor_visible();
                        self.on_buffer_edited(false);
                        return;
                    }
                    Some(KeyCode::KeyV) => {
                        if let Some(cb) = self.clipboard.as_mut() {
                            if let Ok(clip) = cb.get_text() {
                                buf.insert_str(&clip);
                                self.anim.clear_typed_glyphs_for_tab(self.active_tab);
                                self.ensure_cursor_visible();
                                self.on_buffer_edited(false);
                            }
                        }
                        return;
                    }
                    _ => {
                        if let Key::Character(c) = &logical_key {
                            if c == "/" {
                                buf.toggle_line_comment();
                                self.on_buffer_edited(false);
                                return;
                            }
                        }
                    }
                }
            }

            if alt && !ctrl {
                match logical_key {
                    Key::Named(NamedKey::ArrowUp) => {
                        buf.move_line_up();
                        self.ensure_cursor_visible();
                        self.on_buffer_edited(false);
                        return;
                    }
                    Key::Named(NamedKey::ArrowDown) => {
                        buf.move_line_down();
                        self.ensure_cursor_visible();
                        self.on_buffer_edited(false);
                        return;
                    }
                    _ => {}
                }
            }

            let multi = buf.cursor_count() > 1;
            match logical_key {
                Key::Named(NamedKey::Escape) => {
                    if self.find_open {
                        self.find_open = false;
                    } else if multi {
                        buf.clear_secondary_cursors();
                        self.status_message = "Cleared secondary cursors".to_string();
                    } else {
                        buf.selection_anchor = None;
                    }
                }
                Key::Named(NamedKey::ArrowLeft) => {
                    if multi {
                        buf.move_cursors(CursorDirection::Left, shift);
                    } else if ctrl {
                        buf.move_word_left(shift);
                    } else {
                        buf.move_left(shift);
                    }
                }
                Key::Named(NamedKey::ArrowRight) => {
                    if multi {
                        buf.move_cursors(CursorDirection::Right, shift);
                    } else if ctrl {
                        buf.move_word_right(shift);
                    } else {
                        buf.move_right(shift);
                    }
                }
                Key::Named(NamedKey::ArrowUp) => {
                    if multi {
                        buf.move_cursors(CursorDirection::Up, shift);
                    } else {
                        buf.move_up(shift);
                    }
                }
                Key::Named(NamedKey::ArrowDown) => {
                    if multi {
                        buf.move_cursors(CursorDirection::Down, shift);
                    } else {
                        buf.move_down(shift);
                    }
                }
                Key::Named(NamedKey::Home) => {
                    if multi {
                        buf.move_cursors(CursorDirection::Home, shift);
                    } else if ctrl {
                        buf.move_doc_start(shift);
                    } else {
                        buf.move_home(shift);
                    }
                }
                Key::Named(NamedKey::End) => {
                    if multi {
                        buf.move_cursors(CursorDirection::End, shift);
                    } else if ctrl {
                        buf.move_doc_end(shift);
                    } else {
                        buf.move_end(shift);
                    }
                }
                Key::Named(NamedKey::PageUp) => buf.move_page_up(page_lines, shift),
                Key::Named(NamedKey::PageDown) => buf.move_page_down(page_lines, shift),
                Key::Named(NamedKey::Enter) => {
                    if multi {
                        buf.insert_str_multi("\n");
                    } else if !ctrl && buf.try_expand_on_enter(tab_size) {
                        // Expanded template (e.g. HTML `!` + Enter or Shift+Enter right after Shift+1)
                    } else if ctrl && shift {
                        buf.insert_line_above();
                    } else if ctrl || shift {
                        buf.insert_line_below();
                    } else {
                        buf.insert_newline_smart(tab_size);
                    }
                    self.anim.clear_typed_glyphs_for_tab(self.active_tab);
                    edited = true;
                    completed_line = true;
                }
                Key::Named(NamedKey::Tab) => {
                    if shift {
                        buf.unindent_line(tab_size);
                    } else if !buf.try_expand_on_tab(tab_size) {
                        buf.insert_tab_with_size(tab_size);
                    }
                    self.anim.clear_typed_glyphs_for_tab(self.active_tab);
                    edited = true;
                }
                Key::Named(NamedKey::Backspace) => {
                    if multi {
                        buf.backspace_multi();
                    } else if ctrl {
                        buf.delete_word_backward();
                    } else {
                        buf.backspace();
                    }
                    self.anim.clear_typed_glyphs_for_tab(self.active_tab);
                    edited = true;
                }
                Key::Named(NamedKey::Delete) => {
                    if multi {
                        buf.delete_multi();
                    } else if ctrl {
                        buf.delete_word_forward();
                    } else {
                        buf.delete();
                    }
                    self.anim.clear_typed_glyphs_for_tab(self.active_tab);
                    edited = true;
                }
                _ => {
                    if !ctrl && !alt {
                        if let Some(t) = text {
                            let clean: String =
                                t.chars().filter(|ch| !ch.is_control()).collect();
                            if !clean.is_empty() {
                                if multi {
                                    buf.insert_str_multi(&clean);
                                } else {
                                    let before_line = buf.cursor.line;
                                    let before_col = buf.cursor.col;
                                    let before_len = buf.line_text(before_line).chars().count();
                                    if auto_pairs {
                                        buf.insert_text_smart(&clean);
                                    } else {
                                        buf.insert_str(&clean);
                                    }
                                    if self.config.animations_enabled
                                        && self.config.typing_effect_enabled
                                    {
                                        let after_len =
                                            buf.line_text(before_line).chars().count();
                                        let inserted_chars =
                                            after_len.saturating_sub(before_len).min(4);
                                        for i in 0..inserted_chars {
                                            let vis = buf.visual_col(
                                                before_line,
                                                before_col + i,
                                                tab_size,
                                            );
                                            self.anim.push_typed_glyph(
                                                self.active_tab,
                                                before_line,
                                                vis,
                                            );
                                        }
                                    }
                                }
                                edited = true;
                                if clean == ";" || clean == "}" {
                                    completed_line = true;
                                }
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

        if edited {
            self.on_buffer_edited(completed_line);
            if completed_line {
                self.completions.clear();
            } else {
                self.update_live_completions();
            }
        }
    }

    /// Handles committed IME text (dead keys, Turkish/European accents, CJK composition).
    fn handle_ime_commit(&mut self, text: &str) {
        let clean: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if clean.is_empty() {
            return;
        }

        if self.settings_open {
            if self.editing_font_input {
                for ch in clean.chars() {
                    if ch.is_ascii_digit() && self.font_input_buf.len() < 2 {
                        self.font_input_buf.push(ch);
                    }
                }
            }
            return;
        }

        if self.palette.open {
            self.palette.query.push_str(&clean);
            self.palette.selected = 0;
            self.palette.scroll_offset = 0;
            if self.palette.mode == PaletteMode::WorkspaceSearch {
                let res = search_workspace(&self.workspace_root, &self.palette.query, 80);
                self.palette.set_search_results(res);
            } else if self.palette.mode == PaletteMode::WorkspaceSymbols {
                let lang = self
                    .tabs
                    .get(self.active_tab)
                    .map(|b| b.language)
                    .unwrap_or(Language::Rust);
                self.lsp
                    .request_workspace_symbols(lang, &self.palette.query);
            }
            return;
        }

        if self.lsp_panel.rename_active {
            self.lsp_panel.rename_input.push_str(&clean);
            return;
        }

        match self.focus {
            FocusTarget::Find if self.find_open => {
                self.find_query.push_str(&clean);
                self.update_find_matches();
            }
            FocusTarget::Replace if self.find_open => {
                self.replace_query.push_str(&clean);
            }
            FocusTarget::GitCommit => {
                self.git_panel.commit_message.push_str(&clean);
            }
            FocusTarget::SearchQuery => {
                self.search_panel.query.push_str(&clean);
            }
            FocusTarget::SearchReplace => {
                self.search_panel.replacement.push_str(&clean);
            }
            FocusTarget::Terminal => {
                if let Some(tab) = self.terminal_mgr.active_tab_mut() {
                    tab.terminal.send_bytes(clean.as_bytes());
                }
            }
            FocusTarget::Editor => {
                if self.active_media().is_some() {
                    return;
                }
                let auto_pairs = self.config.auto_pairs;
                if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                    if buf.cursor_count() > 1 {
                        buf.insert_str_multi(&clean);
                    } else if auto_pairs {
                        buf.insert_text_smart(&clean);
                    } else {
                        buf.insert_str(&clean);
                    }
                    self.ensure_cursor_visible();
                    if self.find_open {
                        self.update_find_matches();
                    }
                    self.on_buffer_edited(false);
                    self.update_live_completions();
                }
            }
            FocusTarget::Palette | FocusTarget::Settings | FocusTarget::Rename | FocusTarget::Find | FocusTarget::Replace => {}
        }
    }
}

impl ApplicationHandler<AppEvent> for RideApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            let init_logical = LogicalSize::new(1340.0, 840.0);
            let mut attrs = WindowAttributes::default()
                .with_title("R.IDE — RIDE Is Definitely an Editor")
                .with_decorations(false)
                .with_transparent(true)
                .with_inner_size(init_logical);
            // Position centered on the primary monitor before mapping so the splash
            // always appears dead-center on screen without flickering from (0, 0).
            if let Some(mon) = event_loop
                .primary_monitor()
                .or_else(|| event_loop.available_monitors().next())
            {
                let m_pos = mon.position();
                let m_size = mon.size();
                let scale = mon.scale_factor();
                let w_px = (init_logical.width * scale).round() as i32;
                let h_px = (init_logical.height * scale).round() as i32;
                let cx = m_pos.x + (m_size.width as i32 - w_px) / 2;
                let cy = m_pos.y + (m_size.height as i32 - h_px) / 2;
                attrs = attrs.with_position(winit::dpi::PhysicalPosition::new(cx, cy));
            }
            let win = Arc::new(
                event_loop
                    .create_window(attrs)
                    .expect("Failed to create RIDE window"),
            );
            win.set_ime_allowed(true);
            if let Some(mon) = win
                .current_monitor()
                .or_else(|| win.primary_monitor())
                .or_else(|| event_loop.primary_monitor())
            {
                let m_pos = mon.position();
                let m_size = mon.size();
                let w_size = win.outer_size();
                let cx = m_pos.x + (m_size.width as i32 - w_size.width as i32) / 2;
                let cy = m_pos.y + (m_size.height as i32 - w_size.height as i32) / 2;
                win.set_outer_position(winit::dpi::PhysicalPosition::new(cx, cy));
            }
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
            if let Some(mhz) = win
                .current_monitor()
                .and_then(|m| m.refresh_rate_millihertz())
            {
                self.anim.set_refresh_rate(mhz as f32 / 1000.0);
            }
            if self.config.animations_enabled && self.config.splash_animation {
                self.anim.start_splash();
            }
            win.request_redraw();
            self.window = Some(win);
            self.sync_terminal_size();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let mut need_redraw = false;

        if let Some(deadline) = self.pending_autosave_at {
            if now >= deadline {
                self.pending_autosave_at = None;
                self.maybe_autosave_active("delay");
                need_redraw = true;
            }
        }

        if let Some(deadline) = self.pending_diag_at {
            if now >= deadline {
                self.flush_diagnostics_now();
                need_redraw = true;
            }
        }

        let media_active = self.tick_media();
        if media_active {
            need_redraw = true;
        }

        if !self.debug_panel.poll_events().is_empty() {
            need_redraw = true;
        }

        if self.toolchain_panel.poll_install() {
            if let Some(msg) = self.toolchain_panel.status_message.clone() {
                self.status_message = msg;
            }
            need_redraw = true;
        }

        if self.anim.is_active() {
            need_redraw = true;
        }

        if need_redraw {
            self.request_redraw();
        }

        let media_deadline = if media_active {
            Some(now + Duration::from_millis(33))
        } else {
            None
        };
        let debug_deadline = if self.debug_panel.is_running {
            Some(now + Duration::from_millis(50))
        } else {
            None
        };
        let toolchain_deadline = if self.toolchain_panel.installing_id.is_some() {
            Some(now + Duration::from_millis(150))
        } else {
            None
        };

        // When animating, `request_redraw()` + Fifo vsync drives exact monitor refresh rate.
        // When idle, `ControlFlow::Wait` sleeps with 0% CPU.
        let next_deadline = [
            self.pending_autosave_at,
            self.pending_diag_at,
            media_deadline,
            debug_deadline,
            toolchain_deadline,
        ]
        .into_iter()
        .flatten()
        .min();

        if let Some(dl) = next_deadline {
            event_loop.set_control_flow(ControlFlow::WaitUntil(dl));
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::TerminalOutput => self.request_redraw(),
            AppEvent::MediaUpdated => {
                self.tick_media();
                self.request_redraw();
            }
            AppEvent::Lsp(ev) => {
                match ev {
                    LspEvent::DiagnosticsUpdated => {}
                    LspEvent::CompletionsReady(items) => {
                        self.completions = items;
                        self.completion_selected = 0;
                        self.completion_scroll = 0;
                        if self.completions.is_empty() {
                            self.status_message = "No completions".to_string();
                        }
                    }
                    LspEvent::DefinitionReady { path, line, col } => {
                        self.execute_action(CommandAction::OpenPathAt { path, line, col });
                    }
                    LspEvent::HoverReady(text) => {
                        let preview = text.lines().next().unwrap_or("").trim();
                        if !preview.is_empty() {
                            self.status_message = format!("Hover: {preview}");
                        }
                    }
                    LspEvent::FormattingReady { path, new_text } => {
                        if let Some(buf) = self.tabs.get_mut(self.active_tab) {
                            let matches_active = buf.path.as_ref().is_none_or(|p| p == &path)
                                || path.ends_with("untitled");
                            if matches_active {
                                let saved_cursor = buf.cursor;
                                buf.select_all();
                                buf.insert_str(&new_text);
                                buf.set_cursor(saved_cursor.line, saved_cursor.col, false);
                                self.status_message = format!("Formatted {}", buf.title());
                                self.refresh_ast_for_tab(self.active_tab);
                                self.flush_diagnostics_now();
                            }
                        }
                    }
                    LspEvent::ReferencesReady(locs) => {
                        let count = locs.len();
                        self.lsp_panel.set_references(locs);
                        self.config.show_terminal = true;
                        self.bottom_tab = BottomPanelTab::Lsp;
                        self.status_message = format!("Found {count} references");
                    }
                    LspEvent::RenameReady(edit) => {
                        self.apply_lsp_workspace_edit(&edit);
                    }
                    LspEvent::CodeActionsReady(actions) => {
                        if actions.is_empty() {
                            self.apply_quick_fix_on_current_line();
                        } else {
                            let count = actions.len();
                            self.lsp_panel.set_code_actions(actions);
                            self.status_message = format!("{count} code actions available");
                        }
                    }
                    LspEvent::DocumentSymbolsReady { path, symbols } => {
                        if symbols.is_empty() {
                            if let Some(buf) = self.tabs.get(self.active_tab) {
                                self.lsp_panel.populate_symbols_from_source(
                                    &buf.rope.to_string(),
                                    buf.language,
                                );
                            }
                        } else {
                            self.lsp_panel.set_document_symbols(symbols);
                        }
                        self.config.show_terminal = true;
                        self.bottom_tab = BottomPanelTab::Lsp;
                        self.status_message = format!(
                            "Outline: {} symbols ({})",
                            self.lsp_panel.document_symbols.len(),
                            path.file_name().and_then(|n| n.to_str()).unwrap_or("file")
                        );
                    }
                    LspEvent::WorkspaceSymbolsReady(symbols) => {
                        let items: Vec<(String, PathBuf, usize, usize)> = symbols
                            .iter()
                            .map(|s| {
                                let fname = s
                                    .location
                                    .path
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("");
                                (
                                    format!("{:?} {} ({fname})", s.kind, s.name),
                                    s.location.path.clone(),
                                    s.location.range.start.line,
                                    s.location.range.start.character,
                                )
                            })
                            .collect();
                        self.lsp_panel.set_workspace_symbols(symbols);
                        if self.palette.open && self.palette.mode == PaletteMode::WorkspaceSymbols {
                            self.palette.set_workspace_symbols(items);
                        }
                    }
                    LspEvent::SignatureHelpReady(help) => {
                        self.lsp_panel.set_signature_help(Some(help));
                    }
                    LspEvent::InlayHintsReady { path, hints } => {
                        self.lsp_panel.set_inlay_hints(path, hints);
                    }
                }
                self.request_redraw();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                self.on_focus_lost_or_tab_switch();
                event_loop.exit();
            }
            WindowEvent::Focused(focused) => {
                self.anim.window_focused = focused;
                if !focused {
                    self.on_focus_lost_or_tab_switch();
                } else {
                    self.anim.reset_caret_blink();
                }
                self.request_redraw();
            }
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
                state: ElementState::Pressed,
                button: MouseButton::Right,
                ..
            } => {
                let (x, y) = self.cursor_pos;
                self.handle_right_click(x, y);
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
                let (dx, dy, is_line_delta) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x * 48.0, y * 48.0, true),
                    MouseScrollDelta::PixelDelta(p) => (p.x as f32, p.y as f32, false),
                };
                self.handle_scroll(dx, dy, is_line_delta);
                self.request_redraw();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed {
                    let text_str = event.text.as_deref();
                    self.handle_key(event.physical_key, event.logical_key, text_str);
                    self.request_redraw();
                }
            }
            WindowEvent::Ime(Ime::Commit(text)) => {
                self.handle_ime_commit(&text);
                self.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let layout = self.current_layout();
                self.sync_anim_targets(&layout);
                let anim_active = self.anim.tick(
                    now,
                    AnimSettings {
                        enabled: self.config.animations_enabled,
                        global_speed: self.config.animation_speed,
                        typing_enabled: self.config.typing_effect_enabled,
                        typing_speed: self.config.typing_effect_speed,
                    },
                );
                let _ = &mut self.next_anim_frame_at;
                self.tick_media();
                let layout = self.current_layout();
                let active_media_path = self.active_media_path();
                let diags = if active_media_path.is_some() {
                    Vec::new()
                } else {
                    self.tabs
                        .get(self.active_tab)
                        .and_then(|b| b.path.as_deref())
                        .map(|p| self.lsp.diagnostics_for(p))
                        .unwrap_or_default()
                };
                let active_media_ref = active_media_path
                    .as_ref()
                    .and_then(|p| self.media_previews.get(p));
                if let Some(renderer) = &mut self.renderer {
                    let w = renderer.width as f32;
                    let h = renderer.height as f32;
                    let snapshot = UiSnapshot {
                        theme: &self.theme,
                        themes: &self.themes,
                        config: &self.config,
                        tabs: &self.tabs,
                        active_tab: self.active_tab,
                        active_media: active_media_ref,
                        file_tree: &self.file_tree,
                        git_status: &self.git_status,
                        terminal_mgr: &self.terminal_mgr,
                        split_layout: &self.split_layout,
                        sidebar_view: self.sidebar_view,
                        git_panel: &self.git_panel,
                        search_panel: &self.search_panel,
                        debug_panel: &self.debug_panel,
                        lsp_panel: &self.lsp_panel,
                        plugin_panel: &self.plugin_panel,
                        toolchain_panel: &self.toolchain_panel,
                        remote_workspace: self.remote_workspace.as_ref(),
                        show_inlay_hints: self.show_inlay_hints,
                        ast_highlights: &self.ast_highlights,
                        ast_folds: &self.ast_folds,
                        palette: &self.palette,
                        focus: self.focus,
                        status_message: &self.status_message,
                        mouse_pos: self.cursor_pos,
                        selected_dir: self.selected_dir.as_deref(),
                        dragging_file: match &self.drag_mode {
                            DragMode::FileTreeDragging(p) => Some(p.as_path()),
                            _ => None,
                        },
                        drop_target_dir: self.drop_target_dir.as_deref(),
                        find_open: self.find_open,
                        replace_open: self.replace_open,
                        find_query: &self.find_query,
                        replace_query: &self.replace_query,
                        find_matches: &self.find_matches,
                        find_index: self.find_index,
                        bottom_tab: self.bottom_tab,
                        active_top_menu: self.active_top_menu,
                        context_menu: self.context_menu.as_ref(),
                        settings_open: self.settings_open,
                        settings_category: self.settings_category,
                        settings_scroll_y: self.settings_scroll_y,
                        editing_font_input: self.editing_font_input,
                        font_input_buf: &self.font_input_buf,
                        suppress_line_diag: self.suppress_line_diag,
                        diagnostics: &diags,
                        completions: &self.completions,
                        completion_selected: self.completion_selected,
                        completion_scroll: self.completion_scroll,
                        onboarding_step: self.onboarding_step,
                        anim: &self.anim,
                    };
                    let (scene, hits, m_hits, ob_hits, ide_hits) =
                        build_scene(&layout, &snapshot, w, h);
                    self.settings_hits = hits;
                    self.media_hits = m_hits;
                    self.onboarding_hits = ob_hits;
                    self.ide_hits = ide_hits;
                    match renderer.render(&scene) {
                        Ok(()) => {
                            if anim_active {
                                self.request_redraw();
                            }
                        }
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
    let workspace_root = if let Some(arg) = std::env::args().nth(1) {
        PathBuf::from(arg)
    } else {
        let cfg = RideConfig::load();
        cfg.last_workspace
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
    };

    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .build()
        .expect("Failed to create event loop");
    event_loop.set_control_flow(ControlFlow::Wait);

    let proxy = event_loop.create_proxy();
    let mut app = RideApp::new(workspace_root, proxy);
    let _ = event_loop.run_app(&mut app);
}
