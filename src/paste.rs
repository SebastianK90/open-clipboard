//! Auto-paste: after the panel closes, focus is back on the previous app and we send
//! the paste shortcut there. Wayland forbids synthetic input for normal clients, so we use
//! the RemoteDesktop portal (one-time permission) and fall back to /dev/uinput.

#[derive(Clone, Copy)]
enum Keys {
    CtrlV,
    CtrlShiftV,
    ShiftInsert,
}

fn keys(s: &str) -> Keys {
    match s.to_ascii_lowercase().replace(' ', "").as_str() {
        "ctrl+shift+v" => Keys::CtrlShiftV,
        "shift+insert" => Keys::ShiftInsert,
        _ => Keys::CtrlV,
    }
}

#[cfg(windows)]
static TARGET: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Remember the window that had focus before the panel opened.
pub fn remember_target() {
    #[cfg(windows)]
    unsafe {
        let h = windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow();
        TARGET.store(h as isize, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Returns whether the keystroke could be sent.
pub async fn paste(keys_cfg: String, delay_ms: u64) -> bool {
    let k = keys(&keys_cfg);
    tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
    #[cfg(windows)]
    unsafe {
        let h = TARGET.load(std::sync::atomic::Ordering::Relaxed);
        if h != 0 {
            windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow(h as _);
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        }
    }
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        const CTRL: i32 = 0xffe3;
        const SHIFT: i32 = 0xffe1;
        const INSERT: i32 = 0xff63;
        const V: i32 = 0x76;
        let syms = match k {
            Keys::CtrlV => vec![CTRL, V],
            Keys::CtrlShiftV => vec![CTRL, SHIFT, V],
            Keys::ShiftInsert => vec![SHIFT, INSERT],
        };
        let start = std::time::Instant::now();
        let portal = crate::portal::send_keysyms(syms).await;
        if portal.is_ok() {
            return true;
        }
        if start.elapsed() < crate::portal::PASTE_DEADLINE && tokio::task::spawn_blocking(move || uinput::send(k)).await.ok().flatten().is_some() {
            return true;
        }
        eprintln!("open-clipboard: auto-paste failed ({}); the entry is on the clipboard, press Ctrl+V", portal.unwrap_err());
        return false;
    }
    tokio::task::spawn_blocking(move || enigo_paste(k)).await.unwrap_or(false)
}

/// Windows: the virtual key V, not the character "v". On a layout without "v" (Cyrillic,
/// Greek) enigo would type the character as text, and Ctrl+text is no paste.
#[cfg(windows)]
const V_KEY: enigo::Key = enigo::Key::V;
/// X11: enigo maps the keysym to the current layout's key, or remaps a spare keycode to it.
#[cfg(not(windows))]
const V_KEY: enigo::Key = enigo::Key::Unicode('v');

fn enigo_paste(k: Keys) -> bool {
    use enigo::{Direction::*, Enigo, Key, Keyboard, Settings};
    let Ok(mut e) = Enigo::new(&Settings::default()) else {
        eprintln!("open-clipboard: cannot simulate keys");
        return false;
    };
    let (mods, key): (&[Key], Key) = match k {
        Keys::CtrlV => (&[Key::Control], V_KEY),
        Keys::CtrlShiftV => (&[Key::Control, Key::Shift], V_KEY),
        Keys::ShiftInsert => (&[Key::Shift], Key::Insert),
    };
    for m in mods {
        let _ = e.key(*m, Press);
    }
    let ok = e.key(key, Click).is_ok();
    for m in mods.iter().rev() {
        let _ = e.key(*m, Release);
    }
    ok
}

#[cfg(target_os = "linux")]
pub mod uinput {
    use super::Keys;
    use evdev::{AttributeSet, EventType, InputEvent, KeyCode, uinput::VirtualDevice};
    use std::sync::Mutex;

    static DEV: Mutex<Option<VirtualDevice>> = Mutex::new(None);

    /// Creates the virtual keyboard early: the compositor needs a moment to pick it up.
    /// Needs write access to /dev/uinput (see README: udev rule).
    pub fn init() {
        let mut keys = AttributeSet::<KeyCode>::new();
        for k in [KeyCode::KEY_LEFTCTRL, KeyCode::KEY_LEFTSHIFT, KeyCode::KEY_V, KeyCode::KEY_INSERT] {
            keys.insert(k);
        }
        match VirtualDevice::builder().and_then(|b| b.name("open-clipboard virtual keyboard").with_keys(&keys)).and_then(|b| b.build()) {
            Ok(d) => *DEV.lock().unwrap() = Some(d),
            Err(e) => eprintln!("open-clipboard: /dev/uinput not usable ({e})"),
        }
    }

    pub(super) fn send(k: Keys) -> Option<()> {
        let mut g = DEV.lock().unwrap();
        let dev = g.as_mut()?;
        // Physical key codes: V is V on QWERTY/QWERTZ/AZERTY, not on Dvorak (portal path handles that).
        let seq: &[KeyCode] = match k {
            Keys::CtrlV => &[KeyCode::KEY_LEFTCTRL, KeyCode::KEY_V],
            Keys::CtrlShiftV => &[KeyCode::KEY_LEFTCTRL, KeyCode::KEY_LEFTSHIFT, KeyCode::KEY_V],
            Keys::ShiftInsert => &[KeyCode::KEY_LEFTSHIFT, KeyCode::KEY_INSERT],
        };
        let ev = |c: KeyCode, v| InputEvent::new(EventType::KEY.0, c.0, v);
        let mut ok = true;
        for c in seq {
            ok = dev.emit(&[ev(*c, 1)]).is_ok();
            if !ok {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        // Release every key even after a failed press, so no modifier stays held down.
        for c in seq.iter().rev() {
            ok &= dev.emit(&[ev(*c, 0)]).is_ok();
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        ok.then_some(())
    }
}
