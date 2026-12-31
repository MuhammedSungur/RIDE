use crate::anim::{anim_key, AnimEngine};
use crate::ui::Rect;
use ride_core::{AutoSaveMode, Color, RideConfig, Theme};
use ride_render::{Scene, TextSpan};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsCategory {
    Appearance,
    Effects,
    Editor,
    AutoSave,
    Intelligence,
}

impl SettingsCategory {
    pub const ALL: [SettingsCategory; 5] = [
        SettingsCategory::Appearance,
        SettingsCategory::Effects,
        SettingsCategory::Editor,
        SettingsCategory::AutoSave,
        SettingsCategory::Intelligence,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Effects => "Effects",
            Self::Editor => "Editor",
            Self::AutoSave => "Auto Save",
            Self::Intelligence => "Intelligence",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::Appearance => "Theme, typography, and visual guides",
            Self::Effects => "Motion, startup animation, and typing effects",
            Self::Editor => "Indentation and typing behavior",
            Self::AutoSave => "Choose when modified files are saved automatically",
            Self::Intelligence => "Language servers, typo quick-fixes, and Git",
        }
    }
}

#[derive(Debug, Clone)]
pub enum SettingsControlAction {
    BackToEditor,
    SelectCategory(SettingsCategory),
    SelectTheme(String),
    FontDec,
    FontInc,
    FocusFontInput,
    SetTabSize(usize),
    SetAutoSave(AutoSaveMode),
    ToggleAutoPairs,
    ToggleLineNumbers,
    ToggleIndentGuides,
    ToggleAnimations,
    ToggleSplashAnimation,
    ToggleTypingEffect,
    TypingSpeedDec,
    TypingSpeedInc,
    SetTypingSpeed(f32),
    ToggleLsp,
    ToggleGit,
}

pub struct SettingsHitRegion {
    pub rect: Rect,
    pub action: SettingsControlAction,
}

pub struct SettingsViewState<'a> {
    pub category: SettingsCategory,
    pub scroll_y: f32,
    pub editing_font_input: bool,
    pub font_input_buf: &'a str,
    pub config: &'a RideConfig,
    pub theme: &'a Theme,
    pub themes: &'a [(String, Option<std::path::PathBuf>, Theme)],
    pub mouse_pos: (f32, f32),
    pub anim: &'a AnimEngine,
}

/// Renders the two-column Settings page and returns all interactive hit regions.
pub fn draw_settings_page(
    scene: &mut Scene,
    page: Rect,
    scale: f32,
    st: &SettingsViewState<'_>,
) -> Vec<SettingsHitRegion> {
    let s = scale;
    let t = &st.theme.ui;
    let (mx, my) = st.mouse_pos;
    let mut hits = Vec::new();

    // Base page background
    scene.rect(page.x, page.y, page.w, page.h, t.bg_editor);

    // Top bar
    let header_h = 52.0 * s;
    scene.rect(page.x, page.y + header_h, page.w, 1.0, t.border);
    scene.text(
        page.x + 24.0 * s,
        page.y + 14.0 * s,
        240.0 * s,
        26.0 * s,
        16.0 * s,
        "Settings",
        t.text_primary,
        true,
    );

    let back_btn = Rect {
        x: page.x + page.w - 160.0 * s,
        y: page.y + 12.0 * s,
        w: 138.0 * s,
        h: 28.0 * s,
    };
    let back_hover = back_btn.contains(mx, my);
    scene.rounded_rect(
        back_btn.x,
        back_btn.y,
        back_btn.w,
        back_btn.h,
        5.0 * s,
        if back_hover { t.bg_hover } else { t.bg_sidebar },
        1.0 * s,
        t.border,
    );
    scene.text(
        back_btn.x + 12.0 * s,
        back_btn.y + 5.5 * s,
        back_btn.w - 16.0 * s,
        20.0 * s,
        11.5 * s,
        "← Back to Editor",
        if back_hover { t.text_primary } else { t.text_secondary },
        false,
    );
    hits.push(SettingsHitRegion {
        rect: back_btn,
        action: SettingsControlAction::BackToEditor,
    });

    // Left category navigation rail
    let nav_w = 186.0 * s;
    let body_y = page.y + header_h + 1.0;
    let body_h = (page.h - header_h - 1.0).max(1.0);
    scene.rect(page.x, body_y, nav_w, body_h, t.bg_sidebar);
    scene.rect(page.x + nav_w, body_y, 1.0, body_h, t.border);

    // Smoothly sliding active category pill & accent bar
    let cat_y = body_y + 18.0 * s + st.anim.settings_cat_y.value() * 36.0 * s;
    scene.rounded_rect(
        page.x + 12.0 * s,
        cat_y,
        nav_w - 24.0 * s,
        32.0 * s,
        5.0 * s,
        t.bg_tab_active,
        0.0,
        t.border,
    );
    scene.rect(
        page.x + 12.0 * s,
        cat_y + 6.0 * s,
        2.5 * s,
        20.0 * s,
        t.accent,
    );

    for (i, cat) in SettingsCategory::ALL.iter().enumerate() {
        let r = Rect {
            x: page.x + 12.0 * s,
            y: body_y + 18.0 * s + i as f32 * 36.0 * s,
            w: nav_w - 24.0 * s,
            h: 32.0 * s,
        };
        let active = *cat == st.category;
        let hovered = r.contains(mx, my);
        if !active && hovered {
            scene.rounded_rect(r.x, r.y, r.w, r.h, 5.0 * s, t.bg_hover, 0.0, t.border);
        }
        scene.text(
            r.x + 14.0 * s,
            r.y + 7.0 * s,
            r.w - 18.0 * s,
            20.0 * s,
            12.5 * s,
            cat.label(),
            if active {
                t.text_primary
            } else if hovered {
                t.text_primary
            } else {
                t.text_secondary
            },
            active,
        );
        hits.push(SettingsHitRegion {
            rect: r,
            action: SettingsControlAction::SelectCategory(*cat),
        });
    }

    // Right content column (spacious, clean dividers — no nested card clutter)
    let content_x = page.x + nav_w + 36.0 * s;
    let content_w = (page.w - nav_w - 72.0 * s).min(680.0 * s).max(260.0 * s);
    let mut y = body_y + 24.0 * s - st.scroll_y;
    let clip_top = body_y + 4.0 * s;
    let clip_bottom = page.y + page.h - 8.0 * s;

    // Section title + subtitle
    if y >= clip_top - 30.0 * s && y <= clip_bottom {
        scene.text(
            content_x,
            y,
            content_w,
            24.0 * s,
            15.5 * s,
            st.category.label(),
            t.text_primary,
            true,
        );
        scene.text(
            content_x,
            y + 24.0 * s,
            content_w,
            18.0 * s,
            11.5 * s,
            st.category.subtitle(),
            t.text_muted,
            false,
        );
    }
    y += 58.0 * s;

    match st.category {
        SettingsCategory::Appearance => {
            // 1. Font Size: Stepper + Editable Numeric Input
            draw_setting_header(
                scene,
                content_x,
                y,
                content_w,
                s,
                "Font Size",
                "Controls the editor font size in pixels. Click the number to type directly.",
                t,
                clip_top,
                clip_bottom,
            );
            let ctrl_y = y + 48.0 * s;
            if ctrl_y >= clip_top && ctrl_y + 30.0 * s <= clip_bottom {
                let btn_minus = Rect {
                    x: content_x,
                    y: ctrl_y,
                    w: 32.0 * s,
                    h: 30.0 * s,
                };
                let input_box = Rect {
                    x: content_x + 36.0 * s,
                    y: ctrl_y,
                    w: 64.0 * s,
                    h: 30.0 * s,
                };
                let btn_plus = Rect {
                    x: content_x + 104.0 * s,
                    y: ctrl_y,
                    w: 32.0 * s,
                    h: 30.0 * s,
                };

                draw_small_btn(scene, btn_minus, "−", btn_minus.contains(mx, my), t, s);
                scene.rounded_rect(
                    input_box.x,
                    input_box.y,
                    input_box.w,
                    input_box.h,
                    5.0 * s,
                    t.bg_sidebar,
                    1.0 * s,
                    if st.editing_font_input { t.accent } else { t.border },
                );
                let val_str = if st.editing_font_input {
                    format!("{}|", st.font_input_buf)
                } else {
                    format!("{}", st.config.font_size as i32)
                };
                scene.text(
                    input_box.x + 14.0 * s,
                    input_box.y + 6.0 * s,
                    input_box.w - 18.0 * s,
                    20.0 * s,
                    12.5 * s,
                    val_str,
                    t.text_primary,
                    true,
                );
                draw_small_btn(scene, btn_plus, "+", btn_plus.contains(mx, my), t, s);
                scene.text(
                    content_x + 146.0 * s,
                    ctrl_y + 7.0 * s,
                    40.0 * s,
                    20.0 * s,
                    11.5 * s,
                    "px",
                    t.text_muted,
                    false,
                );

                hits.push(SettingsHitRegion {
                    rect: btn_minus,
                    action: SettingsControlAction::FontDec,
                });
                hits.push(SettingsHitRegion {
                    rect: input_box,
                    action: SettingsControlAction::FocusFontInput,
                });
                hits.push(SettingsHitRegion {
                    rect: btn_plus,
                    action: SettingsControlAction::FontInc,
                });
            }
            y += 96.0 * s;
            draw_divider(scene, content_x, y, content_w, t.border, clip_top, clip_bottom);
            y += 20.0 * s;

            // 2. Switches: Line Numbers & Indent Guides
            if let Some(hit) = draw_switch_row(
                scene,
                content_x,
                y,
                content_w,
                s,
                "Show Line Numbers",
                "Display line numbers in the left gutter next to your code.",
                st.config.line_numbers,
                mx,
                my,
                t,
                clip_top,
                clip_bottom,
                SettingsControlAction::ToggleLineNumbers,
                st.anim,
            ) {
                hits.push(hit);
            }
            y += 66.0 * s;
            draw_divider(scene, content_x, y, content_w, t.border, clip_top, clip_bottom);
            y += 20.0 * s;

            if let Some(hit) = draw_switch_row(
                scene,
                content_x,
                y,
                content_w,
                s,
                "Indent Guides",
                "Render subtle vertical gray lines for nested indentation blocks.",
                st.config.indent_guides,
                mx,
                my,
                t,
                clip_top,
                clip_bottom,
                SettingsControlAction::ToggleIndentGuides,
                st.anim,
            ) {
                hits.push(hit);
            }
            y += 66.0 * s;
            draw_divider(scene, content_x, y, content_w, t.border, clip_top, clip_bottom);
            y += 20.0 * s;

            // 3. Color Theme Radio Selector with Color Swatch Previews
            draw_setting_header(
                scene,
                content_x,
                y,
                content_w,
                s,
                "Color Theme",
                "Select a built-in theme or drop custom .toml files into themes/.",
                t,
                clip_top,
                clip_bottom,
            );
            y += 50.0 * s;
            for (name, _, th) in st.themes {
                let r = Rect {
                    x: content_x,
                    y,
                    w: content_w,
                    h: 36.0 * s,
                };
                if r.y >= clip_top && r.y + r.h <= clip_bottom {
                    let selected = *name == st.theme.name;
                    let hovered = r.contains(mx, my);
                    if hovered {
                        scene.rounded_rect(r.x, r.y, r.w, r.h, 6.0 * s, t.bg_hover, 0.0, t.border);
                    }
                    draw_radio_circle(scene, r.x + 10.0 * s, r.y + 10.0 * s, 16.0 * s, selected, t, s);
                    scene.text(
                        r.x + 36.0 * s,
                        r.y + 9.0 * s,
                        r.w - 120.0 * s,
                        20.0 * s,
                        12.5 * s,
                        name.clone(),
                        if selected { t.text_primary } else { t.text_secondary },
                        selected,
                    );
                    // 3 swatch dots showing theme preview
                    let sw_y = r.y + 12.0 * s;
                    let sw_x = r.x + r.w - 64.0 * s;
                    for (si, col) in [th.ui.bg_editor, th.ui.accent, th.syntax.function].iter().enumerate() {
                        scene.rounded_rect(
                            sw_x + si as f32 * 18.0 * s,
                            sw_y,
                            12.0 * s,
                            12.0 * s,
                            6.0 * s,
                            *col,
                            1.0,
                            t.border,
                        );
                    }
                    hits.push(SettingsHitRegion {
                        rect: r,
                        action: SettingsControlAction::SelectTheme(name.clone()),
                    });
                }
                y += 40.0 * s;
            }
        }

        SettingsCategory::Effects => {
            // 1. Master switch for all UI animations
            if let Some(hit) = draw_switch_row(
                scene,
                content_x,
                y,
                content_w,
                s,
                "Enable Animations",
                "Master switch for all hardware-accelerated motion and effects in R.IDE.",
                st.config.animations_enabled,
                mx,
                my,
                t,
                clip_top,
                clip_bottom,
                SettingsControlAction::ToggleAnimations,
                st.anim,
            ) {
                hits.push(hit);
            }
            y += 66.0 * s;
            draw_divider(scene, content_x, y, content_w, t.border, clip_top, clip_bottom);
            y += 20.0 * s;

            // 2. Startup splash animation switch
            if let Some(hit) = draw_switch_row(
                scene,
                content_x,
                y,
                content_w,
                s,
                "Startup Logo Animation",
                "Play the floating R.Ide/ logo and LED strip transition when launching.",
                st.config.splash_animation,
                mx,
                my,
                t,
                clip_top,
                clip_bottom,
                SettingsControlAction::ToggleSplashAnimation,
                st.anim,
            ) {
                hits.push(hit);
            }
            y += 66.0 * s;
            draw_divider(scene, content_x, y, content_w, t.border, clip_top, clip_bottom);
            y += 20.0 * s;

            // 3. Typing slide effect switch (sliding caret + gliding characters)
            if let Some(hit) = draw_switch_row(
                scene,
                content_x,
                y,
                content_w,
                s,
                "Typing Slide Effect",
                "Smoothly glide the caret and slide newly typed characters into place.",
                st.config.typing_effect_enabled,
                mx,
                my,
                t,
                clip_top,
                clip_bottom,
                SettingsControlAction::ToggleTypingEffect,
                st.anim,
            ) {
                hits.push(hit);
            }
            y += 66.0 * s;
            draw_divider(scene, content_x, y, content_w, t.border, clip_top, clip_bottom);
            y += 20.0 * s;

            // 4. Typing Effect Speed: Stepper + Quick Presets (0.5x | 1.0x | 1.5x | 2.0x)
            draw_setting_header(
                scene,
                content_x,
                y,
                content_w,
                s,
                "Typing Effect Speed",
                "Adjust how fast the caret glides and newly typed letters slide in.",
                t,
                clip_top,
                clip_bottom,
            );
            let ctrl_y = y + 48.0 * s;
            if ctrl_y >= clip_top && ctrl_y + 32.0 * s <= clip_bottom {
                let btn_minus = Rect {
                    x: content_x,
                    y: ctrl_y,
                    w: 32.0 * s,
                    h: 30.0 * s,
                };
                let val_box = Rect {
                    x: content_x + 36.0 * s,
                    y: ctrl_y,
                    w: 68.0 * s,
                    h: 30.0 * s,
                };
                let btn_plus = Rect {
                    x: content_x + 108.0 * s,
                    y: ctrl_y,
                    w: 32.0 * s,
                    h: 30.0 * s,
                };

                draw_small_btn(scene, btn_minus, "−", btn_minus.contains(mx, my), t, s);
                scene.rounded_rect(
                    val_box.x,
                    val_box.y,
                    val_box.w,
                    val_box.h,
                    5.0 * s,
                    t.bg_sidebar,
                    1.0 * s,
                    t.border,
                );
                scene.text(
                    val_box.x + 12.0 * s,
                    val_box.y + 6.0 * s,
                    val_box.w - 16.0 * s,
                    20.0 * s,
                    12.5 * s,
                    format!("{:.2}x", st.config.typing_effect_speed),
                    t.text_primary,
                    true,
                );
                draw_small_btn(scene, btn_plus, "+", btn_plus.contains(mx, my), t, s);

                hits.push(SettingsHitRegion {
                    rect: btn_minus,
                    action: SettingsControlAction::TypingSpeedDec,
                });
                hits.push(SettingsHitRegion {
                    rect: btn_plus,
                    action: SettingsControlAction::TypingSpeedInc,
                });

                // Quick speed preset pills
                let presets = [(0.5f32, "0.5x"), (1.0, "1.0x"), (1.5, "1.5x"), (2.0, "2.0x")];
                let pill_start_x = content_x + 158.0 * s;
                let pill_w = 56.0 * s;
                let total_pill_w = pill_w * presets.len() as f32;
                scene.rounded_rect(
                    pill_start_x,
                    ctrl_y,
                    total_pill_w,
                    30.0 * s,
                    6.0 * s,
                    t.bg_sidebar,
                    1.0 * s,
                    t.border,
                );
                for (i, (val, label)) in presets.iter().enumerate() {
                    let r = Rect {
                        x: pill_start_x + i as f32 * pill_w,
                        y: ctrl_y,
                        w: pill_w,
                        h: 30.0 * s,
                    };
                    let selected = (st.config.typing_effect_speed - *val).abs() < 0.05;
                    let hovered = r.contains(mx, my);
                    if selected {
                        scene.rounded_rect(
                            r.x + 2.0 * s,
                            r.y + 2.0 * s,
                            r.w - 4.0 * s,
                            r.h - 4.0 * s,
                            4.0 * s,
                            t.bg_tab_active,
                            1.0 * s,
                            Color::rgba(t.accent.r, t.accent.g, t.accent.b, 140),
                        );
                    } else if hovered {
                        scene.rounded_rect(
                            r.x + 2.0 * s,
                            r.y + 2.0 * s,
                            r.w - 4.0 * s,
                            r.h - 4.0 * s,
                            4.0 * s,
                            t.bg_hover,
                            0.0,
                            t.border,
                        );
                    }
                    scene.text(
                        r.x + 12.0 * s,
                        r.y + 6.5 * s,
                        r.w - 14.0 * s,
                        18.0 * s,
                        11.5 * s,
                        *label,
                        if selected { t.text_primary } else { t.text_secondary },
                        selected,
                    );
                    hits.push(SettingsHitRegion {
                        rect: r,
                        action: SettingsControlAction::SetTypingSpeed(*val),
                    });
                }
            }
        }

        SettingsCategory::Editor => {
            // 1. Tab Size Segmented Control (2 | 4 | 8)
            draw_setting_header(
                scene,
                content_x,
                y,
                content_w,
                s,
                "Tab Size",
                "Number of spaces inserted when pressing Tab and used for indent guides.",
                t,
                clip_top,
                clip_bottom,
            );
            let seg_y = y + 48.0 * s;
            if seg_y >= clip_top && seg_y + 32.0 * s <= clip_bottom {
                let options = [(2usize, "2 spaces"), (4usize, "4 spaces"), (8usize, "8 spaces")];
                let seg_w = 96.0 * s;
                let total_w = seg_w * options.len() as f32;
                scene.rounded_rect(
                    content_x,
                    seg_y,
                    total_w,
                    32.0 * s,
                    6.0 * s,
                    t.bg_sidebar,
                    1.0 * s,
                    t.border,
                );
                for (i, (val, label)) in options.iter().enumerate() {
                    let r = Rect {
                        x: content_x + i as f32 * seg_w,
                        y: seg_y,
                        w: seg_w,
                        h: 32.0 * s,
                    };
                    let selected = st.config.tab_size == *val;
                    let hovered = r.contains(mx, my);
                    if selected {
                        scene.rounded_rect(
                            r.x + 2.0 * s,
                            r.y + 2.0 * s,
                            r.w - 4.0 * s,
                            r.h - 4.0 * s,
                            4.0 * s,
                            t.bg_tab_active,
                            1.0 * s,
                            Color::rgba(92, 200, 255, 110),
                        );
                    } else if hovered {
                        scene.rounded_rect(
                            r.x + 2.0 * s,
                            r.y + 2.0 * s,
                            r.w - 4.0 * s,
                            r.h - 4.0 * s,
                            4.0 * s,
                            t.bg_hover,
                            0.0,
                            t.border,
                        );
                    }
                    scene.text(
                        r.x + 16.0 * s,
                        r.y + 7.5 * s,
                        r.w - 20.0 * s,
                        20.0 * s,
                        12.0 * s,
                        *label,
                        if selected { t.text_primary } else { t.text_secondary },
                        selected,
                    );
                    hits.push(SettingsHitRegion {
                        rect: r,
                        action: SettingsControlAction::SetTabSize(*val),
                    });
                }
            }
            y += 98.0 * s;
            draw_divider(scene, content_x, y, content_w, t.border, clip_top, clip_bottom);
            y += 20.0 * s;

            // 2. Auto Close Pairs Switch
            if let Some(hit) = draw_switch_row(
                scene,
                content_x,
                y,
                content_w,
                s,
                "Auto Close Pairs",
                "Automatically insert matching (), [], {}, and quotes while typing.",
                st.config.auto_pairs,
                mx,
                my,
                t,
                clip_top,
                clip_bottom,
                SettingsControlAction::ToggleAutoPairs,
                st.anim,
            ) {
                hits.push(hit);
            }
        }

        SettingsCategory::AutoSave => {
            let modes = [
                (
                    AutoSaveMode::Off,
                    "Off",
                    "Save modified files only manually using Ctrl+S.",
                ),
                (
                    AutoSaveMode::AfterDelay,
                    "After Delay (1.5s)",
                    "Automatically saves 1.5 seconds after you pause typing.",
                ),
                (
                    AutoSaveMode::OnFocusChange,
                    "On Focus Change",
                    "Saves when switching tabs, clicking the terminal, or leaving the window.",
                ),
                (
                    AutoSaveMode::OnLineComplete,
                    "On Line Complete",
                    "Saves right after pressing Enter or finishing a statement with ';' or '}'.",
                ),
                (
                    AutoSaveMode::Smart,
                    "Smart (All Combined)",
                    "Combines focus change, line completion, and 1.5s idle delay automatically.",
                ),
            ];

            for (mode, title, desc) in modes {
                let r = Rect {
                    x: content_x,
                    y,
                    w: content_w,
                    h: 54.0 * s,
                };
                if r.y >= clip_top && r.y + r.h <= clip_bottom {
                    let selected = st.config.auto_save == mode;
                    let hovered = r.contains(mx, my);
                    if selected {
                        scene.rounded_rect(
                            r.x,
                            r.y,
                            r.w,
                            r.h,
                            6.0 * s,
                            t.bg_sidebar,
                            1.0 * s,
                            Color::rgba(92, 200, 255, 85),
                        );
                    } else if hovered {
                        scene.rounded_rect(r.x, r.y, r.w, r.h, 6.0 * s, t.bg_hover, 0.0, t.border);
                    }
                    draw_radio_circle(scene, r.x + 14.0 * s, r.y + 18.0 * s, 16.0 * s, selected, t, s);
                    scene.text(
                        r.x + 42.0 * s,
                        r.y + 8.0 * s,
                        r.w - 56.0 * s,
                        20.0 * s,
                        12.5 * s,
                        title,
                        if selected { t.text_primary } else { t.text_secondary },
                        selected,
                    );
                    scene.text(
                        r.x + 42.0 * s,
                        r.y + 28.0 * s,
                        r.w - 56.0 * s,
                        18.0 * s,
                        11.0 * s,
                        desc,
                        t.text_muted,
                        false,
                    );
                    hits.push(SettingsHitRegion {
                        rect: r,
                        action: SettingsControlAction::SetAutoSave(mode),
                    });
                }
                y += 62.0 * s;
            }
        }

        SettingsCategory::Intelligence => {
            if let Some(hit) = draw_switch_row(
                scene,
                content_x,
                y,
                content_w,
                s,
                "LSP, Autocomplete & Typo Suggestions",
                "Connects to installed language servers (rust-analyzer, clangd, pyright) and provides fuzzy autocomplete + Ctrl+. typo quick-fixes.",
                st.config.lsp_enabled,
                mx,
                my,
                t,
                clip_top,
                clip_bottom,
                SettingsControlAction::ToggleLsp,
                st.anim,
            ) {
                hits.push(hit);
            }
            y += 74.0 * s;
            draw_divider(scene, content_x, y, content_w, t.border, clip_top, clip_bottom);
            y += 20.0 * s;

            if let Some(hit) = draw_switch_row(
                scene,
                content_x,
                y,
                content_w,
                s,
                "Git Status Integration",
                "Shows the current Git branch in the status bar and M/U file status badges in Explorer.",
                st.config.git_enabled,
                mx,
                my,
                t,
                clip_top,
                clip_bottom,
                SettingsControlAction::ToggleGit,
                st.anim,
            ) {
                hits.push(hit);
            }
        }
    }

    hits
}

#[allow(clippy::too_many_arguments)]
fn draw_setting_header(
    scene: &mut Scene,
    x: f32,
    y: f32,
    w: f32,
    s: f32,
    title: &str,
    desc: &str,
    t: &ride_core::UiColors,
    clip_top: f32,
    clip_bottom: f32,
) {
    if y < clip_top - 10.0 * s || y > clip_bottom {
        return;
    }
    scene.text(x, y, w, 20.0 * s, 13.0 * s, title, t.text_primary, true);
    scene.text(x, y + 20.0 * s, w, 20.0 * s, 11.5 * s, desc, t.text_muted, false);
}

#[allow(clippy::too_many_arguments)]
fn draw_switch_row(
    scene: &mut Scene,
    x: f32,
    y: f32,
    w: f32,
    s: f32,
    title: &str,
    desc: &str,
    value: bool,
    mx: f32,
    my: f32,
    t: &ride_core::UiColors,
    clip_top: f32,
    clip_bottom: f32,
    action: SettingsControlAction,
    anim: &AnimEngine,
) -> Option<SettingsHitRegion> {
    if y < clip_top || y + 48.0 * s > clip_bottom {
        return None;
    }
    let text_w = (w - 68.0 * s).max(120.0);
    scene.text(x, y, text_w, 20.0 * s, 13.0 * s, title, t.text_primary, true);
    scene.text(x, y + 20.0 * s, text_w, 22.0 * s, 11.5 * s, desc, t.text_muted, false);

    let sw_id: u64 = match action {
        SettingsControlAction::ToggleLineNumbers => 1,
        SettingsControlAction::ToggleIndentGuides => 2,
        SettingsControlAction::ToggleAnimations => 3,
        SettingsControlAction::ToggleSplashAnimation => 4,
        SettingsControlAction::ToggleTypingEffect => 5,
        SettingsControlAction::ToggleAutoPairs => 6,
        SettingsControlAction::ToggleLsp => 7,
        SettingsControlAction::ToggleGit => 8,
        _ => 0,
    };
    const NS_SWITCH: u64 = 0x5357_4954;
    let fallback = if value { 1.0 } else { 0.0 };
    let sw_p = if sw_id != 0 {
        anim.get_smooth(anim_key(NS_SWITCH, sw_id), fallback)
            .clamp(0.0, 1.0)
    } else {
        fallback
    };

    let sw_w = 42.0 * s;
    let sw_h = 22.0 * s;
    let sw_rect = Rect {
        x: x + w - sw_w,
        y: y + 10.0 * s,
        w: sw_w,
        h: sw_h,
    };
    let hovered = sw_rect.contains(mx, my);
    let off_col = if hovered {
        Color::rgba(46, 48, 60, 255)
    } else {
        Color::rgba(32, 34, 43, 255)
    };
    let on_col = Color::rgba(92, 200, 255, if hovered { 235 } else { 205 });
    let track_bg = off_col.lerp(on_col, sw_p);
    let border_col = t.border.lerp(t.border_focus, sw_p);
    scene.rounded_rect(
        sw_rect.x,
        sw_rect.y,
        sw_rect.w,
        sw_rect.h,
        sw_h * 0.5,
        track_bg,
        1.0 * s,
        border_col,
    );
    let knob_d = 16.0 * s;
    let knob_off_x = sw_rect.x + 3.0 * s;
    let knob_on_x = sw_rect.x + sw_w - knob_d - 3.0 * s;
    let knob_x = knob_off_x + (knob_on_x - knob_off_x) * sw_p;
    scene.rounded_rect(
        knob_x,
        sw_rect.y + 3.0 * s,
        knob_d,
        knob_d,
        knob_d * 0.5,
        Color::rgba(242, 244, 248, 255),
        0.0,
        t.border,
    );

    Some(SettingsHitRegion {
        rect: Rect {
            x,
            y,
            w,
            h: 46.0 * s,
        },
        action,
    })
}

fn draw_radio_circle(
    scene: &mut Scene,
    x: f32,
    y: f32,
    d: f32,
    selected: bool,
    t: &ride_core::UiColors,
    s: f32,
) {
    scene.rounded_rect(
        x,
        y,
        d,
        d,
        d * 0.5,
        t.bg_editor,
        1.5 * s,
        if selected { t.border_focus } else { t.text_muted },
    );
    if selected {
        let inner = d * 0.48;
        let off = (d - inner) * 0.5;
        scene.rounded_rect(
            x + off,
            y + off,
            inner,
            inner,
            inner * 0.5,
            t.border_focus,
            0.0,
            t.border_focus,
        );
    }
}

fn draw_small_btn(
    scene: &mut Scene,
    r: Rect,
    label: &str,
    hovered: bool,
    t: &ride_core::UiColors,
    s: f32,
) {
    scene.rounded_rect(
        r.x,
        r.y,
        r.w,
        r.h,
        5.0 * s,
        if hovered { t.bg_hover } else { t.bg_sidebar },
        1.0 * s,
        t.border,
    );
    scene.text(
        r.x + 10.0 * s,
        r.y + 5.0 * s,
        r.w - 12.0 * s,
        20.0 * s,
        14.0 * s,
        label,
        if hovered { t.text_primary } else { t.text_secondary },
        true,
    );
}

fn draw_divider(
    scene: &mut Scene,
    x: f32,
    y: f32,
    w: f32,
    color: Color,
    clip_top: f32,
    clip_bottom: f32,
) {
    if y >= clip_top && y <= clip_bottom {
        scene.rect(x, y, w, 1.0, Color::rgba(color.r, color.g, color.b, 120));
    }
}

// Keep TextSpan import warning-free if extended later
#[allow(dead_code)]
fn _unused(_: TextSpan) {}
