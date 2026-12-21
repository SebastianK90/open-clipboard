//! Global shortcuts. Windows: low-level keyboard hook, so even Win+V / Win+. (owned by
//! Explorer) can be taken over. X11: global-hotkey. Wayland: xdg GlobalShortcuts portal.
use crate::config::Config;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Clipboard,
    Emoji,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Combo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub sup: bool,
    /// "V", "7", "Period", "Comma", "Space", "F5", ...
    pub key: String,
}

impl Combo {
    pub fn parse(s: &str) -> Option<Combo> {
        let mut c = Combo::default();
        for t in s.split('+').map(str::trim) {
            match t.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => c.ctrl = true,
                "alt" => c.alt = true,
                "shift" => c.shift = true,
                "super" | "win" | "meta" | "logo" => c.sup = true,
                "." => c.key = "Period".into(),
                "," => c.key = "Comma".into(),
                "" => return None,
                _ if !c.key.is_empty() => return None,
                k => {
                    if !k.is_ascii() {
                        return None;
                    }
                    let mut k = k.to_string();
                    k[..1].make_ascii_uppercase();
                    c.key = k;
                }
            }
        }
        (!c.key.is_empty()).then_some(c)
    }

    /// Whether this may be a global shortcut: without Ctrl, Alt or Win only function keys, as
    /// "V" or "Shift+V" would take that letter away from every app.
    pub fn is_global(&self) -> bool {
        self.ctrl || self.alt || self.sup || self.key.strip_prefix('F').is_some_and(|n| n.parse::<u8>().is_ok())
    }
}

impl std::fmt::Display for Combo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.sup {
            parts.push("Super");
        }
        parts.push(&self.key);
        f.write_str(&parts.join("+"))
    }
}

impl Combo {

    /// XDG shortcuts spec format, e.g. "LOGO+period".
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn to_xdg(&self) -> String {
        let mut s = String::new();
        for (on, m) in [(self.ctrl, "CTRL+"), (self.alt, "ALT+"), (self.shift, "SHIFT+"), (self.sup, "LOGO+")] {
            if on {
                s.push_str(m);
            }
        }
        s + &self.key.to_lowercase()
    }
}

/// Active bindings from the config (disabled panels get none).
pub fn bindings(cfg: &Config) -> Vec<(Combo, Panel)> {
    let mut v = Vec::new();
    if cfg.clipboard_enabled {
        v.extend(Combo::parse(&cfg.hotkey_clipboard).map(|c| (c, Panel::Clipboard)));
    }
    if cfg.emoji_enabled {
        v.extend(Combo::parse(&cfg.hotkey_emoji).map(|c| (c, Panel::Emoji)));
    }
    v
}

/// (Re-)registers the shortcuts. Call on the main thread.
pub fn apply(cfg: &Config) -> Result<(), String> {
    let b = bindings(cfg);
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        crate::portal::bind_shortcuts(b);
        return Ok(());
    }
    imp::apply(b)
}

#[cfg(windows)]
mod imp {
    use super::{Combo, Panel};
    use crate::events::{self, AppEvent};
    use std::sync::mpsc::{Sender, channel};
    use std::sync::{Mutex, OnceLock, RwLock};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    #[derive(Clone, Copy)]
    struct Vk {
        vk: u32,
        ctrl: bool,
        alt: bool,
        shift: bool,
        win: bool,
        panel: Panel,
    }

    const WM_REBIND: u32 = WM_APP + 1;

    struct RebindReq {
        bindings: Vec<Vk>,
        reply: Sender<Result<(), String>>,
    }

    static PENDING: Mutex<Option<RebindReq>> = Mutex::new(None);
    static WORKER_TID: OnceLock<u32> = OnceLock::new();
    /// Only populated for shortcuts that RegisterHotKey could not claim (e.g. Explorer's Win+V / Win+.).
    static HOOK_BINDINGS: RwLock<Vec<Vk>> = RwLock::new(Vec::new());
    /// Key of the last shortcut hit, until it is released.
    static LAST_HOOK_FIRE: Mutex<Option<(u32, Instant)>> = Mutex::new(None);

    /// Records a shortcut key-down; true if it is only the auto-repeat of a held key. Windows
    /// repeats after at most 1 s, so an older entry means that the key-up was missed.
    fn is_repeat(last: &mut Option<(u32, Instant)>, vk: u32, now: Instant) -> bool {
        let repeat = last.is_some_and(|(k, t)| k == vk && now.duration_since(t) < Duration::from_millis(1500));
        *last = Some((vk, now));
        repeat
    }

    #[cfg(test)]
    #[test]
    fn held_shortcut_fires_once() {
        let (mut last, t) = (None, Instant::now());
        assert!(!is_repeat(&mut last, 0x56, t));
        // First repeat after 500 ms (Windows default) or 1 s (slowest setting), then quickly.
        for ms in [500, 1500, 1530] {
            assert!(is_repeat(&mut last, 0x56, t + Duration::from_millis(ms)), "{ms}");
        }
        assert!(!is_repeat(&mut last, 0xBE, t + Duration::from_millis(1540)), "another key");
        assert!(!is_repeat(&mut last, 0xBE, t + Duration::from_millis(3100)), "key-up was missed");
    }

    fn vk(key: &str) -> Option<u32> {
        let b = key.as_bytes();
        if b.len() == 1 && (b[0].is_ascii_uppercase() || b[0].is_ascii_digit()) {
            return Some(b[0] as u32);
        }
        if let Some(n) = key.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=24).contains(n)) {
            return Some(0x6F + n);
        }
        Some(match key {
            "Period" => 0xBE,
            "Comma" => 0xBC,
            "Semicolon" => 0xBA,
            "Minus" => 0xBD,
            "Equal" => 0xBB,
            "Slash" => 0xBF,
            "Space" => 0x20,
            "Insert" => 0x2D,
            _ => return None,
        })
    }

    unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        unsafe {
            if code == HC_ACTION as i32 && (wparam == WM_KEYUP as usize || wparam == WM_SYSKEYUP as usize) {
                let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
                let mut last = LAST_HOOK_FIRE.lock().unwrap_or_else(|e| e.into_inner());
                if last.is_some_and(|(k, _)| k == kb.vkCode) {
                    *last = None;
                }
            }
            if code == HC_ACTION as i32 && (wparam == WM_KEYDOWN as usize || wparam == WM_SYSKEYDOWN as usize) {
                let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
                if kb.flags & LLKHF_INJECTED == 0 {
                    let down = |k: VIRTUAL_KEY| GetAsyncKeyState(k as i32) as u16 & 0x8000 != 0;
                    let (ctrl, alt, shift) = (down(VK_CONTROL), down(VK_MENU), down(VK_SHIFT));
                    let win = down(VK_LWIN) || down(VK_RWIN);
                    let hit = HOOK_BINDINGS
                        .read()
                        .unwrap_or_else(|e| e.into_inner())
                        .iter()
                        .find(|b| b.vk == kb.vkCode && b.ctrl == ctrl && b.alt == alt && b.shift == shift && b.win == win)
                        .map(|b| b.panel);
                    if let Some(panel) = hit {
                        let repeat = is_repeat(&mut LAST_HOOK_FIRE.lock().unwrap_or_else(|e| e.into_inner()), kb.vkCode, Instant::now());
                        if !repeat {
                            if win {
                                // A lone Win key-up would open the Start menu; a dummy key cancels that.
                                let mut inputs: [INPUT; 2] = std::mem::zeroed();
                                for (i, flags) in [0, KEYEVENTF_KEYUP].into_iter().enumerate() {
                                    inputs[i].r#type = INPUT_KEYBOARD;
                                    inputs[i].Anonymous.ki.wVk = 0xE8;
                                    inputs[i].Anonymous.ki.dwFlags = flags;
                                }
                                SendInput(2, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32);
                            }
                            events::send(AppEvent::Toggle(panel));
                        }
                        return 1;
                    }
                }
            }
            CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
        }
    }

    fn ensure_worker() -> u32 {
        *WORKER_TID.get_or_init(|| {
            let (tx, rx) = channel();
            std::thread::Builder::new()
                .name("win-hotkeys".into())
                .spawn(move || unsafe {
                    // Force Windows to create a message queue on this thread before publishing its ID.
                    let mut msg: MSG = std::mem::zeroed();
                    PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
                    let _ = tx.send(GetCurrentThreadId());

                    let mut registered: Vec<(i32, Panel)> = Vec::new();
                    let mut hook_handle: HHOOK = std::ptr::null_mut();

                    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                        match msg.message {
                            WM_HOTKEY => {
                                let id = msg.wParam as i32;
                                if let Some((_, panel)) = registered.iter().find(|(rid, _)| *rid == id) {
                                    events::send(AppEvent::Toggle(*panel));
                                }
                            }
                            WM_REBIND => {
                                let Some(req) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take() else {
                                    continue;
                                };
                                for (id, _) in registered.drain(..) {
                                    UnregisterHotKey(std::ptr::null_mut(), id);
                                }
                                if !hook_handle.is_null() {
                                    UnhookWindowsHookEx(hook_handle);
                                    hook_handle = std::ptr::null_mut();
                                }
                                let mut fallback = Vec::new();
                                for (i, b) in req.bindings.into_iter().enumerate() {
                                    let id = (i + 1) as i32;
                                    let mut mods = MOD_NOREPEAT;
                                    if b.ctrl {
                                        mods |= MOD_CONTROL;
                                    }
                                    if b.alt {
                                        mods |= MOD_ALT;
                                    }
                                    if b.shift {
                                        mods |= MOD_SHIFT;
                                    }
                                    if b.win {
                                        mods |= MOD_WIN;
                                    }
                                    if RegisterHotKey(std::ptr::null_mut(), id, mods, b.vk) != 0 {
                                        registered.push((id, b.panel));
                                    } else {
                                        fallback.push(b);
                                    }
                                }
                                *HOOK_BINDINGS.write().unwrap_or_else(|e| e.into_inner()) = fallback;
                                let need_hook = !HOOK_BINDINGS.read().unwrap_or_else(|e| e.into_inner()).is_empty();
                                let res = if need_hook {
                                    hook_handle = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), GetModuleHandleW(std::ptr::null()), 0);
                                    if hook_handle.is_null() {
                                        Err("could not install keyboard hook".to_string())
                                    } else {
                                        Ok(())
                                    }
                                } else {
                                    Ok(())
                                };
                                let _ = req.reply.send(res);
                            }
                            _ => {
                                TranslateMessage(&msg);
                                DispatchMessageW(&msg);
                            }
                        }
                    }
                })
                .expect("win-hotkeys thread");
            rx.recv().unwrap_or(0)
        })
    }

    pub fn apply(b: Vec<(Combo, Panel)>) -> Result<(), String> {
        let mut out = Vec::new();
        for (c, panel) in b {
            let vk = vk(&c.key).ok_or_else(|| format!("unknown key: {}", c.key))?;
            out.push(Vk { vk, ctrl: c.ctrl, alt: c.alt, shift: c.shift, win: c.sup, panel });
        }
        let tid = ensure_worker();
        let (tx, rx) = channel();
        *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(RebindReq { bindings: out, reply: tx });
        unsafe {
            PostThreadMessageW(tid, WM_REBIND, 0, 0);
        }
        rx.recv_timeout(Duration::from_secs(2)).unwrap_or_else(|_| Err("hotkey worker did not respond".into()))
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::{Combo, Panel};
    use crate::events::{self, AppEvent};
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
    use std::cell::RefCell;
    use std::str::FromStr;
    use std::sync::{Mutex, Once};

    static IDS: Mutex<Vec<(u32, Panel)>> = Mutex::new(Vec::new());
    static FORWARD: Once = Once::new();
    thread_local! {
        static MANAGER: RefCell<Option<(GlobalHotKeyManager, Vec<HotKey>)>> = const { RefCell::new(None) };
    }

    pub fn apply(b: Vec<(Combo, Panel)>) -> Result<(), String> {
        FORWARD.call_once(|| {
            std::thread::spawn(|| {
                while let Ok(ev) = GlobalHotKeyEvent::receiver().recv() {
                    if ev.state == HotKeyState::Pressed
                        && let Some((_, p)) = IDS.lock().unwrap().iter().find(|(id, _)| *id == ev.id)
                    {
                        events::send(AppEvent::Toggle(*p));
                    }
                }
            });
        });
        MANAGER.with_borrow_mut(|m| {
            if m.is_none() {
                *m = Some((GlobalHotKeyManager::new().map_err(|e| e.to_string())?, Vec::new()));
            }
            let (mgr, registered) = m.as_mut().unwrap();
            let _ = mgr.unregister_all(registered);
            registered.clear();
            let mut ids = IDS.lock().unwrap();
            ids.clear();
            let mut errors = Vec::new();
            for (c, panel) in b {
                match HotKey::from_str(&c.to_string()) {
                    Ok(hk) => match mgr.register(hk) {
                        Ok(()) => {
                            ids.push((hk.id(), panel));
                            registered.push(hk);
                        }
                        Err(e) => errors.push(format!("{c}: {e}")),
                    },
                    Err(e) => errors.push(format!("{c}: {e}")),
                }
            }
            if errors.is_empty() { Ok(()) } else { Err(errors.join("; ")) }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Combo;
    #[test]
    fn parse_roundtrip() {
        let c = Combo::parse("super+.").unwrap();
        assert_eq!(c.to_string(), "Super+Period");
        assert_eq!(c.to_xdg(), "LOGO+period");
        assert_eq!(Combo::parse("Ctrl+Shift+v").unwrap().to_string(), "Ctrl+Shift+V");
        assert_eq!(Combo::parse("Super+Alt+V").unwrap().to_string(), "Alt+Super+V");
        assert_eq!(Combo::parse("Super+Alt+Period").unwrap().to_string(), "Alt+Super+Period");
        assert!(Combo::parse("Ctrl+").is_none());
        for (s, ok) in [("V", false), ("Shift+V", false), ("F", false), ("Shift+Insert", false), ("F5", true), ("Alt+V", true), ("Super+Period", true)] {
            assert_eq!(Combo::parse(s).unwrap().is_global(), ok, "{s}");
        }
        assert!(Combo::parse("V+B").is_none());
        assert!(Combo::parse("Ctrl+ä").is_none());
    }
}
