use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn from_hex(hex: &str) -> Self {
        let s = hex.trim().trim_start_matches('#');
        let parse_byte = |i: usize| -> u8 {
            u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(255)
        };
        match s.len() {
            6 => Self::rgba(parse_byte(0), parse_byte(2), parse_byte(4), 255),
            8 => Self::rgba(parse_byte(0), parse_byte(2), parse_byte(4), parse_byte(6)),
            _ => Self::rgba(255, 107, 26, 255),
        }
    }

    /// Converts sRGB channel to linear float for wgpu shaders.
    pub fn to_linear_f32(self) -> [f32; 4] {
        fn srgb_to_linear(c: u8) -> f32 {
            let v = c as f32 / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        }
        [
            srgb_to_linear(self.r),
            srgb_to_linear(self.g),
            srgb_to_linear(self.b),
            self.a as f32 / 255.0,
        ]
    }

    pub fn to_srgb_f32(self) -> [f32; 4] {
        [
            self.r as f32 / 255.0,
            self.g as f32 / 255.0,
            self.b as f32 / 255.0,
            self.a as f32 / 255.0,
        ]
    }

    /// Returns a copy of this color with an explicit alpha byte.
    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    /// Scales this color's alpha by `factor` in `0.0..=1.0`.
    pub fn with_alpha_f32(self, factor: f32) -> Self {
        let a = ((self.a as f32) * factor.clamp(0.0, 1.0)).round() as u8;
        Self { a, ..self }
    }

    /// Linearly interpolates between `self` and `other` by `t` in `0.0..=1.0`.
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let inv = 1.0 - t;
        Self {
            r: (self.r as f32 * inv + other.r as f32 * t).round() as u8,
            g: (self.g as f32 * inv + other.g as f32 * t).round() as u8,
            b: (self.b as f32 * inv + other.b as f32 * t).round() as u8,
            a: (self.a as f32 * inv + other.a as f32 * t).round() as u8,
        }
    }

    /// Shifts RGB channels toward white (`amount > 0`) or black (`amount < 0`).
    pub fn brighten(self, amount: f32) -> Self {
        let shift = |c: u8| -> u8 {
            if amount >= 0.0 {
                let f = c as f32;
                (f + (255.0 - f) * amount.clamp(0.0, 1.0)).round() as u8
            } else {
                let f = c as f32;
                (f * (1.0 + amount.clamp(-1.0, 0.0))).round() as u8
            }
        };
        Self {
            r: shift(self.r),
            g: shift(self.g),
            b: shift(self.b),
            a: self.a,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ThemeFile {
    pub name: String,
    #[serde(default)]
    pub author: String,
    pub ui: UiHex,
    pub syntax: SyntaxHex,
}

fn default_title_bar() -> String {
    "#161B26".to_string()
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct UiHex {
    #[serde(default = "default_title_bar")]
    pub bg_title_bar: String,
    pub bg_editor: String,
    pub bg_sidebar: String,
    pub bg_activity_bar: String,
    pub bg_tab_bar: String,
    pub bg_tab_active: String,
    pub bg_status_bar: String,
    pub bg_terminal: String,
    pub bg_palette: String,
    pub bg_selection: String,
    pub bg_active_line: String,
    pub bg_hover: String,
    pub border: String,
    pub border_focus: String,
    pub accent: String,
    pub accent_hover: String,
    pub accent_muted: String,
    pub text_primary: String,
    pub text_secondary: String,
    pub text_muted: String,
    pub gutter_text: String,
    pub gutter_active: String,
    pub cursor: String,
    pub status_ok: String,
    pub status_warn: String,
    pub status_error: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SyntaxHex {
    pub plain: String,
    pub keyword: String,
    pub type_name: String,
    pub function: String,
    pub string: String,
    pub number: String,
    pub comment: String,
    pub operator: String,
    pub attribute: String,
    pub punctuation: String,
}

#[derive(Debug, Clone)]
pub struct UiColors {
    pub bg_title_bar: Color,
    pub bg_editor: Color,
    pub bg_sidebar: Color,
    pub bg_activity_bar: Color,
    pub bg_tab_bar: Color,
    pub bg_tab_active: Color,
    pub bg_status_bar: Color,
    pub bg_terminal: Color,
    pub bg_palette: Color,
    pub bg_selection: Color,
    pub bg_active_line: Color,
    pub bg_hover: Color,
    pub border: Color,
    pub border_focus: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_muted: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub gutter_text: Color,
    pub gutter_active: Color,
    pub cursor: Color,
    pub status_ok: Color,
    pub status_warn: Color,
    pub status_error: Color,
}

#[derive(Debug, Clone)]
pub struct SyntaxColors {
    pub plain: Color,
    pub keyword: Color,
    pub type_name: Color,
    pub function: Color,
    pub string: Color,
    pub number: Color,
    pub comment: Color,
    pub operator: Color,
    pub attribute: Color,
    pub punctuation: Color,
}

#[derive(Debug, Clone)]
pub struct Theme {
    pub name: String,
    pub ui: UiColors,
    pub syntax: SyntaxColors,
}

impl Theme {
    pub fn from_toml_str(src: &str) -> Result<Self, toml::de::Error> {
        let tf: ThemeFile = toml::from_str(src)?;
        Ok(Self::from_file(tf))
    }

    pub fn load_from_path(path: &Path) -> Result<Self, String> {
        let content = fs::read_to_string(path).map_err(|e| e.to_string())?;
        Self::from_toml_str(&content).map_err(|e| e.to_string())
    }

    fn from_file(tf: ThemeFile) -> Self {
        let u = tf.ui;
        let s = tf.syntax;
        Self {
            name: tf.name,
            ui: UiColors {
                bg_title_bar: Color::from_hex(&u.bg_title_bar),
                bg_editor: Color::from_hex(&u.bg_editor),
                bg_sidebar: Color::from_hex(&u.bg_sidebar),
                bg_activity_bar: Color::from_hex(&u.bg_activity_bar),
                bg_tab_bar: Color::from_hex(&u.bg_tab_bar),
                bg_tab_active: Color::from_hex(&u.bg_tab_active),
                bg_status_bar: Color::from_hex(&u.bg_status_bar),
                bg_terminal: Color::from_hex(&u.bg_terminal),
                bg_palette: Color::from_hex(&u.bg_palette),
                bg_selection: Color::from_hex(&u.bg_selection),
                bg_active_line: Color::from_hex(&u.bg_active_line),
                bg_hover: Color::from_hex(&u.bg_hover),
                border: Color::from_hex(&u.border),
                border_focus: Color::from_hex(&u.border_focus),
                accent: Color::from_hex(&u.accent),
                accent_hover: Color::from_hex(&u.accent_hover),
                accent_muted: Color::from_hex(&u.accent_muted),
                text_primary: Color::from_hex(&u.text_primary),
                text_secondary: Color::from_hex(&u.text_secondary),
                text_muted: Color::from_hex(&u.text_muted),
                gutter_text: Color::from_hex(&u.gutter_text),
                gutter_active: Color::from_hex(&u.gutter_active),
                cursor: Color::from_hex(&u.cursor),
                status_ok: Color::from_hex(&u.status_ok),
                status_warn: Color::from_hex(&u.status_warn),
                status_error: Color::from_hex(&u.status_error),
            },
            syntax: SyntaxColors {
                plain: Color::from_hex(&s.plain),
                keyword: Color::from_hex(&s.keyword),
                type_name: Color::from_hex(&s.type_name),
                function: Color::from_hex(&s.function),
                string: Color::from_hex(&s.string),
                number: Color::from_hex(&s.number),
                comment: Color::from_hex(&s.comment),
                operator: Color::from_hex(&s.operator),
                attribute: Color::from_hex(&s.attribute),
                punctuation: Color::from_hex(&s.punctuation),
            },
        }
    }

    /// Signature built-in theme: R.Ide/ Obsidian & Orange
    pub fn obsidian_orange() -> Self {
        Self::from_toml_str(include_str!("../../../themes/ride-obsidian.toml"))
            .expect("built-in ride-obsidian.toml must be valid")
    }

    /// Built-in alternate theme so users can test theme switching out of the box.
    pub fn midnight_slate() -> Self {
        let mut t = Self::obsidian_orange();
        t.name = "RIDE Midnight Slate".to_string();
        t.ui.bg_title_bar = Color::from_hex("#131C28");
        t.ui.bg_editor = Color::from_hex("#0D131C");
        t.ui.bg_sidebar = Color::from_hex("#121A24");
        t.ui.bg_activity_bar = Color::from_hex("#0A0F15");
        t.ui.bg_tab_bar = Color::from_hex("#121A24");
        t.ui.bg_tab_active = Color::from_hex("#1A2433");
        t.ui.bg_status_bar = Color::from_hex("#121A24");
        t.ui.bg_terminal = Color::from_hex("#090D12");
        t.ui.bg_palette = Color::from_hex("#16202D");
        t.ui.border = Color::from_hex("#243244");
        t.ui.border_focus = Color::from_hex("#38BDF8");
        t.ui.accent = Color::from_hex("#38BDF8");
        t.ui.accent_hover = Color::from_hex("#7DD3FC");
        t.ui.cursor = Color::from_hex("#38BDF8");
        t.ui.gutter_active = Color::from_hex("#38BDF8");
        t.ui.bg_selection = Color::from_hex("#38BDF82E");
        t.ui.bg_active_line = Color::from_hex("#38BDF814");
        t.syntax.keyword = Color::from_hex("#7DD3FC");
        t
    }

    pub fn discover_themes(themes_dir: &Path) -> Vec<(String, Option<PathBuf>, Theme)> {
        let mut list = vec![
            (
                "R.Ide/ Obsidian & Orange".to_string(),
                None,
                Self::obsidian_orange(),
            ),
            (
                "RIDE Midnight Slate".to_string(),
                None,
                Self::midnight_slate(),
            ),
        ];

        if let Ok(entries) = fs::read_dir(themes_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("toml") {
                    if let Ok(theme) = Self::load_from_path(&path) {
                        if !list.iter().any(|(name, _, _)| name == &theme.name) {
                            list.push((theme.name.clone(), Some(path), theme));
                        }
                    }
                }
            }
        }
        list
    }
}
