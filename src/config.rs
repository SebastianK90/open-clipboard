use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const LAYOUT: u32 = 4;
pub const DEFAULT_WIDTH: f32 = 361.33334;
pub const DEFAULT_HEIGHT: f32 = 400.0;

/// Where the main panel opens: at the focused input (default), mouse cursor, centered, system tray corner, or last position.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowPosition {
    #[default]
    #[serde(alias = "default")]
    Focus,
    Mouse,
    Centered,
    Tray,
    Last,
}

impl WindowPosition {
    pub const ALL: [Self; 5] = [Self::Focus, Self::Mouse, Self::Centered, Self::Tray, Self::Last];

    pub fn label(self) -> &'static str {
        use crate::i18n::t;
        match self {
            // Only Windows tells where the text caret is, Linux gets as far as the window.
            Self::Focus if cfg!(windows) => t("Eingabefeld", "Input field"),
            Self::Focus => t("Aktives Fenster", "Active window"),
            Self::Mouse => t("Mausposition", "Mouse position"),
            Self::Centered => t("Zentriert", "Centered"),
            Self::Tray => t("Systemtray", "System tray"),
            Self::Last => t("Letzte Position", "Last position"),
        }
    }
}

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
    /// Reopen the picker panel after inserting an emoji, kaomoji, symbol or GIF.
    #[serde(default)]
    pub reopen_after_insert: bool,
    /// Keys sent for auto-paste: "ctrl+v", "ctrl+shift+v" (terminals) or "shift+insert".
    pub paste_keys: String,
    /// Wait for focus to return to the target window before pasting.
    pub paste_delay_ms: u64,
    /// Linux: put the newest entry back when the clipboard becomes empty (source app closed).
    pub restore_empty_clipboard: bool,
    pub width: f32,
    pub height: f32,
    /// Where the panel opens: default, mouse, tray, or last.
    #[serde(default)]
    pub window_position: WindowPosition,
    /// Last window position (logical pixels, used on Windows and X11; Wayland uses KWin rules).
    #[serde(default)]
    pub pos: Option<(f32, f32)>,
    /// Skin tone index 0 (default yellow) ..= 5.
    pub skin_tone: u8,
    /// "auto" (system language) or a code from i18n::CODES.
    pub language: String,
    /// GIF search provider: "giphy" or "klipy". Its API key is in the system credential store.
    pub gif_provider: String,
    /// GIF rate limit per provider (max requests per rolling window); missing = 100 per 60 min.
    pub gif_rates: crate::gifs::Rates,
    /// Bumped when the default panel size changes, so stored sizes from older versions are reset.
    /// Missing in old files, hence 0 there instead of the struct default.
    #[serde(default)]
    pub layout: u32,
    /// Where the emoji panel was left, so it opens there again.
    pub picker_pos: PickerPos,
    /// Whether the first-run system-tray notice has already been shown.
    #[serde(default)]
    pub welcomed: bool,
}

/// Tab, category and scroll position of the emoji panel when it was last shown.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PickerPos {
    /// "home", "emoji", "kaomoji" or "symbols".
    pub tab: String,
    /// Category index; usize::MAX means "recently used".
    pub group: usize,
    /// Vertical offset of the list in pixels.
    pub scroll: f32,
    /// Horizontal offset of the category bar in pixels.
    pub cat_scroll: f32,
}

impl Default for PickerPos {
    fn default() -> Self {
        Self { tab: "emoji".into(), group: usize::MAX, scroll: 0.0, cat_scroll: 0.0 }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            clipboard_enabled: true,
            emoji_enabled: true,
            hotkey_clipboard: if cfg!(windows) { "Super+Alt+V" } else { "Super+V" }.into(),
            hotkey_emoji: if cfg!(windows) { "Super+Alt+Period" } else { "Super+Period" }.into(),
            max_items: 50,
            persist_history: false,
            auto_paste: true,
            reopen_after_insert: false,
            paste_keys: "ctrl+v".into(),
            paste_delay_ms: 120,
            restore_empty_clipboard: true,
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            window_position: WindowPosition::Focus,
            pos: None,
            skin_tone: 0,
            language: "auto".into(),
            gif_provider: "giphy".into(),
            gif_rates: Default::default(),
            layout: LAYOUT,
            picker_pos: PickerPos::default(),
            welcomed: false,
        }
    }
}

/// The user's directory; unit tests get a scratch one so they never touch real settings or history.
fn base(dir: Option<PathBuf>) -> PathBuf {
    if cfg!(test) {
        return std::env::temp_dir().join(format!("oc-test-{}", std::process::id()));
    }
    dir.unwrap_or_else(std::env::temp_dir)
}

pub fn config_dir() -> PathBuf {
    let d = base(dirs::config_dir()).join("open-clipboard");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Holds the clipboard history and the portal token, so on Unix only the owner may enter it.
pub fn data_dir() -> PathBuf {
    let d = base(dirs::data_dir()).join("open-clipboard");
    let _ = std::fs::create_dir_all(&d);
    #[cfg(unix)]
    let _ = std::fs::set_permissions(&d, std::os::unix::fs::PermissionsExt::from_mode(0o700));
    d
}

/// Files that exist but could not be read at the start. They still hold the user's data, so the
/// first write to one of them moves it aside (see `write_atomic`).
static UNREAD: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Reads one of our files. One that exists but can't be read is kept, see `UNREAD`.
pub fn read_or_keep(path: &std::path::Path) -> Result<Vec<u8>, std::io::ErrorKind> {
    // Windows: a backup program or virus scanner may hold the file for a moment.
    let mut tries = 0;
    loop {
        match std::fs::read(path) {
            Ok(b) => return Ok(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(e.kind()),
            Err(_) if tries < 4 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(e) => {
                eprintln!("open-clipboard: cannot read {}: {e}", path.display());
                UNREAD.lock().unwrap_or_else(|e| e.into_inner()).push(path.to_path_buf());
                return Err(e.kind());
            }
        }
    }
}

/// Moves a file that could not be read to `<name>.bak-<time>` before it would be overwritten.
fn set_unread_aside(path: &std::path::Path) -> std::io::Result<()> {
    let mut unread = UNREAD.lock().unwrap_or_else(|e| e.into_inner());
    let Some(i) = unread.iter().position(|p| p == path) else { return Ok(()) };
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut bak = path.as_os_str().to_owned();
    bak.push(format!(".bak-{secs}"));
    match std::fs::rename(path, &bak) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    eprintln!("open-clipboard: kept the unreadable {} as {}", path.display(), bak.display());
    unread.swap_remove(i);
    Ok(())
}

/// Writes `bytes` to `path` atomically via a sibling `.tmp` file.
/// When `private` is true, creates the temp file with `0600` permissions on Unix right away.
pub fn write_atomic(path: &std::path::Path, bytes: &[u8], private: bool) -> std::io::Result<()> {
    use std::io::Write;
    set_unread_aside(path)?;
    let tmp = path.with_extension("tmp");
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp)?;
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::PermissionsExt;
        let _ = f.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = private;
    f.write_all(bytes)?;
    // Data on disk before the rename, so a crash can't leave an empty file in place of the old one.
    f.sync_all()?;
    drop(f);
    // Windows: a virus scanner or indexer briefly holding the target makes the rename fail.
    let mut tries = 0;
    loop {
        match std::fs::rename(&tmp, path) {
            Err(_) if cfg!(windows) && tries < 4 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            r => return r,
        }
    }
}

impl Config {
    /// Clamps persisted window dimensions so the panel never opens smaller than its default size.
    pub fn clamp_size(&mut self) -> bool {
        let w = self.width.max(DEFAULT_WIDTH);
        let h = self.height.max(DEFAULT_HEIGHT);
        let changed = (w - self.width).abs() > f32::EPSILON || (h - self.height).abs() > f32::EPSILON;
        self.width = w;
        self.height = h;
        changed
    }

    /// Loads the config and returns whether the first-run system-tray notice should be shown.
    pub fn load() -> (Self, bool) {
        Self::load_from(&config_dir().join("config.json"))
    }

    fn load_from(path: &std::path::Path) -> (Self, bool) {
        let mut save = false;
        let mut c = match read_or_keep(path) {
            Ok(b) => {
                let mut c: Config = serde_json::from_slice(&b).unwrap_or_else(|e| {
                    // Kept aside, as the defaults are saved over config.json below.
                    let bak = path.with_extension("json.bak");
                    eprintln!("open-clipboard: invalid {}: {e}, using defaults, old file is {}", path.display(), bak.display());
                    let _ = std::fs::rename(path, &bak);
                    Config::default()
                });
                if c.layout < LAYOUT {
                    let d = Config::default();
                    if c.layout < 3 {
                        (c.width, c.height) = (d.width, d.height);
                    }
                    // Mouse was the default before layout 4 and saved without being chosen.
                    if c.window_position == WindowPosition::Mouse {
                        c.window_position = d.window_position;
                    }
                    c.layout = LAYOUT;
                    save = true;
                }
                if c.clamp_size() {
                    save = true;
                }
                c
            }
            Err(std::io::ErrorKind::NotFound) => {
                save = true;
                Config::default()
            }
            // Not a first start, and nothing to save until the user changes something.
            Err(_) => return (Config::default(), false),
        };
        let show_welcome = !c.welcomed;
        if show_welcome {
            c.welcomed = true;
            save = true;
        }
        if save {
            c.save_to(path);
        }
        (c, show_welcome)
    }

    pub fn save(&self) {
        self.save_to(&config_dir().join("config.json"));
    }

    fn save_to(&self, path: &std::path::Path) {
        let _ = write_atomic(path, &serde_json::to_vec_pretty(self).unwrap_or_default(), false);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn invalid_config_is_kept_aside() {
        let dir = std::env::temp_dir().join(format!("oc-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let broken = r#"{"max_items": 200, "welcomed": true,}"#;
        std::fs::write(&path, broken).unwrap();
        assert_eq!(super::Config::load_from(&path).0.max_items, super::Config::default().max_items);
        assert_eq!(std::fs::read_to_string(dir.join("config.json.bak")).unwrap(), broken);
        // The new config.json is valid, so the next start leaves the backup alone.
        super::Config::load_from(&path);
        assert_eq!(std::fs::read_to_string(dir.join("config.json.bak")).unwrap(), broken);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_overwritten() {
        let dir = std::env::temp_dir().join(format!("oc-config-unread-{}", std::process::id()));
        // A directory in the file's place: reading it fails on every system, also for root.
        let path = dir.join("config.json");
        std::fs::create_dir_all(path.join("user data")).unwrap();
        let (c, welcome) = super::Config::load_from(&path);
        assert!(path.join("user data").exists() && !welcome, "loading leaves it alone");
        c.save_to(&path);
        assert!(path.is_file());
        let kept = std::fs::read_dir(&dir).unwrap().flatten().find(|e| e.file_name().to_string_lossy().starts_with("config.json.bak-")).unwrap();
        assert!(kept.path().join("user data").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn old_mouse_default_moves_to_the_focused_input_once() {
        use super::WindowPosition::*;
        let dir = std::env::temp_dir().join(format!("oc-config-pos-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        for (layout, saved, expected) in [(3, "mouse", Focus), (3, "tray", Tray), (4, "mouse", Mouse)] {
            std::fs::write(&path, format!(r#"{{"layout": {layout}, "width": 500.0, "height": 600.0, "window_position": "{saved}"}}"#)).unwrap();
            let c = super::Config::load_from(&path).0;
            assert_eq!((c.window_position, c.width, c.height), (expected, 500.0, 600.0));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn old_config_has_layout_zero() {
        let c: super::Config = serde_json::from_str(r#"{"width": 360.0, "height": 500.0}"#).unwrap();
        assert_eq!(c.layout, 0);
    }

    #[test]
    fn old_config_opens_emoji_on_recents() {
        let c: super::Config = serde_json::from_str(r#"{"width": 360.0, "height": 500.0}"#).unwrap();
        assert_eq!(c.picker_pos, super::PickerPos::default());
        assert_eq!((c.picker_pos.tab.as_str(), c.picker_pos.group, c.picker_pos.scroll), ("emoji", usize::MAX, 0.0));
        assert_eq!(c.pos, None);
        assert_eq!(c.window_position, super::WindowPosition::Focus);
        let with_pos: super::Config = serde_json::from_str(r#"{"pos": [120.5, 240.0], "window_position": "tray"}"#).unwrap();
        assert_eq!(with_pos.pos, Some((120.5, 240.0)));
        assert_eq!(with_pos.window_position, super::WindowPosition::Tray);
        for (raw, expected) in [
            ("\"default\"", super::WindowPosition::Focus),
            ("\"focus\"", super::WindowPosition::Focus),
            ("\"mouse\"", super::WindowPosition::Mouse),
            ("\"centered\"", super::WindowPosition::Centered),
            ("\"tray\"", super::WindowPosition::Tray),
            ("\"last\"", super::WindowPosition::Last),
        ] {
            let parsed: super::WindowPosition = serde_json::from_str(raw).unwrap();
            assert_eq!(parsed, expected);
        }
    }

    #[test]
    fn clamp_size_enforces_default_minimum() {
        let mut c: super::Config = serde_json::from_str(r#"{"width": 300.0, "height": 320.0}"#).unwrap();
        assert!(c.clamp_size());
        assert_eq!((c.width, c.height), (super::DEFAULT_WIDTH, super::DEFAULT_HEIGHT));
        assert!(!c.clamp_size());
        c.width = 500.0;
        c.height = 600.0;
        assert!(!c.clamp_size());
        assert_eq!((c.width, c.height), (500.0, 600.0));
    }
}
