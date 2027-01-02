#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! open-clipboard: clipboard history (Win+V) and emoji panel (Win+.) for Windows and Linux.
#[cfg(windows)]
mod caret;
mod catalog;
mod clip;
mod config;
mod debug;
mod events;
mod gifs;
mod history;
mod hotkey;
mod i18n;
mod ipc;
mod paste;
mod placement;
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
  open-clipboard debug on|off      write a debug log (path is printed)
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        debug::attach_console();
    }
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
        Some("debug") => {
            let on = match args.get(1).map(String::as_str) {
                Some("on") => true,
                Some("off") => false,
                _ => return eprintln!("Usage: open-clipboard debug on|off"),
            };
            return match debug::set(on) {
                Ok(()) => {
                    // A running instance switches right away; otherwise it applies at the next start.
                    ipc::send(if on { "debug-on" } else { "debug-off" });
                    if on {
                        println!("Debug log enabled: {}", debug::log_path().display());
                    } else {
                        println!("Debug log disabled");
                    }
                }
                Err(e) => eprintln!("Debug: {e}"),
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
    debug::init();
    let (cfg, first_run) = config::Config::load();
    i18n::set(&cfg.language);
    gifs::set_rates(&cfg.gif_rates);
    events::init();
    if let Err(e) = ipc::serve() {
        eprintln!("open-clipboard: IPC unavailable: {e}");
    }
    integration::install(&cfg);
    catalog::preload();
    clip::start(cfg.restore_empty_clipboard);
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        paste::uinput::init();
        portal::init_remote_desktop(!clip::wayland_active(), cfg.restore_empty_clipboard);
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
pub(crate) mod integration {
    #[cfg(target_os = "linux")]
    fn exe() -> String {
        // Inside an AppImage, $APPIMAGE is the stable path; current_exe is a temp mount.
        std::env::var("APPIMAGE")
            .ok()
            .or_else(|| std::env::current_exe().ok().map(|p| p.display().to_string()))
            .unwrap_or_else(|| "open-clipboard".into())
    }

    /// Quotes a path for `Exec=` per the Desktop Entry spec: inside the quotes `"`, `` ` ``, `$`
    /// and `\` get a backslash, then the value's own string escaping doubles every backslash,
    /// and `%` (field codes) becomes `%%`. Control characters are dropped.
    #[cfg(target_os = "linux")]
    fn desktop_exec_escape(path: &str) -> String {
        let mut out = String::with_capacity(path.len() + 2);
        out.push('"');
        for ch in path.chars().filter(|c| !c.is_control()) {
            match ch {
                '"' | '`' | '$' => {
                    out.push_str("\\\\");
                    out.push(ch);
                }
                '\\' => out.push_str("\\\\\\\\"),
                '%' => out.push_str("%%"),
                _ => out.push(ch),
            }
        }
        out.push('"');
        out
    }

    #[cfg(target_os = "linux")]
    fn desktop_entry(autostart: bool) -> String {
        format!(
            "[Desktop Entry]\nType=Application\nName=open-clipboard\nComment=Clipboard history and emoji panel\nExec={}\nIcon=edit-paste\nTerminal=false\nCategories=Utility;\n{}",
            desktop_exec_escape(&exe()),
            if autostart { "X-GNOME-Autostart-enabled=true\n" } else { "NoDisplay=false\n" }
        )
    }

    /// The desktop entry with its `Exec=` replaced.
    #[cfg(target_os = "linux")]
    fn with_exec(entry: &str, exec: &str) -> String {
        entry.lines().map(|l| if l.starts_with("Exec=") { format!("Exec={exec}\n") } else { format!("{l}\n") }).collect()
    }

    /// Whether the desktop's settings left the autostart entry switched on.
    #[cfg(target_os = "linux")]
    fn entry_enabled(entry: &str) -> bool {
        !entry.lines().any(|l| matches!(l.replace(' ', "").as_str(), "Hidden=true" | "X-GNOME-Autostart-enabled=false"))
    }

    #[cfg(target_os = "linux")]
    pub fn install(cfg: &crate::config::Config) {
        if let Some(dir) = dirs::data_dir().map(|d| d.join("applications")) {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join(format!("{}.desktop", crate::portal::APP_ID)), desktop_entry(false));
        }
        // Keep the autostart entry pointing at the current AppImage location, and the rest as the
        // desktop's own settings may have changed it (switched off, delayed).
        if let Some(p) = autostart_path()
            && let Ok(old) = std::fs::read_to_string(&p)
        {
            let new = with_exec(&old, &desktop_exec_escape(&exe()));
            if new != old {
                let _ = std::fs::write(p, new);
            }
        }
        sync_kwin_position(cfg.window_position, (cfg.width, cfg.height), None);
    }

    #[cfg(target_os = "linux")]
    static KWIN_RULES_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Read-modify-write of `~/.config/kwinrulesrc` under KConfig's own lock file, so a
    /// concurrent save by KWin or System Settings is not lost. A symlinked file (dotfile
    /// managers) is written through to its target. Returns whether the file was changed, or
    /// `None` if it could not be updated.
    #[cfg(target_os = "linux")]
    fn update_kwin_rules(max_wait: std::time::Duration, update: impl FnOnce(&str) -> Option<String>) -> Option<bool> {
        let path = dirs::config_dir()?.join("kwinrulesrc");
        let _guard = KWIN_RULES_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let Some(_lock) = KconfigLock::acquire(&path, max_wait) else {
            if crate::debug::on() {
                eprintln!("[kwin] kwinrulesrc is locked by another program, not changed");
            }
            return None;
        };
        let target = std::fs::canonicalize(&path).unwrap_or(path);
        let old = std::fs::read_to_string(&target).unwrap_or_default();
        let Some(new) = update(&old) else { return Some(false) };
        match crate::config::write_atomic(&target, new.as_bytes(), false) {
            Ok(()) => Some(true),
            Err(e) => {
                eprintln!("open-clipboard: cannot write {}: {e}", target.display());
                None
            }
        }
    }

    /// The `<file>.lock` that KConfig (QLockFile) takes while it saves a config file.
    #[cfg(target_os = "linux")]
    struct KconfigLock(std::path::PathBuf);

    #[cfg(target_os = "linux")]
    impl KconfigLock {
        /// KConfig holds its lock for milliseconds; an older one was left by a crashed program.
        const STALE: std::time::Duration = std::time::Duration::from_secs(10);

        fn acquire(file: &std::path::Path, max_wait: std::time::Duration) -> Option<Self> {
            use std::io::Write;
            let mut lock = file.as_os_str().to_owned();
            lock.push(".lock");
            let lock = std::path::PathBuf::from(lock);
            let deadline = std::time::Instant::now() + max_wait;
            loop {
                match std::fs::OpenOptions::new().write(true).create_new(true).open(&lock) {
                    Ok(mut f) => {
                        // QLockFile format: pid, app name, host name (lets KConfig detect a stale lock).
                        let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
                        let _ = write!(f, "{}\nopen-clipboard\n{}\n", std::process::id(), host.trim());
                        return Some(Self(lock));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        let age = std::fs::metadata(&lock).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
                        if age.is_some_and(|a| a > Self::STALE) {
                            let _ = std::fs::remove_file(&lock);
                            continue;
                        }
                        if std::time::Instant::now() >= deadline {
                            return None;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => return None,
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    impl Drop for KconfigLock {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    /// Wayland apps can't place their own windows. On KDE a KWin window rule implements
    /// Focus (kwin-focus.js, default), Mouse (under mouse), Centered, Tray (bottom-right), and Last (remembered).
    #[cfg(target_os = "linux")]
    pub fn sync_kwin_position(mode: crate::config::WindowPosition, win_size: (f32, f32), fallback_screen: Option<(f32, f32)>) {
        if !std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.contains("KDE")) {
            return;
        }
        let tray_xy = if mode == crate::config::WindowPosition::Tray {
            let area = crate::placement::kde_primary_work_area().or_else(|| {
                fallback_screen.map(|(w, h)| crate::placement::WorkArea {
                    x: 0,
                    y: 0,
                    width: w.round().max(1.0) as u32,
                    height: (h - 48.0).round().max(1.0) as u32,
                })
            });
            area.map(|a| {
                let size = (win_size.0.round().max(1.0) as u32, win_size.1.round().max(1.0) as u32);
                crate::placement::place_panel(crate::config::WindowPosition::Tray, None, a, size, crate::placement::TrayCorner::BottomRight, 12)
            })
        } else {
            None
        };
        if update_kwin_rules(std::time::Duration::from_secs(1), |old| sync_kwin_rules(old, mode, tray_xy)) == Some(true) {
            let _ = std::process::Command::new("dbus-send")
                .args(["--session", "--type=method_call", "--dest=org.kde.KWin", "/KWin", "org.kde.KWin.reconfigure"])
                .status();
            *LAST_RECONFIGURE.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
        }
        sync_kwin_script(mode == crate::config::WindowPosition::Focus);
    }

    /// Loads or unloads the KWin script that moves the opening panel to the focused window.
    /// It lives in KWin until KWin exits, so it is loaded again on every start of the app.
    #[cfg(target_os = "linux")]
    fn sync_kwin_script(on: bool) {
        const NAME: &str = "string:open-clipboard-focus";
        static LOADED: std::sync::Mutex<Option<bool>> = std::sync::Mutex::new(None);
        let mut loaded = LOADED.lock().unwrap_or_else(|e| e.into_inner());
        if loaded.replace(on) == Some(on) {
            return;
        }
        let call = |method: &str, args: &[&str]| {
            let out = std::process::Command::new("dbus-send")
                .args(["--session", "--print-reply", "--reply-timeout=1000", "--dest=org.kde.KWin", "/Scripting"])
                .arg(format!("org.kde.kwin.Scripting.{method}"))
                .args(args)
                .output();
            if crate::debug::on() {
                eprintln!("[kwin] {method}: {out:?}");
            }
        };
        call("unloadScript", &[NAME]);
        if on {
            let path = crate::config::data_dir().join("kwin-focus.js");
            let js = include_str!("kwin-focus.js").replace("@APP_ID@", crate::portal::APP_ID);
            if let Err(e) = crate::config::write_atomic(&path, js.as_bytes(), true) {
                return eprintln!("open-clipboard: cannot write {}: {e}", path.display());
            }
            call("loadScript", &[&format!("string:{}", path.display()), NAME]);
            call("start", &[]);
        }
    }

    /// Parsed `~/.config/kwinrulesrc` supporting both Plasma <= 6.4 (`count=` + `rules=`)
    /// and Plasma 6.5+ (`Order=`), preserving every unrelated rule and section.
    #[cfg(target_os = "linux")]
    struct KwinRulesDoc {
        uses_order: bool,
        order: Vec<String>,
        general_extra: Vec<String>,
        sections: Vec<(String, Vec<String>)>,
    }

    #[cfg(target_os = "linux")]
    impl KwinRulesDoc {
        fn parse(raw: &str) -> Self {
            let mut uses_order = false;
            let mut order: Vec<String> = Vec::new();
            let mut general_extra: Vec<String> = Vec::new();
            let mut sections: Vec<(String, Vec<String>)> = Vec::new();
            let mut cur_name: Option<String> = None;
            let mut cur_lines: Vec<String> = Vec::new();

            let flush = |name: Option<String>,
                         lines: &mut Vec<String>,
                         uses_order: &mut bool,
                         order: &mut Vec<String>,
                         general_extra: &mut Vec<String>,
                         sections: &mut Vec<(String, Vec<String>)>| {
                let Some(name) = name else {
                    lines.clear();
                    return;
                };
                while lines.last().is_some_and(|l| l.is_empty()) {
                    lines.pop();
                }
                if name == "General" {
                    for line in lines.iter() {
                        if let Some(r) = line.strip_prefix("Order=") {
                            *uses_order = true;
                            *order = r.split(',').filter(|r| !r.is_empty()).map(String::from).collect();
                        } else if let Some(r) = line.strip_prefix("rules=") {
                            if !*uses_order {
                                *order = r.split(',').filter(|r| !r.is_empty()).map(String::from).collect();
                            }
                        } else if !line.starts_with("count=") && !line.is_empty() {
                            general_extra.push(line.clone());
                        }
                    }
                } else {
                    sections.push((name, std::mem::take(lines)));
                }
                lines.clear();
            };

            for line in raw.lines() {
                if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                    flush(cur_name.take(), &mut cur_lines, &mut uses_order, &mut order, &mut general_extra, &mut sections);
                    cur_name = Some(name.to_string());
                } else {
                    cur_lines.push(line.to_string());
                }
            }
            flush(cur_name.take(), &mut cur_lines, &mut uses_order, &mut order, &mut general_extra, &mut sections);

            // Keep every existing rule group listed in `order` so KWin never purges stray groups.
            for (name, _) in &sections {
                if !name.starts_with('$') && !order.iter().any(|r| r == name) {
                    order.push(name.clone());
                }
            }
            Self { uses_order, order, general_extra, sections }
        }

        fn section(&self, id: &str) -> Option<&[String]> {
            self.sections.iter().find(|(n, _)| n == id).map(|(_, l)| l.as_slice())
        }

        fn val<'a>(lines: &'a [String], key: &str) -> Option<&'a str> {
            lines.iter().find_map(|l| l.strip_prefix(key).and_then(|s| s.strip_prefix('=')))
        }

        fn in_order(&self, id: &str) -> bool {
            self.order.iter().any(|r| r == id)
        }

        fn set_section(&mut self, id: &str, body: Vec<String>) {
            if !self.in_order(id) {
                self.order.push(id.into());
            }
            if let Some((_, existing)) = self.sections.iter_mut().find(|(n, _)| n == id) {
                *existing = body;
            } else {
                self.sections.push((id.into(), body));
            }
        }

        fn render(&self) -> String {
            let mut out = String::from("[General]\n");
            if self.uses_order {
                out.push_str(&format!("Order={}\n", self.order.join(",")));
            } else {
                out.push_str(&format!("count={}\nrules={}\n", self.order.len(), self.order.join(",")));
            }
            for line in &self.general_extra {
                out.push_str(line);
                out.push('\n');
            }
            for (name, lines) in &self.sections {
                out.push_str(&format!("\n[{name}]\n"));
                for line in lines {
                    out.push_str(line);
                    out.push('\n');
                }
            }
            out
        }
    }

    /// Ensures our KWin rules (`open-clipboard-position`, `open-clipboard-welcome`) match `mode`.
    /// Returns `None` if `kwinrulesrc` already matches, preserving all unrelated rules and any
    /// remembered `position=` written by KWin.
    #[cfg(target_os = "linux")]
    pub(crate) fn sync_kwin_rules(old: &str, mode: crate::config::WindowPosition, tray_xy: Option<(i32, i32)>) -> Option<String> {
        use crate::config::WindowPosition;
        const POS_ID: &str = "open-clipboard-position";
        const WELCOME_ID: &str = "open-clipboard-welcome";

        let mut doc = KwinRulesDoc::parse(old);
        let existing_pos = doc.section(POS_ID);
        let existing_pos_rule = existing_pos.and_then(|l| KwinRulesDoc::val(l, "positionrule")).map(String::from);
        let existing_pos_xy = existing_pos
            .and_then(|l| KwinRulesDoc::val(l, "position"))
            .filter(|xy| *xy != "99999,99999")
            .map(String::from);

        let pos_matches = existing_pos.is_some_and(|l| match mode {
            WindowPosition::Centered => {
                KwinRulesDoc::val(l, "placement") == Some("5")
                    && KwinRulesDoc::val(l, "placementrule") == Some("2")
                    && KwinRulesDoc::val(l, "positionrule").is_none()
            }
            // Focus: under the mouse is where the panel opens if KWin does not run our script.
            WindowPosition::Focus | WindowPosition::Mouse => {
                KwinRulesDoc::val(l, "placement") == Some("7")
                    && KwinRulesDoc::val(l, "placementrule") == Some("2")
                    && KwinRulesDoc::val(l, "positionrule").is_none()
            }
            WindowPosition::Tray => {
                KwinRulesDoc::val(l, "positionrule") == Some("3")
                    && KwinRulesDoc::val(l, "placementrule").is_none()
                    && match tray_xy {
                        Some((x, y)) => existing_pos_xy.as_deref() == Some(format!("{x},{y}").as_str()),
                        None => existing_pos_xy.is_some(),
                    }
            }
            WindowPosition::Last => {
                KwinRulesDoc::val(l, "positionrule") == Some("4")
                    && KwinRulesDoc::val(l, "placementrule").is_none()
                    && existing_pos_xy.is_some()
            }
        });

        let has_welcome = doc.section(WELCOME_ID).is_some() && doc.in_order(WELCOME_ID);
        if pos_matches && has_welcome && doc.in_order(POS_ID) {
            return None;
        }

        let app_id = crate::portal::APP_ID;
        let mut pos_body = vec!["Description=open-clipboard panel position".into()];
        match mode {
            WindowPosition::Centered => {
                pos_body.push("placement=5".into());
                pos_body.push("placementrule=2".into());
            }
            WindowPosition::Focus | WindowPosition::Mouse => {
                pos_body.push("placement=7".into());
                pos_body.push("placementrule=2".into());
            }
            WindowPosition::Tray => {
                let xy = tray_xy
                    .map(|(x, y)| format!("{x},{y}"))
                    .or_else(|| (existing_pos_rule.as_deref() == Some("3")).then_some(existing_pos_xy).flatten())?;
                pos_body.push(format!("position={xy}"));
                pos_body.push("positionrule=3".into());
            }
            WindowPosition::Last => {
                let xy = (existing_pos_rule.as_deref() == Some("4"))
                    .then_some(existing_pos_xy)
                    .flatten()
                    .unwrap_or_else(|| "0,0".into());
                pos_body.push(format!("position={xy}"));
                pos_body.push("positionrule=4".into());
            }
        }
        pos_body.push(format!("wmclass={app_id}"));
        pos_body.push("wmclassmatch=1".into());
        doc.set_section(POS_ID, pos_body);

        if !has_welcome {
            doc.set_section(
                WELCOME_ID,
                vec![
                    "Description=open-clipboard welcome dialog".into(),
                    "placement=5".into(),
                    "placementrule=2".into(),
                    format!("wmclass={app_id}.welcome"),
                    "wmclassmatch=1".into(),
                ],
            );
        }
        Some(doc.render())
    }

    /// Updates `[open-clipboard-reopen]` in `kwinrulesrc` so an auto-reopened panel opens at the
    /// exact `(x, y)` it just closed from, without touching `[open-clipboard-position]` or other rules.
    #[cfg(target_os = "linux")]
    pub(crate) fn sync_kwin_reopen_rule(old: &str, xy: (i32, i32)) -> Option<String> {
        const REOPEN_ID: &str = "open-clipboard-reopen";
        let mut doc = KwinRulesDoc::parse(old);
        let want_pos = format!("{},{}", xy.0, xy.1);
        let matches = doc.section(REOPEN_ID).is_some_and(|l| {
            KwinRulesDoc::val(l, "position") == Some(want_pos.as_str())
                && KwinRulesDoc::val(l, "positionrule") == Some("3")
                && KwinRulesDoc::val(l, "placementrule").is_none()
        });
        if matches && doc.in_order(REOPEN_ID) {
            return None;
        }
        let app_id = crate::portal::APP_ID;
        doc.set_section(
            REOPEN_ID,
            vec![
                "Description=open-clipboard reopen position".into(),
                format!("position={want_pos}"),
                "positionrule=3".into(),
                format!("wmclass={app_id}.reopen"),
                "wmclassmatch=1".into(),
            ],
        );
        Some(doc.render())
    }

    /// Result of capturing the open window's KWin geometry before closing for auto-reopen.
    #[cfg(target_os = "linux")]
    #[derive(Clone, Copy, Debug)]
    pub struct KwinReopen {
        pub use_reopen_id: bool,
        /// Timestamp of the last `KWin.reconfigure` call (KWin reloads rules after a 200 ms timer
        /// in `Workspace::reconfigure()`).
        pub reconfigured_at: Option<std::time::Instant>,
    }

    #[cfg(target_os = "linux")]
    static LAST_RECONFIGURE: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

    // KWin's `dbusutils_p.h` marshals `int categoryRelevance` as `i32` (`a(sssida{sv})`) even though
    // `org.kde.krunner1.xml` declares `u` (`a(sssuda{sv})`). Accept both across Plasma versions.
    #[cfg(target_os = "linux")]
    type RunnerMatchI = (String, String, String, i32, f64, std::collections::HashMap<String, zbus::OwnedVariant>);
    #[cfg(target_os = "linux")]
    type RunnerMatchU = (String, String, String, u32, f64, std::collections::HashMap<String, zbus::OwnedVariant>);

    /// On KDE Plasma Wayland, captures our currently open panel's exact `(x, y)` via KWin D-Bus
    /// (filtering strictly to our own app_id / pid) and updates `[open-clipboard-reopen]` so
    /// "Reopen panel after inserting" returns to the exact same position.
    #[cfg(target_os = "linux")]
    pub async fn prepare_kwin_reopen() -> KwinReopen {
        let none = KwinReopen { use_reopen_id: false, reconfigured_at: None };
        if std::env::var_os("WAYLAND_DISPLAY").is_none()
            || !std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.contains("KDE"))
        {
            return none;
        }
        let debug = crate::debug::on();
        let fut = async {
            use std::collections::HashMap;
            use zbus::OwnedVariant;

            let conn = match zbus::Connection::session().await {
                Ok(c) => c,
                Err(e) => {
                    if debug {
                        eprintln!("[kwin-reopen] session bus: {e}");
                    }
                    return none;
                }
            };
            let msg = match conn
                .call_method(Some("org.kde.KWin"), "/WindowsRunner", Some("org.kde.krunner1"), "Match", &("open-clipboard",))
                .await
            {
                Ok(m) => m,
                Err(e) => {
                    if debug {
                        eprintln!("[kwin-reopen] WindowsRunner.Match: {e}");
                    }
                    return none;
                }
            };
            let pairs: Vec<(String, String)> = if let Ok(rows) = msg.body().deserialize::<Vec<RunnerMatchI>>() {
                rows.into_iter().map(|(k, c, ..)| (k, c)).collect()
            } else if let Ok(rows) = msg.body().deserialize::<Vec<RunnerMatchU>>() {
                rows.into_iter().map(|(k, c, ..)| (k, c)).collect()
            } else {
                if debug {
                    eprintln!("[kwin-reopen] deserialize Match failed (sig {:?})", msg.header().signature());
                }
                return none;
            };
            let my_pid = std::process::id();
            let app_id = crate::portal::APP_ID;
            let reopen_id = format!("{app_id}.reopen");
            let mut found = None;
            for (key, caption) in pairs {
                if !caption.starts_with("open-clipboard") {
                    continue;
                }
                let Some(uuid) = key.strip_prefix("0_") else { continue };
                let Ok(reply) = conn.call_method(Some("org.kde.KWin"), "/KWin", Some("org.kde.KWin"), "getWindowInfo", &(uuid,)).await else {
                    continue;
                };
                let Ok(info): Result<HashMap<String, OwnedVariant>, _> = reply.body().deserialize() else {
                    continue;
                };
                // Plasma <= 6.3 omits `pid` from getWindowInfo; verify resourceClass always and pid when present.
                let class_ok = info
                    .get("resourceClass")
                    .and_then(|v| String::try_from(v.try_clone().ok()?).ok())
                    .is_some_and(|c| c.eq_ignore_ascii_case(app_id) || c.eq_ignore_ascii_case(&reopen_id));
                let pid_ok = match info.get("pid") {
                    Some(v) => {
                        i32::try_from(v).ok().and_then(|p| u32::try_from(p).ok()) == Some(my_pid)
                            || u32::try_from(v).ok() == Some(my_pid)
                    }
                    None => true,
                };
                if !class_ok || !pid_ok {
                    continue;
                }
                let coord = |k: &str| -> Option<i32> {
                    let v = info.get(k)?;
                    if let Ok(f) = f64::try_from(v) {
                        return f.is_finite().then_some(f.round() as i32);
                    }
                    if let Ok(i) = i32::try_from(v) {
                        return Some(i);
                    }
                    i64::try_from(v).ok().and_then(|i| i32::try_from(i).ok())
                };
                if let (Some(x), Some(y)) = (coord("x"), coord("y")) {
                    found = Some((x, y));
                    break;
                }
            }
            let Some(xy) = found else {
                if debug {
                    eprintln!("[kwin-reopen] window not found for {app_id} (pid {my_pid})");
                }
                return none;
            };
            // Short wait: this runs inside the 250 ms budget below.
            let Some(wrote) = update_kwin_rules(std::time::Duration::from_millis(100), |old| sync_kwin_reopen_rule(old, xy)) else {
                return none;
            };
            if wrote {
                let _ = conn.call_method(Some("org.kde.KWin"), "/KWin", Some("org.kde.KWin"), "reconfigure", &()).await;
                *LAST_RECONFIGURE.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
            }
            let reconfigured_at = *LAST_RECONFIGURE.lock().unwrap_or_else(|e| e.into_inner());
            if debug {
                eprintln!("[kwin-reopen] captured {xy:?}, since_reconf={:?}", reconfigured_at.map(|t| t.elapsed()));
            }
            KwinReopen { use_reopen_id: true, reconfigured_at }
        };
        tokio::time::timeout(std::time::Duration::from_millis(250), fut).await.unwrap_or(none)
    }

    #[cfg(target_os = "linux")]
    fn autostart_path() -> Option<std::path::PathBuf> {
        dirs::config_dir().map(|d| d.join("autostart").join(format!("{}.desktop", crate::portal::APP_ID)))
    }

    #[cfg(target_os = "linux")]
    pub fn autostart_enabled() -> bool {
        autostart_path().and_then(|p| std::fs::read_to_string(p).ok()).is_some_and(|e| entry_enabled(&e))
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
    pub fn install(_cfg: &crate::config::Config) {
        // Keep the autostart entry pointing at the current .exe location.
        if autostart_enabled() {
            let _ = autostart(true);
        }
    }

    #[cfg(windows)]
    pub fn sync_kwin_position(_mode: crate::config::WindowPosition, _win_size: (f32, f32), _fallback_screen: Option<(f32, f32)>) {}

    #[cfg(windows)]
    pub fn autostart_enabled() -> bool {
        use windows_sys::Win32::System::Registry::*;
        let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (key, name) = (w(r"Software\Microsoft\Windows\CurrentVersion\Run"), w("open-clipboard"));
        unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) == 0 }
    }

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

    #[cfg(all(test, target_os = "linux"))]
    #[test]
    fn autostart_switched_off_by_the_desktop_stays_off() {
        let on = desktop_entry(true);
        assert!(entry_enabled(&on));
        for off in [on.replace("enabled=true", "enabled=false"), format!("{on}Hidden=true\n")] {
            let moved = with_exec(&off, "\"/new/app\"");
            assert!(!entry_enabled(&moved));
            assert!(moved.contains("\nExec=\"/new/app\"\n") && !moved.contains(&desktop_exec_escape(&exe())), "{moved}");
        }
    }

    #[cfg(all(test, target_os = "linux"))]
    #[test]
    fn desktop_exec_escape_follows_spec() {
        assert_eq!(desktop_exec_escape("/opt/a b/app"), r#""/opt/a b/app""#);
        // Quoting escape plus string escape: `$` -> `\$` -> `\\$` on disk.
        assert_eq!(desktop_exec_escape("/x/$y\"z`w\\v"), r#""/x/\\$y\\"z\\`w\\\\v""#);
        assert_eq!(desktop_exec_escape("/x/100%/a\nb"), r#""/x/100%%/ab""#);
    }

    #[cfg(all(test, target_os = "linux"))]
    #[test]
    fn kconfig_lock_waits_and_clears_stale_lock() {
        use std::time::Duration;
        let dir = std::env::temp_dir().join(format!("oc-kwinlock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("kwinrulesrc");
        let lock = dir.join("kwinrulesrc.lock");
        let held = KconfigLock::acquire(&file, Duration::ZERO).unwrap();
        assert!(std::fs::read_to_string(&lock).unwrap().starts_with(&format!("{}\nopen-clipboard\n", std::process::id())));
        assert!(KconfigLock::acquire(&file, Duration::from_millis(30)).is_none());
        drop(held);
        assert!(!lock.exists());
        // A lock left behind by a crashed program is taken over.
        let f = std::fs::File::create(&lock).unwrap();
        f.set_modified(std::time::SystemTime::now() - Duration::from_secs(60)).unwrap();
        drop(f);
        assert!(KconfigLock::acquire(&file, Duration::ZERO).is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn runner_match_signatures() -> (String, String) {
        use zbus::zvariant::Type;
        (<Vec<RunnerMatchI> as Type>::SIGNATURE.to_string(), <Vec<RunnerMatchU> as Type>::SIGNATURE.to_string())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::config::WindowPosition;
    use super::integration::{runner_match_signatures, sync_kwin_reopen_rule, sync_kwin_rules};

    #[test]
    fn kwin_runner_match_signatures_cover_cpp_and_xml() {
        assert_eq!(runner_match_signatures(), ("a(sssida{sv})".into(), "a(sssuda{sv})".into()));
    }

    #[test]
    fn kwin_rules_sync_all_modes_and_preserve_unrelated_rules() {
        let old = "[General]\ncount=1\nrules=abc\n\n[abc]\nwmclass=foo\n";
        // Mouse (default): Force Under Mouse (placement=7, placementrule=2)
        let mouse = sync_kwin_rules(old, WindowPosition::Mouse, None).unwrap();
        assert!(mouse.starts_with("[General]\ncount=3\nrules=abc,open-clipboard-position,open-clipboard-welcome\n"));
        assert!(mouse.contains("[abc]\nwmclass=foo\n"));
        assert!(mouse.contains("[open-clipboard-position]\nDescription=open-clipboard panel position\nplacement=7\nplacementrule=2\n"));
        assert!(sync_kwin_rules(&mouse, WindowPosition::Mouse, None).is_none());

        // Centered: Force Centered (placement=5, placementrule=2)
        let centered = sync_kwin_rules(&mouse, WindowPosition::Centered, None).unwrap();
        assert!(centered.contains("placement=5\nplacementrule=2\n"));
        assert!(!centered.contains("positionrule="));
        assert!(sync_kwin_rules(&centered, WindowPosition::Centered, None).is_none());

        // Tray: Apply Initially (position=x,y, positionrule=3); skips if coordinates are unknown yet
        assert!(sync_kwin_rules(&centered, WindowPosition::Tray, None).is_none());
        let tray = sync_kwin_rules(&centered, WindowPosition::Tray, Some((1547, 620))).unwrap();
        assert!(tray.contains("position=1547,620\npositionrule=3\n"));
        assert!(sync_kwin_rules(&tray, WindowPosition::Tray, Some((1547, 620))).is_none());
        assert!(sync_kwin_rules(&tray, WindowPosition::Tray, None).is_none());

        // Last: Remember (positionrule=4), preserves KWin-saved position on subsequent syncs
        let last = sync_kwin_rules(&tray, WindowPosition::Last, None).unwrap();
        assert!(last.contains("position=0,0\npositionrule=4\n"));
        let kwin_saved = last.replace("position=0,0", "position=420,310");
        assert!(sync_kwin_rules(&kwin_saved, WindowPosition::Last, None).is_none());
        assert!(kwin_saved.contains("[abc]\nwmclass=foo\n"));

        // Reopen rule: tracks exact (x, y) on .reopen app_id without modifying main panel rule.
        let with_reopen = sync_kwin_reopen_rule(&mouse, (640, 320)).unwrap();
        assert!(with_reopen.starts_with("[General]\ncount=4\nrules=abc,open-clipboard-position,open-clipboard-welcome,open-clipboard-reopen\n"));
        assert!(with_reopen.contains("[open-clipboard-position]\nDescription=open-clipboard panel position\nplacement=7\nplacementrule=2\n"));
        assert!(with_reopen.contains("[open-clipboard-reopen]\nDescription=open-clipboard reopen position\nposition=640,320\npositionrule=3\nwmclass=io.github.open_clipboard.reopen\n"));
        assert!(sync_kwin_reopen_rule(&with_reopen, (640, 320)).is_none());
        let moved_reopen = sync_kwin_reopen_rule(&with_reopen, (800, 410)).unwrap();
        assert!(moved_reopen.contains("position=800,410\npositionrule=3\n"));
        // Updating the main position rule preserves [open-clipboard-reopen].
        let after_mode_switch = sync_kwin_rules(&moved_reopen, WindowPosition::Centered, None).unwrap();
        assert!(after_mode_switch.contains("[open-clipboard-reopen]\nDescription=open-clipboard reopen position\nposition=800,410\n"));
    }

    #[test]
    fn kwin_rules_preserve_plasma_65_order_format() {
        let plasma65 = "[General]\nOrder=abc,open-clipboard-position,open-clipboard-welcome\n\n[abc]\nwmclass=foo\n\n[open-clipboard-position]\nDescription=open-clipboard panel position\nplacement=7\nplacementrule=2\nwmclass=io.github.open_clipboard\nwmclassmatch=1\n\n[open-clipboard-welcome]\nDescription=open-clipboard welcome dialog\nplacement=5\nplacementrule=2\nwmclass=io.github.open_clipboard.welcome\nwmclassmatch=1\n";
        assert!(sync_kwin_rules(plasma65, WindowPosition::Mouse, None).is_none());
        // Updating reopen rule must keep Order= (never reset to count=/rules=) and keep all rules!
        let with_reopen = sync_kwin_reopen_rule(plasma65, (670, 197)).unwrap();
        assert!(with_reopen.starts_with("[General]\nOrder=abc,open-clipboard-position,open-clipboard-welcome,open-clipboard-reopen\n"));
        assert!(!with_reopen.contains("rules="));
        assert!(!with_reopen.contains("count="));
        assert!(with_reopen.contains("[open-clipboard-position]\nDescription=open-clipboard panel position\nplacement=7\nplacementrule=2\n"));
        assert!(with_reopen.contains("[open-clipboard-reopen]\nDescription=open-clipboard reopen position\nposition=670,197\npositionrule=3\n"));
    }
}
