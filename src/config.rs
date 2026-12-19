use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Record clipboard history and enable its shortcut.
    pub clipboard_enabled: bool,
    /// Enable the emoji/kaomoji/symbol panel and its shortcut.
    pub emoji_enabled: bool,
    /// Shortcut for the clipboard panel, e.g. "Super+V".
    pub hotkey_clipboard: String,
    /// Shortcut for the emoji panel, e.g. "Super+Period".
    pub hotkey_emoji: String,
    /// Maximum number of unpinned entries (Windows uses 25).
    pub max_items: usize,
    /// Keep unpinned history across restarts (Windows keeps only pinned items).
    pub persist_history: bool,
    /// Type the pick straight into the previously focused app.
    pub auto_paste: bool,
    /// Keys sent for auto-paste: "ctrl+v", "ctrl+shift+v" (terminals) or "shift+insert".
    pub paste_keys: String,
    /// Wait for focus to return to the target window before pasting.
    pub paste_delay_ms: u64,
    /// Linux: put the newest entry back when the clipboard becomes empty (source app closed).
    pub restore_empty_clipboard: bool,
    /// Colour palette index 0..6, see ui::PALETTES.
    pub palette: usize,
    pub dark: bool,
    /// Translucent, blurred panel background.
    pub glass: bool,
    pub width: f32,
    pub height: f32,
    /// Skin tone index 0 (default yellow) ..= 5.
    pub skin_tone: u8,
    /// "auto" (system language), "de" or "en".
    pub language: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            clipboard_enabled: true,
            emoji_enabled: true,
            hotkey_clipboard: "Super+V".into(),
            hotkey_emoji: "Super+Period".into(),
            max_items: 50,
            persist_history: true,
            auto_paste: true,
            paste_keys: "ctrl+v".into(),
            paste_delay_ms: 120,
            restore_empty_clipboard: true,
            palette: 0,
            dark: true,
            glass: false,
            width: 360.0,
            height: 400.0,
            skin_tone: 0,
            language: "auto".into(),
        }
    }
}

pub fn config_dir() -> PathBuf {
    let d = dirs::config_dir().unwrap_or_else(std::env::temp_dir).join("open-clipboard");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn data_dir() -> PathBuf {
    let d = dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("open-clipboard");
    let _ = std::fs::create_dir_all(&d);
    d
}

impl Config {
    pub fn load() -> Self {
        let path = config_dir().join("config.json");
        match std::fs::read(&path) {
            Ok(b) => {
                let mut c: Config = serde_json::from_slice(&b).unwrap_or_else(|e| {
                    eprintln!("open-clipboard: invalid {}: {e}, using defaults", path.display());
                    Config::default()
                });
                // Earlier versions stored their default sizes; move them to the Win+V size.
                if matches!((c.width, c.height), (380.0, 500.0) | (360.0, 460.0)) {
                    let d = Config::default();
                    (c.width, c.height) = (d.width, d.height);
                }
                c
            }
            Err(_) => {
                let c = Config::default();
                c.save();
                c
            }
        }
    }

    pub fn save(&self) {
        let path = config_dir().join("config.json");
        let _ = std::fs::write(path, serde_json::to_vec_pretty(self).unwrap_or_default());
    }
}
