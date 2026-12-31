use crate::media::{format_bytes, format_time, MediaKind, MediaPreview};
use crate::ui::Rect;
use ride_core::{Color, Theme};
use ride_render::Scene;

#[derive(Debug, Clone)]
pub enum MediaControlAction {
    TogglePlay,
    SeekRatio(f64),
    SeekDelta(f64),
    ToggleMute,
    SetVolumeRatio(f32),
    ToggleLoop,
    CycleSpeed,
    ZoomIn,
    ZoomOut,
    ZoomActual,
    ZoomFit,
    RotateCw,
    ToggleCheckerboard,
    EditAsText,
}

#[derive(Debug, Clone)]
pub struct MediaHitRegion {
    pub rect: Rect,
    pub action: MediaControlAction,
    pub is_seek_bar: bool,
    pub is_volume_bar: bool,
}

pub fn draw_media_preview(
    scene: &mut Scene,
    area: Rect,
    media: &MediaPreview,
    theme: &Theme,
    mouse_pos: (f32, f32),
    s: f32,
) -> Vec<MediaHitRegion> {
    let mut hits = Vec::new();
    let t = &theme.ui;
    scene.rect(area.x, area.y, area.w, area.h, t.bg_editor);

    match media.kind {
        MediaKind::Image => draw_image_preview(scene, area, media, theme, mouse_pos, s, &mut hits),
        MediaKind::Audio => draw_audio_preview(scene, area, media, theme, mouse_pos, s, &mut hits),
        MediaKind::Video => draw_video_preview(scene, area, media, theme, mouse_pos, s, &mut hits),
    }

    hits
}

fn draw_pill_btn(
    scene: &mut Scene,
    rect: Rect,
    label: &str,
    active: bool,
    mx: f32,
    my: f32,
    t: &ride_core::UiColors,
    s: f32,
    hits: &mut Vec<MediaHitRegion>,
    action: MediaControlAction,
) {
    let hovered = rect.contains(mx, my);
    let bg = if active {
        Color::rgba(t.accent.r, t.accent.g, t.accent.b, 44)
    } else if hovered {
        t.bg_hover
    } else {
        Color::rgba(32, 34, 43, 220)
    };
    let border = if active {
        t.accent
    } else if hovered {
        t.border_focus
    } else {
        t.border
    };
    scene.fg_rounded_rect(rect.x, rect.y, rect.w, rect.h, 5.0 * s, bg, 1.0 * s, border);
    let text_w = label.chars().count() as f32 * 6.8 * s;
    let tx = rect.x + ((rect.w - text_w) * 0.5).max(4.0 * s);
    scene.text(
        tx,
        rect.y + (rect.h - 14.0 * s) * 0.5,
        (rect.w - 4.0 * s).max(8.0),
        rect.h,
        11.0 * s,
        label.to_string(),
        if active || hovered {
            t.text_primary
        } else {
            t.text_secondary
        },
        active,
    );
    hits.push(MediaHitRegion {
        rect,
        action,
        is_seek_bar: false,
        is_volume_bar: false,
    });
}

fn draw_image_preview(
    scene: &mut Scene,
    area: Rect,
    media: &MediaPreview,
    theme: &Theme,
    mouse_pos: (f32, f32),
    s: f32,
    hits: &mut Vec<MediaHitRegion>,
) {
    let t = &theme.ui;
    let (mx, my) = mouse_pos;
    let toolbar_h = 38.0 * s;

    // Viewport area below toolbar
    let vp = Rect {
        x: area.x,
        y: area.y + toolbar_h,
        w: area.w,
        h: (area.h - toolbar_h).max(1.0),
    };
    scene.rect(vp.x, vp.y, vp.w, vp.h, Color::rgba(11, 12, 16, 255));

    // Compute image draw rectangle
    let effective_zoom = if media.has_texture && media.texture_width > 0 && media.texture_height > 0
    {
        let pad = 28.0 * s;
        let avail_w = (vp.w - pad * 2.0).max(16.0);
        let avail_h = (vp.h - pad * 2.0).max(16.0);
        let fit_scale = (avail_w / media.texture_width as f32)
            .min(avail_h / media.texture_height as f32)
            .min(1.0);
        let z = if media.fit_mode {
            fit_scale
        } else {
            media.zoom
        };
        let draw_w = media.texture_width as f32 * z;
        let draw_h = media.texture_height as f32 * z;
        let draw_x = vp.x + (vp.w - draw_w) * 0.5 + media.pan_x;
        let draw_y = vp.y + (vp.h - draw_h) * 0.5 + media.pan_y;

        // Subtle checkerboard behind image for transparent PNG/SVG/WebP
        if media.show_checkerboard {
            let cx0 = draw_x.max(vp.x);
            let cy0 = draw_y.max(vp.y);
            let cx1 = (draw_x + draw_w).min(vp.x + vp.w);
            let cy1 = (draw_y + draw_h).min(vp.y + vp.h);
            if cx1 > cx0 && cy1 > cy0 {
                scene.rect(cx0, cy0, cx1 - cx0, cy1 - cy0, Color::rgba(28, 30, 38, 255));
                let tile = (14.0 * s).max(10.0);
                let cols = ((cx1 - cx0) / tile).ceil() as usize;
                let rows = ((cy1 - cy0) / tile).ceil() as usize;
                if cols * rows <= 2400 {
                    let light = Color::rgba(40, 43, 54, 255);
                    for r in 0..rows {
                        for c in 0..cols {
                            if (r + c) % 2 == 0 {
                                let tx = cx0 + c as f32 * tile;
                                let ty = cy0 + r as f32 * tile;
                                let tw = (cx1 - tx).min(tile);
                                let th = (cy1 - ty).min(tile);
                                scene.rect(tx, ty, tw, th, light);
                            }
                        }
                    }
                }
            }
        }

        scene.image(
            media.id,
            [draw_x, draw_y, draw_w, draw_h],
            [vp.x, vp.y, vp.w, vp.h],
            2.0 * s,
            1.0,
            z >= 3.0,
        );
        z
    } else {
        1.0
    };

    if media.loading {
        scene.text(
            vp.x + vp.w * 0.5 - 70.0 * s,
            vp.y + vp.h * 0.5 - 10.0 * s,
            180.0 * s,
            24.0 * s,
            13.0 * s,
            "Loading image...",
            t.text_muted,
            false,
        );
    } else if let Some(err) = &media.error {
        scene.text(
            vp.x + 32.0 * s,
            vp.y + vp.h * 0.5 - 12.0 * s,
            (vp.w - 64.0 * s).max(100.0),
            30.0 * s,
            13.0 * s,
            format!("Preview error: {err}"),
            t.status_error,
            false,
        );
    }

    // Top toolbar (drawn in fg_quads so it always stays crisp above panned/zoomed images)
    scene.fg_rect(area.x, area.y, area.w, toolbar_h, t.bg_tab_bar);
    scene.fg_rect(area.x, area.y + toolbar_h - 1.0, area.w, 1.0, t.border);

    let zoom_pct = (effective_zoom * 100.0).round() as i32;
    let info = if media.metadata.width > 0 {
        format!(
            "{}  ·  {} × {}  ·  {}  ·  {}%",
            media.metadata.format_label,
            media.metadata.width,
            media.metadata.height,
            format_bytes(media.metadata.file_size),
            zoom_pct
        )
    } else {
        format!(
            "{}  ·  {}",
            media.metadata.format_label,
            format_bytes(media.metadata.file_size)
        )
    };
    scene.text(
        area.x + 14.0 * s,
        area.y + 11.0 * s,
        (area.w * 0.48).max(120.0),
        20.0 * s,
        11.5 * s,
        info,
        t.text_secondary,
        false,
    );

    // Right-aligned toolbar buttons
    let btn_h = 24.0 * s;
    let btn_y = area.y + (toolbar_h - btn_h) * 0.5;
    let mut rx = area.x + area.w - 12.0 * s;

    let is_svg = media
        .path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
    if is_svg {
        let w = 68.0 * s;
        rx -= w;
        draw_pill_btn(
            scene,
            Rect { x: rx, y: btn_y, w, h: btn_h },
            "</> Code",
            false,
            mx,
            my,
            t,
            s,
            hits,
            MediaControlAction::EditAsText,
        );
        rx -= 6.0 * s;
    }

    if !media.anim_frames.is_empty() {
        let w = 64.0 * s;
        rx -= w;
        draw_pill_btn(
            scene,
            Rect { x: rx, y: btn_y, w, h: btn_h },
            if media.is_playing() { "Pause" } else { "Play" },
            media.is_playing(),
            mx,
            my,
            t,
            s,
            hits,
            MediaControlAction::TogglePlay,
        );
        rx -= 6.0 * s;
    }

    let btn_specs: [(&str, f32, bool, MediaControlAction); 6] = [
        ("Grid", 46.0 * s, media.show_checkerboard, MediaControlAction::ToggleCheckerboard),
        ("Rot 90°", 60.0 * s, false, MediaControlAction::RotateCw),
        ("Fit", 38.0 * s, media.fit_mode, MediaControlAction::ZoomFit),
        ("100%", 46.0 * s, !media.fit_mode && (media.zoom - 1.0).abs() < 0.02, MediaControlAction::ZoomActual),
        ("+", 28.0 * s, false, MediaControlAction::ZoomIn),
        ("−", 28.0 * s, false, MediaControlAction::ZoomOut),
    ];

    for (label, w, active, action) in btn_specs {
        rx -= w;
        if rx > area.x + 180.0 * s {
            draw_pill_btn(
                scene,
                Rect { x: rx, y: btn_y, w, h: btn_h },
                label,
                active,
                mx,
                my,
                t,
                s,
                hits,
                action,
            );
        }
        rx -= 5.0 * s;
    }
}

fn draw_audio_preview(
    scene: &mut Scene,
    area: Rect,
    media: &MediaPreview,
    theme: &Theme,
    mouse_pos: (f32, f32),
    s: f32,
    hits: &mut Vec<MediaHitRegion>,
) {
    let t = &theme.ui;
    let (mx, my) = mouse_pos;

    let card_w = (area.w - 64.0 * s).clamp(320.0 * s, 740.0 * s);
    let card_h = (340.0 * s).min(area.h - 32.0 * s).max(240.0 * s);
    let card_x = area.x + (area.w - card_w) * 0.5;
    let card_y = area.y + (area.h - card_h) * 0.5;

    scene.rounded_rect(
        card_x,
        card_y,
        card_w,
        card_h,
        12.0 * s,
        t.bg_sidebar,
        1.0 * s,
        t.border,
    );

    // Header: Album Art (or Emblem) + Track Title + Metadata Badges
    let art_sz = 88.0 * s;
    let art_x = card_x + 24.0 * s;
    let art_y = card_y + 24.0 * s;
    if media.has_texture {
        scene.rounded_rect(
            art_x - 1.0,
            art_y - 1.0,
            art_sz + 2.0,
            art_sz + 2.0,
            10.0 * s,
            t.bg_editor,
            1.0 * s,
            t.border,
        );
        scene.image(
            media.id,
            [art_x, art_y, art_sz, art_sz],
            [art_x, art_y, art_sz, art_sz],
            9.0 * s,
            1.0,
            false,
        );
    } else {
        scene.rounded_rect(
            art_x,
            art_y,
            art_sz,
            art_sz,
            10.0 * s,
            Color::rgba(t.accent.r, t.accent.g, t.accent.b, 26),
            1.0 * s,
            Color::rgba(t.accent.r, t.accent.g, t.accent.b, 95),
        );
        scene.text(
            art_x + 28.0 * s,
            art_y + 24.0 * s,
            40.0 * s,
            44.0 * s,
            32.0 * s,
            "\u{f001}",
            t.accent,
            false,
        );
    }

    let info_x = art_x + art_sz + 20.0 * s;
    let info_w = (card_x + card_w - info_x - 24.0 * s).max(100.0);
    let title = media
        .metadata
        .title_tag
        .clone()
        .unwrap_or_else(|| media.title());
    scene.text(
        info_x,
        art_y + 6.0 * s,
        info_w,
        28.0 * s,
        17.0 * s,
        title,
        t.text_primary,
        true,
    );

    let subtitle = match (&media.metadata.artist_tag, &media.metadata.album_tag) {
        (Some(a), Some(al)) => format!("{a}  ·  {al}"),
        (Some(a), None) => a.clone(),
        (None, Some(al)) => al.clone(),
        (None, None) => media.title(),
    };
    scene.text(
        info_x,
        art_y + 34.0 * s,
        info_w,
        22.0 * s,
        12.5 * s,
        subtitle,
        t.text_secondary,
        false,
    );

    // Format / sample rate / channel / size metadata line
    let mut specs = vec![media.metadata.format_label.clone()];
    if let Some(codec) = &media.metadata.audio_codec {
        if !codec.eq_ignore_ascii_case(&media.metadata.format_label) {
            specs.push(codec.clone());
        }
    }
    if media.metadata.sample_rate > 0 {
        specs.push(format!("{:.1} kHz", media.metadata.sample_rate as f32 / 1000.0));
    }
    if media.metadata.channels > 0 {
        specs.push(match media.metadata.channels {
            1 => "Mono".to_string(),
            2 => "Stereo".to_string(),
            n => format!("{n} ch"),
        });
    }
    if media.metadata.bitrate_kbps > 0 {
        specs.push(format!("{} kbps", media.metadata.bitrate_kbps));
    }
    specs.push(format_bytes(media.metadata.file_size));
    scene.text(
        info_x,
        art_y + 60.0 * s,
        info_w,
        20.0 * s,
        11.0 * s,
        specs.join("  ·  "),
        t.text_muted,
        false,
    );

    // Interactive Waveform Scrubber
    let wf_rect = Rect {
        x: card_x + 24.0 * s,
        y: art_y + art_sz + 24.0 * s,
        w: card_w - 48.0 * s,
        h: 96.0 * s,
    };
    scene.rounded_rect(
        wf_rect.x,
        wf_rect.y,
        wf_rect.w,
        wf_rect.h,
        8.0 * s,
        t.bg_editor,
        1.0 * s,
        t.border,
    );

    let progress = if media.metadata.duration_secs > 0.01 {
        (media.current_time / media.metadata.duration_secs).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };

    let bars = if media.waveform.is_empty() {
        vec![0.18f32; 80]
    } else {
        media.waveform.clone()
    };
    let bar_count = bars.len().max(1);
    let inner_x = wf_rect.x + 12.0 * s;
    let inner_w = (wf_rect.w - 24.0 * s).max(16.0);
    let step = inner_w / bar_count as f32;
    let bar_w = (step * 0.62).clamp(1.5 * s, 5.0 * s);
    let mid_y = wf_rect.y + wf_rect.h * 0.5;
    let max_bar_h = wf_rect.h - 22.0 * s;

    for (i, &amp) in bars.iter().enumerate() {
        let frac = i as f32 / bar_count as f32;
        let bh = (amp * max_bar_h).max(4.0 * s);
        let bx = inner_x + i as f32 * step;
        let col = if frac <= progress {
            t.accent
        } else {
            Color::rgba(92, 98, 118, 165)
        };
        scene.rounded_rect(bx, mid_y - bh * 0.5, bar_w, bh, bar_w * 0.5, col, 0.0, col);
    }

    // Playhead line
    let playhead_x = inner_x + progress * inner_w;
    scene.rect(
        playhead_x,
        wf_rect.y + 6.0 * s,
        2.0 * s,
        wf_rect.h - 12.0 * s,
        t.text_primary,
    );

    // Hover cursor line on waveform
    if wf_rect.contains(mx, my) {
        let hover_x = mx.clamp(inner_x, inner_x + inner_w);
        scene.rect(
            hover_x,
            wf_rect.y + 6.0 * s,
            1.0 * s,
            wf_rect.h - 12.0 * s,
            Color::rgba(255, 255, 255, 90),
        );
    }

    hits.push(MediaHitRegion {
        rect: wf_rect,
        action: MediaControlAction::SeekRatio(0.0),
        is_seek_bar: true,
        is_volume_bar: false,
    });

    // Timecodes row
    let time_y = wf_rect.y + wf_rect.h + 8.0 * s;
    scene.text(
        wf_rect.x,
        time_y,
        90.0 * s,
        18.0 * s,
        11.0 * s,
        format_time(media.current_time),
        t.text_secondary,
        false,
    );
    let dur_str = format_time(media.metadata.duration_secs);
    scene.text(
        wf_rect.x + wf_rect.w - 58.0 * s,
        time_y,
        64.0 * s,
        18.0 * s,
        11.0 * s,
        dur_str,
        t.text_muted,
        false,
    );

    // Transport Controls Row
    let ctrl_y = time_y + 24.0 * s;
    draw_transport_controls(
        scene,
        Rect {
            x: wf_rect.x,
            y: ctrl_y,
            w: wf_rect.w,
            h: 34.0 * s,
        },
        media,
        t,
        mx,
        my,
        s,
        hits,
    );

    if let Some(err) = &media.error {
        scene.text(
            card_x + 24.0 * s,
            card_y + card_h - 22.0 * s,
            card_w - 48.0 * s,
            18.0 * s,
            11.0 * s,
            format!("Audio error: {err}"),
            t.status_error,
            false,
        );
    }
}

fn draw_video_preview(
    scene: &mut Scene,
    area: Rect,
    media: &MediaPreview,
    theme: &Theme,
    mouse_pos: (f32, f32),
    s: f32,
    hits: &mut Vec<MediaHitRegion>,
) {
    let t = &theme.ui;
    let (mx, my) = mouse_pos;
    let top_h = 34.0 * s;
    let ctrl_h = 72.0 * s;

    // Top metadata bar
    scene.fg_rect(area.x, area.y, area.w, top_h, t.bg_tab_bar);
    scene.fg_rect(area.x, area.y + top_h - 1.0, area.w, 1.0, t.border);

    let mut specs = vec![media.metadata.format_label.clone()];
    if media.metadata.width > 0 {
        specs.push(format!("{} × {}", media.metadata.width, media.metadata.height));
    }
    if media.metadata.fps > 0.5 {
        specs.push(format!("{:.1} fps", media.metadata.fps));
    }
    if let Some(vc) = &media.metadata.video_codec {
        specs.push(vc.clone());
    }
    if let Some(ac) = &media.metadata.audio_codec {
        specs.push(ac.clone());
    }
    specs.push(format_bytes(media.metadata.file_size));

    scene.text(
        area.x + 14.0 * s,
        area.y + 9.0 * s,
        (area.w - 140.0 * s).max(100.0),
        20.0 * s,
        11.5 * s,
        specs.join("  ·  "),
        t.text_secondary,
        false,
    );

    // Main cinema video viewport
    let vp = Rect {
        x: area.x,
        y: area.y + top_h,
        w: area.w,
        h: (area.h - top_h - ctrl_h).max(40.0),
    };
    scene.rect(vp.x, vp.y, vp.w, vp.h, Color::rgba(8, 9, 12, 255));

    if media.has_texture && media.texture_width > 0 && media.texture_height > 0 {
        let scale = (vp.w / media.texture_width as f32).min(vp.h / media.texture_height as f32);
        let dw = media.texture_width as f32 * scale;
        let dh = media.texture_height as f32 * scale;
        let dx = vp.x + (vp.w - dw) * 0.5;
        let dy = vp.y + (vp.h - dh) * 0.5;
        scene.image(
            media.id,
            [dx, dy, dw, dh],
            [vp.x, vp.y, vp.w, vp.h],
            0.0,
            1.0,
            false,
        );
    }

    // Click anywhere on video viewport to toggle play/pause
    hits.push(MediaHitRegion {
        rect: vp,
        action: MediaControlAction::TogglePlay,
        is_seek_bar: false,
        is_volume_bar: false,
    });

    if media.loading && !media.has_texture {
        scene.text(
            vp.x + vp.w * 0.5 - 64.0 * s,
            vp.y + vp.h * 0.5 - 10.0 * s,
            160.0 * s,
            24.0 * s,
            13.0 * s,
            "Loading video...",
            t.text_muted,
            false,
        );
    } else if let Some(err) = &media.error {
        scene.text(
            vp.x + 32.0 * s,
            vp.y + vp.h * 0.5 - 12.0 * s,
            (vp.w - 64.0 * s).max(100.0),
            30.0 * s,
            13.0 * s,
            format!("Video error: {err}"),
            t.status_error,
            false,
        );
    } else if !media.is_playing() && media.has_texture {
        // Subtle centered play indicator when paused
        let badge_d = 56.0 * s;
        let bx = vp.x + (vp.w - badge_d) * 0.5;
        let by = vp.y + (vp.h - badge_d) * 0.5;
        let hover_vp = vp.contains(mx, my);
        scene.fg_rounded_rect(
            bx,
            by,
            badge_d,
            badge_d,
            badge_d * 0.5,
            Color::rgba(14, 15, 20, if hover_vp { 210 } else { 170 }),
            1.5 * s,
            if hover_vp { t.accent } else { t.border },
        );
        scene.text(
            bx + 21.0 * s,
            by + 14.0 * s,
            28.0 * s,
            28.0 * s,
            22.0 * s,
            "▶",
            if hover_vp { t.accent } else { t.text_primary },
            true,
        );
    }

    // Bottom Transport Bar
    let bar = Rect {
        x: area.x,
        y: vp.y + vp.h,
        w: area.w,
        h: ctrl_h,
    };
    scene.fg_rect(bar.x, bar.y, bar.w, bar.h, t.bg_tab_bar);
    scene.fg_rect(bar.x, bar.y, bar.w, 1.0, t.border);

    // Seek Bar
    let seek_hit = Rect {
        x: bar.x + 16.0 * s,
        y: bar.y + 8.0 * s,
        w: (bar.w - 32.0 * s).max(40.0),
        h: 18.0 * s,
    };
    let track_h = 5.0 * s;
    let track_y = seek_hit.y + (seek_hit.h - track_h) * 0.5;
    let progress = if media.metadata.duration_secs > 0.01 {
        (media.current_time / media.metadata.duration_secs).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    scene.fg_rounded_rect(
        seek_hit.x,
        track_y,
        seek_hit.w,
        track_h,
        track_h * 0.5,
        Color::rgba(50, 54, 68, 255),
        0.0,
        t.border,
    );
    let fill_w = seek_hit.w * progress;
    if fill_w > 1.0 {
        scene.fg_rounded_rect(
            seek_hit.x,
            track_y,
            fill_w,
            track_h,
            track_h * 0.5,
            t.accent,
            0.0,
            t.accent,
        );
    }
    let knob_d = if seek_hit.contains(mx, my) { 13.0 * s } else { 10.0 * s };
    scene.fg_rounded_rect(
        seek_hit.x + fill_w - knob_d * 0.5,
        track_y + track_h * 0.5 - knob_d * 0.5,
        knob_d,
        knob_d,
        knob_d * 0.5,
        t.text_primary,
        1.0 * s,
        t.accent,
    );

    hits.push(MediaHitRegion {
        rect: seek_hit,
        action: MediaControlAction::SeekRatio(0.0),
        is_seek_bar: true,
        is_volume_bar: false,
    });

    // Transport buttons row
    draw_transport_controls(
        scene,
        Rect {
            x: bar.x + 16.0 * s,
            y: bar.y + 30.0 * s,
            w: (bar.w - 32.0 * s).max(40.0),
            h: 32.0 * s,
        },
        media,
        t,
        mx,
        my,
        s,
        hits,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_transport_controls(
    scene: &mut Scene,
    row: Rect,
    media: &MediaPreview,
    t: &ride_core::UiColors,
    mx: f32,
    my: f32,
    s: f32,
    hits: &mut Vec<MediaHitRegion>,
) {
    let btn_h = 28.0 * s;
    let by = row.y + (row.h - btn_h) * 0.5;
    let mut lx = row.x;

    // Play / Pause primary button
    let play_rect = Rect {
        x: lx,
        y: by,
        w: 68.0 * s,
        h: btn_h,
    };
    draw_pill_btn(
        scene,
        play_rect,
        if media.is_playing() { "⏸ Pause" } else { "▶ Play" },
        media.is_playing(),
        mx,
        my,
        t,
        s,
        hits,
        MediaControlAction::TogglePlay,
    );
    lx += play_rect.w + 6.0 * s;

    // -5s and +5s
    let back_rect = Rect {
        x: lx,
        y: by,
        w: 40.0 * s,
        h: btn_h,
    };
    draw_pill_btn(
        scene,
        back_rect,
        "-5s",
        false,
        mx,
        my,
        t,
        s,
        hits,
        MediaControlAction::SeekDelta(-5.0),
    );
    lx += back_rect.w + 5.0 * s;

    let fwd_rect = Rect {
        x: lx,
        y: by,
        w: 40.0 * s,
        h: btn_h,
    };
    draw_pill_btn(
        scene,
        fwd_rect,
        "+5s",
        false,
        mx,
        my,
        t,
        s,
        hits,
        MediaControlAction::SeekDelta(5.0),
    );
    lx += fwd_rect.w + 14.0 * s;

    // Timecode
    let tc = format!(
        "{} / {}",
        format_time(media.current_time),
        format_time(media.metadata.duration_secs)
    );
    scene.text(
        lx,
        by + 6.0 * s,
        140.0 * s,
        btn_h,
        11.5 * s,
        tc,
        t.text_secondary,
        false,
    );

    // Right side: Volume slider + Mute + Speed + Loop
    let mut rx = row.x + row.w;

    // Volume slider
    let vol_w = 78.0 * s;
    rx -= vol_w;
    let vol_hit = Rect {
        x: rx,
        y: by,
        w: vol_w,
        h: btn_h,
    };
    let vol_track_h = 5.0 * s;
    let vol_track_y = vol_hit.y + (vol_hit.h - vol_track_h) * 0.5;
    let vol_level = if media.is_muted() { 0.0 } else { media.volume() };
    scene.fg_rounded_rect(
        vol_hit.x,
        vol_track_y,
        vol_hit.w,
        vol_track_h,
        vol_track_h * 0.5,
        Color::rgba(50, 54, 68, 255),
        0.0,
        t.border,
    );
    if vol_level > 0.01 {
        scene.fg_rounded_rect(
            vol_hit.x,
            vol_track_y,
            vol_hit.w * vol_level,
            vol_track_h,
            vol_track_h * 0.5,
            t.accent,
            0.0,
            t.accent,
        );
    }
    hits.push(MediaHitRegion {
        rect: vol_hit,
        action: MediaControlAction::SetVolumeRatio(vol_level),
        is_seek_bar: false,
        is_volume_bar: true,
    });
    rx -= 6.0 * s;

    // Mute button
    let mute_w = 48.0 * s;
    rx -= mute_w;
    draw_pill_btn(
        scene,
        Rect { x: rx, y: by, w: mute_w, h: btn_h },
        if media.is_muted() { "Mute" } else { "Vol" },
        media.is_muted(),
        mx,
        my,
        t,
        s,
        hits,
        MediaControlAction::ToggleMute,
    );
    rx -= 6.0 * s;

    // Speed button
    let spd_w = 46.0 * s;
    rx -= spd_w;
    let spd_label = format!("{:.2}x", media.speed)
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string()
        + if (media.speed.fract()).abs() < 0.01 { "x" } else { "" };
    let spd_label = if spd_label.ends_with('x') {
        spd_label
    } else {
        format!("{:.1}x", media.speed)
    };
    draw_pill_btn(
        scene,
        Rect { x: rx, y: by, w: spd_w, h: btn_h },
        &spd_label,
        (media.speed - 1.0).abs() > 0.05,
        mx,
        my,
        t,
        s,
        hits,
        MediaControlAction::CycleSpeed,
    );
    rx -= 6.0 * s;

    // Loop button
    let loop_w = 48.0 * s;
    rx -= loop_w;
    if rx > lx + 90.0 * s {
        draw_pill_btn(
            scene,
            Rect { x: rx, y: by, w: loop_w, h: btn_h },
            "Loop",
            media.looping,
            mx,
            my,
            t,
            s,
            hits,
            MediaControlAction::ToggleLoop,
        );
    }
}
