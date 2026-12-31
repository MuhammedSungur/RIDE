use crate::palette::CommandAction;
use crate::ui::{Layout, Rect};
use ride_core::{Color, Theme};
use ride_render::Scene;

pub const TOTAL_TOUR_STEPS: usize = 6;

#[derive(Debug, Clone)]
pub enum OnboardingAction {
    NextStep,
    PrevStep,
    Finish,
    RunCommand(CommandAction),
}

#[derive(Debug, Clone)]
pub struct OnboardingHitRegion {
    pub rect: Rect,
    pub action: OnboardingAction,
}

struct TourStep {
    title: &'static str,
    lines: &'static [&'static str],
    shortcut_hint: &'static str,
}

fn tour_step(index: usize) -> TourStep {
    match index {
        0 => TourStep {
            title: "R.Ide/ Başlangıç Turu",
            lines: &[
                "R.Ide/ native Rust ve GPU tabanlı bir kod editörüdür.",
                "Bu kısa turda temel panelleri ve sık kullanılan kısayolları",
                "görebilir, istediğin zaman Esc ile çıkabilirsin.",
            ],
            shortcut_hint: "Enter / İleri: Devam · Esc: Kapat",
        },
        1 => TourStep {
            title: "Dosya Gezgini",
            lines: &[
                "Proje dosyalarını görüntüle, yeni dosya veya klasör oluştur,",
                "sağ tık menüsüyle yeniden adlandır veya sil.",
            ],
            shortcut_hint: "Ctrl+B: Kenar çubuğu · F2: Yeniden adlandır",
        },
        2 => TourStep {
            title: "Dosya Aç & Komut Paleti",
            lines: &[
                "Ctrl+P ile dosyalara, Ctrl+Shift+P ile komutlara, temalara",
                "ve eklenti eylemlerine doğrudan erişebilirsin.",
            ],
            shortcut_hint: "Ctrl+P: Dosya · Ctrl+Shift+P: Komutlar · Ctrl+Shift+F: Ara",
        },
        3 => TourStep {
            title: "Kod Editörü & LSP",
            lines: &[
                "Tree-sitter renklendirme, kod katlama, çoklu imleç (Ctrl+D),",
                "LSP tamamlama, referanslar (Shift+F12) ve yeniden adlandırma (F2)",
                "burada çalışır.",
            ],
            shortcut_hint: "Ctrl+Space: Tamamla · Ctrl+.: Hızlı Düzelt · Ctrl+\\: Böl",
        },
        4 => TourStep {
            title: "Terminal, Sorunlar & Hata Ayıklama",
            lines: &[
                "Çok sekmeli gömülü terminalde komut çalıştır, PROBLEMS ve",
                "REFERENCES sekmelerini izle, F9/F5 ile hata ayıklamayı yönet.",
            ],
            shortcut_hint: "Ctrl+`: Terminal · Ctrl+Shift+T: Yeni Sekme · F5: Başlat",
        },
        _ => TourStep {
            title: "Ayarlar & Özelleştirme",
            lines: &[
                "Tema, yazı tipi, Auto-Save, LSP ve eklenti tercihlerini",
                "Ayarlar panelinden değiştirebilirsin.",
            ],
            shortcut_hint: "Ctrl+,: Ayarlar · Komut Paletinden turu tekrar açabilirsin",
        },
    }
}

fn spotlight_rect_for_step(step: usize, layout: &Layout, s: f32) -> Option<Rect> {
    match step {
        0 => None,
        1 => (layout.sidebar.w > 8.0).then_some(layout.sidebar),
        2 => Some(layout.btn_quick_open),
        3 => Some(layout.editor),
        4 => (layout.terminal.h > 8.0).then_some(layout.terminal),
        5 => Some(Rect {
            x: layout.activity_bar.x + 2.0 * s,
            y: (layout.activity_bar.y + layout.activity_bar.h - 46.0 * s).max(layout.activity_bar.y),
            w: (layout.activity_bar.w - 4.0 * s).max(32.0 * s),
            h: 42.0 * s,
        }),
        _ => None,
    }
}

/// Draws the interactive Welcome Hub inside the editor area when no tabs are open.
pub fn draw_welcome_hub(
    scene: &mut Scene,
    ed: Rect,
    theme: &Theme,
    mouse_pos: (f32, f32),
    s: f32,
) -> Vec<OnboardingHitRegion> {
    let mut hits = Vec::new();
    let t = &theme.ui;
    let (mx, my) = mouse_pos;

    let card_w = (206.0 * s).min((ed.w - 48.0 * s) * 0.48).max(130.0 * s);
    let card_h = 56.0 * s;
    let gap = 12.0 * s;
    let grid_w = card_w * 2.0 + gap;
    let grid_x = (ed.x + (ed.w - grid_w) * 0.5).max(ed.x + 16.0 * s);
    let top_y = (ed.y + ed.h * 0.24).max(ed.y + 24.0 * s);

    // Brand Title + Greeting
    scene.text(
        grid_x,
        top_y,
        grid_w,
        42.0 * s,
        32.0 * s,
        "R.Ide/",
        Color::rgba(t.accent.r, t.accent.g, t.accent.b, 230),
        true,
    );
    scene.text(
        grid_x,
        top_y + 42.0 * s,
        grid_w,
        22.0 * s,
        13.0 * s,
        "Merhaba! Başlamak için aşağıdan bir aksiyon seç veya rehber turunu aç.",
        t.text_secondary,
        false,
    );

    let actions: [(&str, &str, &str, CommandAction); 4] = [
        ("Klasör Aç", "Bir proje klasörü aç", "Ctrl+K", CommandAction::OpenFolderDialog),
        ("Yeni Dosya", "Boş bir sekmede başla", "Ctrl+N", CommandAction::NewFile),
        ("Hızlı Dosya Ara", "Projede dosyaya atla", "Ctrl+P", CommandAction::OpenQuickFile),
        (
            "Rehber Turunu Başlat",
            "1 dakikada R.Ide/'yi tanı",
            "Tur",
            CommandAction::StartOnboardingTour,
        ),
    ];

    let grid_y = top_y + 78.0 * s;
    for (idx, (title, subtitle, badge, cmd)) in actions.into_iter().enumerate() {
        let col = (idx % 2) as f32;
        let row = (idx / 2) as f32;
        let rect = Rect {
            x: grid_x + col * (card_w + gap),
            y: grid_y + row * (card_h + gap),
            w: card_w,
            h: card_h,
        };
        let hovered = rect.contains(mx, my);
        let is_tour = idx == 3;
        let bg = if hovered {
            t.bg_hover
        } else if is_tour {
            Color::rgba(t.accent.r, t.accent.g, t.accent.b, 22)
        } else {
            t.bg_sidebar
        };
        let border = if hovered {
            t.accent
        } else if is_tour {
            Color::rgba(t.accent.r, t.accent.g, t.accent.b, 120)
        } else {
            t.border
        };

        scene.rounded_rect(rect.x, rect.y, rect.w, rect.h, 8.0 * s, bg, 1.0 * s, border);
        scene.text(
            rect.x + 12.0 * s,
            rect.y + 10.0 * s,
            rect.w - 64.0 * s,
            18.0 * s,
            12.5 * s,
            title,
            if is_tour { t.accent_hover } else { t.text_primary },
            true,
        );
        scene.text(
            rect.x + 12.0 * s,
            rect.y + 30.0 * s,
            rect.w - 24.0 * s,
            16.0 * s,
            10.8 * s,
            subtitle,
            t.text_muted,
            false,
        );

        let bw = (badge.chars().count() as f32 * 6.8 + 12.0) * s;
        let bx = rect.x + rect.w - bw - 10.0 * s;
        let by = rect.y + 10.0 * s;
        scene.rounded_rect(
            bx,
            by,
            bw,
            18.0 * s,
            4.0 * s,
            Color::rgba(255, 255, 255, 14),
            0.0,
            t.border,
        );
        scene.text(
            bx + 5.0 * s,
            by + 2.5 * s,
            bw - 6.0 * s,
            15.0 * s,
            10.0 * s,
            badge,
            if is_tour { t.accent } else { t.text_secondary },
            false,
        );

        hits.push(OnboardingHitRegion {
            rect,
            action: OnboardingAction::RunCommand(cmd),
        });
    }

    // Compact quick-tips footer
    let footer_y = grid_y + (card_h + gap) * 2.0 + 10.0 * s;
    scene.text(
        grid_x,
        footer_y,
        grid_w,
        18.0 * s,
        11.0 * s,
        "Ctrl+Shift+P Komut Paleti  ·  F5 Çalıştır  ·  Ctrl+Shift+I Formatla  ·  Ctrl+, Ayarlar",
        t.text_muted,
        false,
    );

    hits
}

/// Draws the interactive Spotlight Guided Tour overlay.
pub fn draw_onboarding_tour(
    scene: &mut Scene,
    layout: &Layout,
    step: usize,
    width: f32,
    height: f32,
    theme: &Theme,
    mouse_pos: (f32, f32),
    s: f32,
) -> Vec<OnboardingHitRegion> {
    let mut hits = Vec::new();
    let t = &theme.ui;
    let (mx, my) = mouse_pos;
    let step = step.min(TOTAL_TOUR_STEPS - 1);
    let info = tour_step(step);
    let dim = Color::rgba(5, 6, 9, 155);

    let spotlight = spotlight_rect_for_step(step, layout, s);

    // 1. Dimmed backdrop framing the spotlight cutout (keeps highlighted area 100% crisp!)
    if let Some(sp) = spotlight {
        let pad = 3.0 * s;
        let sx = (sp.x - pad).max(0.0);
        let sy = (sp.y - pad).max(0.0);
        let sx2 = (sp.x + sp.w + pad).min(width);
        let sy2 = (sp.y + sp.h + pad).min(height);
        let sw = (sx2 - sx).max(0.0);
        let sh = (sy2 - sy).max(0.0);

        // Top, Bottom, Left, Right dim bands
        if sy > 0.0 {
            scene.overlay_rect(0.0, 0.0, width, sy, dim);
        }
        if sy2 < height {
            scene.overlay_rect(0.0, sy2, width, height - sy2, dim);
        }
        if sx > 0.0 {
            scene.overlay_rect(0.0, sy, sx, sh, dim);
        }
        if sx2 < width {
            scene.overlay_rect(sx2, sy, width - sx2, sh, dim);
        }

        // Clean accent border around the spotlighted panel
        scene.overlay_rounded_rect(
            sx,
            sy,
            sw,
            sh,
            4.0 * s,
            Color::rgba(0, 0, 0, 0),
            1.5 * s,
            t.accent,
        );
    } else {
        scene.overlay_rect(0.0, 0.0, width, height, dim);
    }

    // 2. Position the Tour Card smartly near the spotlight (or centered for welcome step)
    let card_w = (430.0 * s).min(width - 32.0 * s).max(280.0 * s);
    let card_h = (192.0 + info.lines.len() as f32 * 20.0) * s;
    let margin = 16.0 * s;

    let (mut card_x, mut card_y) = match (step, spotlight) {
        (1, Some(sp)) => (sp.x + sp.w + margin, sp.y + 36.0 * s),
        (2, Some(sp)) => (sp.x + sp.w * 0.5 - card_w * 0.5, sp.y + sp.h + margin),
        (3, Some(sp)) => (
            sp.x + (sp.w - card_w) * 0.5,
            sp.y + (sp.h - card_h) * 0.42,
        ),
        (4, Some(sp)) => (sp.x + (sp.w - card_w) * 0.5, sp.y - card_h - margin),
        (5, Some(sp)) => (sp.x + sp.w + margin, sp.y + sp.h - card_h),
        _ => ((width - card_w) * 0.5, (height - card_h) * 0.42),
    };
    card_x = card_x.clamp(margin, (width - card_w - margin).max(margin));
    card_y = card_y.clamp(margin, (height - card_h - margin).max(margin));

    // 3. Solid opaque Tour Card with shadow + crisp border
    scene.overlay_shadow_alpha(card_x, card_y, card_w, card_h, 8.0 * s, s, 1.0);
    scene.overlay_rounded_rect(
        card_x,
        card_y,
        card_w,
        card_h,
        8.0 * s,
        t.bg_palette,
        1.0 * s,
        t.border,
    );

    // Header row: Step badge + "Atla" close button
    let badge_text = format!("Adım {} / {}", step + 1, TOTAL_TOUR_STEPS);
    scene.overlay_rounded_rect(
        card_x + 18.0 * s,
        card_y + 16.0 * s,
        82.0 * s,
        20.0 * s,
        5.0 * s,
        Color::rgba(t.accent.r, t.accent.g, t.accent.b, 35),
        0.0,
        t.accent,
    );
    scene.overlay_text(
        card_x + 25.0 * s,
        card_y + 19.0 * s,
        74.0 * s,
        16.0 * s,
        10.5 * s,
        badge_text,
        t.accent_hover,
        true,
    );

    let skip_rect = Rect {
        x: card_x + card_w - 78.0 * s,
        y: card_y + 14.0 * s,
        w: 62.0 * s,
        h: 24.0 * s,
    };
    let skip_hover = skip_rect.contains(mx, my);
    if skip_hover {
        scene.overlay_rounded_rect(
            skip_rect.x,
            skip_rect.y,
            skip_rect.w,
            skip_rect.h,
            5.0 * s,
            t.bg_hover,
            0.0,
            t.border,
        );
    }
    scene.overlay_text(
        skip_rect.x + 14.0 * s,
        skip_rect.y + 4.5 * s,
        44.0 * s,
        16.0 * s,
        11.0 * s,
        "Atla",
        if skip_hover { t.text_primary } else { t.text_muted },
        false,
    );
    hits.push(OnboardingHitRegion {
        rect: skip_rect,
        action: OnboardingAction::Finish,
    });

    // Title
    scene.overlay_text(
        card_x + 18.0 * s,
        card_y + 46.0 * s,
        card_w - 36.0 * s,
        26.0 * s,
        17.0 * s,
        info.title,
        t.text_primary,
        true,
    );

    // Body lines
    let body_y = card_y + 78.0 * s;
    for (i, line) in info.lines.iter().enumerate() {
        scene.overlay_text(
            card_x + 18.0 * s,
            body_y + i as f32 * 20.0 * s,
            card_w - 36.0 * s,
            19.0 * s,
            12.5 * s,
            *line,
            t.text_secondary,
            false,
        );
    }

    // Shortcut tip pill
    let tip_y = body_y + info.lines.len() as f32 * 20.0 * s + 10.0 * s;
    scene.overlay_rounded_rect(
        card_x + 18.0 * s,
        tip_y,
        card_w - 36.0 * s,
        26.0 * s,
        6.0 * s,
        Color::rgba(255, 255, 255, 10),
        1.0 * s,
        Color::rgba(255, 255, 255, 22),
    );
    scene.overlay_text(
        card_x + 28.0 * s,
        tip_y + 5.5 * s,
        card_w - 56.0 * s,
        18.0 * s,
        11.0 * s,
        info.shortcut_hint,
        t.text_muted,
        false,
    );

    // Footer: Progress dots (left) + Back / Next buttons (right)
    let footer_y = card_y + card_h - 44.0 * s;
    for i in 0..TOTAL_TOUR_STEPS {
        let dot_w = if i == step { 16.0 * s } else { 6.0 * s };
        let dot_x = card_x + 18.0 * s + i as f32 * 12.0 * s + if i > step { 10.0 * s } else { 0.0 };
        let dot_color = if i == step {
            t.accent
        } else if i < step {
            Color::rgba(t.accent.r, t.accent.g, t.accent.b, 120)
        } else {
            Color::rgba(255, 255, 255, 40)
        };
        scene.overlay_rounded_rect(dot_x, footer_y + 11.0 * s, dot_w, 6.0 * s, 3.0 * s, dot_color, 0.0, dot_color);
    }

    let next_w = 96.0 * s;
    let btn_h = 28.0 * s;
    let next_rect = Rect {
        x: card_x + card_w - next_w - 18.0 * s,
        y: footer_y,
        w: next_w,
        h: btn_h,
    };
    let next_hover = next_rect.contains(mx, my);
    let is_last = step + 1 >= TOTAL_TOUR_STEPS;
    let next_label = if is_last { "Başla!" } else { "İleri  →" };
    scene.overlay_rounded_rect(
        next_rect.x,
        next_rect.y,
        next_rect.w,
        next_rect.h,
        6.0 * s,
        if next_hover { t.accent_hover } else { t.accent },
        0.0,
        t.accent,
    );
    scene.overlay_text(
        next_rect.x + if is_last { 26.0 * s } else { 22.0 * s },
        next_rect.y + 6.0 * s,
        next_w - 16.0 * s,
        18.0 * s,
        12.0 * s,
        next_label,
        Color::rgba(14, 14, 18, 255),
        true,
    );
    hits.push(OnboardingHitRegion {
        rect: next_rect,
        action: if is_last {
            OnboardingAction::Finish
        } else {
            OnboardingAction::NextStep
        },
    });

    if step > 0 {
        let prev_w = 74.0 * s;
        let prev_rect = Rect {
            x: next_rect.x - prev_w - 8.0 * s,
            y: footer_y,
            w: prev_w,
            h: btn_h,
        };
        let prev_hover = prev_rect.contains(mx, my);
        scene.overlay_rounded_rect(
            prev_rect.x,
            prev_rect.y,
            prev_rect.w,
            prev_rect.h,
            6.0 * s,
            if prev_hover { t.bg_hover } else { Color::rgba(255, 255, 255, 14) },
            1.0 * s,
            t.border,
        );
        scene.overlay_text(
            prev_rect.x + 16.0 * s,
            prev_rect.y + 6.0 * s,
            prev_w - 16.0 * s,
            18.0 * s,
            12.0 * s,
            "← Geri",
            t.text_primary,
            false,
        );
        hits.push(OnboardingHitRegion {
            rect: prev_rect,
            action: OnboardingAction::PrevStep,
        });
    }

    hits
}
