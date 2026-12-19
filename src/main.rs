#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! open-clipboard: clipboard history (Win+V) and emoji panel (Win+.) for Windows and Linux.
mod catalog;
mod clip;
mod config;
mod events;
mod gifs;
mod history;
mod hotkey;
mod i18n;
mod ipc;
mod paste;
mod system;
#[cfg(target_os = "linux")]
mod portal;
mod secrets;
mod tray;
mod ui;

const HELP: &str = "open-clipboard - clipboard history and emoji panel

Usage:
  open-clipboard            start in the background (if already running: show history)
  open-clipboard toggle     show/hide clipboard history
  open-clipboard emoji      show/hide the emoji panel
  open-clipboard settings   open the settings
  open-clipboard quit       quit
  open-clipboard autostart on|off
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("-h" | "--help" | "help") => return print!("{HELP}"),
        Some("-V" | "--version") => return println!("open-clipboard {}", env!("CARGO_PKG_VERSION")),
        Some("autostart") => {
            let on = args.get(1).map(String::as_str) != Some("off");
            return match integration::autostart(on) {
                Ok(()) => println!("Autostart {}", if on { "enabled" } else { "disabled" }),
                Err(e) => eprintln!("Autostart: {e}"),
            };
        }
        Some(cmd @ ("toggle" | "clipboard" | "emoji" | "settings" | "quit")) => {
            if !ipc::send(cmd) {
                eprintln!("open-clipboard is not running.");
                std::process::exit(1);
            }
            return;
        }
        Some(other) => {
            eprintln!("Unknown command: {other}\n\n{HELP}");
            std::process::exit(2);
        }
        None => {}
    }
    // Second start while running: behave like the shortcut.
    if ipc::send("toggle") {
        return;
    }
    run();
}

fn run() {
    let (cfg, first_run) = config::Config::load();
    i18n::set(&cfg.language);
    gifs::set_rates(&cfg.gif_rates);
    events::init();
    if let Err(e) = ipc::serve() {
        eprintln!("open-clipboard: IPC unavailable: {e}");
    }
    integration::install();
    catalog::preload();
    clip::start(cfg.restore_empty_clipboard);
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        paste::uinput::init();
        portal::init_remote_desktop();
    }
    tray::start();
    if let Err(e) = hotkey::apply(&cfg) {
        eprintln!("open-clipboard: shortcut: {e}");
    }
    let boot_cfg = cfg.clone();
    let result = iced::daemon(move || ui::boot(boot_cfg.clone(), first_run), ui::App::update, ui::App::view)
        .title(|_: &ui::App, _| "open-clipboard".to_string())
        .subscription(ui::App::subscription)
        .theme(ui::App::theme)
        .style(ui::App::style)
        .antialiasing(true)
        .run();
    if let Err(e) = result {
        eprintln!("open-clipboard: {e}");
    }
}

/// Desktop integration: .desktop file (needed by the Wayland portals) and autostart.
mod integration {
    #[cfg(target_os = "linux")]
    fn exe() -> String {
        // Inside an AppImage, $APPIMAGE is the stable path; current_exe is a temp mount.
        std::env::var("APPIMAGE")
            .ok()
            .or_else(|| std::env::current_exe().ok().map(|p| p.display().to_string()))
            .unwrap_or_else(|| "open-clipboard".into())
    }

    #[cfg(target_os = "linux")]
    fn desktop_exec_escape(path: &str) -> String {
        let mut out = String::with_capacity(path.len());
        for ch in path.chars() {
            if matches!(ch, '\n' | '\r' | '\0') {
                continue;
            }
            if matches!(ch, '"' | '\\' | '$' | '`') {
                out.push('\\');
            }
            out.push(ch);
        }
        out
    }

    #[cfg(target_os = "linux")]
    fn desktop_entry(autostart: bool) -> String {
        format!(
            "[Desktop Entry]\nType=Application\nName=open-clipboard\nComment=Clipboard history and emoji panel\nExec=\"{}\"\nIcon=edit-paste\nTerminal=false\nCategories=Utility;\n{}",
            desktop_exec_escape(&exe()),
            if autostart { "X-GNOME-Autostart-enabled=true\n" } else { "NoDisplay=false\n" }
        )
    }

    #[cfg(target_os = "linux")]
    pub fn install() {
        if let Some(dir) = dirs::data_dir().map(|d| d.join("applications")) {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join(format!("{}.desktop", crate::portal::APP_ID)), desktop_entry(false));
        }
        // Keep the autostart entry pointing at the current AppImage location.
        if let Some(p) = autostart_path().filter(|p| p.exists()) {
            let _ = std::fs::write(p, desktop_entry(true));
        }
        kwin_remember_position();
    }

    /// Wayland apps can't place their own windows. On KDE a window rule makes KWin
    /// reopen the panel where the user last moved it.
    #[cfg(target_os = "linux")]
    fn kwin_remember_position() {
        if !std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.contains("KDE")) {
            return;
        }
        let Some(path) = dirs::config_dir().map(|d| d.join("kwinrulesrc")) else { return };
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        let Some(new) = add_kwin_rule(&old) else { return };
        let tmp = path.with_extension("open-clipboard.tmp");
        if std::fs::write(&tmp, new).is_ok() && std::fs::rename(&tmp, &path).is_ok() {
            let _ = std::process::Command::new("dbus-send")
                .args(["--session", "--type=method_call", "--dest=org.kde.KWin", "/KWin", "org.kde.KWin.reconfigure"])
                .status();
        }
    }

    /// Adds our KWin window rules (remember main panel position, center welcome dialog) to a kwinrulesrc;
    /// None if all rules are already present.
    #[cfg(target_os = "linux")]
    pub(crate) fn add_kwin_rule(old: &str) -> Option<String> {
        let app_id = crate::portal::APP_ID;
        let desired = [
            (
                "open-clipboard-position",
                format!(
                    "[open-clipboard-position]\nDescription=open-clipboard panel position\nwmclass={app_id}\nwmclassmatch=1\nposition=0,0\npositionrule=4\n"
                ),
            ),
            (
                "open-clipboard-welcome",
                format!(
                    "[open-clipboard-welcome]\nDescription=open-clipboard welcome dialog\nwmclass={app_id}.welcome\nwmclassmatch=1\nplacement=5\nplacementrule=2\n"
                ),
            ),
        ];
        let missing: Vec<_> = desired.iter().filter(|(id, _)| !old.contains(&format!("[{id}]"))).collect();
        if missing.is_empty() {
            return None;
        }
        let mut rules: Vec<String> = Vec::new();
        let mut out = String::new();
        let mut in_general = false;
        for line in old.lines() {
            if line.starts_with('[') {
                in_general = line == "[General]";
            }
            if in_general {
                if let Some(r) = line.strip_prefix("rules=") {
                    rules = r.split(',').filter(|r| !r.is_empty()).map(String::from).collect();
                }
                if line.starts_with("rules=") || line.starts_with("count=") || line == "[General]" {
                    continue;
                }
            }
            out.push_str(line);
            out.push('\n');
        }
        let mut added = String::new();
        for (id, section) in missing {
            if !rules.iter().any(|r| r == id) {
                rules.push((*id).into());
            }
            if !added.is_empty() {
                added.push('\n');
            }
            added.push_str(section);
        }
        Some(format!(
            "[General]\ncount={}\nrules={}\n\n{}{}{}",
            rules.len(),
            rules.join(","),
            out.trim_start(),
            if out.trim().is_empty() { "" } else { "\n" },
            added
        ))
    }

    #[cfg(target_os = "linux")]
    fn autostart_path() -> Option<std::path::PathBuf> {
        dirs::config_dir().map(|d| d.join("autostart").join(format!("{}.desktop", crate::portal::APP_ID)))
    }

    #[cfg(target_os = "linux")]
    pub fn autostart(on: bool) -> Result<(), String> {
        let p = autostart_path().ok_or("no config directory")?;
        if on {
            std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
            std::fs::write(&p, desktop_entry(true)).map_err(|e| e.to_string())
        } else {
            std::fs::remove_file(&p).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }).map_err(|e| e.to_string())
        }
    }

    #[cfg(windows)]
    pub fn install() {}

    #[cfg(windows)]
    pub fn autostart(on: bool) -> Result<(), String> {
        use windows_sys::Win32::System::Registry::*;
        let key: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Run\0".encode_utf16().collect();
        let name: Vec<u16> = "open-clipboard\0".encode_utf16().collect();
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let val: Vec<u16> = format!("\"{}\"\0", exe.display()).encode_utf16().collect();
        unsafe {
            let mut h = std::ptr::null_mut();
            if RegOpenKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, KEY_SET_VALUE, &mut h) != 0 {
                return Err("registry not writable".into());
            }
            let r = if on {
                RegSetValueExW(h, name.as_ptr(), 0, REG_SZ, val.as_ptr() as *const u8, (val.len() * 2) as u32)
            } else {
                RegDeleteValueW(h, name.as_ptr())
            };
            RegCloseKey(h);
            if r == 0 || !on { Ok(()) } else { Err(format!("error {r}")) }
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn kwin_rule_is_added_once() {
        let old = "[General]\ncount=1\nrules=abc\n\n[abc]\nwmclass=foo\n";
        let new = super::integration::add_kwin_rule(old).unwrap();
        assert!(new.starts_with("[General]\ncount=3\nrules=abc,open-clipboard-position,open-clipboard-welcome\n"));
        assert!(new.contains("[abc]\nwmclass=foo\n") && new.contains("positionrule=4") && new.contains("placement=5\nplacementrule=2"));
        assert!(super::integration::add_kwin_rule(&new).is_none());
        let fresh = super::integration::add_kwin_rule("").unwrap();
        assert!(fresh.starts_with("[General]\ncount=2\nrules=open-clipboard-position,open-clipboard-welcome\n\n[open-clipboard-position]"));
    }
}
