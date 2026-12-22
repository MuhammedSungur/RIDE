use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RideConfig {
    pub theme_name: String,
    pub font_size: f32,
    pub sidebar_width: f32,
    pub terminal_height: f32,
    pub show_sidebar: bool,
    pub show_terminal: bool,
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
