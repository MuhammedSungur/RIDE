use crate::palette::{CommandPalette, PaletteMode};
use crate::terminal::EmbeddedTerminal;
use ride_core::{Color, FileTree, SearchMatch, TextBuffer, Theme};
use ride_render::{Scene, TextSpan};
use ride_syntax::highlight_line;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusTarget {
    Editor,
    Terminal,
    Palette,
    Find,
}

#[derive(Debug, Clone, Copy)]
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
    pub btn_close: Rect,
    pub btn_minimize: Rect,
    pub btn_maximize: Rect,
    pub btn_quick_open: Rect,
    pub activity_bar: Rect,
    pub sidebar: Rect,
    pub sidebar_btn_new_file: Rect,
    pub sidebar_btn_new_dir: Rect,
    pub tab_bar: Rect,
    pub breadcrumb: Rect,
    pub editor: Rect,
    pub gutter_w: f32,
    pub terminal: Rect,
    pub status_bar: Rect,
    pub font_size: f32,
    pub line_height: f32,
    pub char_width: f32,
    pub sidebar_row_h: f32,
    pub tab_width: f32,
}

impl Layout {
    #[allow(clippy::too_many_arguments)]
    pub fn compute(
        width: f32,
        height: f32,
        scale: f32,
        show_sidebar: bool,
        show_terminal: bool,
        sidebar_width_logical: f32,
        terminal_height_logical: f32,
        base_font_size: f32,
        has_active_tab: bool,
    ) -> Self {
        let s = scale.max(1.0);
        let title_h = 38.0 * s;
        let activity_w = 46.0 * s;
        let sidebar_w = if show_sidebar {
            (sidebar_width_logical * s).clamp(160.0 * s, (width * 0.45).max(160.0 * s))
        } else {
            0.0
        };
        let status_h = 26.0 * s;
        let tab_h = 34.0 * s;
        let bread_h = if has_active_tab { 24.0 * s } else { 0.0 };

        let body_y = title_h;
        let body_h = (height - title_h - status_h).max(0.0);
        let term_h = if show_terminal {
            (terminal_height_logical * s)
                .clamp(90.0 * s, (body_h - tab_h - bread_h - 100.0 * s).max(90.0 * s))
                .min((body_h - tab_h - bread_h).max(0.0))
        } else {
            0.0
        };

        let main_x = activity_w + sidebar_w;
        let main_w = (width - main_x).max(0.0);
        let editor_h = (body_h - tab_h - bread_h - term_h).max(0.0);

        let font_size = base_font_size * s;
        let line_height = (font_size * 1.48).round();
        let char_width = font_size * 0.60;

        // macOS-style traffic-light dots on the TOP-RIGHT: Minimize (Yellow), Maximize (Green), Close (Red)
        let dot_d = 17.0 * s;
        let dot_y = (title_h - dot_d) * 0.5;
        let btn_close = Rect {
            x: (width - 14.0 * s - dot_d).max(96.0 * s),
            y: dot_y,
            w: dot_d,
            h: dot_d,
        };
        let btn_maximize = Rect {
            x: (btn_close.x - 25.0 * s).max(68.0 * s),
            y: dot_y,
            w: dot_d,
            h: dot_d,
        };
        let btn_minimize = Rect {
            x: (btn_maximize.x - 25.0 * s).max(40.0 * s),
            y: dot_y,
            w: dot_d,
            h: dot_d,
        };

        let quick_w = 156.0 * s;
        let btn_quick_open = Rect {
            x: 12.0 * s,
            y: 6.0 * s,
            w: quick_w,
            h: title_h - 12.0 * s,
        };

        let sidebar_btn_new_file = Rect {
            x: activity_w + sidebar_w - 50.0 * s,
            y: body_y + 6.0 * s,
            w: 22.0 * s,
            h: 22.0 * s,
        };
        let sidebar_btn_new_dir = Rect {
            x: activity_w + sidebar_w - 26.0 * s,
            y: body_y + 6.0 * s,
            w: 22.0 * s,
            h: 22.0 * s,
        };

        Self {
            scale: s,
            title_bar: Rect {
                x: 0.0,
                y: 0.0,
                w: width,
                h: title_h,
            },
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
            sidebar: Rect {
                x: activity_w,
                y: body_y,
                w: sidebar_w,
                h: body_h,
            },
            sidebar_btn_new_file,
            sidebar_btn_new_dir,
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
            editor: Rect {
                x: main_x,
                y: body_y + tab_h + bread_h,
                w: main_w,
                h: editor_h,
            },
            gutter_w: 68.0 * s,
            terminal: Rect {
                x: main_x,
                y: body_y + tab_h + bread_h + editor_h,
                w: main_w,
                h: term_h,
            },
            status_bar: Rect {
                x: 0.0,
                y: title_h + body_h,
                w: width,
                h: status_h,
            },
            font_size,
            line_height,
            char_width,
            sidebar_row_h: 27.0 * s,
            tab_width: 162.0 * s,
        }
    }

    pub fn terminal_grid_size(&self) -> (u16, u16) {
        let s = self.scale;
        let term_header_h = 28.0 * s;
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
        let pw = (560.0 * s).min(width - 40.0 * s);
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
}

pub struct UiSnapshot<'a> {
    pub theme: &'a Theme,
    pub tabs: &'a [TextBuffer],
    pub active_tab: usize,
    pub file_tree: &'a FileTree,
    pub terminal: Option<&'a EmbeddedTerminal>,
    pub palette: &'a CommandPalette,
    pub focus: FocusTarget,
    pub show_sidebar: bool,
    pub show_terminal: bool,
    pub status_message: &'a str,
    pub mouse_pos: (f32, f32),
    pub selected_dir: Option<&'a Path>,
    pub dragging_file: Option<&'a Path>,
    pub drop_target_dir: Option<&'a Path>,
    pub find_open: bool,
    pub find_query: &'a str,
    pub find_matches: &'a [SearchMatch],
    pub find_index: usize,
}

pub fn build_scene(layout: &Layout, ui: &UiSnapshot<'_>, width: f32, height: f32) -> Scene {
    let t = &ui.theme.ui;
    let s = layout.scale;
    let (mx, my) = ui.mouse_pos;
    let mut scene = Scene::new(t.bg_editor);

    // -------------------------------------------------------------------------
    // 1. Custom macOS-style Title Bar (R.IDE)
    // -------------------------------------------------------------------------
    let tb_top = layout.title_bar;
    scene.rect(tb_top.x, tb_top.y, tb_top.w, tb_top.h, t.bg_title_bar);
    scene.rect(tb_top.x, tb_top.y + tb_top.h - 1.0, tb_top.w, 1.0, t.border);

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

    // Centered brand title: R.IDE · WORKSPACE
    let center_label = format!("R.IDE  ·  {}", ui.file_tree.root_name());
    let est_w = center_label.chars().count() as f32 * 8.2 * s;
    let cx = ((width - est_w) * 0.5).max(180.0 * s);
    scene.rich_text(
        cx,
        8.0 * s,
        (layout.btn_minimize.x - cx - 16.0 * s).max(120.0 * s),
        22.0 * s,
        13.5 * s,
        20.0 * s,
        vec![
            TextSpan {
                text: "R.IDE".to_string(),
                color: t.accent,
                bold: true,
            },
            TextSpan {
                text: format!("  ·  {}", ui.file_tree.root_name()),
                color: t.text_secondary,
                bold: false,
            },
        ],
    );

    // Right-side Quick Open pill button -> Left-side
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
        qo.y + 4.0 * s,
        qo.w - 16.0 * s,
        qo.h,
        11.5 * s,
        "\u{ea6d}  Search   Ctrl+P",
        if qo_hover { t.text_primary } else { t.text_muted },
        false,
    );

    // -------------------------------------------------------------------------
    // 2. Activity Bar (Monochrome Line Icons)
    // -------------------------------------------------------------------------
    let ab = layout.activity_bar;
    scene.rect(ab.x, ab.y, ab.w, ab.h, t.bg_activity_bar);
    scene.rect(ab.x + ab.w - 1.0, ab.y, 1.0, ab.h, t.border);

    let act_items = [
        (ab.y + 10.0 * s, "\u{eae9}", ui.show_sidebar),
        (ab.y + 54.0 * s, "\u{ea6d}", ui.palette.open && ui.palette.mode == PaletteMode::QuickOpen),
        (ab.y + 98.0 * s, "\u{ea85}", ui.show_terminal),
        (ab.y + 142.0 * s, "\u{ea6c}", ui.palette.open && ui.palette.mode == PaletteMode::Commands),
    ];
    for (iy, icon, active) in act_items {
        let btn = Rect {
            x: ab.x + 4.0 * s,
            y: iy,
            w: ab.w - 9.0 * s,
            h: 38.0 * s,
        };
        let hovered = btn.contains(mx, my);
        if hovered && !active {
            scene.rounded_rect(btn.x, btn.y, btn.w, btn.h, 6.0 * s, t.bg_hover, 0.0, t.border);
        }
        if active {
            scene.rect(ab.x, iy + 6.0 * s, 2.5 * s, 26.0 * s, t.border_focus);
        }
        scene.text(
            ab.x + 13.0 * s,
            iy + 8.0 * s,
            28.0 * s,
            26.0 * s,
            17.5 * s,
            icon,
            if active {
                t.text_primary
            } else if hovered {
                t.text_secondary
            } else {
                t.text_muted
            },
            false,
        );
    }

    // -------------------------------------------------------------------------
    // 3. Sidebar (Explorer with Monochrome Line Icons)
    // -------------------------------------------------------------------------
    if ui.show_sidebar && layout.sidebar.w > 1.0 {
        let sb = layout.sidebar;
        scene.rect(sb.x, sb.y, sb.w, sb.h, t.bg_sidebar);
        let resize_hover = layout.sidebar_resize_hit(mx, my);
        scene.rect(
            sb.x + sb.w - 1.0,
            sb.y,
            if resize_hover { 2.0 * s } else { 1.0 },
            sb.h,
            if resize_hover { t.border_focus } else { t.border },
        );

        let header_h = 34.0 * s;
        scene.rect(sb.x, sb.y + header_h - 1.0, sb.w, 1.0, t.border);
        scene.text(
            sb.x + 12.0 * s,
            sb.y + 9.0 * s,
            sb.w - 68.0 * s,
            20.0 * s,
            11.0 * s,
            "EXPLORER",
            t.text_muted,
            true,
        );

        // +File and +Folder monochrome action buttons
        let nf = layout.sidebar_btn_new_file;
        let nf_h = nf.contains(mx, my);
        if nf_h {
            scene.rounded_rect(nf.x, nf.y, nf.w, nf.h, 4.0 * s, t.bg_hover, 0.0, t.border);
        }
        scene.text(
            nf.x + 4.0 * s,
            nf.y + 2.0 * s,
            nf.w,
            nf.h,
            13.0 * s,
            "\u{ea7b}",
            if nf_h { t.text_primary } else { t.text_muted },
            false,
        );

        let nd = layout.sidebar_btn_new_dir;
        let nd_h = nd.contains(mx, my);
        if nd_h {
            scene.rounded_rect(nd.x, nd.y, nd.w, nd.h, 4.0 * s, t.bg_hover, 0.0, t.border);
        }
        scene.text(
            nd.x + 4.0 * s,
            nd.y + 2.0 * s,
            nd.w,
            nd.h,
            13.0 * s,
            "\u{ea83}",
            if nd_h { t.text_primary } else { t.text_muted },
            false,
        );

        let active_path = ui.tabs.get(ui.active_tab).and_then(|b| b.path.as_ref());
        let list_top = sb.y + header_h + 6.0 * s;
        let list_h = (sb.h - header_h - 8.0 * s).max(1.0);
        let visible_rows = (list_h / layout.sidebar_row_h).ceil() as usize;
        let start_idx = (ui.file_tree.scroll_y / layout.sidebar_row_h).max(0.0) as usize;

        for (i, entry) in ui
            .file_tree
            .entries
            .iter()
            .skip(start_idx)
            .take(visible_rows)
            .enumerate()
        {
            let row_y = list_top + i as f32 * layout.sidebar_row_h;
            if row_y + layout.sidebar_row_h > sb.y + sb.h {
                break;
            }
            let row_rect = Rect {
                x: sb.x + 6.0 * s,
                y: row_y,
                w: sb.w - 14.0 * s,
                h: layout.sidebar_row_h - 2.0 * s,
            };
            let is_active = active_path.is_some_and(|p| p == &entry.path);
            let is_selected_dir = entry.is_dir && ui.selected_dir.is_some_and(|d| d == entry.path);
            let is_drop_target = ui.drop_target_dir.is_some_and(|d| {
                if entry.is_dir {
                    d == entry.path
                } else {
                    entry.path.parent().is_some_and(|p| p == d)
                }
            });
            let is_hovered = row_rect.contains(mx, my);

            // Subtle depth background tint for nested items inside folders
            if entry.depth > 0 && !is_active && !is_hovered && !is_drop_target {
                let tint_alpha = (18 + (entry.depth.min(4) as u8) * 10).min(60);
                scene.rect(
                    sb.x + 1.0,
                    row_y,
                    sb.w - 2.0,
                    layout.sidebar_row_h,
                    Color::rgba(7, 9, 14, tint_alpha),
                );
            }

            if is_drop_target && entry.is_dir {
                scene.rounded_rect(
                    row_rect.x,
                    row_rect.y,
                    row_rect.w,
                    row_rect.h,
                    4.0 * s,
                    Color::rgba(t.border_focus.r, t.border_focus.g, t.border_focus.b, 42),
                    1.5 * s,
                    t.border_focus,
                );
            } else if is_active || is_selected_dir {
                scene.rounded_rect(
                    row_rect.x,
                    row_rect.y,
                    row_rect.w,
                    row_rect.h,
                    5.0 * s,
                    Color::rgba(36, 38, 48, 255),
                    1.0 * s,
                    if is_selected_dir {
                        Color::rgba(t.border_focus.r, t.border_focus.g, t.border_focus.b, 140)
                    } else {
                        Color::rgba(t.accent.r, t.accent.g, t.accent.b, 110)
                    },
                );
                scene.rect(
                    row_rect.x,
                    row_rect.y + 4.0 * s,
                    2.5 * s,
                    row_rect.h - 8.0 * s,
                    if is_selected_dir { t.border_focus } else { t.accent },
                );
            } else if is_hovered {
                scene.rounded_rect(
                    row_rect.x,
                    row_rect.y,
                    row_rect.w,
                    row_rect.h,
                    4.0 * s,
                    t.bg_hover,
                    0.0,
                    t.border,
                );
            }

            // Tree hierarchy vertical & horizontal branch lines (proper ├─ and └─ termination)
            let abs_idx = start_idx + i;
            let step_w = 16.0 * s;
            let base_x = sb.x + 12.0 * s;
            let entries_all = &ui.file_tree.entries;
            for d in 0..entry.depth {
                let target_depth = d + 1;
                let mut has_next_sibling = false;
                for next in &entries_all[abs_idx + 1..] {
                    if next.depth < target_depth {
                        break;
                    }
                    if next.depth == target_depth {
                        has_next_sibling = true;
                        break;
                    }
                }

                let line_x = base_x + d as f32 * step_w + 6.0 * s;
                let is_current_level = target_depth == entry.depth;
                let line_color = if is_current_level {
                    Color::rgba(t.border_focus.r, t.border_focus.g, t.border_focus.b, 95)
                } else {
                    Color::rgba(t.border.r, t.border.g, t.border.b, 175)
                };

                if is_current_level {
                    let v_height = if has_next_sibling {
                        layout.sidebar_row_h
                    } else {
                        layout.sidebar_row_h * 0.5 + 0.5 * s
                    };
                    scene.rect(line_x, row_y, 1.0 * s, v_height, line_color);
                } else if has_next_sibling {
                    scene.rect(line_x, row_y, 1.0 * s, layout.sidebar_row_h, line_color);
                }
            }
            if entry.depth > 0 {
                let branch_x = base_x + (entry.depth - 1) as f32 * step_w + 6.0 * s;
                let branch_y = row_y + layout.sidebar_row_h * 0.5;
                scene.rect(
                    branch_x,
                    branch_y,
                    8.0 * s,
                    1.0 * s,
                    Color::rgba(t.border_focus.r, t.border_focus.g, t.border_focus.b, 95),
                );
            }

            let indent = base_x + entry.depth as f32 * step_w;
            let icon = monochrome_file_icon(&entry.path, entry.is_dir, entry.expanded);
            let icon_color = if is_active {
                t.border_focus
            } else if entry.is_dir && entry.expanded {
                ui.theme.syntax.type_name
            } else if entry.is_dir {
                t.text_secondary
            } else if is_hovered {
                t.text_primary
            } else if entry.depth > 0 {
                Color::rgba(148, 163, 184, 235)
            } else {
                t.text_secondary
            };

            let label_color = if is_active {
                t.text_primary
            } else if entry.is_dir {
                if entry.expanded {
                    t.text_primary
                } else {
                    t.text_secondary
                }
            } else if entry.depth > 0 {
                Color::rgba(202, 212, 228, 255)
            } else {
                t.text_primary
            };

            // Large crisp monochrome icon rendered separately so it's clearly visible
            scene.text(
                indent,
                row_y + 2.0 * s,
                22.0 * s,
                layout.sidebar_row_h,
                16.5 * s,
                icon,
                icon_color,
                false,
            );

            // File/folder name aligned cleanly next to the icon
            scene.text(
                indent + 22.0 * s,
                row_y + 4.5 * s,
                (sb.x + sb.w - (indent + 22.0 * s) - 10.0 * s).max(10.0),
                layout.sidebar_row_h,
                12.5 * s,
                entry.name.clone(),
                label_color,
                is_active || (entry.is_dir && entry.expanded),
            );
        }

        // Sidebar Scrollbar
        let total_content_h = ui.file_tree.entries.len() as f32 * layout.sidebar_row_h;
        draw_scrollbar(
            &mut scene,
            sb.x + sb.w - 6.0 * s,
            list_top,
            4.0 * s,
            list_h,
            total_content_h,
            ui.file_tree.scroll_y,
            t.border,
            s,
        );
    }

    // -------------------------------------------------------------------------
    // 4. Tab Bar + Breadcrumb
    // -------------------------------------------------------------------------
    let tb = layout.tab_bar;
    scene.rect(tb.x, tb.y, tb.w, tb.h, t.bg_tab_bar);
    scene.rect(tb.x, tb.y + tb.h - 1.0, tb.w, 1.0, t.border);

    let mut tx = tb.x;
    for (idx, buf) in ui.tabs.iter().enumerate() {
        let tw = layout.tab_width;
        if tx + tw > tb.x + tb.w - 16.0 * s {
            break;
        }
        let tab_rect = Rect {
            x: tx,
            y: tb.y,
            w: tw,
            h: tb.h - 1.0,
        };
        let is_active = idx == ui.active_tab;
        let is_hovered = tab_rect.contains(mx, my);

        if is_active {
            scene.rect(tx, tb.y, tw, tb.h - 1.0, t.bg_tab_active);
            scene.rect(tx, tb.y, tw, 2.0 * s, t.accent);
        } else if is_hovered {
            scene.rect(tx, tb.y, tw, tb.h - 1.0, t.bg_hover);
        }
        scene.rect(tx + tw - 1.0, tb.y, 1.0, tb.h, t.border);

        let icon = buf
            .path
            .as_deref()
            .map(|p| monochrome_file_icon(p, false, false))
            .unwrap_or("\u{ea7b}");
        let dirty_mark = if buf.dirty { "● " } else { "" };

        scene.rich_text(
            tx + 10.0 * s,
            tb.y + 8.0 * s,
            tw - 32.0 * s,
            22.0 * s,
            12.5 * s,
            20.0 * s,
            vec![
                TextSpan {
                    text: format!("{icon} "),
                    color: if is_active { t.accent_hover } else { t.text_muted },
                    bold: false,
                },
                TextSpan {
                    text: format!("{dirty_mark}{}", buf.title()),
                    color: if is_active { t.text_primary } else { t.text_secondary },
                    bold: is_active,
                },
            ],
        );

        let close_rect = Rect {
            x: tx + tw - 24.0 * s,
            y: tb.y + 6.0 * s,
            w: 18.0 * s,
            h: 20.0 * s,
        };
        let close_hover = close_rect.contains(mx, my);
        scene.text(
            close_rect.x + 2.0 * s,
            close_rect.y,
            18.0 * s,
            20.0 * s,
            13.0 * s,
            "×",
            if close_hover {
                t.accent
            } else if is_active {
                t.text_secondary
            } else {
                t.text_muted
            },
            close_hover,
        );
        tx += tw;
    }

    // Breadcrumb strip
    if layout.breadcrumb.h > 1.0 {
        let bc = layout.breadcrumb;
        scene.rect(bc.x, bc.y, bc.w, bc.h, t.bg_editor);
        scene.rect(bc.x, bc.y + bc.h - 1.0, bc.w, 1.0, Color::rgba(t.border.r, t.border.g, t.border.b, 140));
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
            scene.text(
                bc.x + 14.0 * s,
                bc.y + 3.0 * s,
                bc.w - 28.0 * s,
                bc.h,
                11.0 * s,
                format!("{}  ›  {rel}", ui.file_tree.root_name()),
                t.text_muted,
                false,
            );
        }
    }

    // -------------------------------------------------------------------------
    // 5. Code Editor (Indent Guides, Find Highlights, Scrollbar, Empty State)
    // -------------------------------------------------------------------------
    let ed = layout.editor;
    scene.rect(ed.x, ed.y, ed.w, ed.h, t.bg_editor);

    if let Some(buf) = ui.tabs.get(ui.active_tab) {
        scene.rect(
            ed.x + layout.gutter_w - 1.0,
            ed.y,
            1.0,
            ed.h,
            Color::rgba(t.border.r, t.border.g, t.border.b, 120),
        );

        let code_x = ed.x + layout.gutter_w + 16.0 * s;
        let code_w = (ed.w - layout.gutter_w - 28.0 * s).max(10.0);
        let pad_top = 4.0 * s;

        let first_line = (buf.scroll_y / layout.line_height).floor().max(0.0) as usize;
        let visible_lines = (ed.h / layout.line_height).ceil() as usize + 2;
        let last_line = (first_line + visible_lines).min(buf.line_count());
        let selection = buf.selection_range();
        let guide_color = Color::rgba(t.border.r, t.border.g, t.border.b, 105);

        for line_idx in first_line..last_line {
            let y = ed.y + pad_top + (line_idx as f32 * layout.line_height) - buf.scroll_y;
            if y + layout.line_height < ed.y || y > ed.y + ed.h {
                continue;
            }

            let is_cur_line = line_idx == buf.cursor.line;
            if is_cur_line {
                scene.rect(ed.x, y, ed.w, layout.line_height, t.bg_active_line);
            }

            // Selection highlight
            if let Some((start, end)) = selection {
                if line_idx >= start.line && line_idx <= end.line {
                    let line_chars = buf.line_len_chars(line_idx);
                    let sel_start = if line_idx == start.line { start.col } else { 0 };
                    let sel_end = if line_idx == end.line {
                        end.col
                    } else {
                        line_chars + 1
                    };
                    if sel_end > sel_start {
                        let sx = code_x + sel_start as f32 * layout.char_width;
                        let sw = (sel_end - sel_start) as f32 * layout.char_width;
                        scene.rect(sx, y, sw.min(code_w), layout.line_height, t.bg_selection);
                    }
                }
            }

            // Find-in-file match highlights
            if ui.find_open && !ui.find_matches.is_empty() {
                for (mi, m) in ui.find_matches.iter().enumerate() {
                    if m.line == line_idx {
                        let fx = code_x + m.start_col as f32 * layout.char_width;
                        let fw = (m.end_col - m.start_col) as f32 * layout.char_width;
                        let bg = if mi == ui.find_index {
                            Color::rgba(t.accent.r, t.accent.g, t.accent.b, 120)
                        } else {
                            Color::rgba(255, 209, 102, 58)
                        };
                        scene.rounded_rect(fx, y + 1.0, fw.min(code_w), layout.line_height - 2.0, 2.0 * s, bg, 0.0, t.accent);
                    }
                }
            }

            // Line number with balanced left/right padding
            let num_str = format!("{:>4}", line_idx + 1);
            scene.text(
                ed.x + 14.0 * s,
                y + 1.0 * s,
                layout.gutter_w - 26.0 * s,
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

            // Indent guides (every 4 spaces)
            let line_str = buf.line_text(line_idx);
            let leading_spaces = line_str.chars().take_while(|c| *c == ' ').count();
            let levels = leading_spaces / 4;
            for lvl in 1..=levels {
                let gx = code_x + (lvl * 4) as f32 * layout.char_width;
                scene.rect(gx, y, 1.0, layout.line_height, guide_color);
            }

            // Syntax highlighted text
            if !line_str.is_empty() {
                let spans = highlight_line(&line_str, buf.language);
                let text_spans: Vec<TextSpan> = spans
                    .into_iter()
                    .map(|sp| TextSpan {
                        text: line_str[sp.start..sp.end].to_string(),
                        color: sp.kind.color(&ui.theme.syntax),
                        bold: matches!(sp.kind, ride_syntax::TokenKind::Keyword),
                    })
                    .collect();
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

            // Caret
            if is_cur_line && ui.focus == FocusTarget::Editor {
                let cx = code_x + buf.cursor.col as f32 * layout.char_width;
                scene.rect(cx, y + 1.0 * s, 2.2 * s, layout.line_height - 2.0 * s, t.cursor);
            }
        }

        // Editor vertical scrollbar
        let total_ed_h = buf.line_count() as f32 * layout.line_height + ed.h * 0.4;
        draw_scrollbar(
            &mut scene,
            ed.x + ed.w - 8.0 * s,
            ed.y + 4.0 * s,
            5.0 * s,
            (ed.h - 8.0 * s).max(1.0),
            total_ed_h,
            buf.scroll_y,
            t.border,
            s,
        );

        // Floating Find Bar (Ctrl+F)
        if ui.find_open {
            let fw = (320.0 * s).min(ed.w - 24.0 * s);
            let fh = 36.0 * s;
            let fx = ed.x + ed.w - fw - 16.0 * s;
            let fy = ed.y + 10.0 * s;
            scene.overlay_rounded_rect(
                fx,
                fy,
                fw,
                fh,
                8.0 * s,
                t.bg_palette,
                1.5 * s,
                if ui.focus == FocusTarget::Find {
                    t.accent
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
                "Find in file...".to_string()
            } else {
                format!("{}|", ui.find_query)
            };
            scene.overlay_text(
                fx + 12.0 * s,
                fy + 8.0 * s,
                fw - 72.0 * s,
                22.0 * s,
                12.5 * s,
                display_q,
                if ui.find_query.is_empty() {
                    t.text_muted
                } else {
                    t.text_primary
                },
                false,
            );
            scene.overlay_text(
                fx + fw - 56.0 * s,
                fy + 9.0 * s,
                48.0 * s,
                20.0 * s,
                11.5 * s,
                count_str,
                t.accent_hover,
                true,
            );
        }
    } else {
        // Empty State (when all tabs are closed)
        let center_x = ed.x + ed.w * 0.5;
        let center_y = ed.y + ed.h * 0.42;
        scene.text(
            (center_x - 76.0 * s).max(ed.x + 20.0),
            center_y - 36.0 * s,
            180.0 * s,
            48.0 * s,
            34.0 * s,
            "R.Ide/",
            Color::rgba(t.accent.r, t.accent.g, t.accent.b, 190),
            true,
        );
        let hints = [
            "Ctrl+P        Quick Open File",
            "Ctrl+Shift+P  Command Palette",
            "Ctrl+N        New Untitled File",
            "Ctrl+`        Toggle Terminal",
        ];
        for (i, h_line) in hints.iter().enumerate() {
            scene.text(
                (center_x - 125.0 * s).max(ed.x + 20.0),
                center_y + 20.0 * s + i as f32 * 22.0 * s,
                280.0 * s,
                20.0 * s,
                12.0 * s,
                *h_line,
                t.text_muted,
                false,
            );
        }
    }

    // -------------------------------------------------------------------------
    // 6. Embedded VT100 Terminal
    // -------------------------------------------------------------------------
    if ui.show_terminal && layout.terminal.h > 1.0 {
        let tm = layout.terminal;
        scene.rect(tm.x, tm.y, tm.w, tm.h, t.bg_terminal);
        let term_resize_hover = layout.terminal_resize_hit(mx, my);
        let term_accent = t.status_ok;
        scene.rect(
            tm.x,
            tm.y,
            tm.w,
            if term_resize_hover { 2.5 * s } else { 1.5 * s },
            if term_resize_hover || ui.focus == FocusTarget::Terminal {
                term_accent
            } else {
                t.border
            },
        );

        let term_header_h = 28.0 * s;
        scene.rect(tm.x, tm.y + 1.5 * s, tm.w, term_header_h, t.bg_sidebar);
        scene.rect(tm.x, tm.y + term_header_h, tm.w, 1.0, t.border);
        scene.rect(tm.x + 12.0 * s, tm.y + term_header_h - 2.0 * s, 72.0 * s, 2.0 * s, term_accent);

        scene.text(
            tm.x + 14.0 * s,
            tm.y + 6.0 * s,
            260.0 * s,
            20.0 * s,
            11.5 * s,
            if ui.focus == FocusTarget::Terminal {
                "\u{ea85}  TERMINAL  ·  ACTIVE"
            } else {
                "\u{ea85}  TERMINAL"
            },
            if ui.focus == FocusTarget::Terminal {
                term_accent
            } else {
                t.text_secondary
            },
            true,
        );

        let term_font = 12.5 * s;
        let term_lh = (term_font * 1.4).round();
        let term_cw = term_font * 0.60;
        let body_x = tm.x + 14.0 * s;
        let body_y = tm.y + term_header_h + 6.0 * s;
        let body_w = (tm.w - 26.0 * s).max(10.0);

        if let Some(term) = ui.terminal {
            let snap = term.snapshot();
            for (i, row_spans) in snap.rows.iter().enumerate() {
                let y = body_y + i as f32 * term_lh;
                if y + term_lh > tm.y + tm.h {
                    break;
                }
                // Draw ANSI cell background colors (e.g. fastfetch color blocks)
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
        }
    }

    // -------------------------------------------------------------------------
    // 7. Status Bar (Subtle Mode Pill + Non-overlapping Right Info)
    // -------------------------------------------------------------------------
    let sb = layout.status_bar;
    scene.rect(sb.x, sb.y, sb.w, sb.h, t.bg_status_bar);
    scene.rect(sb.x, sb.y, sb.w, 1.0, t.border);

    let (mode_label, dot_color) = match ui.focus {
        FocusTarget::Editor => ("EDITOR", Color::rgba(229, 142, 88, 255)),
        FocusTarget::Terminal => ("TERMINAL", t.status_ok),
        FocusTarget::Palette => ("PALETTE", t.border_focus),
        FocusTarget::Find => ("FIND", t.status_warn),
    };
    let pill_w = 88.0 * s;
    let pill_h = 18.0 * s;
    let pill_x = sb.x + 10.0 * s;
    let pill_y = sb.y + (sb.h - pill_h) * 0.5;
    scene.rounded_rect(
        pill_x,
        pill_y,
        pill_w,
        pill_h,
        4.0 * s,
        Color::rgba(28, 29, 36, 255),
        1.0 * s,
        t.border,
    );
    scene.rich_text(
        pill_x + 8.0 * s,
        pill_y + 1.5 * s,
        pill_w - 12.0 * s,
        pill_h,
        10.5 * s,
        15.0 * s,
        vec![
            TextSpan {
                text: "● ".to_string(),
                color: dot_color,
                bold: true,
            },
            TextSpan {
                text: mode_label.to_string(),
                color: t.text_secondary,
                bold: true,
            },
        ],
    );

    let right_info = if let Some(buf) = ui.tabs.get(ui.active_tab) {
        format!(
            "{}  ·  Ln {}, Col {}  ·  UTF-8  ·  {}",
            buf.language.display_name(),
            buf.cursor.line + 1,
            buf.cursor.col + 1,
            ui.theme.name
        )
    } else {
        format!("UTF-8  ·  {}", ui.theme.name)
    };
    let right_est_w = (right_info.chars().count() as f32 * 6.9 * s + 20.0 * s).min(sb.w * 0.65);
    let right_x = (sb.x + sb.w - right_est_w - 8.0 * s).max(pill_x + pill_w + 16.0 * s);

    if !ui.status_message.is_empty() {
        let msg_x = pill_x + pill_w + 14.0 * s;
        let avail_w = (right_x - msg_x - 16.0 * s).max(0.0);
        if avail_w > 60.0 * s {
            scene.text(
                msg_x,
                sb.y + 5.5 * s,
                avail_w,
                18.0 * s,
                11.0 * s,
                ui.status_message,
                t.text_muted,
                false,
            );
        }
    }

    scene.text(
        right_x,
        sb.y + 5.5 * s,
        (sb.x + sb.w - right_x - 8.0 * s).max(40.0),
        18.0 * s,
        11.0 * s,
        right_info,
        t.text_secondary,
        false,
    );

    // -------------------------------------------------------------------------
    // 8. Command Palette / Quick Open / New File-Folder Overlay
    // -------------------------------------------------------------------------
    if ui.palette.open {
        scene.overlay_rect(0.0, 0.0, width, height, Color::rgba(4, 6, 10, 150));

        let filtered = ui.palette.filtered();
        let is_prompt = matches!(ui.palette.mode, PaletteMode::NewFile | PaletteMode::NewFolder);
        let max_items = if is_prompt { 1 } else { filtered.len().min(10).max(1) };
        let (modal, input_h, row_h) = layout.palette_metrics(width, max_items);
        let (px, py, pw, ph) = (modal.x, modal.y, modal.w, modal.h);

        scene.overlay_rounded_rect(px, py, pw, ph, 10.0 * s, t.bg_palette, 1.5 * s, t.border_focus);
        scene.overlay_rect(px + 1.5 * s, py + input_h, pw - 3.0 * s, 1.0, t.border);

        let target_label = ui
            .selected_dir
            .and_then(|d| d.strip_prefix(&ui.file_tree.root).ok())
            .map(|p| p.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .map(|p| format!("{p}/"))
            .unwrap_or_else(|| format!("{}/", ui.file_tree.root_name().to_lowercase()));

        let (prefix, placeholder) = match ui.palette.mode {
            PaletteMode::Commands => (
                "> ".to_string(),
                "Type a command (Theme, Terminal, New File...)".to_string(),
            ),
            PaletteMode::QuickOpen => (
                "\u{ea6d} ".to_string(),
                "Type a file name to open...".to_string(),
            ),
            PaletteMode::NewFile => (
                format!("\u{ea7b} {target_label}"),
                "filename.rs (Enter to create)".to_string(),
            ),
            PaletteMode::NewFolder => (
                format!("\u{ea83} {target_label}"),
                "folder_name (Enter to create)".to_string(),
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
            13.5 * s,
            prompt_text,
            if ui.palette.query.is_empty() {
                t.text_muted
            } else {
                t.text_primary
            },
            false,
        );

        if is_prompt {
            let hint = match ui.palette.mode {
                PaletteMode::NewFile => "Press Enter to create & open file, Esc to cancel",
                PaletteMode::NewFolder => "Press Enter to create folder, Esc to cancel",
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
            for (vis_i, item) in filtered.iter().skip(start).take(10).enumerate() {
                let abs_i = start + vis_i;
                let ry = py + input_h + 6.0 * s + vis_i as f32 * row_h;
                let is_sel = abs_i == selected;
                if is_sel {
                    scene.overlay_rounded_rect(
                        px + 8.0 * s,
                        ry,
                        pw - 16.0 * s,
                        row_h - 2.0 * s,
                        6.0 * s,
                        t.bg_tab_active,
                        1.0 * s,
                        t.accent_muted,
                    );
                }
                scene.overlay_text(
                    px + 18.0 * s,
                    ry + 6.0 * s,
                    pw - 110.0 * s,
                    row_h,
                    12.5 * s,
                    item.label.clone(),
                    if is_sel {
                        t.accent_hover
                    } else {
                        t.text_primary
                    },
                    is_sel,
                );
                if !item.shortcut.is_empty() {
                    scene.overlay_text(
                        px + pw - 86.0 * s,
                        ry + 6.0 * s,
                        74.0 * s,
                        row_h,
                        11.5 * s,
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

    scene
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
fn draw_scrollbar(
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

/// Monochrome Nerd Font icons (crisp solid/filled folder & file shapes).
pub fn monochrome_file_icon(path: &Path, is_dir: bool, expanded: bool) -> &'static str {
    if is_dir {
        return if expanded { "\u{f07c}" } else { "\u{f07b}" };
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());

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
