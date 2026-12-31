//! Precision startup splash animation for R.IDE:
//! 1. Matte dark `R.Ide/` card floats cleanly over the transparent desktop.
//! 2. A sharp, restrained LED light-pipe strip traces the card's hairline bezel.
//! 3. The card expands smoothly into the full IDE window with zero neon blur.

use crate::anim::{Easing, SplashAnim};
use ride_core::{Color, Theme};
use ride_render::Scene;
use std::f32::consts::FRAC_PI_2;

/// Renders the startup splash animation onto `scene.overlay`.
pub fn draw_splash_overlay(
    scene: &mut Scene,
    width: f32,
    height: f32,
    scale: f32,
    theme: &Theme,
    splash: &SplashAnim,
) {
    if !splash.is_active() || width <= 1.0 || height <= 1.0 {
        return;
    }

    let s = scale.max(1.0);
    let t = splash.elapsed();
    let ui = &theme.ui;

    // Fast, crisp timings (~1.15s total):
    // 1. Entrance (0.00..0.28s): card rises + scales cleanly into exact screen center
    // 2. LED strip orbit (0.14..0.80s): precision light-pipe traces the rounded bezel
    // 3. Page morph (0.78..1.15s): card expands smoothly into the full IDE window
    let enter_raw = (t / 0.28).clamp(0.0, 1.0);
    let enter_scale = 0.80 + 0.20 * Easing::EaseOutBack.sample(enter_raw);
    let enter_alpha = Easing::EaseOutCubic.sample((t / 0.20).clamp(0.0, 1.0));
    let enter_lift = (1.0 - Easing::EaseOutExpo.sample(enter_raw)) * (26.0 * s);

    let expand_raw = ((t - 0.78) / 0.37).clamp(0.0, 1.0);
    let expand = Easing::EaseOutExpo.sample(expand_raw);

    // Base logo card dimensions
    let base_w = (336.0 * s).min(width * 0.78);
    let base_h = (118.0 * s).min(height * 0.40);

    let card_w = lerp(base_w * enter_scale, width, expand);
    let card_h = lerp(base_h * enter_scale, height, expand);
    let card_x = (width - card_w) * 0.5;
    let card_y = (height - card_h) * 0.5 + enter_lift * (1.0 - expand);
    let card_radius = lerp(20.0 * s * enter_scale, 0.0, expand);

    // -------------------------------------------------------------------------
    // 1. Transparent Desktop Backdrop + Hardware Scissored Editor Reveal
    // -------------------------------------------------------------------------
    scene.clear_color = Some(Color::rgba(0, 0, 0, 0));
    if expand_raw <= 0.001 {
        scene.base_clip = Some([0.0, 0.0, 0.0, 0.0]);
    } else {
        let inset = (card_radius * 0.22).min(card_w * 0.1).min(card_h * 0.1);
        scene.base_clip = Some([
            card_x + inset,
            card_y + inset,
            (card_w - inset * 2.0).max(0.0),
            (card_h - inset * 2.0).max(0.0),
        ]);
    }

    // Grounded, neutral drop shadow (no colored glow)
    let shadow_fade =
        enter_alpha * (1.0 - Easing::EaseOutCubic.sample((expand_raw / 0.40).clamp(0.0, 1.0)));
    if shadow_fade > 0.01 {
        scene.overlay_shadow_alpha(
            card_x,
            card_y,
            card_w,
            card_h,
            card_radius,
            s,
            shadow_fade * 0.75,
        );
    }

    // -------------------------------------------------------------------------
    // 2. Matte Card Surface & Machined Hairline Bezel
    // -------------------------------------------------------------------------
    let card_fill_alpha =
        enter_alpha * (1.0 - Easing::EaseOutQuad.sample((expand_raw / 0.62).clamp(0.0, 1.0)));
    let card_border_alpha = enter_alpha
        * (1.0 - Easing::EaseOutCubic.sample(((expand_raw - 0.18) / 0.82).clamp(0.0, 1.0)));

    let card_bg = Color::rgba(16, 19, 26, 255)
        .lerp(ui.bg_editor, 0.35)
        .with_alpha_f32(card_fill_alpha);
    let card_border = ui.border.brighten(0.08).with_alpha_f32(card_border_alpha);

    if card_fill_alpha > 0.005 || card_border_alpha > 0.005 {
        scene.overlay_rounded_rect(
            card_x,
            card_y,
            card_w,
            card_h,
            card_radius,
            card_bg,
            (1.5 * s).max(1.0),
            card_border,
        );
    }

    // -------------------------------------------------------------------------
    // 3. Precision LED Strip Along the Bezel Track (zero blurry neon fog)
    // -------------------------------------------------------------------------
    let led_in = Easing::EaseOutCubic.sample(((t - 0.14) / 0.10).clamp(0.0, 1.0));
    let led_out = 1.0 - Easing::EaseOutCubic.sample(((t - 0.74) / 0.18).clamp(0.0, 1.0));
    let led_alpha = led_in * led_out;

    if led_alpha > 0.01 {
        let orbit_t = ((t - 0.14) / 0.68).clamp(0.0, 1.0);
        // Single crisp lap along the rounded bezel
        let head_u = (0.04 + Easing::EaseInOutCubic.sample(orbit_t) * 1.15).rem_euclid(1.0);

        let tip_col = Color::rgba(255, 232, 208, 255);
        let mid_col = ui.accent;
        let tail_col = ui.accent_muted;

        // Dense, razor-sharp 2.2px LED light-pipe segments directly on the bezel line
        let segments: usize = 64;
        let tail_len = 0.26;
        let strip_thickness = (2.2 * s).max(2.0);
        let bezel_inset = (0.75 * s).max(0.5);
        let bx = card_x + bezel_inset;
        let by = card_y + bezel_inset;
        let bw = (card_w - bezel_inset * 2.0).max(1.0);
        let bh = (card_h - bezel_inset * 2.0).max(1.0);
        let br = (card_radius - bezel_inset).max(0.0);

        for i in (0..segments).rev() {
            let frac = i as f32 / segments as f32;
            let u = (head_u - frac * tail_len).rem_euclid(1.0);
            let (px, py) = rounded_rect_perimeter_point(bx, by, bw, bh, br, u);

            let intensity = (1.0 - frac).powf(1.85) * led_alpha;
            if intensity <= 0.02 {
                continue;
            }

            let col = if frac < 0.10 {
                tip_col.lerp(mid_col, frac / 0.10)
            } else {
                mid_col.lerp(tail_col, ((frac - 0.10) / 0.90).clamp(0.0, 1.0))
            };

            let sz = lerp(strip_thickness * 1.12, strip_thickness * 0.72, frac);
            scene.overlay_fg_rounded_rect(
                px - sz * 0.5,
                py - sz * 0.5,
                sz,
                sz,
                sz * 0.5,
                col.with_alpha_f32(intensity),
                0.0,
                col,
            );
        }
    }

    // -------------------------------------------------------------------------
    // 4. Crisp R.Ide/ Typographic Wordmark with Staggered Kinetic Entrance
    // -------------------------------------------------------------------------
    let logo_out = 1.0 - Easing::EaseOutCubic.sample((expand_raw / 0.36).clamp(0.0, 1.0));
    let logo_alpha = enter_alpha * logo_out;

    if logo_alpha > 0.01 {
        let logo_scale = enter_scale * (1.0 + 0.05 * Easing::EaseOutCubic.sample(expand_raw));
        let font_size = 50.0 * s * logo_scale;
        let char_w = font_size * 0.60;
        let dot_sz = 8.5 * s * logo_scale;
        let dot_gap = 6.0 * s * logo_scale;

        let total_w = char_w + dot_gap + dot_sz + dot_gap + char_w * 3.0 + char_w * 0.92;
        let start_x = width * 0.5 - total_w * 0.5;
        let base_text_y = (card_y + card_h * 0.5) - font_size * 0.68;

        let stagger = |delay: f32| -> (f32, f32) {
            let p = Easing::EaseOutCubic.sample(((t - delay) / 0.18).clamp(0.0, 1.0));
            let dy = (1.0 - p) * (8.0 * s);
            (p * logo_out, dy)
        };

        let (a_r, dy_r) = stagger(0.05);
        let (a_dot, dy_dot) = stagger(0.08);
        let (a_ide, dy_ide) = stagger(0.11);
        let (a_slash, dy_slash) = stagger(0.14);

        if a_r > 0.01 {
            scene.overlay_text(
                start_x,
                base_text_y + dy_r,
                char_w * 1.4,
                font_size * 1.4,
                font_size,
                "R",
                ui.accent.with_alpha_f32(a_r),
                true,
            );
        }

        let dot_x = start_x + char_w + dot_gap * 0.7;
        let dot_y = base_text_y + font_size * 0.86 + dy_dot;
        if a_dot > 0.01 {
            let c_dot = ui.accent_hover.with_alpha_f32(a_dot);
            scene.overlay_fg_rounded_rect(
                dot_x,
                dot_y,
                dot_sz,
                dot_sz,
                2.0 * s,
                c_dot,
                0.0,
                c_dot,
            );
        }

        let ide_x = dot_x + dot_sz + dot_gap;
        if a_ide > 0.01 {
            scene.overlay_text(
                ide_x,
                base_text_y + dy_ide,
                char_w * 3.4,
                font_size * 1.4,
                font_size,
                "Ide",
                ui.text_primary.with_alpha_f32(a_ide),
                true,
            );
        }

        let slash_x = ide_x + char_w * 3.02;
        if a_slash > 0.01 {
            scene.overlay_text(
                slash_x,
                base_text_y + dy_slash,
                char_w * 1.4,
                font_size * 1.4,
                font_size,
                "/",
                ui.accent.with_alpha_f32(a_slash),
                true,
            );
        }
    }
}

/// Samples a point `(x, y)` at normalized perimeter position `u ∈ [0, 1)` clockwise
/// around a rounded rectangle starting from top-left straight edge.
fn rounded_rect_perimeter_point(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    u: f32,
) -> (f32, f32) {
    let r = radius.clamp(0.0, (w * 0.5).min(h * 0.5));
    let top_len = (w - 2.0 * r).max(0.0);
    let side_len = (h - 2.0 * r).max(0.0);
    let arc_len = FRAC_PI_2 * r;
    let total = 2.0 * top_len + 2.0 * side_len + 4.0 * arc_len;
    if total <= 0.001 {
        return (x, y);
    }

    let mut d = u.rem_euclid(1.0) * total;

    if d <= top_len {
        return (x + r + d, y);
    }
    d -= top_len;

    if d <= arc_len && r > 0.001 {
        let a = -FRAC_PI_2 + (d / arc_len) * FRAC_PI_2;
        return (x + w - r + r * a.cos(), y + r + r * a.sin());
    }
    d -= arc_len;

    if d <= side_len {
        return (x + w, y + r + d);
    }
    d -= side_len;

    if d <= arc_len && r > 0.001 {
        let a = (d / arc_len) * FRAC_PI_2;
        return (x + w - r + r * a.cos(), y + h - r + r * a.sin());
    }
    d -= arc_len;

    if d <= top_len {
        return (x + w - r - d, y + h);
    }
    d -= top_len;

    if d <= arc_len && r > 0.001 {
        let a = FRAC_PI_2 + (d / arc_len) * FRAC_PI_2;
        return (x + r + r * a.cos(), y + h - r + r * a.sin());
    }
    d -= arc_len;

    if d <= side_len {
        return (x, y + h - r - d);
    }
    d -= side_len;

    if r > 0.001 {
        let a = std::f32::consts::PI + (d / arc_len.max(0.001)).clamp(0.0, 1.0) * FRAC_PI_2;
        return (x + r + r * a.cos(), y + r + r * a.sin());
    }
    (x, y)
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
