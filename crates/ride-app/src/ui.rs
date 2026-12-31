use crate::anim::{AnimEngine, Easing};
use crate::ide_panels::{
    DebugPanelState, GitPanelState, LspBottomView, LspPanelState, PluginPanelState,
    SearchPanelState, ToolchainPanelState,
};
use crate::media::{classify_media, format_bytes, format_time, MediaKind, MediaPreview};
use crate::media_ui::{draw_media_preview, MediaHitRegion};
use crate::menus::{ContextMenuState, MenuItem, TopMenuKind};
use crate::onboarding::{draw_onboarding_tour, draw_welcome_hub, OnboardingHitRegion};
use crate::palette::{CommandPalette, PaletteMode};
use crate::settings_ui::{draw_settings_page, SettingsCategory, SettingsHitRegion, SettingsViewState};
use crate::sidebar_ui::draw_sidebar;
use crate::splash_ui::draw_splash_overlay;
use crate::split_pane::{PaneRect, SplitDirection, SplitLayout};
use crate::terminal::TerminalManager;
use ride_core::{
    Color, FileTree, GitStatus, LineDiffKind, RemoteWorkspace, RideConfig, SearchMatch, TextBuffer,
    Theme,
};
use ride_lsp::{CompletionItem, Diagnostic, DiagnosticSeverity};
use ride_render::{Scene, TextSpan};
use ride_syntax::{highlight_line, highlight_line_stateful, FoldRange, HighlightSpan, LexState};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusTarget {
    Editor,
    Terminal,
    Palette,
    Find,
    Replace,
    Settings,
    GitCommit,
    SearchQuery,
    SearchReplace,
    Rename,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarView {
    Explorer,
    Search,
    Git,
    Debug,
    Plugins,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BottomPanelTab {
    Terminal,
    Problems,
    Lsp,
}

#[derive(Debug, Clone)]
pub enum IdeHitAction {
    SelectSidebarView(SidebarView),
    SelectBottomTab(BottomPanelTab),
    TerminalNewTab,
    TerminalSelectTab(usize),
    TerminalCloseTab(usize),
    ToggleBreakpoint(usize),
    ToggleFold(usize, usize),
    GitStage(PathBuf),
    GitUnstage(PathBuf),
    GitDiscard(PathBuf),
    GitShowDiff(PathBuf),
    GitStageAll,
    GitFocusCommitInput,
    GitCommit,
    GitCheckoutBranch(String),
    SearchFocusQuery,
    SearchFocusReplace,
    SearchToggleRegex,
    SearchToggleCase,
    SearchToggleWholeWord,
    SearchRun,
    SearchApplyReplace,
    SearchOpenResult(PathBuf, usize, usize),
    DebugStartContinue,
    DebugStepOver,
    DebugStepInto,
    DebugStepOut,
    DebugStop,
    DebugSelectFrame(usize),
    DebugJumpBreakpoint(PathBuf, usize),
    PluginToggle(String),
    PluginReload,
    PluginRunCommand(String),
    PluginInstallRegistry(String),
    PluginUninstall(String),
    PluginPromptGit,
    PluginPromptScaffold,
    ToolchainDetect,
    ToolchainInstall(String),
    LspSelectReference(usize),
    LspSelectSymbol(usize),
    LspApplyCodeAction(usize),
}

#[derive(Debug, Clone)]
pub struct IdeHitRegion {
    pub rect: Rect,
    pub action: IdeHitAction,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Layout {
    pub scale: f32,
    pub title_bar: Rect,
    pub top_menu_rects: [Rect; 5],
    pub btn_workspace_pill: Rect,
    pub btn_close: Rect,
    pub btn_minimize: Rect,
    pub btn_maximize: Rect,
    pub btn_quick_open: Rect,
    pub activity_bar: Rect,
    pub btn_settings_activity: Rect,
    pub sidebar: Rect,
    pub sidebar_btn_new_file: Rect,
    pub sidebar_btn_new_dir: Rect,
    pub sidebar_btn_refresh: Rect,
    pub tab_bar: Rect,
    pub breadcrumb: Rect,
    pub btn_breadcrumb_find: Rect,
    pub editor: Rect,
    pub minimap: Rect,
    pub gutter_w: f32,
    pub terminal: Rect,
    pub btn_term_clear: Rect,
    pub btn_term_close: Rect,
    pub status_bar: Rect,
    pub btn_status_problems: Rect,
    pub btn_status_tab_size: Rect,
    pub font_size: f32,
    pub line_height: f32,
    pub char_width: f32,
    pub sidebar_row_h: f32,
    pub tab_width: f32,
}

impl Layout {
    #[allow(clippy::too_many_arguments)]
    pub fn compute_with_panels(
        width: f32,
        height: f32,
        scale: f32,
        config: &RideConfig,
        has_active_tab: bool,
        anim_sidebar_w: f32,
        anim_terminal_h: f32,
    ) -> Self {
        let s = scale.max(1.0);
        let title_h = 35.0 * s;
        let activity_w = 48.0 * s;
        let sidebar_w = if anim_sidebar_w > 0.5 {
            (anim_sidebar_w * s).clamp(0.0, (width * 0.45).max(168.0 * s))
        } else {
            0.0
        };
        let status_h = 22.0 * s;
        let tab_h = 35.0 * s;
        let bread_h = if has_active_tab { 22.0 * s } else { 0.0 };

        let body_y = title_h;
        let body_h = (height - title_h - status_h).max(0.0);
        let term_h = if anim_terminal_h > 0.5 {
            (anim_terminal_h * s)
                .clamp(0.0, (body_h - tab_h - bread_h - 100.0 * s).max(96.0 * s))
                .min((body_h - tab_h - bread_h).max(0.0))
        } else {
            0.0
        };

        let main_x = activity_w + sidebar_w;
        let main_w = (width - main_x).max(0.0);
        let editor_h = (body_h - tab_h - bread_h - term_h).max(0.0);
        let minimap_w = if has_active_tab && main_w > 480.0 * s {
            76.0 * s
        } else {
            0.0
        };

        let font_size = config.font_size * s;
        let line_height = (font_size * 1.40).round();
        let char_width = font_size * 0.60;

        // Global menu bar items on top-left of custom title bar
        let mut mx_cursor = 12.0 * s;
        let mut top_menu_rects = [Rect {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
        }; 5];
        for (i, kind) in TopMenuKind::ALL.iter().enumerate() {
            let w = (kind.label().len() as f32 * 8.0 + 18.0) * s;
            top_menu_rects[i] = Rect {
                x: mx_cursor,
                y: 7.0 * s,
                w,
                h: title_h - 14.0 * s,
            };
            mx_cursor += w + 2.0 * s;
        }

        // macOS-style traffic-light dots on TOP-RIGHT
        let dot_d = 16.0 * s;
        let dot_y = (title_h - dot_d) * 0.5;
        let btn_close = Rect {
            x: (width - 14.0 * s - dot_d).max(96.0 * s),
            y: dot_y,
            w: dot_d,
            h: dot_d,
        };
        let btn_maximize = Rect {
            x: (btn_close.x - 24.0 * s).max(68.0 * s),
            y: dot_y,
            w: dot_d,
            h: dot_d,
        };
        let btn_minimize = Rect {
            x: (btn_maximize.x - 24.0 * s).max(40.0 * s),
            y: dot_y,
            w: dot_d,
            h: dot_d,
        };

        let quick_w = 148.0 * s;
        let btn_quick_open = Rect {
            x: (btn_minimize.x - quick_w - 16.0 * s).max(mx_cursor + 12.0 * s),
            y: 7.0 * s,
            w: quick_w,
            h: title_h - 14.0 * s,
        };

        let ws_w = 210.0 * s;
        let btn_workspace_pill = Rect {
            x: ((width - ws_w) * 0.5).max(mx_cursor + 12.0 * s),
            y: 7.0 * s,
            w: ws_w.min((btn_quick_open.x - mx_cursor - 24.0 * s).max(0.0)),
            h: title_h - 14.0 * s,
        };

        let btn_settings_activity = Rect {
            x: 5.0 * s,
            y: (body_y + body_h - 46.0 * s).max(body_y + 250.0 * s),
            w: activity_w - 11.0 * s,
            h: 38.0 * s,
        };

        let sidebar_btn_new_file = Rect {
            x: activity_w + sidebar_w - 74.0 * s,
            y: body_y + 6.5 * s,
            w: 22.0 * s,
            h: 22.0 * s,
        };
        let sidebar_btn_new_dir = Rect {
            x: activity_w + sidebar_w - 50.0 * s,
            y: body_y + 6.5 * s,
            w: 22.0 * s,
            h: 22.0 * s,
        };
        let sidebar_btn_refresh = Rect {
            x: activity_w + sidebar_w - 26.0 * s,
            y: body_y + 6.5 * s,
            w: 22.0 * s,
            h: 22.0 * s,
        };

        let btn_breadcrumb_find = Rect {
            x: main_x + main_w - 28.0 * s,
            y: body_y + tab_h + 1.0 * s,
            w: 20.0 * s,
            h: 20.0 * s,
        };

        let term_y = body_y + tab_h + bread_h + editor_h;
        let btn_term_clear = Rect {
            x: main_x + main_w - 76.0 * s,
            y: term_y + 4.0 * s,
            w: 44.0 * s,
            h: 22.0 * s,
        };
        let btn_term_close = Rect {
            x: main_x + main_w - 28.0 * s,
            y: term_y + 4.0 * s,
            w: 22.0 * s,
            h: 22.0 * s,
        };

        let status_y = title_h + body_h;
        let btn_status_problems = Rect {
            x: 112.0 * s,
            y: status_y + 2.0 * s,
            w: 84.0 * s,
            h: status_h - 4.0 * s,
        };
        let btn_status_tab_size = Rect {
            x: (width - 110.0 * s).max(200.0 * s),
            y: status_y + 2.0 * s,
            w: 98.0 * s,
            h: status_h - 4.0 * s,
        };

        Self {
            scale: s,
            title_bar: Rect {
                x: 0.0,
                y: 0.0,
                w: width,
                h: title_h,
            },
            top_menu_rects,
            btn_workspace_pill,
            btn_close,
            btn_minimize,
            btn_maximize,
            btn_quick_open,
            activity_bar: Rect {
                x: 0.0,
                y: body_y,
                w: activity_w,
                h: body_h,
            },
            btn_settings_activity,
            sidebar: Rect {
                x: activity_w,
                y: body_y,
                w: sidebar_w,
                h: body_h,
            },
            sidebar_btn_new_file,
            sidebar_btn_new_dir,
            sidebar_btn_refresh,
            tab_bar: Rect {
                x: main_x,
                y: body_y,
                w: main_w,
                h: tab_h,
            },
            breadcrumb: Rect {
                x: main_x,
                y: body_y + tab_h,
                w: main_w,
                h: bread_h,
            },
            btn_breadcrumb_find,
            editor: Rect {
                x: main_x,
                y: body_y + tab_h + bread_h,
                w: (main_w - minimap_w).max(0.0),
                h: editor_h,
            },
            minimap: Rect {
                x: main_x + (main_w - minimap_w).max(0.0),
                y: body_y + tab_h + bread_h,
                w: minimap_w,
                h: editor_h,
            },
            gutter_w: if config.line_numbers {
                64.0 * s
            } else {
                22.0 * s
            },
            terminal: Rect {
                x: main_x,
                y: term_y,
                w: main_w,
                h: term_h,
            },
            btn_term_clear,
            btn_term_close,
            status_bar: Rect {
                x: 0.0,
                y: status_y,
                w: width,
                h: status_h,
            },
            btn_status_problems,
            btn_status_tab_size,
            font_size,
            line_height,
            char_width,
            sidebar_row_h: 22.0 * s,
            tab_width: 152.0 * s,
        }
    }

    pub fn new_tab_btn_rect(&self, tab_count: usize) -> Rect {
        let s = self.scale;
        let max_tabs = ((self.tab_bar.w - 40.0 * s) / self.tab_width).floor().max(0.0) as usize;
        let shown = tab_count.min(max_tabs);
        Rect {
            x: self.tab_bar.x + shown as f32 * self.tab_width + 6.0 * s,
            y: self.tab_bar.y + 7.0 * s,
            w: 24.0 * s,
            h: 24.0 * s,
        }
    }

    pub fn terminal_grid_size(&self) -> (u16, u16) {
        let s = self.scale;
        let term_header_h = 54.0 * s;
        let term_font = 12.5 * s;
        let term_lh = (term_font * 1.4).round();
        let term_cw = term_font * 0.615;
        let body_h = (self.terminal.h - term_header_h - 14.0 * s).max(term_lh);
        let body_w = (self.terminal.w - 32.0 * s).max(term_cw * 10.0);
        let rows = (body_h / term_lh).floor().max(2.0) as u16;
        let cols = (body_w / term_cw).floor().max(10.0) as u16;
        (rows, cols)
    }

    pub fn sidebar_resize_hit(&self, x: f32, y: f32) -> bool {
        self.sidebar.w > 1.0
            && y >= self.sidebar.y
            && y <= self.sidebar.y + self.sidebar.h
            && (x - (self.sidebar.x + self.sidebar.w)).abs() <= 5.0 * self.scale
    }

    pub fn terminal_resize_hit(&self, x: f32, y: f32) -> bool {
        self.terminal.h > 1.0
            && x >= self.terminal.x
            && x <= self.terminal.x + self.terminal.w
            && (y - self.terminal.y).abs() <= 5.0 * self.scale
    }

    pub fn palette_metrics(&self, width: f32, visible_rows: usize) -> (Rect, f32, f32) {
        let s = self.scale;
        let pw = (580.0 * s).min(width - 40.0 * s);
        let row_h = 30.0 * s;
        let input_h = 42.0 * s;
        let ph = input_h + 12.0 * s + (visible_rows.max(1) as f32 * row_h) + 8.0 * s;
        let px = (width - pw) * 0.5;
        let py = self.title_bar.h + 26.0 * s;
        (
            Rect {
                x: px,
                y: py,
                w: pw,
                h: ph,
            },
            input_h,
            row_h,
        )
    }

    pub fn settings_page_rect(&self) -> Rect {
        Rect {
            x: self.tab_bar.x,
            y: self.tab_bar.y,
            w: self.tab_bar.w,
            h: self.tab_bar.h + self.breadcrumb.h + self.editor.h,
        }
    }

    pub fn bottom_tab_rects(&self) -> (Rect, Rect, Rect) {
        let s = self.scale;
        let tm = self.terminal;
        let h = 28.0 * s;
        let term_tab = Rect {
            x: tm.x + 8.0 * s,
            y: tm.y + 1.5 * s,
            w: 110.0 * s,
            h,
        };
        let prob_tab = Rect {
            x: tm.x + 124.0 * s,
            y: tm.y + 1.5 * s,
            w: 124.0 * s,
            h,
        };
        let lsp_tab = Rect {
            x: tm.x + 254.0 * s,
            y: tm.y + 1.5 * s,
            w: 128.0 * s,
            h,
        };
        (term_tab, prob_tab, lsp_tab)
    }

    pub fn find_bar_rects(&self, replace_open: bool) -> (Rect, Rect, Rect, Rect, Rect) {
        let s = self.scale;
        let ed = self.editor;
        let fw = (360.0 * s).min(ed.w - 24.0 * s);
        let fh = if replace_open { 74.0 * s } else { 36.0 * s };
        let fx = ed.x + ed.w - fw - 16.0 * s;
        let fy = ed.y + 10.0 * s;
        let box_rect = Rect {
            x: fx,
            y: fy,
            w: fw,
            h: fh,
        };
        let find_input = Rect {
            x: fx + 8.0 * s,
            y: fy + 5.0 * s,
            w: fw - 70.0 * s,
            h: 26.0 * s,
        };
        let replace_input = Rect {
            x: fx + 8.0 * s,
            y: fy + 40.0 * s,
            w: fw - 134.0 * s,
            h: 26.0 * s,
        };
        let btn_replace = Rect {
            x: fx + fw - 120.0 * s,
            y: fy + 40.0 * s,
            w: 64.0 * s,
            h: 26.0 * s,
        };
        let btn_replace_all = Rect {
            x: fx + fw - 52.0 * s,
            y: fy + 40.0 * s,
            w: 44.0 * s,
            h: 26.0 * s,
        };
        (box_rect, find_input, replace_input, btn_replace, btn_replace_all)
    }

    pub fn dropdown_rect(&self, kind: TopMenuKind, item_count: usize) -> (Rect, f32) {
        let s = self.scale;
        let idx = TopMenuKind::ALL
            .iter()
            .position(|k| *k == kind)
            .unwrap_or(0);
        let anchor = self.top_menu_rects[idx];
        let row_h = 28.0 * s;
        let w = 248.0 * s;
        let h = item_count as f32 * row_h + 12.0 * s;
        (
            Rect {
                x: anchor.x,
                y: self.title_bar.h + 2.0 * s,
                w,
                h,
            },
            row_h,
        )
    }

    pub fn context_menu_rect(
        &self,
        ctx: &ContextMenuState,
        width: f32,
        height: f32,
    ) -> (Rect, f32) {
        let s = self.scale;
        let row_h = 28.0 * s;
        let w = 236.0 * s;
        let h = ctx.items.len() as f32 * row_h + 12.0 * s;
        let x = ctx.x.min((width - w - 8.0 * s).max(4.0));
        let y = ctx.y.min((height - h - 8.0 * s).max(self.title_bar.h + 4.0));
        (Rect { x, y, w, h }, row_h)
    }

    pub fn completion_rect(
        &self,
        buf: &TextBuffer,
        item_count: usize,
        width: f32,
        height: f32,
    ) -> (Rect, f32) {
        let s = self.scale;
        let row_h = 25.0 * s;
        let w = 310.0 * s;
        let h = (item_count.min(10) as f32 * row_h + 28.0 * s).max(row_h + 24.0 * s);
        let code_x = self.editor.x + self.gutter_w + 16.0 * s;
        let cx = code_x + buf.cursor.col as f32 * self.char_width;
        let cy = self.editor.y + 4.0 * s + (buf.cursor.line as f32 * self.line_height)
            - buf.scroll_y
            + self.line_height
            + 2.0 * s;
        let x = cx.min((width - w - 12.0 * s).max(self.editor.x));
        let y = if cy + h > height - self.status_bar.h {
            (cy - self.line_height - h - 4.0 * s).max(self.editor.y)
        } else {
            cy
        };
        (Rect { x, y, w, h }, row_h)
    }
}

pub struct UiSnapshot<'a> {
    pub theme: &'a Theme,
    pub themes: &'a [(String, Option<std::path::PathBuf>, Theme)],
    pub config: &'a RideConfig,
    pub tabs: &'a [TextBuffer],
    pub active_tab: usize,
    pub active_media: Option<&'a MediaPreview>,
    pub file_tree: &'a FileTree,
    pub git_status: &'a GitStatus,
    pub terminal_mgr: &'a TerminalManager,
    pub split_layout: &'a SplitLayout,
    pub sidebar_view: SidebarView,
    pub git_panel: &'a GitPanelState,
    pub search_panel: &'a SearchPanelState,
    pub debug_panel: &'a DebugPanelState,
    pub lsp_panel: &'a LspPanelState,
    pub plugin_panel: &'a PluginPanelState,
    pub toolchain_panel: &'a ToolchainPanelState,
    pub remote_workspace: Option<&'a RemoteWorkspace>,
    pub show_inlay_hints: bool,
    pub ast_highlights: &'a HashMap<usize, Vec<Vec<HighlightSpan>>>,
    pub ast_folds: &'a HashMap<usize, Vec<FoldRange>>,
    pub palette: &'a CommandPalette,
    pub focus: FocusTarget,
    pub status_message: &'a str,
    pub mouse_pos: (f32, f32),
    pub selected_dir: Option<&'a Path>,
    pub dragging_file: Option<&'a Path>,
    pub drop_target_dir: Option<&'a Path>,
    pub find_open: bool,
    pub replace_open: bool,
    pub find_query: &'a str,
    pub replace_query: &'a str,
    pub find_matches: &'a [SearchMatch],
    pub find_index: usize,
    pub bottom_tab: BottomPanelTab,
    pub active_top_menu: Option<TopMenuKind>,
    pub context_menu: Option<&'a ContextMenuState>,
    pub settings_open: bool,
    pub settings_category: SettingsCategory,
    pub settings_scroll_y: f32,
    pub editing_font_input: bool,
    pub font_input_buf: &'a str,
    pub suppress_line_diag: Option<usize>,
    pub diagnostics: &'a [Diagnostic],
    pub completions: &'a [CompletionItem],
    pub completion_selected: usize,
    pub completion_scroll: usize,
    pub onboarding_step: Option<usize>,
    #[allow(dead_code)]
    pub anim: &'a AnimEngine,
}

pub fn build_scene(
    layout: &Layout,
    ui: &UiSnapshot<'_>,
    width: f32,
    height: f32,
) -> (
    Scene,
    Vec<SettingsHitRegion>,
    Vec<MediaHitRegion>,
    Vec<OnboardingHitRegion>,
    Vec<IdeHitRegion>,
) {
    let mut settings_hits = Vec::new();
    let mut media_hits = Vec::new();
    let mut onboarding_hits = Vec::new();
    let mut ide_hits = Vec::new();
    let t = &ui.theme.ui;
    let s = layout.scale;
    let (mx, my) = ui.mouse_pos;
    let mut scene = Scene::new(t.bg_editor);

    // -------------------------------------------------------------------------
    // 1. Custom Title Bar: Global Menu (left) + R.IDE (center) + Search + macOS Dots (right)
    // -------------------------------------------------------------------------
    let tb_top = layout.title_bar;
    scene.rect(tb_top.x, tb_top.y, tb_top.w, tb_top.h, t.bg_title_bar);
    scene.rect(tb_top.x, tb_top.y + tb_top.h - 1.0, tb_top.w, 1.0, t.border);

    for (i, kind) in TopMenuKind::ALL.iter().enumerate() {
        let r = layout.top_menu_rects[i];
        let is_open = ui.active_top_menu == Some(*kind);
        let is_hover = r.contains(mx, my);
        if is_open || is_hover {
            scene.rounded_rect(
                r.x,
                r.y,
                r.w,
                r.h,
                5.0 * s,
                if is_open { t.bg_tab_active } else { t.bg_hover },
                if is_open { 1.0 * s } else { 0.0 },
                t.border,
            );
        }
        scene.ui_text(
            r.x + 9.0 * s,
            r.y + 2.5 * s,
            r.w - 10.0 * s,
            r.h,
            12.5 * s,
            kind.label(),
            if is_open || is_hover {
                t.text_primary
            } else {
                t.text_secondary
            },
            false,
        );
    }

    // Centered clickable workspace pill: R.Ide/ · WORKSPACE
    let wp = layout.btn_workspace_pill;
    if wp.w >= 96.0 * s {
        let wp_hover = wp.contains(mx, my);
        if wp_hover {
            scene.rounded_rect(wp.x, wp.y, wp.w, wp.h, 6.0 * s, t.bg_hover, 1.0 * s, t.border);
        }
        let ws_name = ui.file_tree.root_name();
        let label_len = (6 + 5 + ws_name.chars().count()) as f32 * 7.6 * s;
        let tx = wp.x + ((wp.w - label_len) * 0.5).max(8.0 * s);
        scene.rich_text(
            tx,
            wp.y + 4.5 * s,
            (wp.w - 14.0 * s).max(40.0),
            20.0 * s,
            12.5 * s,
            18.0 * s,
            vec![
                TextSpan {
                    text: "R.Ide/".to_string(),
                    color: t.accent,
                    bold: true,
                },
                TextSpan {
                    text: format!("  ·  {ws_name}"),
                    color: if wp_hover { t.text_primary } else { t.text_secondary },
                    bold: false,
                },
            ],
        );
    }

    // Compact Search Ctrl+P pill (left of macOS dots)
    let qo = layout.btn_quick_open;
    let qo_hover = qo.contains(mx, my);
    scene.rounded_rect(
        qo.x,
        qo.y,
        qo.w,
        qo.h,
        6.0 * s,
        if qo_hover { t.bg_hover } else { t.bg_editor },
        1.0 * s,
        if qo_hover { t.border_focus } else { t.border },
    );
    scene.text(
        qo.x + 10.0 * s,
        qo.y + 4.5 * s,
        qo.w - 14.0 * s,
        qo.h,
        11.0 * s,
        "\u{ea6d} Search  Ctrl+P",
        if qo_hover { t.text_primary } else { t.text_muted },
        false,
    );

    // macOS traffic-light dots on TOP-RIGHT
    let dots_hovered = mx >= layout.btn_minimize.x - 6.0 * s
        && mx <= layout.btn_close.x + layout.btn_close.w + 6.0 * s
        && my >= 4.0 * s
        && my <= tb_top.h - 4.0 * s;
    draw_mac_dot(
        &mut scene,
        layout.btn_minimize,
        Color::rgba(255, 189, 46, 255),
        Color::rgba(255, 207, 94, 255),
        dots_hovered,
        layout.btn_minimize.contains(mx, my),
        "−",
        s,
    );
    draw_mac_dot(
        &mut scene,
        layout.btn_maximize,
        Color::rgba(39, 201, 63, 255),
        Color::rgba(74, 222, 102, 255),
        dots_hovered,
        layout.btn_maximize.contains(mx, my),
        "+",
        s,
    );
    draw_mac_dot(
        &mut scene,
        layout.btn_close,
        Color::rgba(255, 95, 86, 255),
        Color::rgba(255, 122, 114, 255),
        dots_hovered,
        layout.btn_close.contains(mx, my),
        "×",
        s,
    );

    // -------------------------------------------------------------------------
    // 2. Activity Bar (Monochrome Line Icons + Bottom Settings Gear)
    // -------------------------------------------------------------------------
    let ab = layout.activity_bar;
    scene.rect(ab.x, ab.y, ab.w, ab.h, t.bg_activity_bar);
    scene.rect(ab.x + ab.w - 1.0, ab.y, 1.0, ab.h, t.border);

    let act_items = [
        (ab.y + 6.0 * s, "\u{eae9}", SidebarView::Explorer),
        (ab.y + 54.0 * s, "\u{ea6d}", SidebarView::Search),
        (ab.y + 102.0 * s, "\u{e725}", SidebarView::Git),
        (ab.y + 150.0 * s, "\u{ead8}", SidebarView::Debug),
        (ab.y + 198.0 * s, "\u{ea6c}", SidebarView::Plugins),
    ];
    for (iy, icon, view) in act_items {
        let btn = Rect {
            x: ab.x,
            y: iy,
            w: ab.w - 1.0,
            h: 44.0 * s,
        };
        let active = ui.config.show_sidebar && ui.sidebar_view == view;
        let hovered = btn.contains(mx, my);
        ide_hits.push(IdeHitRegion {
            rect: btn,
            action: IdeHitAction::SelectSidebarView(view),
        });
        if active {
            scene.rect(ab.x, iy + 2.0 * s, 2.0 * s, 40.0 * s, t.accent);
        }
        scene.text(
            ab.x + 12.5 * s,
            iy + 10.0 * s,
            28.0 * s,
            28.0 * s,
            21.0 * s,
            icon,
            if active {
                Color::rgba(255, 255, 255, 255)
            } else if hovered {
                t.text_primary
            } else {
                Color::rgba(133, 133, 133, 255)
            },
            false,
        );
    }

    // Bottom Settings Gear icon
    let sg = layout.btn_settings_activity;
    let sg_hover = sg.contains(mx, my);
    if ui.settings_open {
        scene.rect(ab.x, sg.y + 2.0 * s, 2.0 * s, sg.h - 4.0 * s, t.accent);
    }
    scene.text(
        ab.x + 12.5 * s,
        sg.y + 8.0 * s,
        28.0 * s,
        28.0 * s,
        21.0 * s,
        "\u{e615}",
        if ui.settings_open {
            Color::rgba(255, 255, 255, 255)
        } else if sg_hover {
            t.text_primary
        } else {
            Color::rgba(133, 133, 133, 255)
        },
        false,
    );

    // -------------------------------------------------------------------------
    // 3. Sidebar (delegated to sidebar_ui.rs)
    // -------------------------------------------------------------------------
    if ui.config.show_sidebar && layout.sidebar.w > 1.0 {
        draw_sidebar(&mut scene, layout, ui, mx, my, &mut ide_hits);
    }

    // -------------------------------------------------------------------------
    // 4 & 5. Either Full-Page Settings View OR Tab Bar + Breadcrumb + Code Editor
    // -------------------------------------------------------------------------
    if ui.settings_open {
        let page = layout.settings_page_rect();
        settings_hits = draw_settings_page(
            &mut scene,
            page,
            s,
            &SettingsViewState {
                category: ui.settings_category,
                scroll_y: ui.settings_scroll_y,
                editing_font_input: ui.editing_font_input,
                font_input_buf: ui.font_input_buf,
                config: ui.config,
                theme: ui.theme,
                themes: ui.themes,
                mouse_pos: ui.mouse_pos,
                anim: ui.anim,
            },
        );
    } else {
    // -------------------------------------------------------------------------
    // 4. Seamless Modern Tab Bar + "+" New Tab Button + Breadcrumb
    // -------------------------------------------------------------------------
    let tb = layout.tab_bar;
    scene.rect(tb.x, tb.y, tb.w, tb.h, t.bg_tab_bar);
    scene.rect(tb.x, tb.y + tb.h - 1.0, tb.w, 1.0, t.border);

    let mut tx = tb.x;
    for (idx, buf) in ui.tabs.iter().enumerate() {
        let tw = layout.tab_width;
        if tx + tw > tb.x + tb.w - 36.0 * s {
            break;
        }
        let tab_rect = Rect {
            x: tx,
            y: tb.y,
            w: tw,
            h: tb.h,
        };
        let is_active = idx == ui.active_tab;
        let is_hovered = tab_rect.contains(mx, my);

        if is_active {
            // Seamlessly merges with the editor surface below (covers bottom border!)
            scene.rect(tx, tb.y, tw, tb.h, t.bg_editor);
        } else if is_hovered {
            scene.rect(tx, tb.y, tw, tb.h - 1.0, t.bg_hover);
        }
        scene.rect(tx + tw - 1.0, tb.y, 1.0, tb.h - if is_active { 0.0 } else { 1.0 }, t.border);

        let icon = buf
            .path
            .as_deref()
            .map(|p| monochrome_file_icon(p, false, false))
            .unwrap_or("\u{f15c}");
        let icon_color = buf
            .path
            .as_deref()
            .map(|p| file_icon_color(p, &ui.theme.syntax, t))
            .unwrap_or(t.text_muted);
        let dirty_mark = if buf.dirty { "● " } else { "" };

        scene.text(
            tx + 10.0 * s,
            tb.y + 9.0 * s,
            18.0 * s,
            20.0 * s,
            13.0 * s,
            icon,
            if is_active || is_hovered { icon_color } else { icon_color.with_alpha_f32(0.75) },
            false,
        );
        scene.ui_text(
            tx + 29.0 * s,
            tb.y + 9.0 * s,
            tw - 54.0 * s,
            20.0 * s,
            12.5 * s,
            format!("{dirty_mark}{}", buf.title()),
            if is_active { t.text_primary } else { t.text_secondary },
            false,
        );

        let close_rect = Rect {
            x: tx + tw - 24.0 * s,
            y: tb.y + 7.5 * s,
            w: 20.0 * s,
            h: 20.0 * s,
        };
        let close_hover = close_rect.contains(mx, my);
        if is_active || is_hovered {
            if close_hover {
                scene.rounded_rect(
                    close_rect.x,
                    close_rect.y,
                    close_rect.w,
                    close_rect.h,
                    4.0 * s,
                    t.bg_hover,
                    0.0,
                    t.border,
                );
            }
            scene.text(
                close_rect.x + 5.0 * s,
                close_rect.y + 1.0 * s,
                16.0 * s,
                18.0 * s,
                13.0 * s,
                "×",
                if close_hover {
                    t.text_primary
                } else if is_active {
                    t.text_secondary
                } else {
                    t.text_muted
                },
                false,
            );
        }
        tx += tw;
    }

    // Smoothly sliding active tab top indicator
    if !ui.tabs.is_empty() {
        let ind_x = ui.anim.tab_ind_x.value().max(tb.x);
        let ind_w = ui.anim.tab_ind_w.value().min((tb.x + tb.w - 36.0 * s - ind_x).max(0.0));
        if ind_w > 2.0 {
            scene.rect(ind_x, tb.y, ind_w, 1.5 * s, t.accent);
        }
    }

    // "+" New Tab Button right after the last tab
    let nt = layout.new_tab_btn_rect(ui.tabs.len());
    if nt.x + nt.w < tb.x + tb.w - 4.0 * s {
        let nt_h = nt.contains(mx, my);
        if nt_h {
            scene.rounded_rect(nt.x, nt.y, nt.w, nt.h, 5.0 * s, t.bg_hover, 0.0, t.border);
        }
        scene.text(
            nt.x + 6.5 * s,
            nt.y + 2.0 * s,
            nt.w,
            nt.h,
            15.0 * s,
            "+",
            if nt_h { t.text_primary } else { t.text_muted },
            false,
        );
    }

    if layout.breadcrumb.h > 1.0 {
        let bc = layout.breadcrumb;
        scene.rect(bc.x, bc.y, bc.w, bc.h, t.bg_editor);
        scene.rect(
            bc.x,
            bc.y + bc.h - 1.0,
            bc.w,
            1.0,
            Color::rgba(t.border.r, t.border.g, t.border.b, 100),
        );
        if let Some(buf) = ui.tabs.get(ui.active_tab) {
            let rel = buf
                .path
                .as_ref()
                .and_then(|p| p.strip_prefix(&ui.file_tree.root).ok())
                .map(|p| {
                    p.components()
                        .map(|c| c.as_os_str().to_string_lossy().to_string())
                        .collect::<Vec<_>>()
                        .join("  ›  ")
                })
                .unwrap_or_else(|| buf.title());
            scene.ui_text(
                bc.x + 12.0 * s,
                bc.y + 3.0 * s,
                bc.w - 56.0 * s,
                bc.h,
                11.5 * s,
                format!("{}  ›  {rel}", ui.file_tree.root_name()),
                t.text_muted,
                false,
            );
        }
        let bf = layout.btn_breadcrumb_find;
        let bf_h = bf.contains(mx, my);
        if bf_h {
            scene.rounded_rect(bf.x, bf.y, bf.w, bf.h, 4.0 * s, t.bg_hover, 0.0, t.border);
        }
        scene.text(
            bf.x + 4.5 * s,
            bf.y + 2.5 * s,
            bf.w,
            bf.h,
            12.0 * s,
            "\u{ea6d}",
            if bf_h { t.text_primary } else { t.text_muted },
            false,
        );
    }

    // -------------------------------------------------------------------------
    // 5. Media Preview OR Code Editor (+ Diagnostics + Autocomplete + Find Bar)
    // -------------------------------------------------------------------------
    let ed = layout.editor;
    if let Some(media) = ui.active_media {
        let full_area = Rect {
            x: ed.x,
            y: ed.y,
            w: ed.w + layout.minimap.w,
            h: ed.h,
        };
        media_hits = draw_media_preview(&mut scene, full_area, media, ui.theme, ui.mouse_pos, s);
    } else {
    scene.rect(ed.x, ed.y, ed.w, ed.h, t.bg_editor);

    if !ui.tabs.is_empty() {
        let pane_rects = ui
            .split_layout
            .compute_rects(PaneRect::new(ed.x, ed.y, ed.w, ed.h));
        let is_split = ui.split_layout.is_split();
        let active_pane_idx = ui.split_layout.active_pane_index();

        for (pane_idx, p_rect) in &pane_rects {
            let pane_ed = Rect {
                x: p_rect.x,
                y: p_rect.y,
                w: p_rect.w,
                h: p_rect.h,
            };
            let is_active_pane = *pane_idx == active_pane_idx;
            let tab_idx = if is_split {
                ui.split_layout
                    .panes()
                    .get(*pane_idx)
                    .map(|p| p.active_tab.min(ui.tabs.len().saturating_sub(1)))
                    .unwrap_or(ui.active_tab)
            } else {
                ui.active_tab
            };
            let Some(buf) = ui.tabs.get(tab_idx) else {
                continue;
            };

            if is_split {
                scene.rect(pane_ed.x, pane_ed.y, pane_ed.w, pane_ed.h, t.bg_editor);
                if is_active_pane {
                    scene.rect(pane_ed.x, pane_ed.y, pane_ed.w, 2.0 * s, t.accent);
                }
            }

            let code_x = pane_ed.x + layout.gutter_w + 12.0 * s;
            let code_w = (pane_ed.w - layout.gutter_w - 24.0 * s).max(10.0);
            let pad_top = 4.0 * s;
            let h_offset_cols = (buf.scroll_x / layout.char_width).floor().max(0.0) as usize;
            let h_shift_px = h_offset_cols as f32 * layout.char_width;

            let vis_lines = buf.visible_lines();
            let first_vis_row = (buf.scroll_y / layout.line_height).floor().max(0.0) as usize;
            let visible_count = (pane_ed.h / layout.line_height).ceil() as usize + 2;
            let last_vis_row = (first_vis_row + visible_count).min(vis_lines.len());
            let selection = buf.selection_range();
            let matching_brackets = buf.matching_bracket();
            let guide_color = Color::rgba(72, 74, 86, 75);
            let active_guide_color = Color::rgba(130, 134, 150, 145);
            let tab_w = ui.config.tab_size.max(2);
            let leading_visual_indent = |line_s: &str| -> usize {
                let mut vis = 0usize;
                for ch in line_s.chars() {
                    if ch == ' ' {
                        vis += 1;
                    } else if ch == '\t' {
                        vis += tab_w - (vis % tab_w);
                    } else {
                        break;
                    }
                }
                vis
            };
            let active_indent_level = leading_visual_indent(&buf.line_text(buf.cursor.line)) / tab_w;

            let is_large_file = buf.is_large_file();
            let ast_doc_highlights = if is_large_file {
                None
            } else {
                ui.ast_highlights.get(&tab_idx)
            };
            let fold_ranges = if is_large_file {
                &[][..]
            } else {
                ui.ast_folds.get(&tab_idx).map(Vec::as_slice).unwrap_or(&[])
            };
            let bp_lines: Vec<usize> = buf
                .path
                .as_deref()
                .map(|p| ui.debug_panel.breakpoints_in_file(p))
                .unwrap_or_default();
            let git_diffs = buf
                .path
                .as_deref()
                .and_then(|p| ui.git_panel.gutter_diffs.get(p));
            let inlay_hints = if ui.show_inlay_hints {
                buf.path
                    .as_deref()
                    .map(|p| ui.lsp_panel.inlay_hints_for(p))
                    .unwrap_or(&[])
            } else {
                &[]
            };

            // Precompute multiline lexer state only when AST highlights are unavailable and not in Large File Mode
            let mut lex_state = LexState::Normal;
            if !is_large_file && ast_doc_highlights.is_none() {
                let first_line = vis_lines.get(first_vis_row).copied().unwrap_or(0);
                let scan_from = first_line.saturating_sub(400);
                for pre_idx in scan_from..first_line {
                    let pre_line = buf.line_text(pre_idx);
                    let (_, next_st) = highlight_line_stateful(&pre_line, buf.language, lex_state);
                    lex_state = next_st;
                }
            }

            // Subtle neutral gray vertical column ruler at column 100
            let ruler_x = code_x + 100.0 * layout.char_width - h_shift_px;
            if ruler_x >= code_x && ruler_x < pane_ed.x + pane_ed.w - 14.0 * s {
                scene.rect(
                    ruler_x,
                    pane_ed.y,
                    1.0,
                    pane_ed.h,
                    Color::rgba(65, 67, 78, 55),
                );
            }

            // Smoothly gliding active line highlight
            if is_active_pane && !is_split {
                let active_y = ui.anim.active_line_y.value();
                if active_y + layout.line_height > pane_ed.y && active_y < pane_ed.y + pane_ed.h {
                    let line_top = active_y.max(pane_ed.y);
                    let line_bot = (active_y + layout.line_height).min(pane_ed.y + pane_ed.h);
                    let line_h = (line_bot - line_top).max(0.0);
                    if line_h > 0.5 {
                        let focus_mul = if ui.focus == FocusTarget::Editor { 1.0 } else { 0.45 };
                        scene.rect(
                            pane_ed.x,
                            line_top,
                            pane_ed.w,
                            line_h,
                            t.bg_active_line.with_alpha_f32(focus_mul),
                        );
                    }
                }
            }

            let mut last_lexed_line = vis_lines.get(first_vis_row).copied().unwrap_or(0);
            for (vis_row, &line_idx) in vis_lines
                .iter()
                .enumerate()
                .skip(first_vis_row)
                .take(last_vis_row.saturating_sub(first_vis_row))
            {
                let y = pane_ed.y + pad_top + (vis_row as f32 * layout.line_height) - buf.scroll_y;
                if y + layout.line_height < pane_ed.y || y > pane_ed.y + pane_ed.h {
                    continue;
                }

                // Advance fallback lexer across skipped folded lines if needed
                if !is_large_file && ast_doc_highlights.is_none() && line_idx > last_lexed_line {
                    for skip_l in last_lexed_line..line_idx {
                        let s_txt = buf.line_text(skip_l);
                        let (_, next_st) = highlight_line_stateful(&s_txt, buf.language, lex_state);
                        lex_state = next_st;
                    }
                }
                last_lexed_line = line_idx + 1;

                let is_cur_line = line_idx == buf.cursor.line;
                if is_cur_line && is_split {
                    let focus_mul = if is_active_pane && ui.focus == FocusTarget::Editor {
                        1.0
                    } else {
                        0.4
                    };
                    scene.rect(
                        pane_ed.x,
                        y,
                        pane_ed.w,
                        layout.line_height,
                        t.bg_active_line.with_alpha_f32(focus_mul),
                    );
                }

                // Matching bracket pair subtle box highlight
                if let Some((b1, b2)) = matching_brackets {
                    for bp in [b1, b2] {
                        if bp.line == line_idx {
                            let b_vis = buf.visual_col(line_idx, bp.col, tab_w);
                            if b_vis >= h_offset_cols {
                                let bx = code_x + (b_vis - h_offset_cols) as f32 * layout.char_width;
                                if bx < code_x + code_w {
                                    scene.rounded_rect(
                                        bx - 1.0,
                                        y + 1.0,
                                        layout.char_width + 2.0,
                                        layout.line_height - 2.0,
                                        2.0 * s,
                                        Color::rgba(92, 200, 255, 36),
                                        1.0,
                                        Color::rgba(92, 200, 255, 130),
                                    );
                                }
                            }
                        }
                    }
                }

                // Primary selection highlight
                if let Some((start, end)) = selection {
                    if line_idx >= start.line && line_idx <= end.line {
                        let line_chars = buf.line_len_chars(line_idx);
                        let sel_start_c = if line_idx == start.line { start.col } else { 0 };
                        let sel_end_c = if line_idx == end.line {
                            end.col
                        } else {
                            line_chars
                        };
                        let sel_start = buf.visual_col(line_idx, sel_start_c, tab_w);
                        let sel_end = buf.visual_col(line_idx, sel_end_c, tab_w)
                            + usize::from(line_idx != end.line);
                        if sel_end > sel_start && sel_end > h_offset_cols {
                            let vis_start = sel_start.saturating_sub(h_offset_cols);
                            let vis_end = sel_end.saturating_sub(h_offset_cols);
                            let sx = code_x + vis_start as f32 * layout.char_width;
                            let sw = (vis_end - vis_start) as f32 * layout.char_width;
                            scene.rounded_rect(
                                sx,
                                y,
                                sw.min(code_w - (sx - code_x)).max(0.0),
                                layout.line_height,
                                2.5 * s,
                                t.bg_selection,
                                0.0,
                                t.bg_selection,
                            );
                        }
                    }
                }

                // Secondary selections (multi-cursor)
                for (sc, sa) in &buf.secondary_cursors {
                    if let Some(anchor) = sa {
                        let (s0, s1) = if (sc.line, sc.col) <= (anchor.line, anchor.col) {
                            (*sc, *anchor)
                        } else {
                            (*anchor, *sc)
                        };
                        if line_idx >= s0.line && line_idx <= s1.line {
                            let line_chars = buf.line_len_chars(line_idx);
                            let c0 = if line_idx == s0.line { s0.col } else { 0 };
                            let c1 = if line_idx == s1.line { s1.col } else { line_chars };
                            let v0 = buf.visual_col(line_idx, c0, tab_w);
                            let v1 = buf.visual_col(line_idx, c1, tab_w)
                                + usize::from(line_idx != s1.line);
                            if v1 > v0 && v1 > h_offset_cols {
                                let sx = code_x
                                    + v0.saturating_sub(h_offset_cols) as f32 * layout.char_width;
                                let sw = (v1.saturating_sub(h_offset_cols)
                                    - v0.saturating_sub(h_offset_cols))
                                    as f32
                                    * layout.char_width;
                                scene.rounded_rect(
                                    sx,
                                    y,
                                    sw.min((code_w - (sx - code_x)).max(0.0)),
                                    layout.line_height,
                                    2.5 * s,
                                    t.bg_selection,
                                    0.0,
                                    t.bg_selection,
                                );
                            }
                        }
                    }
                }

                // Find-in-file highlights
                if is_active_pane && ui.find_open && !ui.find_matches.is_empty() {
                    for (mi, m) in ui.find_matches.iter().enumerate() {
                        if m.line == line_idx {
                            let m_start = buf.visual_col(line_idx, m.start_col, tab_w);
                            let m_end = buf.visual_col(line_idx, m.end_col, tab_w).max(m_start + 1);
                            if m_end > h_offset_cols {
                                let vis_start = m_start.saturating_sub(h_offset_cols);
                                let vis_end = m_end.saturating_sub(h_offset_cols);
                                let fx = code_x + vis_start as f32 * layout.char_width;
                                let fw = (vis_end - vis_start) as f32 * layout.char_width;
                                let bg = if mi == ui.find_index {
                                    Color::rgba(t.accent.r, t.accent.g, t.accent.b, 120)
                                } else {
                                    Color::rgba(255, 209, 102, 58)
                                };
                                scene.rounded_rect(
                                    fx,
                                    y + 1.0,
                                    fw.min((code_w - (fx - code_x)).max(0.0)),
                                    layout.line_height - 2.0,
                                    2.0 * s,
                                    bg,
                                    0.0,
                                    t.accent,
                                );
                            }
                        }
                    }
                }

                // LSP Diagnostic underlines & gutter marker
                if is_active_pane && ui.config.lsp_enabled && ui.suppress_line_diag != Some(line_idx) {
                    for diag in ui.diagnostics.iter().filter(|d| d.line == line_idx) {
                        let d_color = match diag.severity {
                            DiagnosticSeverity::Error => t.status_error,
                            DiagnosticSeverity::Warning => t.status_warn,
                            DiagnosticSeverity::Info => t.border_focus,
                        };
                        let d_start = buf.visual_col(line_idx, diag.start_col, tab_w);
                        let d_end = buf.visual_col(line_idx, diag.end_col, tab_w).max(d_start + 1);
                        if d_end > h_offset_cols {
                            let vis_start = d_start.saturating_sub(h_offset_cols);
                            let vis_end = d_end.saturating_sub(h_offset_cols).max(vis_start + 1);
                            let dx = code_x + vis_start as f32 * layout.char_width;
                            let dw = ((vis_end - vis_start) as f32 * layout.char_width)
                                .min((code_w - (dx - code_x)).max(0.0));
                            let wave_h = (4.0 * s).max(3.5);
                            let wave_y = y + layout.line_height - wave_h;
                            match diag.severity {
                                DiagnosticSeverity::Error | DiagnosticSeverity::Warning => {
                                    scene.squiggle_underline(
                                        dx,
                                        wave_y,
                                        dw,
                                        wave_h,
                                        (6.0 * s).max(5.0),
                                        (1.35 * s).max(1.1),
                                        d_color,
                                    );
                                }
                                DiagnosticSeverity::Info => {
                                    scene.dotted_underline(
                                        dx,
                                        wave_y,
                                        dw,
                                        wave_h,
                                        (4.5 * s).max(4.0),
                                        (1.0 * s).max(0.9),
                                        d_color,
                                    );
                                }
                            }
                        }
                        scene.rounded_rect(
                            pane_ed.x + 5.0 * s,
                            y + layout.line_height * 0.5 - 3.0 * s,
                            6.0 * s,
                            6.0 * s,
                            3.0 * s,
                            d_color,
                            0.0,
                            d_color,
                        );
                    }
                }

                // Gutter: Breakpoint dot + click hit region
                let bp_rect = Rect {
                    x: pane_ed.x,
                    y,
                    w: 16.0 * s,
                    h: layout.line_height,
                };
                if is_active_pane {
                    ide_hits.push(IdeHitRegion {
                        rect: bp_rect,
                        action: IdeHitAction::ToggleBreakpoint(line_idx + 1),
                    });
                }
                if bp_lines.contains(&(line_idx + 1)) {
                    let bp_col = Color::rgba(229, 72, 77, 255);
                    scene.rounded_rect(
                        pane_ed.x + 4.0 * s,
                        y + layout.line_height * 0.5 - 4.5 * s,
                        9.0 * s,
                        9.0 * s,
                        4.5 * s,
                        bp_col,
                        0.0,
                        bp_col,
                    );
                }

                // Gutter: Line numbers
                if ui.config.line_numbers {
                    let num_str = format!("{:>4}", line_idx + 1);
                    scene.text(
                        pane_ed.x + 15.0 * s,
                        y + 1.0 * s,
                        layout.gutter_w - 32.0 * s,
                        layout.line_height,
                        layout.font_size * 0.88,
                        num_str,
                        if is_cur_line {
                            t.gutter_active
                        } else {
                            t.gutter_text
                        },
                        is_cur_line,
                    );
                }

                // Gutter: Git diff bar (Added green, Modified amber, Deleted red)
                if let Some(kind) = git_diffs.and_then(|m| m.get(&line_idx)) {
                    let diff_col = match kind {
                        LineDiffKind::Added => t.status_ok,
                        LineDiffKind::Modified => t.status_warn,
                        LineDiffKind::Deleted => t.status_error,
                    };
                    scene.rect(
                        pane_ed.x + layout.gutter_w - 4.0 * s,
                        y,
                        3.0 * s,
                        layout.line_height,
                        diff_col,
                    );
                }

                // Gutter: Code folding chevron (⌄ expanded, › folded)
                if let Some(fr) = fold_ranges.iter().find(|r| r.start_line == line_idx) {
                    let is_folded = buf.folded_ranges.iter().any(|&(s_l, _)| s_l == line_idx);
                    let fold_rect = Rect {
                        x: pane_ed.x + layout.gutter_w - 17.0 * s,
                        y,
                        w: 13.0 * s,
                        h: layout.line_height,
                    };
                    if is_active_pane {
                        ide_hits.push(IdeHitRegion {
                            rect: fold_rect,
                            action: IdeHitAction::ToggleFold(fr.start_line, fr.end_line),
                        });
                    }
                    let chevron = if is_folded { "›" } else { "⌄" };
                    scene.text(
                        fold_rect.x + 1.0 * s,
                        y + 0.5 * s,
                        fold_rect.w,
                        layout.line_height,
                        layout.font_size * 0.85,
                        chevron,
                        if is_folded || fold_rect.contains(mx, my) {
                            t.accent
                        } else {
                            t.text_muted
                        },
                        is_folded,
                    );
                }

                // Indent guides
                let line_str = buf.line_text(line_idx);
                if ui.config.indent_guides {
                    let leading_vis = leading_visual_indent(&line_str);
                    let levels = leading_vis / tab_w;
                    for lvl in 0..levels {
                        let col_pos = lvl * tab_w;
                        if col_pos >= h_offset_cols {
                            let gx = code_x + (col_pos - h_offset_cols) as f32 * layout.char_width;
                            let col = if active_indent_level > 0 && lvl + 1 == active_indent_level {
                                active_guide_color
                            } else {
                                guide_color
                            };
                            scene.rect(gx, y, 1.0, layout.line_height, col);
                        }
                    }
                }

                // Syntax highlighting (Large File Mode -> viewport-only highlight_line;
                // otherwise Tree-sitter AST when cached, stateful lexer fallback)
                let spans = if is_large_file {
                    highlight_line(&line_str, buf.language)
                } else if let Some(doc_spans) = ast_doc_highlights {
                    doc_spans.get(line_idx).cloned().unwrap_or_default()
                } else {
                    let (sp, next_lex_state) =
                        highlight_line_stateful(&line_str, buf.language, lex_state);
                    lex_state = next_lex_state;
                    sp
                };
                if !line_str.is_empty() {
                    let has_anim_glyphs = is_active_pane
                        && ui.anim.has_typed_glyphs_on_line(tab_idx, line_idx);
                    let mut anim_draws: Vec<(char, usize, Color, bool, f32)> = Vec::new();
                    let mut text_spans: Vec<TextSpan> = Vec::with_capacity(spans.len());
                    let mut vis_col = 0usize;
                    for sp in spans {
                        if sp.end > line_str.len() || sp.start > sp.end {
                            continue;
                        }
                        let sp_color = sp.kind.color(&ui.theme.syntax);
                        let sp_bold = false;
                        let mut rendered = String::new();
                        for ch in line_str[sp.start..sp.end].chars() {
                            if ch == '\t' {
                                let step = tab_w - (vis_col % tab_w);
                                for _ in 0..step {
                                    if vis_col >= h_offset_cols {
                                        rendered.push(' ');
                                    }
                                    vis_col += 1;
                                }
                            } else {
                                if vis_col >= h_offset_cols {
                                    if has_anim_glyphs {
                                        if let Some(prog) =
                                            ui.anim.typed_glyph_progress(tab_idx, line_idx, vis_col)
                                        {
                                            rendered.push(' ');
                                            anim_draws.push((ch, vis_col, sp_color, sp_bold, prog));
                                        } else {
                                            rendered.push(ch);
                                        }
                                    } else {
                                        rendered.push(ch);
                                    }
                                }
                                vis_col += 1;
                            }
                        }
                        if !rendered.is_empty() {
                            text_spans.push(TextSpan {
                                text: rendered,
                                color: sp_color,
                                bold: sp_bold,
                            });
                        }
                    }
                    if !text_spans.is_empty() {
                        scene.rich_text(
                            code_x,
                            y,
                            code_w,
                            layout.line_height,
                            layout.font_size,
                            layout.line_height,
                            text_spans,
                        );
                    }
                    for (ch, g_vis_col, color, bold, prog) in anim_draws {
                        let ease = Easing::EaseOutCubic.sample(prog);
                        let alpha_u8: u8 = if prog < 0.25 {
                            120
                        } else if prog < 0.55 {
                            180
                        } else if prog < 0.82 {
                            225
                        } else {
                            255
                        };
                        let gx = code_x + (g_vis_col - h_offset_cols) as f32 * layout.char_width;
                        let dx = (1.0 - ease) * (-3.8 * s);
                        let dy = (1.0 - ease) * (2.2 * s);
                        if gx >= code_x - layout.char_width && gx < code_x + code_w {
                            scene.rich_text(
                                gx + dx,
                                y + dy,
                                layout.char_width * 2.0,
                                layout.line_height,
                                layout.font_size,
                                layout.line_height,
                                vec![TextSpan {
                                    text: ch.to_string(),
                                    color: color.with_alpha(alpha_u8),
                                    bold,
                                }],
                            );
                        }
                    }
                }

                // Folded line badge ("... N lines")
                if let Some(&(_, end_l)) = buf.folded_ranges.iter().find(|&&(s_l, _)| s_l == line_idx) {
                    let hidden_n = end_l.saturating_sub(line_idx);
                    let end_vis = buf.visual_col(line_idx, buf.line_len_chars(line_idx), tab_w);
                    let bx = code_x
                        + (end_vis.saturating_sub(h_offset_cols)) as f32 * layout.char_width
                        + 8.0 * s;
                    let badge = format!("… {hidden_n} lines");
                    let bw = badge.chars().count() as f32 * layout.char_width * 0.85 + 10.0 * s;
                    if bx + bw < pane_ed.x + pane_ed.w - 8.0 * s {
                        scene.rounded_rect(
                            bx,
                            y + 2.0 * s,
                            bw,
                            layout.line_height - 4.0 * s,
                            4.0 * s,
                            t.bg_hover,
                            1.0,
                            t.border,
                        );
                        scene.text(
                            bx + 5.0 * s,
                            y + 2.5 * s,
                            bw - 8.0 * s,
                            layout.line_height,
                            layout.font_size * 0.78,
                            badge,
                            t.text_muted,
                            false,
                        );
                    }
                }

                // LSP Inlay Hints on this line
                if !inlay_hints.is_empty() {
                    let mut hint_x_offset = 0.0f32;
                    for hint in inlay_hints.iter().filter(|h| h.position.line == line_idx) {
                        let h_vis = buf.visual_col(line_idx, hint.position.character, tab_w);
                        if h_vis >= h_offset_cols {
                            let hx = code_x
                                + (h_vis - h_offset_cols) as f32 * layout.char_width
                                + hint_x_offset
                                + 4.0 * s;
                            let hw = (hint.label.chars().count() as f32 * layout.char_width * 0.82
                                + 10.0 * s)
                                .min(220.0 * s);
                            if hx + hw < pane_ed.x + pane_ed.w - 6.0 * s {
                                scene.rounded_rect(
                                    hx,
                                    y + 2.0 * s,
                                    hw,
                                    layout.line_height - 4.0 * s,
                                    3.0 * s,
                                    Color::rgba(40, 44, 58, 170),
                                    0.0,
                                    t.border,
                                );
                                scene.text(
                                    hx + 5.0 * s,
                                    y + 2.5 * s,
                                    hw - 8.0 * s,
                                    layout.line_height,
                                    layout.font_size * 0.78,
                                    hint.label.clone(),
                                    t.text_muted,
                                    false,
                                );
                                hint_x_offset += hw + 4.0 * s;
                            }
                        }
                    }
                }

                // Secondary carets on this line (multi-cursor)
                if is_active_pane && ui.focus == FocusTarget::Editor {
                    for (sc, _) in &buf.secondary_cursors {
                        if sc.line == line_idx {
                            let sc_vis = buf.visual_col(line_idx, sc.col, tab_w);
                            if sc_vis >= h_offset_cols {
                                let cx = code_x
                                    + (sc_vis - h_offset_cols) as f32 * layout.char_width;
                                if cx < pane_ed.x + pane_ed.w - 4.0 * s {
                                    let sc_col = t.cursor.with_alpha_f32(
                                        0.85 * ui.anim.caret_alpha(ui.config.animations_enabled),
                                    );
                                    scene.rounded_rect(
                                        cx,
                                        y + 1.0 * s,
                                        2.0 * s,
                                        (layout.line_height - 2.0 * s).max(2.0),
                                        1.0 * s,
                                        sc_col,
                                        0.0,
                                        sc_col,
                                    );
                                }
                            }
                        }
                    }
                }
            }

            // Primary caret
            if is_active_pane && ui.focus == FocusTarget::Editor {
                if !is_split && ui.anim.caret.is_initialized() {
                    let (cx, cy) = ui.anim.caret.position();
                    if cx >= code_x - 2.0 * s
                        && cx < pane_ed.x + pane_ed.w - 6.0 * s
                        && cy + layout.line_height > pane_ed.y
                        && cy < pane_ed.y + pane_ed.h
                    {
                        let caret_y = (cy + 1.0 * s).max(pane_ed.y);
                        let caret_bottom =
                            (cy + layout.line_height - 1.0 * s).min(pane_ed.y + pane_ed.h);
                        let caret_h = (caret_bottom - caret_y).max(0.0);
                        if caret_h > 1.0 {
                            let caret_col = t
                                .cursor
                                .with_alpha_f32(ui.anim.caret_alpha(ui.config.animations_enabled));
                            scene.rounded_rect(
                                cx,
                                caret_y,
                                2.2 * s,
                                caret_h,
                                1.1 * s,
                                caret_col,
                                0.0,
                                caret_col,
                            );
                        }
                    }
                } else if let Some(cur_vis_row) =
                    vis_lines.iter().position(|&l| l == buf.cursor.line)
                {
                    let cur_vis = buf.visual_col(buf.cursor.line, buf.cursor.col, tab_w);
                    let cx = code_x + (cur_vis as f32 - h_offset_cols as f32) * layout.char_width;
                    let cy = pane_ed.y
                        + pad_top
                        + cur_vis_row as f32 * layout.line_height
                        - buf.scroll_y;
                    if cx >= code_x - 2.0 * s
                        && cx < pane_ed.x + pane_ed.w - 6.0 * s
                        && cy + layout.line_height > pane_ed.y
                        && cy < pane_ed.y + pane_ed.h
                    {
                        let caret_col = t
                            .cursor
                            .with_alpha_f32(ui.anim.caret_alpha(ui.config.animations_enabled));
                        scene.rounded_rect(
                            cx,
                            (cy + 1.0 * s).max(pane_ed.y),
                            2.2 * s,
                            (layout.line_height - 2.0 * s).max(2.0),
                            1.1 * s,
                            caret_col,
                            0.0,
                            caret_col,
                        );
                    }
                }
            }
        }

        // Split pane divider line
        if is_split && pane_rects.len() == 2 {
            let p1 = pane_rects[1].1;
            match ui.split_layout.direction() {
                Some(SplitDirection::Vertical) => {
                    scene.rect(p1.x - 1.0, p1.y, 2.0 * s, p1.h, t.border);
                }
                Some(SplitDirection::Horizontal) => {
                    scene.rect(p1.x, p1.y - 1.0, p1.w, 2.0 * s, t.border);
                }
                None => {}
            }
        }

        let buf = &ui.tabs[ui.active_tab.min(ui.tabs.len() - 1)];
        let code_x = ed.x + layout.gutter_w + 12.0 * s;
        let code_w = (ed.w - layout.gutter_w - 24.0 * s).max(10.0);

        let total_ed_h = buf.line_count() as f32 * layout.line_height + ed.h * 0.4;
        let sb_w = ui.anim.scrollbar_width.value() * s;
        let sb_alpha = ui.anim.scrollbar_alpha.value();
        draw_scrollbar(
            &mut scene,
            ed.x + ed.w - sb_w - 3.0 * s,
            ed.y + 4.0 * s,
            sb_w,
            (ed.h - 14.0 * s).max(1.0),
            total_ed_h,
            buf.scroll_y,
            t.border.brighten(0.25).with_alpha_f32(sb_alpha),
            s,
        );

        // Horizontal scrollbar if any line is wider than viewport
        let total_ed_w = buf.max_line_chars() as f32 * layout.char_width + 80.0 * s;
        if total_ed_w > code_w + 10.0 * s {
            let track_w = (code_w - 8.0 * s).max(20.0);
            let ratio = (track_w / total_ed_w).clamp(0.08, 1.0);
            let thumb_w = (track_w * ratio).max(28.0 * s);
            let max_sx = (total_ed_w - code_w).max(1.0);
            let prog = (buf.scroll_x / max_sx).clamp(0.0, 1.0);
            let thumb_x = code_x + prog * (track_w - thumb_w);
            scene.rounded_rect(
                thumb_x,
                ed.y + ed.h - 7.0 * s,
                thumb_w,
                4.5 * s,
                2.25 * s,
                Color::rgba(t.border.r, t.border.g, t.border.b, 185),
                0.0,
                t.border,
            );
        }

        // GPU Code Minimap (right side of editor)
        if layout.minimap.w > 10.0 {
            let mm = layout.minimap;
            scene.rect(mm.x, mm.y, mm.w, mm.h, t.bg_editor);

            let total_lines = buf.line_count().max(1);
            let row_step = 3.0 * s;
            let max_mm_lines = ((mm.h - 8.0 * s) / row_step).floor().max(1.0) as usize;
            let step_stride = (total_lines / max_mm_lines).max(1);

            let mut draw_i = 0usize;
            let mut l = 0usize;
            while l < total_lines && draw_i < max_mm_lines {
                let line_str = buf.line_text(l);
                let trimmed = line_str.trim();
                if !trimmed.is_empty() {
                    let indent = line_str.chars().take_while(|c| *c == ' ').count();
                    let len = trimmed.chars().count();
                    let lx = mm.x + 8.0 * s + (indent as f32 * 0.7 * s).min(mm.w * 0.4);
                    let lw = (len as f32 * 0.85 * s).clamp(4.0 * s, (mm.x + mm.w - lx - 6.0 * s).max(4.0 * s));
                    let ly = mm.y + 4.0 * s + draw_i as f32 * row_step;

                    let has_err = ui.diagnostics.iter().any(|d| d.line == l);
                    let bar_col = if l == buf.cursor.line {
                        Color::rgba(t.accent.r, t.accent.g, t.accent.b, 190)
                    } else if has_err {
                        Color::rgba(t.status_error.r, t.status_error.g, t.status_error.b, 200)
                    } else if trimmed.starts_with("//") || trimmed.starts_with('#') {
                        Color::rgba(95, 98, 112, 110)
                    } else {
                        Color::rgba(150, 155, 172, 115)
                    };
                    scene.rect(lx, ly, lw, 1.8 * s, bar_col);
                }
                l += step_stride;
                draw_i += 1;
            }

            // Visible viewport slider band on minimap
            let total_px = (total_lines as f32 * layout.line_height).max(ed.h);
            let vis_frac = (ed.h / total_px).clamp(0.06, 1.0);
            let scroll_frac = (buf.scroll_y / total_px).clamp(0.0, 1.0 - vis_frac);
            let mm_content_h = (draw_i as f32 * row_step).max(32.0 * s).min(mm.h);
            let band_y = mm.y + scroll_frac * mm_content_h;
            let band_h = (vis_frac * mm_content_h).max(20.0 * s);
            scene.rect(
                mm.x + 1.0,
                band_y,
                mm.w - 2.0,
                band_h,
                Color::rgba(255, 255, 255, if mm.contains(mx, my) { 26 } else { 15 }),
            );
        }

        // Scrollable, borderless-feel Autocomplete Popup (fade + slide + sliding selection)
        if !ui.completions.is_empty() && ui.focus == FocusTarget::Editor {
            let ac_p = ui.anim.ac_open.value().clamp(0.0, 1.0);
            let slide_y = (1.0 - ac_p) * (-5.0 * s);
            let (mut popup, row_h) = layout.completion_rect(buf, ui.completions.len(), width, height);
            popup.y += slide_y;
            scene.overlay_shadow_alpha(popup.x, popup.y, popup.w, popup.h, 6.0 * s, s, ac_p);
            scene.overlay_rounded_rect(
                popup.x,
                popup.y,
                popup.w,
                popup.h,
                6.0 * s,
                t.bg_palette.with_alpha_f32(ac_p),
                1.0 * s,
                t.border.with_alpha_f32(ac_p),
            );
            let total = ui.completions.len();
            let sel = ui.completion_selected.min(total - 1);
            let start = ui.completion_scroll.min(total.saturating_sub(1));
            // Smoothly sliding selection pill
            let sel_pill_y = popup.y + 4.0 * s + ui.anim.ac_sel_y.value() * row_h;
            scene.overlay_rounded_rect(
                popup.x + 4.0 * s,
                sel_pill_y,
                popup.w - 8.0 * s,
                row_h - 2.0 * s,
                4.0 * s,
                Color::rgba(38, 41, 54, 255).with_alpha_f32(ac_p),
                0.0,
                t.border,
            );
            for (vis_i, item) in ui.completions.iter().skip(start).take(10).enumerate() {
                let abs_i = start + vis_i;
                let ry = popup.y + 4.0 * s + vis_i as f32 * row_h;
                let is_sel = abs_i == sel;
                scene.overlay_text(
                    popup.x + 12.0 * s,
                    ry + 4.0 * s,
                    popup.w - 92.0 * s,
                    row_h,
                    12.0 * s,
                    item.label.clone(),
                    if is_sel {
                        t.text_primary.with_alpha_f32(ac_p)
                    } else {
                        t.text_secondary.with_alpha_f32(ac_p)
                    },
                    is_sel,
                );
                let right_tag = if is_sel {
                    format!("{}  Tab", item.detail)
                } else {
                    item.detail.clone()
                };
                scene.overlay_text(
                    popup.x + popup.w - 78.0 * s,
                    ry + 4.5 * s,
                    70.0 * s,
                    row_h,
                    10.5 * s,
                    right_tag,
                    t.text_muted.with_alpha_f32(ac_p),
                    false,
                );
            }
            // Footer counter (e.g. "3 / 118  ↑↓ scroll")
            let footer_y = popup.y + popup.h - 20.0 * s;
            scene.overlay_rect(
                popup.x + 4.0 * s,
                footer_y - 2.0 * s,
                popup.w - 8.0 * s,
                1.0,
                Color::rgba(40, 42, 52, 160),
            );
            scene.overlay_text(
                popup.x + 12.0 * s,
                footer_y + 1.0 * s,
                popup.w - 24.0 * s,
                16.0 * s,
                10.0 * s,
                format!("{} / {}  ·  Tab to accept", sel + 1, total),
                t.text_muted,
                false,
            );
        }

        // LSP Signature Help floating popup
        if let Some(sig_help) = &ui.lsp_panel.signature_help {
            if let Some(sig) = sig_help
                .signatures
                .get(sig_help.active_signature)
                .or_else(|| sig_help.signatures.first())
            {
                let pw = ((sig.label.chars().count() as f32 * 7.6 + 28.0) * s)
                    .clamp(220.0 * s, (ed.w - 32.0 * s).max(220.0 * s));
                let ph = if sig.documentation.is_some() { 54.0 * s } else { 32.0 * s };
                let cx = code_x + buf.cursor.col as f32 * layout.char_width;
                let cy = ed.y + 4.0 * s + (buf.cursor.line as f32 * layout.line_height)
                    - buf.scroll_y
                    - ph
                    - 4.0 * s;
                let px = cx.clamp(ed.x + 8.0 * s, (width - pw - 12.0 * s).max(ed.x + 8.0 * s));
                let py = cy.max(ed.y + 6.0 * s);
                scene.overlay_shadow(px, py, pw, ph, 6.0 * s, s);
                scene.overlay_rounded_rect(
                    px,
                    py,
                    pw,
                    ph,
                    6.0 * s,
                    Color::rgba(22, 24, 30, 250),
                    1.0 * s,
                    t.border_focus,
                );
                scene.overlay_text(
                    px + 10.0 * s,
                    py + 6.0 * s,
                    pw - 20.0 * s,
                    20.0 * s,
                    11.5 * s,
                    sig.label.clone(),
                    t.text_primary,
                    true,
                );
                if let Some(doc) = &sig.documentation {
                    let first_doc = doc.lines().next().unwrap_or("");
                    scene.overlay_text(
                        px + 10.0 * s,
                        py + 28.0 * s,
                        pw - 20.0 * s,
                        18.0 * s,
                        10.5 * s,
                        first_doc.to_string(),
                        t.text_muted,
                        false,
                    );
                }
            }
        }

        // LSP Rename Symbol floating input bar
        if ui.lsp_panel.rename_active {
            let rw = (320.0 * s).min(ed.w - 24.0 * s);
            let rh = 56.0 * s;
            let cx = code_x + buf.cursor.col as f32 * layout.char_width;
            let cy = ed.y + 4.0 * s + (buf.cursor.line as f32 * layout.line_height)
                - buf.scroll_y
                + layout.line_height
                + 4.0 * s;
            let rx = cx.clamp(ed.x + 8.0 * s, (width - rw - 12.0 * s).max(ed.x + 8.0 * s));
            let ry = cy.clamp(ed.y + 8.0 * s, (ed.y + ed.h - rh - 8.0 * s).max(ed.y + 8.0 * s));
            scene.overlay_shadow(rx, ry, rw, rh, 8.0 * s, s);
            scene.overlay_rounded_rect(
                rx,
                ry,
                rw,
                rh,
                8.0 * s,
                t.bg_palette,
                1.2 * s,
                t.border_focus,
            );
            scene.overlay_text(
                rx + 10.0 * s,
                ry + 6.0 * s,
                rw - 20.0 * s,
                16.0 * s,
                10.5 * s,
                "Rename Symbol (Enter to apply, Esc to cancel)",
                t.text_muted,
                false,
            );
            scene.overlay_rounded_rect(
                rx + 8.0 * s,
                ry + 24.0 * s,
                rw - 16.0 * s,
                24.0 * s,
                4.0 * s,
                t.bg_editor,
                1.0 * s,
                t.accent,
            );
            scene.overlay_text(
                rx + 14.0 * s,
                ry + 27.5 * s,
                rw - 28.0 * s,
                20.0 * s,
                12.0 * s,
                format!("{}|", ui.lsp_panel.rename_input),
                t.text_primary,
                false,
            );
        }

        // LSP Code Actions / Quick Fix floating popup
        if ui.lsp_panel.active_panel == Some(LspBottomView::CodeActions)
            && !ui.lsp_panel.code_actions.is_empty()
        {
            let row_h = 26.0 * s;
            let count = ui.lsp_panel.code_actions.len().min(8);
            let cw = 320.0 * s;
            let ch = count as f32 * row_h + 26.0 * s;
            let cx = code_x + buf.cursor.col as f32 * layout.char_width;
            let cy = ed.y + 4.0 * s + (buf.cursor.line as f32 * layout.line_height)
                - buf.scroll_y
                + layout.line_height
                + 4.0 * s;
            let px = cx.clamp(ed.x + 8.0 * s, (width - cw - 12.0 * s).max(ed.x + 8.0 * s));
            let py = cy.clamp(ed.y + 8.0 * s, (ed.y + ed.h - ch - 8.0 * s).max(ed.y + 8.0 * s));
            scene.overlay_shadow(px, py, cw, ch, 8.0 * s, s);
            scene.overlay_rounded_rect(
                px,
                py,
                cw,
                ch,
                8.0 * s,
                t.bg_palette,
                1.0 * s,
                t.border_focus,
            );
            scene.overlay_text(
                px + 10.0 * s,
                py + 5.0 * s,
                cw - 20.0 * s,
                16.0 * s,
                10.5 * s,
                "Code Actions / Quick Fix",
                t.accent,
                true,
            );
            for (i, action) in ui.lsp_panel.code_actions.iter().take(8).enumerate() {
                let ry = py + 22.0 * s + i as f32 * row_h;
                let row_r = Rect {
                    x: px + 4.0 * s,
                    y: ry,
                    w: cw - 8.0 * s,
                    h: row_h - 2.0 * s,
                };
                let is_sel = i == ui.lsp_panel.selected_index || row_r.contains(mx, my);
                if is_sel {
                    scene.overlay_rounded_rect(
                        row_r.x,
                        row_r.y,
                        row_r.w,
                        row_r.h,
                        4.0 * s,
                        t.bg_hover,
                        0.0,
                        t.border,
                    );
                }
                ide_hits.push(IdeHitRegion {
                    rect: row_r,
                    action: IdeHitAction::LspApplyCodeAction(i),
                });
                let pref = if action.is_preferred { "★ " } else { "• " };
                scene.overlay_text(
                    row_r.x + 8.0 * s,
                    row_r.y + 4.0 * s,
                    row_r.w - 14.0 * s,
                    row_r.h,
                    11.5 * s,
                    format!("{pref}{}", action.title),
                    if is_sel { t.text_primary } else { t.text_secondary },
                    is_sel,
                );
            }
        }

        // Floating Find & Replace Bar (Ctrl+F / Ctrl+H) with smooth slide-in & height
        if ui.find_open {
            let fp = ui.anim.find_open.value().clamp(0.0, 1.0);
            let slide_y = (1.0 - fp) * (-8.0 * s);
            let (mut box_rect, mut find_in, mut rep_in, mut btn_rep, mut btn_all) =
                layout.find_bar_rects(ui.replace_open);
            box_rect.h = ui.anim.find_h.value().max(34.0 * s);
            box_rect.y += slide_y;
            find_in.y += slide_y;
            rep_in.y += slide_y;
            btn_rep.y += slide_y;
            btn_all.y += slide_y;
            scene.overlay_shadow_alpha(box_rect.x, box_rect.y, box_rect.w, box_rect.h, 8.0 * s, s, fp);
            scene.overlay_rounded_rect(
                box_rect.x,
                box_rect.y,
                box_rect.w,
                box_rect.h,
                6.0 * s,
                t.bg_palette.with_alpha_f32(fp),
                1.0 * s,
                t.border.with_alpha_f32(fp),
            );

            // Find input row
            scene.overlay_rounded_rect(
                find_in.x,
                find_in.y,
                find_in.w,
                find_in.h,
                4.0 * s,
                t.bg_editor,
                1.0 * s,
                if ui.focus == FocusTarget::Find {
                    t.border_focus
                } else {
                    t.border
                },
            );
            let count_str = if ui.find_query.is_empty() {
                "Esc".to_string()
            } else if ui.find_matches.is_empty() {
                "0/0".to_string()
            } else {
                format!("{}/{}", ui.find_index + 1, ui.find_matches.len())
            };
            let display_q = if ui.find_query.is_empty() {
                "Find...".to_string()
            } else if ui.focus == FocusTarget::Find {
                format!("{}|", ui.find_query)
            } else {
                ui.find_query.to_string()
            };
            scene.overlay_text(
                find_in.x + 8.0 * s,
                find_in.y + 4.5 * s,
                find_in.w - 14.0 * s,
                20.0 * s,
                12.0 * s,
                display_q,
                if ui.find_query.is_empty() {
                    t.text_muted
                } else {
                    t.text_primary
                },
                false,
            );
            scene.overlay_text(
                box_rect.x + box_rect.w - 56.0 * s,
                find_in.y + 5.0 * s,
                48.0 * s,
                20.0 * s,
                11.0 * s,
                count_str,
                t.status_warn,
                true,
            );

            // Replace row (Ctrl+H)
            if ui.replace_open {
                scene.overlay_rounded_rect(
                    rep_in.x,
                    rep_in.y,
                    rep_in.w,
                    rep_in.h,
                    4.0 * s,
                    t.bg_editor,
                    1.0 * s,
                    if ui.focus == FocusTarget::Replace {
                        t.border_focus
                    } else {
                        t.border
                    },
                );
                let rep_display = if ui.replace_query.is_empty() {
                    "Replace...".to_string()
                } else if ui.focus == FocusTarget::Replace {
                    format!("{}|", ui.replace_query)
                } else {
                    ui.replace_query.to_string()
                };
                scene.overlay_text(
                    rep_in.x + 8.0 * s,
                    rep_in.y + 4.5 * s,
                    rep_in.w - 14.0 * s,
                    20.0 * s,
                    12.0 * s,
                    rep_display,
                    if ui.replace_query.is_empty() {
                        t.text_muted
                    } else {
                        t.text_primary
                    },
                    false,
                );

                let rep_h = btn_rep.contains(mx, my);
                scene.overlay_rounded_rect(
                    btn_rep.x,
                    btn_rep.y,
                    btn_rep.w,
                    btn_rep.h,
                    4.0 * s,
                    if rep_h { t.bg_hover } else { t.bg_tab_active },
                    1.0 * s,
                    t.border,
                );
                scene.overlay_text(
                    btn_rep.x + 8.0 * s,
                    btn_rep.y + 5.0 * s,
                    btn_rep.w - 10.0 * s,
                    18.0 * s,
                    11.0 * s,
                    "Replace",
                    t.text_primary,
                    false,
                );

                let all_h = btn_all.contains(mx, my);
                scene.overlay_rounded_rect(
                    btn_all.x,
                    btn_all.y,
                    btn_all.w,
                    btn_all.h,
                    4.0 * s,
                    if all_h { t.bg_hover } else { t.bg_tab_active },
                    1.0 * s,
                    t.border,
                );
                scene.overlay_text(
                    btn_all.x + 11.0 * s,
                    btn_all.y + 5.0 * s,
                    btn_all.w - 12.0 * s,
                    18.0 * s,
                    11.0 * s,
                    "All",
                    t.accent_hover,
                    true,
                );
            }
        }
    } else {
        // Interactive Welcome Hub
        onboarding_hits.extend(draw_welcome_hub(&mut scene, ed, ui.theme, ui.mouse_pos, s));
    }
    } // end else (not active_media)
    } // end else (not settings_open)

    // -------------------------------------------------------------------------
    // 6. Bottom Panel: TERMINAL (with Tab Bar) | PROBLEMS | LSP (References/Symbols)
    // -------------------------------------------------------------------------
    if ui.config.show_terminal && layout.terminal.h > 1.0 {
        let tm = layout.terminal;
        scene.rect(tm.x, tm.y, tm.w, tm.h, t.bg_terminal);
        let term_resize_hover = layout.terminal_resize_hit(mx, my);
        let term_accent = match ui.bottom_tab {
            BottomPanelTab::Problems => t.status_warn,
            BottomPanelTab::Lsp => t.border_focus,
            BottomPanelTab::Terminal => t.status_ok,
        };
        scene.rect(
            tm.x,
            tm.y,
            tm.w,
            if term_resize_hover { 2.0 * s } else { 1.0 },
            if term_resize_hover {
                t.border_focus
            } else {
                t.border
            },
        );

        let term_header_h = 28.0 * s;
        scene.rect(tm.x, tm.y + 1.5 * s, tm.w, term_header_h, t.bg_sidebar);
        scene.rect(tm.x, tm.y + term_header_h, tm.w, 1.0, t.border);

        let (term_tab_r, prob_tab_r, lsp_tab_r) = layout.bottom_tab_rects();
        let term_active = ui.bottom_tab == BottomPanelTab::Terminal;
        let prob_active = ui.bottom_tab == BottomPanelTab::Problems;
        let lsp_active = ui.bottom_tab == BottomPanelTab::Lsp;

        ide_hits.push(IdeHitRegion {
            rect: term_tab_r,
            action: IdeHitAction::SelectBottomTab(BottomPanelTab::Terminal),
        });
        ide_hits.push(IdeHitRegion {
            rect: prob_tab_r,
            action: IdeHitAction::SelectBottomTab(BottomPanelTab::Problems),
        });
        ide_hits.push(IdeHitRegion {
            rect: lsp_tab_r,
            action: IdeHitAction::SelectBottomTab(BottomPanelTab::Lsp),
        });

        if !term_active && term_tab_r.contains(mx, my) {
            scene.rounded_rect(term_tab_r.x, term_tab_r.y + 2.0 * s, term_tab_r.w, term_tab_r.h - 4.0 * s, 4.0 * s, t.bg_hover, 0.0, t.border);
        }
        scene.text(
            term_tab_r.x + 8.0 * s,
            tm.y + 6.0 * s,
            term_tab_r.w - 10.0 * s,
            20.0 * s,
            11.5 * s,
            "\u{ea85}  TERMINAL",
            if term_active {
                if ui.focus == FocusTarget::Terminal { t.status_ok } else { t.text_primary }
            } else {
                t.text_muted
            },
            term_active,
        );

        if !prob_active && prob_tab_r.contains(mx, my) {
            scene.rounded_rect(prob_tab_r.x, prob_tab_r.y + 2.0 * s, prob_tab_r.w, prob_tab_r.h - 4.0 * s, 4.0 * s, t.bg_hover, 0.0, t.border);
        }
        let prob_label = if ui.diagnostics.is_empty() {
            "PROBLEMS".to_string()
        } else {
            format!("PROBLEMS ({})", ui.diagnostics.len())
        };
        scene.text(
            prob_tab_r.x + 8.0 * s,
            tm.y + 6.0 * s,
            prob_tab_r.w - 10.0 * s,
            20.0 * s,
            11.5 * s,
            prob_label,
            if prob_active {
                t.status_warn
            } else if !ui.diagnostics.is_empty() {
                t.text_secondary
            } else {
                t.text_muted
            },
            prob_active,
        );

        if !lsp_active && lsp_tab_r.contains(mx, my) {
            scene.rounded_rect(lsp_tab_r.x, lsp_tab_r.y + 2.0 * s, lsp_tab_r.w, lsp_tab_r.h - 4.0 * s, 4.0 * s, t.bg_hover, 0.0, t.border);
        }
        let lsp_label = match ui.lsp_panel.active_panel {
            Some(LspBottomView::References) => format!("REFS ({})", ui.lsp_panel.references.len()),
            Some(LspBottomView::Symbols) => format!("OUTLINE ({})", ui.lsp_panel.document_symbols.len()),
            _ => "LSP".to_string(),
        };
        scene.text(
            lsp_tab_r.x + 8.0 * s,
            tm.y + 6.0 * s,
            lsp_tab_r.w - 10.0 * s,
            20.0 * s,
            11.5 * s,
            lsp_label,
            if lsp_active { t.border_focus } else { t.text_muted },
            lsp_active,
        );

        // Smoothly sliding bottom panel tab underline
        let bt_x = ui.anim.bottom_tab_x.value();
        let bt_w = ui.anim.bottom_tab_w.value();
        if bt_w > 2.0 {
            scene.rect(
                bt_x,
                tm.y + term_header_h - 2.0 * s,
                bt_w,
                2.0 * s,
                term_accent,
            );
        }

        // Bottom panel right-side controls: Clear & Close
        if term_active {
            let bc = layout.btn_term_clear;
            let bc_h = bc.contains(mx, my);
            if bc_h {
                scene.rounded_rect(bc.x, bc.y, bc.w, bc.h, 4.0 * s, t.bg_hover, 0.0, t.border);
            }
            scene.text(
                bc.x + 6.0 * s,
                bc.y + 3.0 * s,
                bc.w - 6.0 * s,
                18.0 * s,
                10.5 * s,
                "Clear",
                if bc_h { t.text_primary } else { t.text_muted },
                false,
            );
        }
        let bx = layout.btn_term_close;
        let bx_h = bx.contains(mx, my);
        if bx_h {
            scene.rounded_rect(bx.x, bx.y, bx.w, bx.h, 4.0 * s, t.bg_hover, 0.0, t.border);
        }
        scene.text(
            bx.x + 5.5 * s,
            bx.y + 1.5 * s,
            bx.w,
            bx.h,
            14.0 * s,
            "×",
            if bx_h { t.accent } else { t.text_muted },
            false,
        );

        let body_x = tm.x + 14.0 * s;
        let mut body_y = tm.y + term_header_h + 6.0 * s;
        let body_w = (tm.w - 26.0 * s).max(10.0);

        if prob_active {
            if ui.diagnostics.is_empty() {
                scene.text(
                    body_x,
                    body_y + 4.0 * s,
                    body_w,
                    22.0 * s,
                    12.0 * s,
                    "No problems detected in active file.",
                    t.text_muted,
                    false,
                );
            } else {
                let row_h = 26.0 * s;
                for (i, d) in ui.diagnostics.iter().enumerate() {
                    let ry = body_y + i as f32 * row_h;
                    if ry + row_h > tm.y + tm.h {
                        break;
                    }
                    let row_r = Rect {
                        x: tm.x + 6.0 * s,
                        y: ry,
                        w: tm.w - 12.0 * s,
                        h: row_h - 2.0 * s,
                    };
                    if row_r.contains(mx, my) {
                        scene.rounded_rect(row_r.x, row_r.y, row_r.w, row_r.h, 4.0 * s, t.bg_hover, 0.0, t.border);
                    }
                    let (sym, col) = match d.severity {
                        DiagnosticSeverity::Error => ("✕", t.status_error),
                        DiagnosticSeverity::Warning => ("▲", t.status_warn),
                        DiagnosticSeverity::Info => ("●", t.border_focus),
                    };
                    scene.rich_text(
                        body_x,
                        ry + 4.0 * s,
                        body_w,
                        row_h,
                        12.0 * s,
                        row_h,
                        vec![
                            TextSpan {
                                text: format!("{sym}  "),
                                color: col,
                                bold: true,
                            },
                            TextSpan {
                                text: format!("Ln {}, Col {}  ", d.line + 1, d.start_col + 1),
                                color: t.text_muted,
                                bold: false,
                            },
                            TextSpan {
                                text: d.message.clone(),
                                color: t.text_primary,
                                bold: false,
                            },
                        ],
                    );
                }
            }
        } else if lsp_active {
            let row_h = 24.0 * s;
            match ui.lsp_panel.active_panel {
                Some(LspBottomView::References) => {
                    if ui.lsp_panel.references.is_empty() {
                        scene.text(
                            body_x,
                            body_y + 4.0 * s,
                            body_w,
                            22.0 * s,
                            12.0 * s,
                            "No references found. Press Shift+F12 on a symbol.",
                            t.text_muted,
                            false,
                        );
                    } else {
                        for (i, loc) in ui.lsp_panel.references.iter().enumerate() {
                            let ry = body_y + i as f32 * row_h;
                            if ry + row_h > tm.y + tm.h {
                                break;
                            }
                            let row_r = Rect {
                                x: tm.x + 6.0 * s,
                                y: ry,
                                w: tm.w - 12.0 * s,
                                h: row_h - 2.0 * s,
                            };
                            let is_sel = i == ui.lsp_panel.selected_index || row_r.contains(mx, my);
                            if is_sel {
                                scene.rounded_rect(row_r.x, row_r.y, row_r.w, row_r.h, 4.0 * s, t.bg_hover, 0.0, t.border);
                            }
                            ide_hits.push(IdeHitRegion {
                                rect: row_r,
                                action: IdeHitAction::LspSelectReference(i),
                            });
                            let rel = loc
                                .path
                                .strip_prefix(&ui.file_tree.root)
                                .unwrap_or(&loc.path)
                                .to_string_lossy()
                                .to_string();
                            scene.text(
                                body_x,
                                ry + 4.0 * s,
                                body_w,
                                row_h,
                                11.5 * s,
                                format!(
                                    "{rel}:{}:{}",
                                    loc.range.start.line + 1,
                                    loc.range.start.character + 1
                                ),
                                if is_sel { t.border_focus } else { t.text_primary },
                                is_sel,
                            );
                        }
                    }
                }
                Some(LspBottomView::Symbols) => {
                    if ui.lsp_panel.document_symbols.is_empty() {
                        scene.text(
                            body_x,
                            body_y + 4.0 * s,
                            body_w,
                            22.0 * s,
                            12.0 * s,
                            "No document symbols. Press Ctrl+Shift+O to populate outline.",
                            t.text_muted,
                            false,
                        );
                    } else {
                        for (i, sym) in ui.lsp_panel.document_symbols.iter().enumerate() {
                            let ry = body_y + i as f32 * row_h;
                            if ry + row_h > tm.y + tm.h {
                                break;
                            }
                            let row_r = Rect {
                                x: tm.x + 6.0 * s,
                                y: ry,
                                w: tm.w - 12.0 * s,
                                h: row_h - 2.0 * s,
                            };
                            let is_sel = i == ui.lsp_panel.selected_index || row_r.contains(mx, my);
                            if is_sel {
                                scene.rounded_rect(row_r.x, row_r.y, row_r.w, row_r.h, 4.0 * s, t.bg_hover, 0.0, t.border);
                            }
                            ide_hits.push(IdeHitRegion {
                                rect: row_r,
                                action: IdeHitAction::LspSelectSymbol(i),
                            });
                            scene.text(
                                body_x,
                                ry + 4.0 * s,
                                body_w,
                                row_h,
                                11.5 * s,
                                format!(
                                    "{:?}  {}  (Ln {})",
                                    sym.kind,
                                    sym.name,
                                    sym.selection_range.start.line + 1
                                ),
                                if is_sel { t.accent } else { t.text_primary },
                                is_sel,
                            );
                        }
                    }
                }
                _ => {
                    scene.text(
                        body_x,
                        body_y + 4.0 * s,
                        body_w,
                        22.0 * s,
                        12.0 * s,
                        "Use Shift+F12 (Find References) or Ctrl+Shift+O (Document Outline).",
                        t.text_muted,
                        false,
                    );
                }
            }
        } else {
            // Terminal Tab Bar (+ button, tab pills, active highlight, exited badge, × close)
            let tbar_h = 24.0 * s;
            let tbar_y = tm.y + term_header_h + 1.0;
            scene.rect(tm.x, tbar_y, tm.w, tbar_h, t.bg_tab_bar);
            scene.rect(tm.x, tbar_y + tbar_h - 1.0, tm.w, 1.0, t.border);

            let mut ttx = tm.x + 8.0 * s;
            for (idx, ttab) in ui.terminal_mgr.tabs().iter().enumerate() {
                let is_active = idx == ui.terminal_mgr.active_index();
                let label = if ttab.is_exited() {
                    format!("{} [exited]", ttab.title)
                } else {
                    ttab.title.clone()
                };
                let tw = ((label.chars().count() as f32 * 7.2 + 34.0) * s).clamp(72.0 * s, 180.0 * s);
                if ttx + tw + 28.0 * s > tm.x + tm.w {
                    break;
                }
                let tab_r = Rect {
                    x: ttx,
                    y: tbar_y + 2.0 * s,
                    w: tw,
                    h: tbar_h - 4.0 * s,
                };
                let close_r = Rect {
                    x: tab_r.x + tab_r.w - 18.0 * s,
                    y: tab_r.y + 1.0 * s,
                    w: 16.0 * s,
                    h: tab_r.h - 2.0 * s,
                };
                let select_r = Rect {
                    x: tab_r.x,
                    y: tab_r.y,
                    w: (tab_r.w - 18.0 * s).max(10.0),
                    h: tab_r.h,
                };
                scene.rounded_rect(
                    tab_r.x,
                    tab_r.y,
                    tab_r.w,
                    tab_r.h,
                    4.0 * s,
                    if is_active {
                        t.bg_terminal
                    } else if tab_r.contains(mx, my) {
                        t.bg_hover
                    } else {
                        t.bg_tab_bar
                    },
                    if is_active { 1.0 } else { 0.0 },
                    t.border,
                );
                scene.text(
                    tab_r.x + 8.0 * s,
                    tab_r.y + 3.0 * s,
                    tab_r.w - 26.0 * s,
                    tab_r.h,
                    10.5 * s,
                    label,
                    if ttab.is_exited() {
                        t.status_warn
                    } else if is_active {
                        t.text_primary
                    } else {
                        t.text_muted
                    },
                    is_active,
                );
                scene.text(
                    close_r.x + 3.0 * s,
                    close_r.y + 1.0 * s,
                    close_r.w,
                    close_r.h,
                    11.5 * s,
                    "×",
                    if close_r.contains(mx, my) {
                        t.accent
                    } else {
                        t.text_muted
                    },
                    false,
                );
                ide_hits.push(IdeHitRegion {
                    rect: select_r,
                    action: IdeHitAction::TerminalSelectTab(ttab.id),
                });
                ide_hits.push(IdeHitRegion {
                    rect: close_r,
                    action: IdeHitAction::TerminalCloseTab(ttab.id),
                });
                ttx += tw + 4.0 * s;
            }
            let plus_r = Rect {
                x: ttx + 2.0 * s,
                y: tbar_y + 2.0 * s,
                w: 22.0 * s,
                h: tbar_h - 4.0 * s,
            };
            if plus_r.contains(mx, my) {
                scene.rounded_rect(plus_r.x, plus_r.y, plus_r.w, plus_r.h, 4.0 * s, t.bg_hover, 0.0, t.border);
            }
            scene.text(
                plus_r.x + 6.0 * s,
                plus_r.y + 1.0 * s,
                plus_r.w,
                plus_r.h,
                13.0 * s,
                "+",
                if plus_r.contains(mx, my) {
                    t.text_primary
                } else {
                    t.text_muted
                },
                false,
            );
            ide_hits.push(IdeHitRegion {
                rect: plus_r,
                action: IdeHitAction::TerminalNewTab,
            });

            body_y = tbar_y + tbar_h + 4.0 * s;
            let term_font = 12.5 * s;
            let term_lh = (term_font * 1.4).round();
            let term_cw = term_font * 0.60;

            if let Some(tab) = ui.terminal_mgr.active_tab() {
                let snap = tab.terminal.snapshot();
                for (i, row_spans) in snap.rows.iter().enumerate() {
                    let y = body_y + i as f32 * term_lh;
                    if y + term_lh > tm.y + tm.h {
                        break;
                    }
                    for sp in row_spans {
                        if let Some(bg) = sp.bg {
                            let bx = body_x + sp.start_col as f32 * term_cw;
                            let bw = sp.char_len as f32 * term_cw;
                            if bx < body_x + body_w {
                                scene.rect(bx, y, bw.min(body_x + body_w - bx), term_lh, bg);
                            }
                        }
                    }
                    if !row_spans.is_empty() {
                        let spans: Vec<TextSpan> = row_spans
                            .iter()
                            .map(|sp| TextSpan {
                                text: sp.text.clone(),
                                color: sp.fg.unwrap_or(t.text_primary),
                                bold: sp.bold,
                            })
                            .collect();
                        scene.rich_text(body_x, y, body_w, term_lh, term_font, term_lh, spans);
                    }
                }

                if !snap.hide_cursor && ui.focus == FocusTarget::Terminal {
                    let cx = body_x + snap.cursor_col as f32 * term_cw;
                    let cy = body_y + snap.cursor_row as f32 * term_lh;
                    if cy + term_lh <= tm.y + tm.h {
                        scene.rect(
                            cx,
                            cy + 1.0 * s,
                            term_cw.max(2.5 * s),
                            term_lh - 2.0 * s,
                            Color::rgba(t.accent.r, t.accent.g, t.accent.b, 175),
                        );
                    }
                }
            } else {
                scene.text(
                    body_x,
                    body_y + 4.0 * s,
                    body_w,
                    22.0 * s,
                    12.0 * s,
                    "No open terminal tabs. Click '+' or press Ctrl+Shift+T.",
                    t.text_muted,
                    false,
                );
            }
        }
    }

    // -------------------------------------------------------------------------
    // 7. Status Bar (Mode Pill + Git Branch + Diagnostics + Non-overlapping Right Info)
    // -------------------------------------------------------------------------
    let sb = layout.status_bar;
    scene.rect(sb.x, sb.y, sb.w, sb.h, t.bg_status_bar);
    scene.rect(sb.x, sb.y, sb.w, 1.0, t.border);

    let (mode_label, dot_color) = if let Some(media) = ui.active_media {
        match media.kind {
            MediaKind::Image => ("IMAGE", Color::rgba(92, 200, 255, 255)),
            MediaKind::Audio => ("AUDIO", Color::rgba(166, 227, 161, 255)),
            MediaKind::Video => ("VIDEO", Color::rgba(249, 142, 88, 255)),
        }
    } else {
        match ui.focus {
            FocusTarget::Editor => ("EDITOR", t.accent),
            FocusTarget::Terminal => ("TERMINAL", t.status_ok),
            FocusTarget::Palette => ("PALETTE", t.border_focus),
            FocusTarget::Find | FocusTarget::Replace => ("FIND", t.status_warn),
            FocusTarget::Settings => ("SETTINGS", ui.theme.syntax.keyword),
            FocusTarget::GitCommit => ("GIT", t.status_ok),
            FocusTarget::SearchQuery | FocusTarget::SearchReplace => ("SEARCH", t.status_warn),
            FocusTarget::Rename => ("RENAME", t.border_focus),
        }
    };
    let pill_w = 78.0 * s;
    let pill_h = sb.h;
    let pill_x = sb.x + 8.0 * s;
    let pill_y = sb.y;
    scene.rich_text(
        pill_x + 2.0 * s,
        pill_y + 3.5 * s,
        pill_w,
        pill_h,
        10.5 * s,
        15.0 * s,
        vec![
            TextSpan {
                text: "● ".to_string(),
                color: dot_color,
                bold: false,
            },
            TextSpan {
                text: mode_label.to_string(),
                color: t.text_secondary,
                bold: false,
            },
        ],
    );

    let mut left_x = pill_x + pill_w + 12.0 * s;
    if ui.config.git_enabled {
        if let Some(branch) = &ui.git_status.branch {
            let b_str = format!("⎇ {branch}");
            let bw = (b_str.chars().count() as f32 * 7.0 + 10.0) * s;
            scene.text(
                left_x,
                sb.y + 5.5 * s,
                bw,
                18.0 * s,
                11.0 * s,
                b_str,
                t.border_focus,
                false,
            );
            left_x += bw + 8.0 * s;
        }
    }

    if ui.config.lsp_enabled && !ui.diagnostics.is_empty() {
        let errs = ui
            .diagnostics
            .iter()
            .filter(|d| d.severity == DiagnosticSeverity::Error)
            .count();
        let warns = ui
            .diagnostics
            .iter()
            .filter(|d| d.severity == DiagnosticSeverity::Warning)
            .count();
        let d_str = format!("✕ {errs}  ▲ {warns}");
        let dw = 78.0 * s;
        scene.text(
            left_x,
            sb.y + 5.5 * s,
            dw,
            18.0 * s,
            11.0 * s,
            d_str,
            if errs > 0 { t.status_error } else { t.status_warn },
            true,
        );
        left_x += dw + 8.0 * s;
    }

    if let Some(remote) = ui.remote_workspace {
        let ssh_label = format!("SSH: {}", remote.target.display_spec());
        let sw = (ssh_label.chars().count() as f32 * 6.5 + 14.0) * s;
        scene.rounded_rect(
            left_x,
            sb.y + 3.0 * s,
            sw,
            sb.h - 6.0 * s,
            3.0 * s,
            t.bg_tab_active,
            1.0,
            t.border_focus,
        );
        scene.text(
            left_x + 6.0 * s,
            sb.y + 5.0 * s,
            sw - 8.0 * s,
            16.0 * s,
            10.0 * s,
            ssh_label,
            t.border_focus,
            true,
        );
        left_x += sw + 8.0 * s;
    }

    if ui.tabs.get(ui.active_tab).is_some_and(TextBuffer::is_large_file) {
        let lf_w = 78.0 * s;
        scene.rounded_rect(
            left_x,
            sb.y + 3.0 * s,
            lf_w,
            sb.h - 6.0 * s,
            3.0 * s,
            t.bg_tab_active,
            1.0,
            t.status_warn,
        );
        scene.text(
            left_x + 7.0 * s,
            sb.y + 5.0 * s,
            lf_w - 10.0 * s,
            16.0 * s,
            10.0 * s,
            "LARGE FILE",
            t.status_warn,
            true,
        );
        left_x += lf_w + 8.0 * s;
    }

    if ui.debug_panel.is_running {
        let dbg_label = if ui.debug_panel.is_paused {
            "⏸ DEBUG: PAUSED"
        } else {
            "▶ DEBUG: RUNNING"
        };
        let dw = (dbg_label.chars().count() as f32 * 6.8 + 10.0) * s;
        scene.text(
            left_x,
            sb.y + 5.5 * s,
            dw,
            18.0 * s,
            11.0 * s,
            dbg_label,
            if ui.debug_panel.is_paused {
                t.status_warn
            } else {
                t.status_ok
            },
            true,
        );
        left_x += dw + 8.0 * s;
    }

    let right_info = if let Some(media) = ui.active_media {
        match media.kind {
            MediaKind::Image => {
                if media.metadata.width > 0 {
                    format!(
                        "{}  ·  {}×{}  ·  {}  ·  {}",
                        media.metadata.format_label,
                        media.metadata.width,
                        media.metadata.height,
                        format_bytes(media.metadata.file_size),
                        ui.theme.name
                    )
                } else {
                    format!(
                        "{}  ·  {}  ·  {}",
                        media.metadata.format_label,
                        format_bytes(media.metadata.file_size),
                        ui.theme.name
                    )
                }
            }
            MediaKind::Audio => {
                format!(
                    "{}  ·  {} / {}  ·  {}  ·  {}",
                    media.metadata.format_label,
                    format_time(media.current_time),
                    format_time(media.metadata.duration_secs),
                    format_bytes(media.metadata.file_size),
                    ui.theme.name
                )
            }
            MediaKind::Video => {
                format!(
                    "{}  ·  {}×{}  ·  {} / {}  ·  {}",
                    media.metadata.format_label,
                    media.metadata.width,
                    media.metadata.height,
                    format_time(media.current_time),
                    format_time(media.metadata.duration_secs),
                    ui.theme.name
                )
            }
        }
    } else if let Some(buf) = ui.tabs.get(ui.active_tab) {
        let indent_label = if buf.language.uses_tabs() {
            format!("Tab: {}", ui.config.tab_size)
        } else {
            format!("Spaces: {}", ui.config.tab_size)
        };
        let wrap_tag = if ui.config.word_wrap { "  ·  Wrap" } else { "" };
        let cursors_tag = if buf.cursor_count() > 1 {
            format!("  ·  {} cursors", buf.cursor_count())
        } else {
            String::new()
        };
        let blame_tag = ui
            .git_panel
            .current_blame
            .as_ref()
            .map(|b| format!("  ·  {}", b.author))
            .unwrap_or_default();
        format!(
            "{}  ·  {} · {}  ·  {}  ·  Ln {}, Col {}{}{}{}  ·  {}",
            buf.language.display_name(),
            buf.encoding.display_name(),
            buf.line_ending.display_name(),
            indent_label,
            buf.cursor.line + 1,
            buf.cursor.col + 1,
            cursors_tag,
            wrap_tag,
            blame_tag,
            ui.theme.name
        )
    } else {
        format!(
            "AutoSave: {}  ·  {}",
            ui.config.auto_save.display_name(),
            ui.theme.name
        )
    };
    let right_est_w = (right_info.chars().count() as f32 * 6.8 * s + 20.0 * s).min(sb.w * 0.62);
    let right_x = (sb.x + sb.w - right_est_w - 8.0 * s).max(left_x + 12.0 * s);

    // Show active line diagnostic message or status message in middle space
    let cur_diag_msg = ui.tabs.get(ui.active_tab).and_then(|buf| {
        ui.diagnostics
            .iter()
            .find(|d| d.line == buf.cursor.line)
            .map(|d| d.message.as_str())
    });
    let center_msg = cur_diag_msg.unwrap_or(ui.status_message);
    if !center_msg.is_empty() {
        let avail_w = (right_x - left_x - 14.0 * s).max(0.0);
        if avail_w > 60.0 * s {
            let toast_a = if cur_diag_msg.is_none() {
                ui.anim.status_toast_alpha()
            } else {
                0.0
            };
            if toast_a > 0.02 {
                let msg_w = (center_msg.chars().count() as f32 * 6.8 * s + 16.0 * s).min(avail_w);
                scene.rounded_rect(
                    left_x - 4.0 * s,
                    sb.y + 3.5 * s,
                    msg_w,
                    sb.h - 7.0 * s,
                    4.0 * s,
                    t.status_ok.with_alpha_f32(0.16 * toast_a),
                    1.0 * s,
                    t.status_ok.with_alpha_f32(0.45 * toast_a),
                );
                scene.text(
                    left_x + 4.0 * s,
                    sb.y + 5.5 * s,
                    (msg_w - 8.0 * s).max(20.0),
                    18.0 * s,
                    11.0 * s,
                    center_msg,
                    t.text_muted.lerp(t.status_ok, toast_a),
                    false,
                );
            } else {
                scene.text(
                    left_x,
                    sb.y + 5.5 * s,
                    avail_w,
                    18.0 * s,
                    11.0 * s,
                    center_msg,
                    if cur_diag_msg.is_some() {
                        t.status_warn
                    } else {
                        t.text_muted
                    },
                    false,
                );
            }
        }
    }

    scene.ui_text(
        right_x,
        sb.y + 3.0 * s,
        (sb.x + sb.w - right_x - 8.0 * s).max(40.0),
        18.0 * s,
        11.0 * s,
        right_info,
        t.text_secondary,
        false,
    );

    // -------------------------------------------------------------------------
    // 8. Global Menu Dropdown Overlay
    // -------------------------------------------------------------------------
    if let Some(kind) = ui.active_top_menu {
        let items = kind.items();
        let (rect, row_h) = layout.dropdown_rect(kind, items.len());
        let mp = ui.anim.menu_open.value().clamp(0.0, 1.0);
        draw_popup_menu(&mut scene, rect, row_h, &items, mx, my, t, s, mp);
    }

    // -------------------------------------------------------------------------
    // 9. Explorer Right-Click Context Menu Overlay
    // -------------------------------------------------------------------------
    if let Some(ctx) = ui.context_menu {
        let (rect, row_h) = layout.context_menu_rect(ctx, width, height);
        let mp = ui.anim.menu_open.value().clamp(0.0, 1.0);
        draw_popup_menu(&mut scene, rect, row_h, &ctx.items, mx, my, t, s, mp);
    }

    // -------------------------------------------------------------------------
    // 10. Command Palette / Quick Open / Workspace Search / Prompts Overlay
    // -------------------------------------------------------------------------
    if ui.palette.open {
        let pp = ui.anim.palette_open.value().clamp(0.0, 1.0);
        let slide_y = (1.0 - pp) * (-9.0 * s);
        scene.overlay_rect(
            0.0,
            0.0,
            width,
            height,
            Color::rgba(4, 6, 10, (145.0 * pp).round() as u8),
        );

        let filtered = ui.palette.filtered();
        let is_prompt = ui.palette.is_text_prompt();
        let max_items = if is_prompt { 1 } else { filtered.len().min(10).max(1) };
        let (modal, input_h, row_h) = layout.palette_metrics(width, max_items);
        let (px, py, pw, ph) = (modal.x, modal.y + slide_y, modal.w, modal.h);

        scene.overlay_shadow_alpha(px, py, pw, ph, 10.0 * s, s, pp);
        scene.overlay_rounded_rect(
            px,
            py,
            pw,
            ph,
            8.0 * s,
            t.bg_palette.with_alpha_f32(pp),
            1.0 * s,
            t.border.with_alpha_f32(pp),
        );
        scene.overlay_rect(
            px + 1.0 * s,
            py + input_h,
            pw - 2.0 * s,
            1.0,
            t.border.with_alpha_f32(pp),
        );

        let target_label = ui
            .selected_dir
            .and_then(|d| d.strip_prefix(&ui.file_tree.root).ok())
            .map(|p| p.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .map(|p| format!("{p}/"))
            .unwrap_or_else(|| format!("{}/", ui.file_tree.root_name().to_lowercase()));

        let (prefix, placeholder) = match &ui.palette.mode {
            PaletteMode::Commands => (
                "> ".to_string(),
                "Type a command (Theme, Settings, New Window...)".to_string(),
            ),
            PaletteMode::QuickOpen => (
                "\u{ea6d} ".to_string(),
                "Type a file name to open...".to_string(),
            ),
            PaletteMode::WorkspaceSearch => (
                "\u{ea6d} Find in workspace: ".to_string(),
                "Type text to search across all files...".to_string(),
            ),
            PaletteMode::WorkspaceSymbols => (
                "# ".to_string(),
                "Type a symbol name across workspace...".to_string(),
            ),
            PaletteMode::GitSwitchBranch => (
                "⎇ Branch: ".to_string(),
                "Select a git branch to checkout...".to_string(),
            ),
            PaletteMode::NewFile => (
                format!("\u{f15c} {target_label}"),
                "filename.rs (Enter to create)".to_string(),
            ),
            PaletteMode::NewFolder => (
                format!("\u{f07b} {target_label}"),
                "folder_name (Enter to create)".to_string(),
            ),
            PaletteMode::Rename(_) => (
                "Rename: ".to_string(),
                "New name (Enter to rename)".to_string(),
            ),
            PaletteMode::OpenFolder => (
                "\u{f07c} Open Folder: ".to_string(),
                "/path/to/project (Enter to open)".to_string(),
            ),
            PaletteMode::InstallPluginGit => (
                "Git Plugin URL: ".to_string(),
                "https://github.com/user/ride-plugin.git (Enter to install)".to_string(),
            ),
            PaletteMode::ScaffoldPlugin => (
                "New Plugin: ".to_string(),
                "my-plugin or my-plugin: Display Name (Enter to scaffold)".to_string(),
            ),
            PaletteMode::RemoteConnect => (
                "SSH Remote: ".to_string(),
                "user@host:/path or ssh://user@host/path (Enter to connect)".to_string(),
            ),
        };
        let prompt_text = if ui.palette.query.is_empty() {
            format!("{prefix}{placeholder}")
        } else {
            format!("{prefix}{}|", ui.palette.query)
        };
        scene.overlay_text(
            px + 14.0 * s,
            py + 11.0 * s,
            pw - 28.0 * s,
            24.0 * s,
            13.0 * s,
            prompt_text,
            if ui.palette.query.is_empty() {
                t.text_muted
            } else {
                t.text_primary
            },
            false,
        );

        if is_prompt {
            let hint = match &ui.palette.mode {
                PaletteMode::NewFile => "Press Enter to create & open file, Esc to cancel",
                PaletteMode::NewFolder => "Press Enter to create folder, Esc to cancel",
                PaletteMode::Rename(_) => "Press Enter to rename, Esc to cancel",
                PaletteMode::OpenFolder => "Press Enter to switch workspace folder, Esc to cancel",
                PaletteMode::InstallPluginGit => "Press Enter to clone & install plugin, Esc to cancel",
                PaletteMode::ScaffoldPlugin => "Press Enter to scaffold plugin in .ride/plugins/, Esc to cancel",
                PaletteMode::RemoteConnect => "Press Enter to connect SSH workspace, Esc to cancel",
                _ => "",
            };
            scene.overlay_text(
                px + 16.0 * s,
                py + input_h + 10.0 * s,
                pw - 32.0 * s,
                row_h,
                12.0 * s,
                hint,
                t.text_muted,
                false,
            );
        } else if filtered.is_empty() {
            scene.overlay_text(
                px + 16.0 * s,
                py + input_h + 10.0 * s,
                pw - 32.0 * s,
                row_h,
                12.5 * s,
                "No matches found",
                t.text_muted,
                false,
            );
        } else {
            let selected = ui.palette.selected.min(filtered.len() - 1);
            let start = ui.palette.scroll_offset.min(filtered.len().saturating_sub(1));
            // Smoothly sliding palette selection highlight
            let sel_pill_y = py + input_h + 6.0 * s + ui.anim.palette_sel_y.value() * row_h;
            scene.overlay_rounded_rect(
                px + 8.0 * s,
                sel_pill_y,
                pw - 16.0 * s,
                row_h - 2.0 * s,
                6.0 * s,
                t.bg_tab_active.with_alpha_f32(pp),
                1.0 * s,
                t.accent_muted.with_alpha_f32(pp),
            );
            for (vis_i, item) in filtered.iter().skip(start).take(10).enumerate() {
                let abs_i = start + vis_i;
                let ry = py + input_h + 6.0 * s + vis_i as f32 * row_h;
                let is_sel = abs_i == selected;
                scene.overlay_text(
                    px + 18.0 * s,
                    ry + 6.0 * s,
                    pw - 110.0 * s,
                    row_h,
                    12.0 * s,
                    item.label.clone(),
                    if is_sel { t.border_focus } else { t.text_primary },
                    is_sel,
                );
                if !item.shortcut.is_empty() {
                    scene.overlay_text(
                        px + pw - 96.0 * s,
                        ry + 6.0 * s,
                        84.0 * s,
                        row_h,
                        11.0 * s,
                        item.shortcut.clone(),
                        t.text_muted,
                        false,
                    );
                }
            }
        }
    }

    // Dragging ghost badge for Explorer drag-and-drop
    if let Some(src) = ui.dragging_file {
        let name = src
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("item");
        let target_suffix = ui
            .drop_target_dir
            .and_then(|d| {
                d.strip_prefix(&ui.file_tree.root)
                    .ok()
                    .map(|p| {
                        let s = p.to_string_lossy().to_string();
                        if s.is_empty() {
                            "root/".to_string()
                        } else {
                            format!("{s}/")
                        }
                    })
            })
            .unwrap_or_else(|| "root/".to_string());
        let label = format!("Move {name} → {target_suffix}");
        let bw = (label.chars().count() as f32 * 7.8 * s + 20.0 * s).min(360.0 * s);
        let bh = 26.0 * s;
        let bx = (mx + 14.0 * s).min(width - bw - 8.0 * s);
        let by = (my + 10.0 * s).min(height - bh - 8.0 * s);
        scene.overlay_rounded_rect(bx, by, bw, bh, 6.0 * s, t.bg_palette, 1.5 * s, t.border_focus);
        scene.overlay_text(
            bx + 10.0 * s,
            by + 4.0 * s,
            bw - 16.0 * s,
            bh,
            11.5 * s,
            label,
            t.text_primary,
            true,
        );
    }

    // Hover Tooltips (for Activity Bar, Explorer actions, Title Bar buttons, and Editor Diagnostics)
    if !ui.palette.open
        && ui.active_top_menu.is_none()
        && ui.context_menu.is_none()
        && ui.dragging_file.is_none()
    {
        if let Some((tip_text, tip_x, tip_y, is_error)) = resolve_tooltip(layout, ui, mx, my) {
            draw_tooltip(&mut scene, &tip_text, tip_x, tip_y, width, height, is_error, t, s);
        }
    }

    // Interactive Spotlight Guided Tour overlay (shown after splash completes)
    if let Some(step) = ui.onboarding_step {
        if !ui.anim.splash.is_active() {
            onboarding_hits = draw_onboarding_tour(
                &mut scene,
                layout,
                step,
                width,
                height,
                ui.theme,
                ui.mouse_pos,
                s,
            );
        }
    }

    // Startup Splash Animation (R.Ide/ logo -> orbiting LED strip -> expands into page)
    if ui.anim.splash.is_active() {
        draw_splash_overlay(&mut scene, width, height, s, ui.theme, &ui.anim.splash);
    }

    (scene, settings_hits, media_hits, onboarding_hits, ide_hits)
}

fn resolve_tooltip(
    layout: &Layout,
    ui: &UiSnapshot<'_>,
    mx: f32,
    my: f32,
) -> Option<(String, f32, f32, bool)> {
    let s = layout.scale;

    // 1. Title Bar window controls & Quick Open
    if layout.btn_minimize.contains(mx, my) {
        return Some(("Minimize".into(), layout.btn_minimize.x - 20.0 * s, layout.title_bar.h + 6.0 * s, false));
    }
    if layout.btn_maximize.contains(mx, my) {
        return Some(("Maximize / Restore".into(), layout.btn_maximize.x - 50.0 * s, layout.title_bar.h + 6.0 * s, false));
    }
    if layout.btn_close.contains(mx, my) {
        return Some(("Close".into(), layout.btn_close.x - 30.0 * s, layout.title_bar.h + 6.0 * s, false));
    }
    if layout.btn_quick_open.contains(mx, my) {
        return Some(("Quick Open File (Ctrl+P)".into(), layout.btn_quick_open.x, layout.title_bar.h + 6.0 * s, false));
    }

    // 2. Activity Bar icons
    let ab = layout.activity_bar;
    if ab.contains(mx, my) {
        let tx = ab.x + ab.w + 8.0 * s;
        if layout.btn_settings_activity.contains(mx, my) {
            return Some(("Settings (Ctrl+,)".into(), tx, layout.btn_settings_activity.y + 6.0 * s, false));
        }
        let rel_y = my - ab.y;
        if (6.0 * s..50.0 * s).contains(&rel_y) {
            return Some(("Explorer (Ctrl+B)".into(), tx, ab.y + 16.0 * s, false));
        }
        if (54.0 * s..98.0 * s).contains(&rel_y) {
            return Some(("Search & Replace (Ctrl+Shift+F)".into(), tx, ab.y + 60.0 * s, false));
        }
        if (102.0 * s..146.0 * s).contains(&rel_y) {
            return Some(("Source Control (Git)".into(), tx, ab.y + 108.0 * s, false));
        }
        if (150.0 * s..194.0 * s).contains(&rel_y) {
            return Some(("Run & Debug (F5 / F9)".into(), tx, ab.y + 156.0 * s, false));
        }
        if (198.0 * s..242.0 * s).contains(&rel_y) {
            return Some(("Plugins & Extensions".into(), tx, ab.y + 204.0 * s, false));
        }
    }

    // 3. Sidebar header buttons
    if ui.config.show_sidebar {
        if layout.sidebar_btn_new_file.contains(mx, my) {
            return Some((
                "New File in Selected Folder".into(),
                layout.sidebar_btn_new_file.x,
                layout.sidebar_btn_new_file.y + 28.0 * s,
                false,
            ));
        }
        if layout.sidebar_btn_new_dir.contains(mx, my) {
            return Some((
                "New Folder in Selected Folder".into(),
                layout.sidebar_btn_new_dir.x,
                layout.sidebar_btn_new_dir.y + 28.0 * s,
                false,
            ));
        }
    }

    // 4. Editor diagnostic hover tooltip (hovering over red/yellow underlined token)
    if !ui.settings_open && ui.config.lsp_enabled && !ui.diagnostics.is_empty() && layout.editor.contains(mx, my) {
        if let Some(buf) = ui.tabs.get(ui.active_tab) {
            let pad_top = 4.0 * s;
            let code_x = layout.editor.x + layout.gutter_w + 16.0 * s;
            let hover_line = ((my - layout.editor.y - pad_top + buf.scroll_y).max(0.0)
                / layout.line_height) as usize;
            if ui.suppress_line_diag != Some(hover_line) && mx >= code_x {
                let tab_w = ui.config.tab_size.max(2);
                let h_offset_cols = (buf.scroll_x / layout.char_width).floor().max(0.0) as usize;
                let hover_vis = h_offset_cols + ((mx - code_x) / layout.char_width) as usize;
                let hover_col = buf.char_col_from_visual(hover_line, hover_vis, tab_w);
                if let Some(diag) = ui.diagnostics.iter().find(|d| {
                    d.line == hover_line && hover_col >= d.start_col && hover_col <= d.end_col + 1
                }) {
                    let y = layout.editor.y
                        + pad_top
                        + (hover_line as f32 * layout.line_height)
                        - buf.scroll_y
                        + layout.line_height
                        + 4.0 * s;
                    let d_vis = buf.visual_col(hover_line, diag.start_col, tab_w);
                    let x = code_x + (d_vis.saturating_sub(h_offset_cols)) as f32 * layout.char_width;
                    let is_err = diag.severity == DiagnosticSeverity::Error;
                    return Some((diag.message.clone(), x, y, is_err));
                }
            }
        }
    }

    None
}

#[allow(clippy::too_many_arguments)]
fn draw_tooltip(
    scene: &mut Scene,
    text: &str,
    x: f32,
    y: f32,
    win_w: f32,
    win_h: f32,
    is_error: bool,
    t: &ride_core::UiColors,
    s: f32,
) {
    let w = (text.chars().count() as f32 * 7.2 * s + 22.0 * s).min(win_w - 24.0 * s);
    let h = 26.0 * s;
    let clamped_x = x.clamp(8.0 * s, (win_w - w - 8.0 * s).max(8.0 * s));
    let clamped_y = if y + h > win_h - 32.0 * s {
        (y - h - 24.0 * s).max(8.0 * s)
    } else {
        y.max(8.0 * s)
    };
    let border_col = if is_error {
        Color::rgba(t.status_error.r, t.status_error.g, t.status_error.b, 160)
    } else {
        Color::rgba(52, 55, 68, 220)
    };
    scene.overlay_shadow(clamped_x, clamped_y, w, h, 5.0 * s, s);
    scene.overlay_rounded_rect(
        clamped_x,
        clamped_y,
        w,
        h,
        5.0 * s,
        Color::rgba(20, 21, 27, 250),
        1.0 * s,
        border_col,
    );
    scene.overlay_text(
        clamped_x + 10.0 * s,
        clamped_y + 4.5 * s,
        w - 18.0 * s,
        h,
        11.0 * s,
        text.to_string(),
        if is_error { t.text_primary } else { t.text_secondary },
        false,
    );
}

#[allow(clippy::too_many_arguments)]
#[allow(clippy::too_many_arguments)]
fn draw_popup_menu(
    scene: &mut Scene,
    mut rect: Rect,
    row_h: f32,
    items: &[MenuItem],
    mx: f32,
    my: f32,
    t: &ride_core::UiColors,
    s: f32,
    open_p: f32,
) {
    let p = open_p.clamp(0.0, 1.0);
    rect.y += (1.0 - p) * (-4.5 * s);
    scene.overlay_shadow_alpha(rect.x, rect.y, rect.w, rect.h, 8.0 * s, s, p);
    scene.overlay_rounded_rect(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        6.0 * s,
        t.bg_palette.with_alpha_f32(p),
        1.0 * s,
        t.border.with_alpha_f32(p),
    );
    for (i, item) in items.iter().enumerate() {
        let ry = rect.y + 6.0 * s + i as f32 * row_h;
        let r = Rect {
            x: rect.x + 6.0 * s,
            y: ry,
            w: rect.w - 12.0 * s,
            h: row_h - 2.0 * s,
        };
        let hover = r.contains(mx, my);
        if hover {
            scene.overlay_rounded_rect(
                r.x,
                r.y,
                r.w,
                r.h,
                5.0 * s,
                if item.danger {
                    Color::rgba(255, 107, 107, 45)
                } else {
                    t.bg_hover
                },
                0.0,
                t.border,
            );
        }
        let fg = if item.danger {
            t.status_error
        } else if hover {
            t.text_primary
        } else {
            t.text_secondary
        };
        scene.overlay_text(
            r.x + 10.0 * s,
            r.y + 5.0 * s,
            r.w - 78.0 * s,
            r.h,
            12.0 * s,
            item.label.clone(),
            fg,
            hover,
        );
        if !item.shortcut.is_empty() {
            scene.overlay_text(
                r.x + r.w - 74.0 * s,
                r.y + 5.5 * s,
                68.0 * s,
                r.h,
                10.5 * s,
                item.shortcut.clone(),
                t.text_muted,
                false,
            );
        }
        if item.separator_after && i + 1 < items.len() {
            scene.overlay_rect(
                rect.x + 10.0 * s,
                ry + row_h - 1.0,
                rect.w - 20.0 * s,
                1.0,
                Color::rgba(t.border.r, t.border.g, t.border.b, 150),
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_mac_dot(
    scene: &mut Scene,
    rect: Rect,
    color: Color,
    hover_color: Color,
    group_hover: bool,
    self_hover: bool,
    symbol: &str,
    scale: f32,
) {
    let fill = if self_hover { hover_color } else { color };
    scene.rounded_rect(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        rect.w * 0.5,
        fill,
        0.0,
        fill,
    );
    if group_hover {
        scene.text(
            rect.x + 4.0 * scale,
            rect.y - 0.5 * scale,
            rect.w,
            rect.h + 2.0 * scale,
            13.0 * scale,
            symbol,
            Color::rgba(20, 16, 16, 230),
            true,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_scrollbar(
    scene: &mut Scene,
    x: f32,
    y: f32,
    w: f32,
    track_h: f32,
    content_h: f32,
    scroll_y: f32,
    color: Color,
    scale: f32,
) {
    if content_h <= track_h + 1.0 || track_h < 20.0 {
        return;
    }
    let ratio = (track_h / content_h).clamp(0.08, 1.0);
    let thumb_h = (track_h * ratio).max(24.0 * scale);
    let max_scroll = (content_h - track_h).max(1.0);
    let progress = (scroll_y / max_scroll).clamp(0.0, 1.0);
    let thumb_y = y + progress * (track_h - thumb_h);
    scene.rounded_rect(
        x,
        thumb_y,
        w,
        thumb_h,
        w * 0.5,
        Color::rgba(color.r, color.g, color.b, 175),
        0.0,
        color,
    );
}

/// Extension-aware icon tint colors modeled after VS Code Dark Modern.
pub fn file_icon_color(
    path: &Path,
    syntax: &ride_core::SyntaxColors,
    ui: &ride_core::UiColors,
) -> Color {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    match ext.as_deref() {
        Some("rs") => Color::rgba(222, 165, 132, 255),
        Some("js" | "mjs" | "cjs" | "jsx") => Color::rgba(241, 224, 90, 255),
        Some("ts" | "mts" | "cts" | "tsx") => Color::rgba(49, 120, 198, 255),
        Some("py" | "pyi") => Color::rgba(53, 114, 165, 255),
        Some("c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "hh") => Color::rgba(86, 156, 214, 255),
        Some("go") => Color::rgba(0, 173, 216, 255),
        Some("java") => Color::rgba(176, 114, 25, 255),
        Some("html" | "htm" | "xml") => Color::rgba(227, 76, 38, 255),
        Some("css" | "scss") => Color::rgba(86, 156, 214, 255),
        Some("json" | "jsonc") => Color::rgba(203, 203, 65, 255),
        Some("toml" | "yaml" | "yml" | "ini") => Color::rgba(156, 220, 254, 255),
        Some("md" | "markdown") => Color::rgba(81, 154, 186, 255),
        Some("sh" | "bash" | "zsh") => syntax.comment,
        _ => ui.text_secondary,
    }
}

/// Monochrome Nerd Font icons (crisp solid/filled folder & file shapes).
pub fn monochrome_file_icon(path: &Path, is_dir: bool, expanded: bool) -> &'static str {
    if is_dir {
        return if expanded { "\u{f07c}" } else { "\u{f07b}" };
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());

    if let Some(kind) = classify_media(path) {
        return match kind {
            MediaKind::Image => "\u{f021f}",
            MediaKind::Audio => "\u{f001}",
            MediaKind::Video => "\u{f03d}",
        };
    }

    match ext.as_deref() {
        Some("rs") => "\u{e7a8}",
        Some("js" | "mjs" | "cjs" | "jsx") => "\u{e74e}",
        Some("ts" | "mts" | "cts" | "tsx") => "\u{e628}",
        Some("py" | "pyi") => "\u{e73c}",
        Some("c" | "h") => "\u{e61e}",
        Some("cpp" | "cc" | "cxx" | "hpp" | "hh") => "\u{e61d}",
        Some("go") => "\u{e627}",
        Some("java") => "\u{e738}",
        Some("html" | "htm" | "xml") => "\u{e736}",
        Some("css" | "scss") => "\u{e749}",
        Some("json" | "jsonc") => "\u{e60b}",
        Some("toml" | "yaml" | "yml" | "ini") => "\u{e615}",
        Some("md" | "markdown") => "\u{e73e}",
        Some("sh" | "bash" | "zsh") => "\u{f489}",
        Some("png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "ico") => "\u{f021f}",
        _ => "\u{f15c}",
    }
}
