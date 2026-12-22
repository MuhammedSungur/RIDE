use crate::palette::CommandPalette;
use crate::terminal::EmbeddedTerminal;
use ride_core::{Color, FileTree, Language, TextBuffer, Theme};
use ride_render::{Scene, TextSpan};
use ride_syntax::highlight_line;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusTarget {
    Editor,
    Terminal,
    Palette,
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
    pub activity_bar: Rect,
    pub sidebar: Rect,
    pub tab_bar: Rect,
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
    pub fn compute(
        width: f32,
        height: f32,
        scale: f32,
        show_sidebar: bool,
        show_terminal: bool,
        base_font_size: f32,
    ) -> Self {
        let s = scale.max(1.0);
        let activity_w = 46.0 * s;
        let sidebar_w = if show_sidebar { 240.0 * s } else { 0.0 };
        let status_h = 26.0 * s;
        let tab_h = 36.0 * s;
        let term_h = if show_terminal {
            (210.0 * s).min((height - status_h - tab_h - 120.0 * s).max(0.0))
        } else {
            0.0
        };

        let body_h = (height - status_h).max(0.0);
        let main_x = activity_w + sidebar_w;
        let main_w = (width - main_x).max(0.0);
        let editor_h = (body_h - tab_h - term_h).max(0.0);

        let font_size = base_font_size * s;
        let line_height = (font_size * 1.48).round();
        let char_width = font_size * 0.60;

        Self {
            scale: s,
            activity_bar: Rect {
                x: 0.0,
                y: 0.0,
                w: activity_w,
                h: body_h,
            },
            sidebar: Rect {
                x: activity_w,
                y: 0.0,
                w: sidebar_w,
                h: body_h,
            },
            tab_bar: Rect {
                x: main_x,
                y: 0.0,
                w: main_w,
                h: tab_h,
            },
            editor: Rect {
                x: main_x,
                y: tab_h,
                w: main_w,
                h: editor_h,
            },
            gutter_w: 56.0 * s,
            terminal: Rect {
                x: main_x,
                y: tab_h + editor_h,
                w: main_w,
                h: term_h,
            },
            status_bar: Rect {
                x: 0.0,
                y: body_h,
                w: width,
                h: status_h,
            },
            font_size,
            line_height,
            char_width,
            sidebar_row_h: 24.0 * s,
            tab_width: 156.0 * s,
        }
    }

    pub fn terminal_grid_size(&self) -> (u16, u16) {
        let s = self.scale;
        let term_header_h = 28.0 * s;
        let term_font = 12.5 * s;
        let term_lh = (term_font * 1.4).round();
        let term_cw = term_font * 0.60;
        let body_h = (self.terminal.h - term_header_h - 10.0 * s).max(term_lh);
        let body_w = (self.terminal.w - 24.0 * s).max(term_cw * 10.0);
        let rows = (body_h / term_lh).floor().max(2.0) as u16;
        let cols = (body_w / term_cw).floor().max(10.0) as u16;
        (rows, cols)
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
}

pub fn build_scene(layout: &Layout, ui: &UiSnapshot<'_>, width: f32, height: f32) -> Scene {
    let t = &ui.theme.ui;
    let s = layout.scale;
    let mut scene = Scene::new(t.bg_editor);

    // 1. Activity Bar
    let ab = layout.activity_bar;
    scene.rect(ab.x, ab.y, ab.w, ab.h, t.bg_activity_bar);
    scene.rect(ab.x + ab.w - 1.0, ab.y, 1.0, ab.h, t.border);

    // Brand monogram at top of activity bar: R.
    scene.text(
        ab.x + 11.0 * s,
        10.0 * s,
        ab.w,
        28.0 * s,
        16.0 * s,
        "R.",
        t.accent,
        true,
    );

    // Activity icons: Explorer (y: 52..92), Terminal (y: 96..136), Palette (y: 140..180)
    draw_activity_button(
        &mut scene,
        ab.x,
        52.0 * s,
        ab.w,
        40.0 * s,
        s,
        "EX",
        ui.show_sidebar,
        t.accent,
        t.text_primary,
        t.text_muted,
    );
    draw_activity_button(
        &mut scene,
        ab.x,
        96.0 * s,
        ab.w,
        40.0 * s,
        s,
        ">_",
        ui.show_terminal,
        t.accent,
        t.text_primary,
        t.text_muted,
    );
    draw_activity_button(
        &mut scene,
        ab.x,
        140.0 * s,
        ab.w,
        40.0 * s,
        s,
        "⌘",
        ui.palette.open,
        t.accent,
        t.text_primary,
        t.text_muted,
    );

    // 2. Sidebar (Explorer)
    if ui.show_sidebar && layout.sidebar.w > 1.0 {
        let sb = layout.sidebar;
        scene.rect(sb.x, sb.y, sb.w, sb.h, t.bg_sidebar);
        scene.rect(sb.x + sb.w - 1.0, sb.y, 1.0, sb.h, t.border);

        // Header
        let header_h = 36.0 * s;
        scene.rect(sb.x, sb.y + header_h - 1.0, sb.w, 1.0, t.border);
        scene.text(
            sb.x + 12.0 * s,
            sb.y + 10.0 * s,
            sb.w - 20.0 * s,
            22.0 * s,
            11.5 * s,
            format!("EXPLORER  {}", ui.file_tree.root_name()),
            t.text_muted,
            true,
        );

        let active_path = ui.tabs.get(ui.active_tab).and_then(|b| b.path.as_ref());
        let list_top = sb.y + header_h + 6.0 * s;
        let visible_rows = ((sb.h - header_h - 8.0 * s) / layout.sidebar_row_h).ceil() as usize;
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
            let is_active = active_path.is_some_and(|p| p == &entry.path);
            if is_active {
                scene.rounded_rect(
                    sb.x + 6.0 * s,
                    row_y,
                    sb.w - 12.0 * s,
                    layout.sidebar_row_h - 2.0 * s,
                    4.0 * s,
                    t.bg_active_line,
                    0.0,
                    t.accent,
                );
            }

            let indent = 12.0 * s + entry.depth as f32 * 14.0 * s;
            let prefix = if entry.is_dir {
                if entry.expanded { "▾ " } else { "▸ " }
            } else {
                "  "
            };

            let label_color = if is_active {
                t.accent_hover
            } else if entry.is_dir {
                t.text_secondary
            } else {
                t.text_primary
            };

            if !entry.is_dir {
                let dot_color = lang_badge_color(Language::from_path(&entry.path), ui.theme);
                scene.rounded_rect(
                    sb.x + indent + 2.0 * s,
                    row_y + 8.0 * s,
                    6.0 * s,
                    6.0 * s,
                    3.0 * s,
                    dot_color,
                    0.0,
                    dot_color,
                );
            }

            scene.text(
                sb.x + indent,
                row_y + 3.0 * s,
                (sb.w - indent - 10.0 * s).max(10.0),
                layout.sidebar_row_h,
                12.5 * s,
                format!("{prefix}{}", entry.name),
                label_color,
                is_active,
            );
        }
    }

    // 3. Tab Bar
    let tb = layout.tab_bar;
    scene.rect(tb.x, tb.y, tb.w, tb.h, t.bg_tab_bar);
    scene.rect(tb.x, tb.y + tb.h - 1.0, tb.w, 1.0, t.border);

    let mut tx = tb.x;
    for (idx, buf) in ui.tabs.iter().enumerate() {
        let tw = layout.tab_width;
        if tx + tw > tb.x + tb.w - 86.0 * s {
            break;
        }
        let is_active = idx == ui.active_tab;
        if is_active {
            scene.rect(tx, tb.y, tw, tb.h - 1.0, t.bg_tab_active);
            scene.rect(tx, tb.y + tb.h - 2.5 * s, tw, 2.5 * s, t.accent);
        }
        scene.rect(tx + tw - 1.0, tb.y, 1.0, tb.h, t.border);

        let dirty_mark = if buf.dirty { "● " } else { "" };
        let title = format!("{dirty_mark}{}", buf.title());
        scene.text(
            tx + 12.0 * s,
            tb.y + 9.0 * s,
            tw - 34.0 * s,
            22.0 * s,
            12.5 * s,
            title,
            if is_active {
                t.text_primary
            } else {
                t.text_muted
            },
            is_active,
        );
        scene.text(
            tx + tw - 22.0 * s,
            tb.y + 8.0 * s,
            18.0 * s,
            20.0 * s,
            13.0 * s,
            "×",
            if is_active {
                t.text_secondary
            } else {
                t.text_muted
            },
            false,
        );
        tx += tw;
    }

    // Right side of tab bar: R.Ide/ signature wordmark
    scene.text(
        (tb.x + tb.w - 76.0 * s).max(tb.x + 8.0 * s),
        tb.y + 8.0 * s,
        72.0 * s,
        24.0 * s,
        14.0 * s,
        "R.Ide/",
        t.accent,
        true,
    );

    // 4. Main Code Editor
    let ed = layout.editor;
    scene.rect(ed.x, ed.y, ed.w, ed.h, t.bg_editor);
    scene.rect(
        ed.x + layout.gutter_w - 1.0,
        ed.y,
        1.0,
        ed.h,
        Color::rgba(t.border.r, t.border.g, t.border.b, 140),
    );

    if let Some(buf) = ui.tabs.get(ui.active_tab) {
        let code_x = ed.x + layout.gutter_w + 10.0 * s;
        let code_w = (ed.w - layout.gutter_w - 16.0 * s).max(10.0);
        let pad_top = 8.0 * s;

        let first_line = (buf.scroll_y / layout.line_height).floor().max(0.0) as usize;
        let visible_lines = (ed.h / layout.line_height).ceil() as usize + 2;
        let last_line = (first_line + visible_lines).min(buf.line_count());
        let selection = buf.selection_range();

        for line_idx in first_line..last_line {
            let y = ed.y + pad_top + (line_idx as f32 * layout.line_height) - buf.scroll_y;
            if y + layout.line_height < ed.y || y > ed.y + ed.h {
                continue;
            }

            let is_cur_line = line_idx == buf.cursor.line;
            if is_cur_line {
                scene.rect(ed.x, y, ed.w, layout.line_height, t.bg_active_line);
            }

            // Selection highlight on this line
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

            // Line number
            let num_str = format!("{:>4}", line_idx + 1);
            scene.text(
                ed.x + 6.0 * s,
                y + 1.0 * s,
                layout.gutter_w - 12.0 * s,
                layout.line_height,
                layout.font_size * 0.90,
                num_str,
                if is_cur_line {
                    t.gutter_active
                } else {
                    t.gutter_text
                },
                is_cur_line,
            );

            // Syntax highlighted line
            let line_str = buf.line_text(line_idx);
            if !line_str.is_empty() {
                let spans = highlight_line(&line_str, buf.language);
                let text_spans: Vec<TextSpan> = spans
                    .into_iter()
                    .map(|sp| TextSpan {
                        text: line_str[sp.start..sp.end].to_string(),
                        color: sp.kind.color(&ui.theme.syntax),
                        bold: false,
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

            // Caret (orange cursor)
            if is_cur_line && ui.focus == FocusTarget::Editor {
                let cx = code_x + buf.cursor.col as f32 * layout.char_width;
                scene.rect(cx, y + 1.0 * s, 2.2 * s, layout.line_height - 2.0 * s, t.cursor);
            }
        }
    }

    // 5. Embedded Terminal Panel
    if ui.show_terminal && layout.terminal.h > 1.0 {
        let tm = layout.terminal;
        scene.rect(tm.x, tm.y, tm.w, tm.h, t.bg_terminal);
        scene.rect(
            tm.x,
            tm.y,
            tm.w,
            1.5 * s,
            if ui.focus == FocusTarget::Terminal {
                t.accent
            } else {
                t.border
            },
        );

        let term_header_h = 28.0 * s;
        scene.rect(tm.x, tm.y + 1.5 * s, tm.w, term_header_h, t.bg_sidebar);
        scene.rect(tm.x, tm.y + term_header_h, tm.w, 1.0, t.border);
        scene.rect(tm.x + 12.0 * s, tm.y + term_header_h - 2.0 * s, 68.0 * s, 2.0 * s, t.accent);

        scene.text(
            tm.x + 14.0 * s,
            tm.y + 6.0 * s,
            240.0 * s,
            20.0 * s,
            11.5 * s,
            if ui.focus == FocusTarget::Terminal {
                "TERMINAL  (ACTIVE)"
            } else {
                "TERMINAL  (click to type)"
            },
            if ui.focus == FocusTarget::Terminal {
                t.accent_hover
            } else {
                t.text_secondary
            },
            true,
        );

        let term_font = 12.5 * s;
        let term_lh = (term_font * 1.4).round();
        let term_cw = term_font * 0.60;
        let body_x = tm.x + 12.0 * s;
        let body_y = tm.y + term_header_h + 6.0 * s;
        let body_w = (tm.w - 24.0 * s).max(10.0);

        if let Some(term) = ui.terminal {
            let snap = term.snapshot();
            for (i, row_spans) in snap.rows.iter().enumerate() {
                let y = body_y + i as f32 * term_lh;
                if y + term_lh > tm.y + tm.h {
                    break;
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
                        Color::rgba(t.accent.r, t.accent.g, t.accent.b, 170),
                    );
                }
            }
        }
    }

    // 6. Status Bar
    let sb = layout.status_bar;
    scene.rect(sb.x, sb.y, sb.w, sb.h, t.bg_status_bar);
    scene.rect(sb.x, sb.y, sb.w, 1.0, t.border);

    let mode_label = match ui.focus {
        FocusTarget::Editor => "● EDITOR",
        FocusTarget::Terminal => "● TERMINAL",
        FocusTarget::Palette => "● PALETTE",
    };
    scene.text(
        sb.x + 12.0 * s,
        sb.y + 5.0 * s,
        110.0 * s,
        20.0 * s,
        11.5 * s,
        mode_label,
        t.accent,
        true,
    );

    if !ui.status_message.is_empty() {
        scene.text(
            sb.x + 124.0 * s,
            sb.y + 5.0 * s,
            (sb.w * 0.45).max(100.0),
            20.0 * s,
            11.5 * s,
            ui.status_message,
            t.text_secondary,
            false,
        );
    }

    if let Some(buf) = ui.tabs.get(ui.active_tab) {
        let right_info = format!(
            "{}   Ln {}, Col {}   UTF-8   {}",
            buf.language.display_name(),
            buf.cursor.line + 1,
            buf.cursor.col + 1,
            ui.theme.name
        );
        let right_w = 420.0 * s;
        scene.text(
            (sb.x + sb.w - right_w).max(sb.x + 220.0 * s),
            sb.y + 5.0 * s,
            right_w - 12.0 * s,
            20.0 * s,
            11.5 * s,
            right_info,
            t.text_muted,
            false,
        );
    }

    // 7. Command Palette Overlay (Ctrl+Shift+P)
    if ui.palette.open {
        scene.overlay_rect(0.0, 0.0, width, height, Color::rgba(5, 7, 10, 140));

        let pw = (540.0 * s).min(width - 40.0 * s);
        let filtered = ui.palette.filtered();
        let max_items = filtered.len().min(9);
        let row_h = 30.0 * s;
        let input_h = 40.0 * s;
        let ph = input_h + 12.0 * s + (max_items.max(1) as f32 * row_h) + 8.0 * s;
        let px = (width - pw) * 0.5;
        let py = 54.0 * s;

        scene.overlay_rounded_rect(px, py, pw, ph, 10.0 * s, t.bg_palette, 1.5 * s, t.border_focus);
        scene.overlay_rect(px + 1.5 * s, py + input_h, pw - 3.0 * s, 1.0, t.border);

        let prompt_text = if ui.palette.query.is_empty() {
            "> Type a command (e.g. Theme, Terminal, Sidebar)...".to_string()
        } else {
            format!("> {}|", ui.palette.query)
        };
        scene.overlay_text(
            px + 14.0 * s,
            py + 10.0 * s,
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

        if filtered.is_empty() {
            scene.overlay_text(
                px + 16.0 * s,
                py + input_h + 12.0 * s,
                pw - 32.0 * s,
                row_h,
                12.5 * s,
                "No matching commands",
                t.text_muted,
                false,
            );
        } else {
            let selected = ui.palette.selected.min(filtered.len() - 1);
            for (i, item) in filtered.iter().take(max_items).enumerate() {
                let ry = py + input_h + 6.0 * s + i as f32 * row_h;
                let is_sel = i == selected;
                if is_sel {
                    scene.overlay_rounded_rect(
                        px + 8.0 * s,
                        ry,
                        pw - 16.0 * s,
                        row_h - 2.0 * s,
                        6.0 * s,
                        t.bg_active_line,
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
                        px + pw - 84.0 * s,
                        ry + 6.0 * s,
                        72.0 * s,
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

    scene
}

#[allow(clippy::too_many_arguments)]
fn draw_activity_button(
    scene: &mut Scene,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    scale: f32,
    label: &str,
    active: bool,
    accent: Color,
    fg_active: Color,
    fg_muted: Color,
) {
    if active {
        scene.rect(x, y + 6.0 * scale, 2.5 * scale, h - 12.0 * scale, accent);
    }
    scene.text(
        x + 12.0 * scale,
        y + 10.0 * scale,
        w - 14.0 * scale,
        h - 12.0 * scale,
        13.0 * scale,
        label,
        if active { fg_active } else { fg_muted },
        active,
    );
}

fn lang_badge_color(lang: Language, theme: &Theme) -> Color {
    match lang {
        Language::Rust => theme.ui.accent,
        Language::Python => theme.syntax.function,
        Language::JavaScript | Language::TypeScript => theme.syntax.type_name,
        Language::Json | Language::Toml => theme.syntax.string,
        Language::Html | Language::Css => theme.syntax.attribute,
        Language::C | Language::Cpp | Language::Go | Language::Java => theme.syntax.operator,
        _ => theme.ui.text_muted,
    }
}
