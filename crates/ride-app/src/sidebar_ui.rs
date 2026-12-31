use crate::ui::{
    draw_scrollbar, file_icon_color, monochrome_file_icon, FocusTarget, IdeHitAction,
    IdeHitRegion, Layout, Rect, SidebarView, UiSnapshot,
};
use ride_core::{Color, GitFileState, ToolKind, ToolStatus};
use ride_render::Scene;
use std::path::PathBuf;

pub fn draw_sidebar(
    scene: &mut Scene,
    layout: &Layout,
    ui: &UiSnapshot<'_>,
    mx: f32,
    my: f32,
    ide_hits: &mut Vec<IdeHitRegion>,
) {
    let t = &ui.theme.ui;
    let s = layout.scale;
    let sb = layout.sidebar;
    scene.rect(sb.x, sb.y, sb.w, sb.h, t.bg_sidebar);
    let resize_hover = layout.sidebar_resize_hit(mx, my);
    scene.rect(
        sb.x + sb.w - 1.0,
        sb.y,
        if resize_hover { 2.0 * s } else { 1.0 },
        sb.h,
        if resize_hover {
            t.border_focus
        } else {
            t.border
        },
    );

    match ui.sidebar_view {
        SidebarView::Explorer => draw_explorer_sidebar(scene, layout, sb, ui, mx, my, s),
        SidebarView::Search => draw_search_sidebar(scene, sb, ui, mx, my, s, ide_hits),
        SidebarView::Git => draw_git_sidebar(scene, sb, ui, mx, my, s, ide_hits),
        SidebarView::Debug => draw_debug_sidebar(scene, sb, ui, mx, my, s, ide_hits),
        SidebarView::Plugins => draw_plugins_sidebar(scene, sb, ui, mx, my, s, ide_hits),
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_explorer_sidebar(
    scene: &mut Scene,
    layout: &Layout,
    sb: Rect,
    ui: &UiSnapshot<'_>,
    mx: f32,
    my: f32,
    s: f32,
) {
    let t = &ui.theme.ui;
    let header_h = 35.0 * s;
    let sb_hovered = sb.contains(mx, my);

    scene.ui_text(
        sb.x + 12.0 * s,
        sb.y + 10.0 * s,
        sb.w - if sb_hovered { 86.0 * s } else { 20.0 * s },
        20.0 * s,
        11.0 * s,
        format!("EXPLORER  ·  {}", ui.file_tree.root_name().to_uppercase()),
        t.text_secondary,
        false,
    );

    if sb_hovered {
        let nf = layout.sidebar_btn_new_file;
        let nf_h = nf.contains(mx, my);
        if nf_h {
            scene.rounded_rect(nf.x, nf.y, nf.w, nf.h, 4.0 * s, t.bg_hover, 0.0, t.border);
        }
        scene.text(
            nf.x + 4.0 * s,
            nf.y + 2.5 * s,
            nf.w,
            nf.h,
            13.0 * s,
            "\u{f15c}",
            if nf_h {
                t.text_primary
            } else {
                t.text_secondary
            },
            false,
        );

        let nd = layout.sidebar_btn_new_dir;
        let nd_h = nd.contains(mx, my);
        if nd_h {
            scene.rounded_rect(nd.x, nd.y, nd.w, nd.h, 4.0 * s, t.bg_hover, 0.0, t.border);
        }
        scene.text(
            nd.x + 4.0 * s,
            nd.y + 2.5 * s,
            nd.w,
            nd.h,
            13.0 * s,
            "\u{f07b}",
            if nd_h {
                t.text_primary
            } else {
                t.text_secondary
            },
            false,
        );

        let rf = layout.sidebar_btn_refresh;
        let rf_h = rf.contains(mx, my);
        if rf_h {
            scene.rounded_rect(rf.x, rf.y, rf.w, rf.h, 4.0 * s, t.bg_hover, 0.0, t.border);
        }
        scene.text(
            rf.x + 5.0 * s,
            rf.y + 2.0 * s,
            rf.w,
            rf.h,
            13.0 * s,
            "↻",
            if rf_h {
                t.text_primary
            } else {
                t.text_secondary
            },
            false,
        );
    }

    let active_path = ui.tabs.get(ui.active_tab).and_then(|b| b.path.as_ref());
    let list_top = sb.y + header_h;
    let list_h = (sb.h - header_h - 4.0 * s).max(1.0);
    let visible_rows = (list_h / layout.sidebar_row_h).ceil() as usize;
    let start_idx = (ui.file_tree.scroll_y / layout.sidebar_row_h).max(0.0) as usize;
    let entries_all = &ui.file_tree.entries;

    for (i, entry) in entries_all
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
            x: sb.x,
            y: row_y,
            w: sb.w - 1.0,
            h: layout.sidebar_row_h,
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

        if is_drop_target && entry.is_dir {
            scene.rect(
                row_rect.x,
                row_rect.y,
                row_rect.w,
                row_rect.h,
                Color::rgba(t.border_focus.r, t.border_focus.g, t.border_focus.b, 55),
            );
        } else if is_active || is_selected_dir {
            let sel_bg = if sb_hovered {
                Color::rgba(t.accent.r, t.accent.g, t.accent.b, 72)
            } else {
                Color::rgba(55, 55, 61, 255)
            };
            scene.rect(row_rect.x, row_rect.y, row_rect.w, row_rect.h, sel_bg);
        } else if is_hovered {
            scene.rect(row_rect.x, row_rect.y, row_rect.w, row_rect.h, t.bg_hover);
        }

        // Minimal vertical indent guides
        let step_w = 12.0 * s;
        let base_x = sb.x + 8.0 * s;
        for d in 0..entry.depth {
            let line_x = base_x + d as f32 * step_w + 5.0 * s;
            scene.rect(
                line_x,
                row_y,
                1.0,
                layout.sidebar_row_h,
                Color::rgba(64, 64, 64, 150),
            );
        }

        let indent = base_x + entry.depth as f32 * step_w;
        let icon = monochrome_file_icon(&entry.path, entry.is_dir, entry.expanded);
        let icon_color = if entry.is_dir {
            t.text_secondary
        } else {
            file_icon_color(&entry.path, &ui.theme.syntax, t)
        };

        let git_state = if ui.config.git_enabled && !entry.is_dir {
            ui.git_status.files.get(&entry.path).copied()
        } else {
            None
        };

        let label_color = if let Some(gs) = git_state {
            match gs {
                GitFileState::Modified => t.status_warn,
                GitFileState::Untracked | GitFileState::Added => t.status_ok,
                GitFileState::Deleted => t.status_error,
            }
        } else if is_active || is_hovered {
            Color::rgba(255, 255, 255, 240)
        } else {
            t.text_primary
        };

        let text_start_x = if entry.is_dir {
            scene.text(
                indent,
                row_y + 1.5 * s,
                12.0 * s,
                layout.sidebar_row_h,
                13.0 * s,
                if entry.expanded { "⌄" } else { "›" },
                t.text_secondary,
                false,
            );
            scene.text(
                indent + 12.0 * s,
                row_y + 2.5 * s,
                18.0 * s,
                layout.sidebar_row_h,
                13.5 * s,
                icon,
                icon_color,
                false,
            );
            indent + 30.0 * s
        } else {
            scene.text(
                indent + 12.0 * s,
                row_y + 2.5 * s,
                18.0 * s,
                layout.sidebar_row_h,
                13.5 * s,
                icon,
                icon_color,
                false,
            );
            indent + 30.0 * s
        };

        let badge_reserve = if git_state.is_some() { 22.0 * s } else { 8.0 * s };
        scene.ui_text(
            text_start_x,
            row_y + 2.5 * s,
            (sb.x + sb.w - text_start_x - badge_reserve).max(10.0),
            layout.sidebar_row_h,
            12.5 * s,
            entry.name.clone(),
            label_color,
            false,
        );

        if let Some(gs) = git_state {
            scene.text(
                sb.x + sb.w - 22.0 * s,
                row_y + 5.0 * s,
                16.0 * s,
                layout.sidebar_row_h,
                11.0 * s,
                gs.badge(),
                label_color,
                true,
            );
        }
    }

    let total_content_h = entries_all.len() as f32 * layout.sidebar_row_h;
    draw_scrollbar(
        scene,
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

#[allow(clippy::too_many_arguments)]
fn draw_search_sidebar(
    scene: &mut Scene,
    sb: Rect,
    ui: &UiSnapshot<'_>,
    mx: f32,
    my: f32,
    s: f32,
    ide_hits: &mut Vec<IdeHitRegion>,
) {
    let t = &ui.theme.ui;
    let pad = 10.0 * s;
    let inner_w = (sb.w - pad * 2.0).max(40.0);
    let mut y = sb.y + 10.0 * s;

    scene.ui_text(
        sb.x + pad,
        y,
        inner_w,
        18.0 * s,
        11.0 * s,
        "SEARCH & REPLACE",
        t.text_secondary,
        true,
    );
    y += 24.0 * s;

    // Query input
    let q_rect = Rect {
        x: sb.x + pad,
        y,
        w: inner_w,
        h: 26.0 * s,
    };
    let q_focus = ui.focus == FocusTarget::SearchQuery;
    scene.rounded_rect(
        q_rect.x,
        q_rect.y,
        q_rect.w,
        q_rect.h,
        4.0 * s,
        t.bg_editor,
        1.0 * s,
        if q_focus { t.border_focus } else { t.border },
    );
    let q_text = if ui.search_panel.query.is_empty() {
        "Search workspace...".to_string()
    } else if q_focus {
        format!("{}|", ui.search_panel.query)
    } else {
        ui.search_panel.query.clone()
    };
    scene.text(
        q_rect.x + 8.0 * s,
        q_rect.y + 5.0 * s,
        q_rect.w - 14.0 * s,
        18.0 * s,
        11.5 * s,
        q_text,
        if ui.search_panel.query.is_empty() {
            t.text_muted
        } else {
            t.text_primary
        },
        false,
    );
    ide_hits.push(IdeHitRegion {
        rect: q_rect,
        action: IdeHitAction::SearchFocusQuery,
    });
    y += 30.0 * s;

    // Options row: .* (Regex), Aa (Case), \b (Whole Word), Find
    let btn_w = ((inner_w - 12.0 * s) / 4.0).max(24.0 * s);
    let opts = [
        (".*", ui.search_panel.options.regex, IdeHitAction::SearchToggleRegex),
        ("Aa", ui.search_panel.options.case_sensitive, IdeHitAction::SearchToggleCase),
        ("\\b", ui.search_panel.options.whole_word, IdeHitAction::SearchToggleWholeWord),
        ("Find", false, IdeHitAction::SearchRun),
    ];
    for (i, (label, active, act)) in opts.into_iter().enumerate() {
        let r = Rect {
            x: sb.x + pad + i as f32 * (btn_w + 4.0 * s),
            y,
            w: btn_w,
            h: 22.0 * s,
        };
        let hov = r.contains(mx, my);
        scene.rounded_rect(
            r.x,
            r.y,
            r.w,
            r.h,
            4.0 * s,
            if active {
                t.accent
            } else if hov {
                t.bg_hover
            } else {
                t.bg_tab_active
            },
            1.0,
            t.border,
        );
        scene.text(
            r.x + 6.0 * s,
            r.y + 3.5 * s,
            r.w - 8.0 * s,
            16.0 * s,
            10.5 * s,
            label,
            if active {
                Color::rgba(18, 18, 22, 255)
            } else {
                t.text_primary
            },
            active,
        );
        ide_hits.push(IdeHitRegion { rect: r, action: act });
    }
    y += 28.0 * s;

    // Replace input + Apply button
    let rep_w = (inner_w - 56.0 * s).max(30.0);
    let rep_rect = Rect {
        x: sb.x + pad,
        y,
        w: rep_w,
        h: 26.0 * s,
    };
    let r_focus = ui.focus == FocusTarget::SearchReplace;
    scene.rounded_rect(
        rep_rect.x,
        rep_rect.y,
        rep_rect.w,
        rep_rect.h,
        4.0 * s,
        t.bg_editor,
        1.0 * s,
        if r_focus { t.border_focus } else { t.border },
    );
    let r_text = if ui.search_panel.replacement.is_empty() {
        "Replace with...".to_string()
    } else if r_focus {
        format!("{}|", ui.search_panel.replacement)
    } else {
        ui.search_panel.replacement.clone()
    };
    scene.text(
        rep_rect.x + 8.0 * s,
        rep_rect.y + 5.0 * s,
        rep_rect.w - 14.0 * s,
        18.0 * s,
        11.5 * s,
        r_text,
        if ui.search_panel.replacement.is_empty() {
            t.text_muted
        } else {
            t.text_primary
        },
        false,
    );
    ide_hits.push(IdeHitRegion {
        rect: rep_rect,
        action: IdeHitAction::SearchFocusReplace,
    });

    let apply_r = Rect {
        x: rep_rect.x + rep_rect.w + 4.0 * s,
        y,
        w: 52.0 * s,
        h: 26.0 * s,
    };
    scene.rounded_rect(
        apply_r.x,
        apply_r.y,
        apply_r.w,
        apply_r.h,
        4.0 * s,
        if apply_r.contains(mx, my) {
            t.accent
        } else {
            t.bg_tab_active
        },
        1.0,
        t.border,
    );
    scene.text(
        apply_r.x + 6.0 * s,
        apply_r.y + 5.5 * s,
        apply_r.w - 8.0 * s,
        18.0 * s,
        10.5 * s,
        "Apply",
        t.text_primary,
        true,
    );
    ide_hits.push(IdeHitRegion {
        rect: apply_r,
        action: IdeHitAction::SearchApplyReplace,
    });
    y += 32.0 * s;

    if let Some(err) = &ui.search_panel.last_error {
        scene.text(
            sb.x + pad,
            y,
            inner_w,
            18.0 * s,
            10.5 * s,
            err.clone(),
            t.status_error,
            false,
        );
        y += 20.0 * s;
    } else if let Some(rep) = &ui.search_panel.last_replace_report {
        scene.text(
            sb.x + pad,
            y,
            inner_w,
            18.0 * s,
            10.5 * s,
            format!(
                "Replaced {} in {} files",
                rep.total_replacements, rep.files_modified
            ),
            t.status_ok,
            false,
        );
        y += 20.0 * s;
    }

    scene.text(
        sb.x + pad,
        y,
        inner_w,
        16.0 * s,
        10.5 * s,
        format!("{} matches", ui.search_panel.results.len()),
        t.text_muted,
        false,
    );
    y += 20.0 * s;

    let row_h = 22.0 * s;
    for m in &ui.search_panel.results {
        if y + row_h > sb.y + sb.h - 4.0 * s {
            break;
        }
        let r = Rect {
            x: sb.x + 4.0 * s,
            y,
            w: sb.w - 10.0 * s,
            h: row_h,
        };
        if r.contains(mx, my) {
            scene.rounded_rect(r.x, r.y, r.w, r.h, 3.0 * s, t.bg_hover, 0.0, t.border);
        }
        scene.text(
            r.x + 6.0 * s,
            r.y + 3.0 * s,
            r.w - 10.0 * s,
            row_h,
            11.0 * s,
            format!("{}:{} {}", m.rel_path, m.line + 1, m.preview.trim()),
            t.text_primary,
            false,
        );
        ide_hits.push(IdeHitRegion {
            rect: r,
            action: IdeHitAction::SearchOpenResult(m.path.clone(), m.line, m.col),
        });
        y += row_h;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_git_sidebar(
    scene: &mut Scene,
    sb: Rect,
    ui: &UiSnapshot<'_>,
    mx: f32,
    my: f32,
    s: f32,
    ide_hits: &mut Vec<IdeHitRegion>,
) {
    let t = &ui.theme.ui;
    let pad = 10.0 * s;
    let inner_w = (sb.w - pad * 2.0).max(40.0);
    let mut y = sb.y + 10.0 * s;

    let branch = ui.git_status.branch.as_deref().unwrap_or("no-branch");
    scene.ui_text(
        sb.x + pad,
        y,
        inner_w,
        18.0 * s,
        11.0 * s,
        format!("SOURCE CONTROL  ·  ⎇ {branch}"),
        t.text_secondary,
        true,
    );
    y += 24.0 * s;

    // Commit message input
    let c_rect = Rect {
        x: sb.x + pad,
        y,
        w: inner_w,
        h: 26.0 * s,
    };
    let c_focus = ui.focus == FocusTarget::GitCommit;
    scene.rounded_rect(
        c_rect.x,
        c_rect.y,
        c_rect.w,
        c_rect.h,
        4.0 * s,
        t.bg_editor,
        1.0 * s,
        if c_focus { t.border_focus } else { t.border },
    );
    let c_txt = if ui.git_panel.commit_message.is_empty() {
        "Commit message...".to_string()
    } else if c_focus {
        format!("{}|", ui.git_panel.commit_message)
    } else {
        ui.git_panel.commit_message.clone()
    };
    scene.text(
        c_rect.x + 8.0 * s,
        c_rect.y + 5.0 * s,
        c_rect.w - 14.0 * s,
        18.0 * s,
        11.5 * s,
        c_txt,
        if ui.git_panel.commit_message.is_empty() {
            t.text_muted
        } else {
            t.text_primary
        },
        false,
    );
    ide_hits.push(IdeHitRegion {
        rect: c_rect,
        action: IdeHitAction::GitFocusCommitInput,
    });
    y += 30.0 * s;

    // Commit & Stage All buttons
    let half_w = ((inner_w - 6.0 * s) * 0.5).max(36.0 * s);
    let commit_r = Rect {
        x: sb.x + pad,
        y,
        w: half_w,
        h: 24.0 * s,
    };
    scene.rounded_rect(
        commit_r.x,
        commit_r.y,
        commit_r.w,
        commit_r.h,
        4.0 * s,
        if commit_r.contains(mx, my) {
            t.accent
        } else {
            t.bg_tab_active
        },
        1.0,
        t.border,
    );
    scene.text(
        commit_r.x + 8.0 * s,
        commit_r.y + 4.5 * s,
        commit_r.w - 10.0 * s,
        18.0 * s,
        11.0 * s,
        "✓ Commit",
        t.text_primary,
        true,
    );
    ide_hits.push(IdeHitRegion {
        rect: commit_r,
        action: IdeHitAction::GitCommit,
    });

    let stage_all_r = Rect {
        x: commit_r.x + half_w + 6.0 * s,
        y,
        w: half_w,
        h: 24.0 * s,
    };
    scene.rounded_rect(
        stage_all_r.x,
        stage_all_r.y,
        stage_all_r.w,
        stage_all_r.h,
        4.0 * s,
        if stage_all_r.contains(mx, my) {
            t.bg_hover
        } else {
            t.bg_tab_active
        },
        1.0,
        t.border,
    );
    scene.text(
        stage_all_r.x + 8.0 * s,
        stage_all_r.y + 4.5 * s,
        stage_all_r.w - 10.0 * s,
        18.0 * s,
        11.0 * s,
        "+ Stage All",
        t.text_secondary,
        false,
    );
    ide_hits.push(IdeHitRegion {
        rect: stage_all_r,
        action: IdeHitAction::GitStageAll,
    });
    y += 30.0 * s;

    if let Some(notice) = &ui.git_panel.status_notice {
        scene.text(
            sb.x + pad,
            y,
            inner_w,
            16.0 * s,
            10.5 * s,
            notice.clone(),
            t.status_ok,
            false,
        );
        y += 18.0 * s;
    }

    // Branches section
    if !ui.git_panel.branches.is_empty() {
        scene.text(
            sb.x + pad,
            y,
            inner_w,
            16.0 * s,
            10.5 * s,
            "BRANCHES",
            t.text_muted,
            true,
        );
        y += 18.0 * s;
        for br in ui.git_panel.branches.iter().take(4) {
            if y + 20.0 * s > sb.y + sb.h * 0.45 {
                break;
            }
            let r = Rect {
                x: sb.x + pad,
                y,
                w: inner_w,
                h: 20.0 * s,
            };
            let is_cur = ui.git_status.branch.as_deref() == Some(br.as_str());
            if r.contains(mx, my) {
                scene.rounded_rect(r.x, r.y, r.w, r.h, 3.0 * s, t.bg_hover, 0.0, t.border);
            }
            scene.text(
                r.x + 4.0 * s,
                r.y + 2.5 * s,
                r.w - 8.0 * s,
                18.0 * s,
                11.0 * s,
                format!("⎇ {br}"),
                if is_cur { t.accent } else { t.text_secondary },
                is_cur,
            );
            ide_hits.push(IdeHitRegion {
                rect: r,
                action: IdeHitAction::GitCheckoutBranch(br.clone()),
            });
            y += 20.0 * s;
        }
        y += 6.0 * s;
    }

    // Changed files list
    scene.text(
        sb.x + pad,
        y,
        inner_w,
        16.0 * s,
        10.5 * s,
        format!("CHANGES ({})", ui.git_status.files.len()),
        t.text_muted,
        true,
    );
    y += 18.0 * s;
    let mut changed: Vec<(&PathBuf, &GitFileState)> = ui.git_status.files.iter().collect();
    changed.sort_by(|a, b| a.0.cmp(b.0));

    let list_limit = if ui.git_panel.selected_diff_text.is_empty() {
        sb.y + sb.h - 6.0 * s
    } else {
        sb.y + sb.h * 0.68
    };
    let row_h = 22.0 * s;
    for (path, state) in changed {
        if y + row_h > list_limit {
            break;
        }
        let name = path
            .strip_prefix(&ui.file_tree.root)
            .unwrap_or(path)
            .to_string_lossy()
            .to_string();
        let row_r = Rect {
            x: sb.x + 4.0 * s,
            y,
            w: sb.w - 8.0 * s,
            h: row_h,
        };
        if row_r.contains(mx, my) {
            scene.rounded_rect(row_r.x, row_r.y, row_r.w, row_r.h, 3.0 * s, t.bg_hover, 0.0, t.border);
        }
        let diff_r = Rect {
            x: row_r.x,
            y,
            w: (row_r.w - 60.0 * s).max(20.0),
            h: row_h,
        };
        ide_hits.push(IdeHitRegion {
            rect: diff_r,
            action: IdeHitAction::GitShowDiff(path.clone()),
        });

        let st_col = match state {
            GitFileState::Modified => t.status_warn,
            GitFileState::Added | GitFileState::Untracked => t.status_ok,
            GitFileState::Deleted => t.status_error,
        };
        scene.text(
            row_r.x + 6.0 * s,
            y + 3.0 * s,
            (row_r.w - 66.0 * s).max(20.0),
            row_h,
            11.0 * s,
            format!("{} {name}", state.badge()),
            st_col,
            false,
        );

        let bx0 = row_r.x + row_r.w - 56.0 * s;
        let b_stage = Rect {
            x: bx0,
            y: y + 2.0 * s,
            w: 16.0 * s,
            h: 18.0 * s,
        };
        let b_unstage = Rect {
            x: bx0 + 18.0 * s,
            y: y + 2.0 * s,
            w: 16.0 * s,
            h: 18.0 * s,
        };
        let b_discard = Rect {
            x: bx0 + 36.0 * s,
            y: y + 2.0 * s,
            w: 16.0 * s,
            h: 18.0 * s,
        };
        scene.text(
            b_stage.x + 3.0 * s,
            b_stage.y,
            b_stage.w,
            b_stage.h,
            11.0 * s,
            "+",
            if b_stage.contains(mx, my) {
                t.status_ok
            } else {
                t.text_muted
            },
            true,
        );
        scene.text(
            b_unstage.x + 3.0 * s,
            b_unstage.y,
            b_unstage.w,
            b_unstage.h,
            11.0 * s,
            "-",
            if b_unstage.contains(mx, my) {
                t.status_warn
            } else {
                t.text_muted
            },
            true,
        );
        scene.text(
            b_discard.x + 2.0 * s,
            b_discard.y,
            b_discard.w,
            b_discard.h,
            11.0 * s,
            "↺",
            if b_discard.contains(mx, my) {
                t.status_error
            } else {
                t.text_muted
            },
            false,
        );
        ide_hits.push(IdeHitRegion {
            rect: b_stage,
            action: IdeHitAction::GitStage(path.clone()),
        });
        ide_hits.push(IdeHitRegion {
            rect: b_unstage,
            action: IdeHitAction::GitUnstage(path.clone()),
        });
        ide_hits.push(IdeHitRegion {
            rect: b_discard,
            action: IdeHitAction::GitDiscard(path.clone()),
        });
        y += row_h;
    }

    // Diff preview box
    if !ui.git_panel.selected_diff_text.is_empty() && y + 36.0 * s < sb.y + sb.h {
        let diff_y = y.max(sb.y + sb.h * 0.68) + 4.0 * s;
        let diff_h = (sb.y + sb.h - diff_y - 6.0 * s).max(24.0 * s);
        scene.rounded_rect(
            sb.x + pad,
            diff_y,
            inner_w,
            diff_h,
            4.0 * s,
            t.bg_editor,
            1.0,
            t.border,
        );
        let mut ly = diff_y + 4.0 * s;
        for line in ui.git_panel.selected_diff_text.lines().take(12) {
            if ly + 14.0 * s > diff_y + diff_h {
                break;
            }
            let col = if line.starts_with('+') && !line.starts_with("+++") {
                t.status_ok
            } else if line.starts_with('-') && !line.starts_with("---") {
                t.status_error
            } else if line.starts_with("@@") {
                t.border_focus
            } else {
                t.text_muted
            };
            scene.text(
                sb.x + pad + 6.0 * s,
                ly,
                inner_w - 10.0 * s,
                14.0 * s,
                10.0 * s,
                line.to_string(),
                col,
                false,
            );
            ly += 14.0 * s;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_debug_sidebar(
    scene: &mut Scene,
    sb: Rect,
    ui: &UiSnapshot<'_>,
    mx: f32,
    my: f32,
    s: f32,
    ide_hits: &mut Vec<IdeHitRegion>,
) {
    let t = &ui.theme.ui;
    let pad = 10.0 * s;
    let inner_w = (sb.w - pad * 2.0).max(40.0);
    let mut y = sb.y + 10.0 * s;

    let state_txt = if !ui.debug_panel.is_running {
        "IDLE"
    } else if ui.debug_panel.is_paused {
        "PAUSED"
    } else {
        "RUNNING"
    };
    scene.ui_text(
        sb.x + pad,
        y,
        inner_w,
        18.0 * s,
        11.0 * s,
        format!("RUN & DEBUG  ·  {state_txt}"),
        t.text_secondary,
        true,
    );
    y += 24.0 * s;

    // Transport controls
    let btn_w = ((inner_w - 16.0 * s) / 5.0).max(24.0 * s);
    let controls = [
        ("▶", t.status_ok, IdeHitAction::DebugStartContinue),
        ("↷", t.text_primary, IdeHitAction::DebugStepOver),
        ("↓", t.text_primary, IdeHitAction::DebugStepInto),
        ("↑", t.text_primary, IdeHitAction::DebugStepOut),
        ("■", t.status_error, IdeHitAction::DebugStop),
    ];
    for (i, (sym, col, act)) in controls.into_iter().enumerate() {
        let r = Rect {
            x: sb.x + pad + i as f32 * (btn_w + 4.0 * s),
            y,
            w: btn_w,
            h: 24.0 * s,
        };
        scene.rounded_rect(
            r.x,
            r.y,
            r.w,
            r.h,
            4.0 * s,
            if r.contains(mx, my) {
                t.bg_hover
            } else {
                t.bg_tab_active
            },
            1.0,
            t.border,
        );
        scene.text(
            r.x + (r.w * 0.32),
            r.y + 4.0 * s,
            r.w,
            18.0 * s,
            12.0 * s,
            sym,
            col,
            true,
        );
        ide_hits.push(IdeHitRegion { rect: r, action: act });
    }
    y += 32.0 * s;

    // Breakpoints
    let bps = ui.debug_panel.breakpoints.list_all();
    scene.text(
        sb.x + pad,
        y,
        inner_w,
        16.0 * s,
        10.5 * s,
        format!("BREAKPOINTS ({})", bps.len()),
        t.text_muted,
        true,
    );
    y += 18.0 * s;
    for (path, bp) in bps.iter().take(6) {
        if y + 20.0 * s > sb.y + sb.h - 60.0 * s {
            break;
        }
        let r = Rect {
            x: sb.x + pad,
            y,
            w: inner_w,
            h: 20.0 * s,
        };
        if r.contains(mx, my) {
            scene.rounded_rect(r.x, r.y, r.w, r.h, 3.0 * s, t.bg_hover, 0.0, t.border);
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
        scene.text(
            r.x + 4.0 * s,
            r.y + 2.5 * s,
            r.w - 8.0 * s,
            18.0 * s,
            11.0 * s,
            format!("● {name}:{}", bp.line),
            Color::rgba(229, 72, 77, 255),
            false,
        );
        ide_hits.push(IdeHitRegion {
            rect: r,
            action: IdeHitAction::DebugJumpBreakpoint(path.clone(), bp.line),
        });
        y += 20.0 * s;
    }
    y += 8.0 * s;

    // Call Stack
    scene.text(
        sb.x + pad,
        y,
        inner_w,
        16.0 * s,
        10.5 * s,
        format!("CALL STACK ({})", ui.debug_panel.stack_frames.len()),
        t.text_muted,
        true,
    );
    y += 18.0 * s;
    for (i, frame) in ui.debug_panel.stack_frames.iter().take(6).enumerate() {
        if y + 20.0 * s > sb.y + sb.h - 40.0 * s {
            break;
        }
        let r = Rect {
            x: sb.x + pad,
            y,
            w: inner_w,
            h: 20.0 * s,
        };
        let is_sel = i == ui.debug_panel.selected_frame_idx;
        if is_sel || r.contains(mx, my) {
            scene.rounded_rect(r.x, r.y, r.w, r.h, 3.0 * s, t.bg_hover, 0.0, t.border);
        }
        scene.text(
            r.x + 4.0 * s,
            r.y + 2.5 * s,
            r.w - 8.0 * s,
            18.0 * s,
            11.0 * s,
            format!("{} (Ln {})", frame.name, frame.line),
            if is_sel { t.accent } else { t.text_primary },
            is_sel,
        );
        ide_hits.push(IdeHitRegion {
            rect: r,
            action: IdeHitAction::DebugSelectFrame(i),
        });
        y += 20.0 * s;
    }
    y += 8.0 * s;

    // Variables
    scene.text(
        sb.x + pad,
        y,
        inner_w,
        16.0 * s,
        10.5 * s,
        format!("VARIABLES ({})", ui.debug_panel.variables.len()),
        t.text_muted,
        true,
    );
    y += 18.0 * s;
    for var in ui.debug_panel.variables.iter().take(6) {
        if y + 18.0 * s > sb.y + sb.h - 28.0 * s {
            break;
        }
        scene.text(
            sb.x + pad + 4.0 * s,
            y,
            inner_w - 8.0 * s,
            18.0 * s,
            10.5 * s,
            format!("{} = {}", var.name, var.value),
            t.text_secondary,
            false,
        );
        y += 18.0 * s;
    }

    // Debug output tail
    if !ui.debug_panel.output_lines.is_empty() && y + 20.0 * s < sb.y + sb.h {
        y += 6.0 * s;
        scene.text(
            sb.x + pad,
            y,
            inner_w,
            16.0 * s,
            10.5 * s,
            "OUTPUT",
            t.text_muted,
            true,
        );
        y += 18.0 * s;
        let skip = ui.debug_panel.output_lines.len().saturating_sub(5);
        for line in ui.debug_panel.output_lines.iter().skip(skip) {
            if y + 16.0 * s > sb.y + sb.h {
                break;
            }
            scene.text(
                sb.x + pad + 4.0 * s,
                y,
                inner_w - 8.0 * s,
                16.0 * s,
                10.0 * s,
                line.clone(),
                t.text_muted,
                false,
            );
            y += 16.0 * s;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_plugins_sidebar(
    scene: &mut Scene,
    sb: Rect,
    ui: &UiSnapshot<'_>,
    mx: f32,
    my: f32,
    s: f32,
    ide_hits: &mut Vec<IdeHitRegion>,
) {
    let t = &ui.theme.ui;
    let pad = 10.0 * s;
    let inner_w = (sb.w - pad * 2.0).max(40.0);
    let max_y = sb.y + sb.h - 8.0 * s;
    let mut y = sb.y + 10.0 * s;

    // Header + compact action buttons (Reload, +Git, +New)
    scene.ui_text(
        sb.x + pad,
        y,
        (inner_w - 118.0 * s).max(40.0),
        18.0 * s,
        11.0 * s,
        "PLUGINS",
        t.text_secondary,
        true,
    );
    let btn_h = 20.0 * s;
    let btn_y = y - 2.0 * s;
    let new_r = Rect {
        x: sb.x + sb.w - 42.0 * s,
        y: btn_y,
        w: 32.0 * s,
        h: btn_h,
    };
    let git_r = Rect {
        x: new_r.x - 38.0 * s,
        y: btn_y,
        w: 34.0 * s,
        h: btn_h,
    };
    let reload_r = Rect {
        x: git_r.x - 28.0 * s,
        y: btn_y,
        w: 24.0 * s,
        h: btn_h,
    };

    for (rect, label, act) in [
        (reload_r, "↻", IdeHitAction::PluginReload),
        (git_r, "+Git", IdeHitAction::PluginPromptGit),
        (new_r, "+New", IdeHitAction::PluginPromptScaffold),
    ] {
        let hov = rect.contains(mx, my);
        scene.rounded_rect(
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            4.0 * s,
            if hov { t.bg_hover } else { t.bg_tab_active },
            1.0,
            t.border,
        );
        scene.text(
            rect.x + 5.0 * s,
            rect.y + 2.5 * s,
            rect.w - 6.0 * s,
            16.0 * s,
            10.0 * s,
            label,
            if hov { t.text_primary } else { t.text_secondary },
            false,
        );
        ide_hits.push(IdeHitRegion { rect, action: act });
    }
    y += 26.0 * s;

    // -------------------------------------------------------------------------
    // 1. Installed Plugins
    // -------------------------------------------------------------------------
    let installed = ui.plugin_panel.manager.list();
    scene.text(
        sb.x + pad,
        y,
        inner_w,
        16.0 * s,
        10.0 * s,
        format!("INSTALLED ({})", installed.len()),
        t.text_muted,
        true,
    );
    y += 17.0 * s;

    if installed.is_empty() {
        scene.text(
            sb.x + pad,
            y,
            inner_w,
            18.0 * s,
            10.5 * s,
            "No installed plugins yet.",
            t.text_muted,
            false,
        );
        y += 20.0 * s;
    } else {
        for p in installed.iter().take(4) {
            if y + 36.0 * s > max_y {
                break;
            }
            let card = Rect {
                x: sb.x + pad,
                y,
                w: inner_w,
                h: 34.0 * s,
            };
            scene.rounded_rect(card.x, card.y, card.w, card.h, 4.0 * s, t.bg_editor, 1.0, t.border);
            scene.text(
                card.x + 7.0 * s,
                card.y + 3.0 * s,
                (card.w - 72.0 * s).max(20.0),
                15.0 * s,
                11.0 * s,
                format!("{} v{}", p.manifest.name, p.manifest.version),
                t.text_primary,
                true,
            );
            scene.text(
                card.x + 7.0 * s,
                card.y + 18.0 * s,
                (card.w - 72.0 * s).max(20.0),
                13.0 * s,
                9.5 * s,
                p.manifest.description.clone(),
                t.text_muted,
                false,
            );

            let tog = Rect {
                x: card.x + card.w - 64.0 * s,
                y: card.y + 7.0 * s,
                w: 36.0 * s,
                h: 19.0 * s,
            };
            scene.rounded_rect(
                tog.x,
                tog.y,
                tog.w,
                tog.h,
                3.5 * s,
                if p.enabled { t.status_ok } else { t.bg_tab_active },
                1.0,
                t.border,
            );
            scene.text(
                tog.x + 7.0 * s,
                tog.y + 2.5 * s,
                tog.w - 6.0 * s,
                15.0 * s,
                9.5 * s,
                if p.enabled { "ON" } else { "OFF" },
                if p.enabled {
                    Color::rgba(16, 18, 22, 255)
                } else {
                    t.text_muted
                },
                true,
            );
            ide_hits.push(IdeHitRegion {
                rect: tog,
                action: IdeHitAction::PluginToggle(p.manifest.id.clone()),
            });

            let del = Rect {
                x: card.x + card.w - 24.0 * s,
                y: card.y + 7.0 * s,
                w: 19.0 * s,
                h: 19.0 * s,
            };
            let del_h = del.contains(mx, my);
            scene.rounded_rect(
                del.x,
                del.y,
                del.w,
                del.h,
                3.5 * s,
                if del_h {
                    Color::rgba(229, 72, 77, 45)
                } else {
                    t.bg_tab_active
                },
                1.0,
                t.border,
            );
            scene.text(
                del.x + 5.0 * s,
                del.y + 1.5 * s,
                del.w,
                del.h,
                11.0 * s,
                "×",
                if del_h { t.status_error } else { t.text_muted },
                false,
            );
            ide_hits.push(IdeHitRegion {
                rect: del,
                action: IdeHitAction::PluginUninstall(p.manifest.id.clone()),
            });
            y += 38.0 * s;
        }
    }

    // Plugin custom commands (if any)
    let cmds = ui.plugin_panel.manager.custom_commands();
    if !cmds.is_empty() && y + 36.0 * s < max_y {
        for (_, cmd) in cmds.iter().take(3) {
            if y + 20.0 * s > max_y {
                break;
            }
            let r = Rect {
                x: sb.x + pad,
                y,
                w: inner_w,
                h: 19.0 * s,
            };
            if r.contains(mx, my) {
                scene.rounded_rect(r.x, r.y, r.w, r.h, 3.0 * s, t.bg_hover, 0.0, t.border);
            }
            scene.text(
                r.x + 5.0 * s,
                r.y + 2.0 * s,
                r.w - 8.0 * s,
                15.0 * s,
                10.5 * s,
                format!("▶ {}", cmd.title),
                t.border_focus,
                false,
            );
            ide_hits.push(IdeHitRegion {
                rect: r,
                action: IdeHitAction::PluginRunCommand(cmd.id.clone()),
            });
            y += 20.0 * s;
        }
        y += 4.0 * s;
    }

    // -------------------------------------------------------------------------
    // 2. Marketplace (Available Plugins)
    // -------------------------------------------------------------------------
    if y + 28.0 * s < max_y {
        scene.rect(sb.x + pad, y, inner_w, 1.0, t.border);
        y += 7.0 * s;
        let available = ui.plugin_panel.available_plugins();
        scene.text(
            sb.x + pad,
            y,
            inner_w,
            16.0 * s,
            10.0 * s,
            format!("MARKETPLACE ({})", available.len()),
            t.text_muted,
            true,
        );
        y += 17.0 * s;

        if available.is_empty() {
            let msg = if ui.plugin_panel.registry.plugins.is_empty() {
                "No bundled registry found."
            } else {
                "All bundled plugins installed."
            };
            scene.text(
                sb.x + pad,
                y,
                inner_w,
                18.0 * s,
                10.5 * s,
                msg,
                t.text_muted,
                false,
            );
            y += 20.0 * s;
        } else {
            for entry in available.iter().take(4) {
                if y + 36.0 * s > max_y {
                    break;
                }
                let card = Rect {
                    x: sb.x + pad,
                    y,
                    w: inner_w,
                    h: 34.0 * s,
                };
                scene.rounded_rect(
                    card.x,
                    card.y,
                    card.w,
                    card.h,
                    4.0 * s,
                    t.bg_editor,
                    1.0,
                    t.border,
                );
                scene.text(
                    card.x + 7.0 * s,
                    card.y + 3.0 * s,
                    (card.w - 60.0 * s).max(20.0),
                    15.0 * s,
                    11.0 * s,
                    format!("{} v{}", entry.name, entry.version),
                    t.text_primary,
                    true,
                );
                scene.text(
                    card.x + 7.0 * s,
                    card.y + 18.0 * s,
                    (card.w - 60.0 * s).max(20.0),
                    13.0 * s,
                    9.5 * s,
                    entry.description.clone(),
                    t.text_muted,
                    false,
                );
                let inst_r = Rect {
                    x: card.x + card.w - 52.0 * s,
                    y: card.y + 7.0 * s,
                    w: 46.0 * s,
                    h: 19.0 * s,
                };
                let inst_h = inst_r.contains(mx, my);
                scene.rounded_rect(
                    inst_r.x,
                    inst_r.y,
                    inst_r.w,
                    inst_r.h,
                    3.5 * s,
                    if inst_h { t.accent } else { t.bg_tab_active },
                    1.0,
                    t.border,
                );
                scene.text(
                    inst_r.x + 6.0 * s,
                    inst_r.y + 2.5 * s,
                    inst_r.w - 6.0 * s,
                    15.0 * s,
                    9.5 * s,
                    "Install",
                    if inst_h {
                        Color::rgba(16, 18, 22, 255)
                    } else {
                        t.text_primary
                    },
                    inst_h,
                );
                ide_hits.push(IdeHitRegion {
                    rect: inst_r,
                    action: IdeHitAction::PluginInstallRegistry(entry.id.clone()),
                });
                y += 38.0 * s;
            }
        }
    }

    // -------------------------------------------------------------------------
    // 3. LSP / DAP Toolchains
    // -------------------------------------------------------------------------
    if y + 34.0 * s < max_y {
        y += 4.0 * s;
        scene.rect(sb.x + pad, y, inner_w, 1.0, t.border);
        y += 7.0 * s;

        let installed_tc = ui.toolchain_panel.installed_count();
        let total_tc = ui.toolchain_panel.detected.len();
        scene.text(
            sb.x + pad,
            y + 2.0 * s,
            (inner_w - 54.0 * s).max(40.0),
            16.0 * s,
            10.0 * s,
            format!("LSP/DAP TOOLCHAINS ({installed_tc}/{total_tc})"),
            t.text_muted,
            true,
        );
        let det_r = Rect {
            x: sb.x + sb.w - 58.0 * s,
            y: y - 1.0 * s,
            w: 48.0 * s,
            h: 19.0 * s,
        };
        let det_h = det_r.contains(mx, my);
        scene.rounded_rect(
            det_r.x,
            det_r.y,
            det_r.w,
            det_r.h,
            3.5 * s,
            if det_h { t.bg_hover } else { t.bg_tab_active },
            1.0,
            t.border,
        );
        scene.text(
            det_r.x + 6.0 * s,
            det_r.y + 2.5 * s,
            det_r.w - 6.0 * s,
            15.0 * s,
            9.5 * s,
            "Detect",
            if det_h {
                t.text_primary
            } else {
                t.text_secondary
            },
            false,
        );
        ide_hits.push(IdeHitRegion {
            rect: det_r,
            action: IdeHitAction::ToolchainDetect,
        });
        y += 22.0 * s;

        for (spec, status) in &ui.toolchain_panel.detected {
            if y + 24.0 * s > max_y {
                break;
            }
            let row = Rect {
                x: sb.x + pad,
                y,
                w: inner_w,
                h: 22.0 * s,
            };
            let kind_tag = match spec.kind {
                ToolKind::Lsp => "LSP",
                ToolKind::Dap => "DAP",
                ToolKind::Formatter => "FMT",
            };
            scene.text(
                row.x + 2.0 * s,
                row.y + 3.5 * s,
                (row.w - 62.0 * s).max(20.0),
                16.0 * s,
                10.5 * s,
                format!("[{kind_tag}] {}", spec.name),
                t.text_primary,
                false,
            );

            let is_installing = ui.toolchain_panel.installing_id.as_deref() == Some(&spec.id);
            match status {
                ToolStatus::Installed(_) => {
                    scene.text(
                        row.x + row.w - 56.0 * s,
                        row.y + 3.5 * s,
                        56.0 * s,
                        16.0 * s,
                        9.5 * s,
                        "Installed",
                        t.status_ok,
                        true,
                    );
                }
                ToolStatus::Missing => {
                    let btn = Rect {
                        x: row.x + row.w - 54.0 * s,
                        y: row.y + 1.5 * s,
                        w: 52.0 * s,
                        h: 19.0 * s,
                    };
                    let hov = !is_installing && btn.contains(mx, my);
                    scene.rounded_rect(
                        btn.x,
                        btn.y,
                        btn.w,
                        btn.h,
                        3.5 * s,
                        if is_installing {
                            t.bg_editor
                        } else if hov {
                            t.accent
                        } else {
                            t.bg_tab_active
                        },
                        1.0,
                        t.border,
                    );
                    scene.text(
                        btn.x + 6.0 * s,
                        btn.y + 2.5 * s,
                        btn.w - 6.0 * s,
                        15.0 * s,
                        9.5 * s,
                        if is_installing { "Busy..." } else { "Install" },
                        if is_installing {
                            t.status_warn
                        } else if hov {
                            Color::rgba(16, 18, 22, 255)
                        } else {
                            t.text_secondary
                        },
                        hov,
                    );
                    if !is_installing {
                        ide_hits.push(IdeHitRegion {
                            rect: btn,
                            action: IdeHitAction::ToolchainInstall(spec.id.clone()),
                        });
                    }
                }
            }
            y += 24.0 * s;
        }
    }

    // Status footer (plugin output or toolchain install status)
    if let Some(msg) = ui
        .toolchain_panel
        .status_message
        .as_deref()
        .or(ui.plugin_panel.last_output.as_deref())
    {
        if y + 16.0 * s <= max_y + 4.0 * s {
            scene.text(
                sb.x + pad,
                y + 2.0 * s,
                inner_w,
                16.0 * s,
                9.5 * s,
                msg.to_string(),
                t.status_ok,
                false,
            );
        }
    }
}
