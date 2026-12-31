use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutoSaveMode {
    Off,
    AfterDelay,
    OnFocusChange,
    OnLineComplete,
    Smart,
}

impl AutoSaveMode {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::AfterDelay => "After Delay (1.5s)",
            Self::OnFocusChange => "On Focus Change",
            Self::OnLineComplete => "On Line Complete",
            Self::Smart => "Smart (All)",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::AfterDelay,
            Self::AfterDelay => Self::OnFocusChange,
            Self::OnFocusChange => Self::OnLineComplete,
            Self::OnLineComplete => Self::Smart,
            Self::Smart => Self::Off,
        }
    }
}

fn default_true() -> bool {
    true
}
fn default_tab_size() -> usize {
    4
}
fn default_auto_save() -> AutoSaveMode {
    AutoSaveMode::Off
}
fn default_animation_speed() -> f32 {
    1.0
}
fn default_typing_effect_speed() -> f32 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RideConfig {
    pub theme_name: String,
    pub font_size: f32,
    pub sidebar_width: f32,
    pub terminal_height: f32,
    pub show_sidebar: bool,
    pub show_terminal: bool,
    #[serde(default = "default_tab_size")]
    pub tab_size: usize,
    #[serde(default = "default_true")]
    pub auto_pairs: bool,
    #[serde(default = "default_true")]
    pub indent_guides: bool,
    #[serde(default = "default_true")]
    pub line_numbers: bool,
    #[serde(default = "default_true")]
    pub lsp_enabled: bool,
    #[serde(default = "default_true")]
    pub git_enabled: bool,
    #[serde(default = "default_auto_save")]
    pub auto_save: AutoSaveMode,
    #[serde(default)]
    pub word_wrap: bool,
    #[serde(default)]
    pub format_on_save: bool,
    #[serde(default = "default_true")]
    pub animations_enabled: bool,
    #[serde(default = "default_animation_speed")]
    pub animation_speed: f32,
    #[serde(default = "default_true")]
    pub splash_animation: bool,
    #[serde(default)]
    pub typing_effect_enabled: bool,
    #[serde(default = "default_typing_effect_speed")]
    pub typing_effect_speed: f32,
    #[serde(default)]
    pub last_workspace: Option<PathBuf>,
    #[serde(default)]
    pub onboarding_completed: bool,
}

impl Default for RideConfig {
    fn default() -> Self {
        Self {
            theme_name: "R.Ide/ Obsidian & Orange".to_string(),
            font_size: 14.0,
            sidebar_width: 248.0,
            terminal_height: 215.0,
            show_sidebar: true,
            show_terminal: true,
            tab_size: 4,
            auto_pairs: true,
            indent_guides: true,
            line_numbers: true,
            lsp_enabled: true,
            git_enabled: true,
            auto_save: AutoSaveMode::Off,
            word_wrap: false,
            format_on_save: false,
            animations_enabled: true,
            animation_speed: 1.0,
            splash_animation: true,
            typing_effect_enabled: false,
            typing_effect_speed: 1.0,
            last_workspace: None,
            onboarding_completed: false,
        }
    }
}

impl RideConfig {
    pub fn config_path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("ride").join("config.toml"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        let Ok(content) = fs::read_to_string(&path) else {
            return Self::default();
        };
        toml::from_str(&content).unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(serialized) = toml::to_string_pretty(self) {
            let _ = fs::write(path, serialized);
        }
    }
}
