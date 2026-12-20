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
    use std::sync::{Once, RwLock};
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    struct Vk {
        vk: u32,
        ctrl: bool,
        alt: bool,
        shift: bool,
        win: bool,
        panel: Panel,
    }

    static BINDINGS: RwLock<Vec<Vk>> = RwLock::new(Vec::new());
    static INSTALL: Once = Once::new();
    /// Prevents key auto-repeat from toggling the panel open and closed while held down.
    static HELD_VK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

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
        use std::sync::atomic::Ordering;
        unsafe {
            if code == HC_ACTION as i32 {
                let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
                if (wparam == WM_KEYUP as usize || wparam == WM_SYSKEYUP as usize) && kb.vkCode != 0 {
                    let _ = HELD_VK.compare_exchange(kb.vkCode, 0, Ordering::Relaxed, Ordering::Relaxed);
                } else if (wparam == WM_KEYDOWN as usize || wparam == WM_SYSKEYDOWN as usize) && kb.flags & LLKHF_INJECTED == 0 {
                    let down = |k: VIRTUAL_KEY| GetAsyncKeyState(k as i32) as u16 & 0x8000 != 0;
                    let (ctrl, alt, shift) = (down(VK_CONTROL), down(VK_MENU), down(VK_SHIFT));
                    let win = down(VK_LWIN) || down(VK_RWIN);
                    let hit = BINDINGS.read().unwrap().iter().find(|b| {
                        b.vk == kb.vkCode && b.ctrl == ctrl && b.alt == alt && b.shift == shift && b.win == win
                    }).map(|b| b.panel);
                    if let Some(panel) = hit {
                        if HELD_VK.swap(kb.vkCode, Ordering::Relaxed) == kb.vkCode {
                            return 1;
                        }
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
                        return 1;
                    }
                }
            }
            CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
        }
    }

    pub fn apply(b: Vec<(Combo, Panel)>) -> Result<(), String> {
        let mut out = Vec::new();
        for (c, panel) in b {
            let vk = vk(&c.key).ok_or_else(|| format!("unknown key: {}", c.key))?;
            out.push(Vk { vk, ctrl: c.ctrl, alt: c.alt, shift: c.shift, win: c.sup, panel });
        }
        *BINDINGS.write().unwrap() = out;
        let mut err = None;
        // The hook lives on this (main/UI) thread, whose message loop winit pumps.
        INSTALL.call_once(|| unsafe {
            if SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), GetModuleHandleW(std::ptr::null()), 0).is_null() {
                err = Some("could not install keyboard hook".to_string());
            }
        });
        err.map_or(Ok(()), Err)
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
        assert!(Combo::parse("V+B").is_none());
        assert!(Combo::parse("Ctrl+ä").is_none());
    }
}
