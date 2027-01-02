//! Windows / macOS / X11 backend.
use crate::events::{self, AppEvent};
use crate::history::Content;
use arboard::Clipboard;
use clipboard_master::{CallbackResult, ClipboardHandler, Master};
use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};

static SETTER: OnceLock<Sender<Put>> = OnceLock::new();

struct Handler(Clipboard);

const MAX_BYTES: usize = 64 << 20;
const MAX_IMAGE_DIM: usize = 8192;

impl ClipboardHandler for Handler {
    fn on_clipboard_change(&mut self) -> CallbackResult {
        match read_unless(excluded, || read(&mut self.0)) {
            Err(Hidden) => events::send(AppEvent::ClipboardHidden),
            Ok(Some(c)) if !super::take_ignored(c.hash64()) => events::send(AppEvent::Clipboard(c)),
            Ok(_) => {}
        }
        CallbackResult::Next
    }

    fn on_clipboard_error(&mut self, e: std::io::Error) -> CallbackResult {
        eprintln!("open-clipboard: clipboard watch error: {e}");
        CallbackResult::Next
    }
}

/// The clipboard holds a password.
#[derive(Debug, PartialEq)]
struct Hidden;

/// Checks before and after reading: a password manager may have replaced the content in between.
fn read_unless(excluded: impl Fn() -> bool, read: impl FnOnce() -> Option<Content>) -> Result<Option<Content>, Hidden> {
    if excluded() {
        return Err(Hidden);
    }
    let content = read();
    if content.is_some() && excluded() { Err(Hidden) } else { Ok(content) }
}

fn read(cb: &mut Clipboard) -> Option<Content> {
    if let Ok(text) = cb.get_text() {
        if text.len() > MAX_BYTES {
            return None;
        }
        let html = cb.get().html().ok().filter(|h| h.len() <= MAX_BYTES);
        return Some(Content::Text { text, html });
    }
    let img = cb.get_image().ok()?;
    if img.width == 0 || img.height == 0 || img.width > MAX_IMAGE_DIM || img.height > MAX_IMAGE_DIM || img.bytes.len() > MAX_BYTES * 2 {
        return None;
    }
    super::rgba_to_content(img.width as u32, img.height as u32, &img.bytes)
}

/// Password managers mark secrets so clipboard histories skip them.
#[cfg(windows)]
fn excluded() -> bool {
    use windows_sys::Win32::System::DataExchange::*;
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    let fmt = |n: &str| {
        let w: Vec<u16> = n.encode_utf16().chain(Some(0)).collect();
        unsafe { RegisterClipboardFormatW(w.as_ptr()) }
    };
    if ["ExcludeClipboardContentFromMonitorProcessing", "Clipboard Viewer Ignore"].iter().any(|n| unsafe { IsClipboardFormatAvailable(fmt(n)) != 0 }) {
        return true;
    }
    // Windows' own Win+V rule: a DWORD 0 here means "keep out of history". Unreadable counts as 0.
    let hist = fmt("CanIncludeInClipboardHistory");
    unsafe {
        if IsClipboardFormatAvailable(hist) == 0 {
            return false;
        }
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return true;
        }
        let h = GetClipboardData(hist);
        let p = if h.is_null() || GlobalSize(h) < std::mem::size_of::<u32>() { std::ptr::null_mut() } else { GlobalLock(h) };
        let allowed = !p.is_null() && *(p as *const u32) != 0;
        if !p.is_null() {
            GlobalUnlock(h);
        }
        CloseClipboard();
        !allowed
    }
}

/// X11: KDE's password manager hint, as on Wayland (see clip/wayland.rs). No answer counts as a password.
#[cfg(target_os = "linux")]
fn excluded() -> bool {
    x11_has_target("x-kde-passwordManagerHint").unwrap_or(true)
}

/// Asks the CLIPBOARD owner for its TARGETS and looks for `name` (1 s timeout).
#[cfg(target_os = "linux")]
fn x11_has_target(name: &str) -> Option<bool> {
    use x11rb::connection::Connection;
    use x11rb::protocol::Event;
    use x11rb::protocol::xproto::*;
    let (conn, screen) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots[screen].root;
    let atom = |n: &str| conn.intern_atom(false, n.as_bytes()).ok()?.reply().ok().map(|r| r.atom);
    let (clipboard, targets, prop, wanted) = (atom("CLIPBOARD")?, atom("TARGETS")?, atom("OPEN_CLIPBOARD_TARGETS")?, atom(name)?);
    let win = conn.generate_id().ok()?;
    conn.create_window(0, win, root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &Default::default()).ok()?;
    conn.convert_selection(win, clipboard, targets, prop, x11rb::CURRENT_TIME).ok()?;
    conn.flush().ok()?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
    let found = loop {
        match conn.poll_for_event().ok()? {
            Some(Event::SelectionNotify(e)) if e.requestor == win => {
                if e.property == x11rb::NONE {
                    break Some(false);
                }
                let r = conn.get_property(true, win, prop, AtomEnum::ATOM, 0, 4096).ok()?.reply().ok()?;
                break Some(r.value32().is_some_and(|mut v| v.any(|a| a == wanted)));
            }
            Some(_) => {}
            None if std::time::Instant::now() > deadline => break None,
            None => std::thread::sleep(std::time::Duration::from_millis(5)),
        }
    };
    let _ = conn.destroy_window(win);
    let _ = conn.flush();
    found
}

#[cfg(not(any(windows, target_os = "linux")))]
fn excluded() -> bool {
    false
}

pub fn start() {
    std::thread::Builder::new()
        .name("clip-watch".into())
        .spawn(|| {
            let cb = match Clipboard::new() {
                Ok(cb) => cb,
                Err(e) => return eprintln!("open-clipboard: no clipboard access: {e}"),
            };
            match Master::new(Handler(cb)) {
                Ok(mut m) => {
                    if let Err(e) = m.run() {
                        eprintln!("open-clipboard: clipboard watcher stopped: {e}");
                    }
                }
                Err(e) => eprintln!("open-clipboard: clipboard watcher failed: {e}"),
            }
        })
        .ok();

    let (tx, rx) = channel::<Put>();
    let _ = SETTER.set(tx);
    std::thread::Builder::new()
        .name("clip-set".into())
        .spawn(move || {
            // Kept alive: on X11 the owning Clipboard serves our data to other apps.
            let Ok(mut cb) = Clipboard::new() else { return };
            for put in rx {
                let c = match put {
                    Put::Content(c) => c,
                    Put::Files(f) => {
                        if let Err(e) = cb.set().file_list(&f) {
                            eprintln!("open-clipboard: could not set clipboard: {e}");
                        }
                        continue;
                    }
                };
                let r = match c {
                    Content::Text { text, html: Some(html) } => cb.set_html(html, Some(text)),
                    Content::Text { text, html: None } => cb.set_text(text),
                    Content::Image { png, .. } => match super::decode_image_bounded(&png) {
                        Some(img) => {
                            let img = img.into_rgba8();
                            cb.set_image(arboard::ImageData {
                                width: img.width() as usize,
                                height: img.height() as usize,
                                bytes: img.into_raw().into(),
                            })
                        }
                        None => continue,
                    },
                };
                if let Err(e) = r {
                    eprintln!("open-clipboard: could not set clipboard: {e}");
                }
            }
        })
        .ok();
}

pub enum Put {
    Content(Content),
    Files(Vec<std::path::PathBuf>),
}

pub fn set(c: Content) {
    put(Put::Content(c));
}

pub fn put(p: Put) {
    if let Some(tx) = SETTER.get() {
        let _ = tx.send(p);
    }
}

#[cfg(test)]
mod read_tests {
    use super::*;

    #[test]
    fn a_password_that_arrives_while_reading_is_dropped() {
        let text = || Some(Content::Text { text: "x".into(), html: None });
        for (before, after, expected) in [(true, true, Err(Hidden)), (false, true, Err(Hidden)), (false, false, Ok(text()))] {
            let hidden = std::cell::Cell::new(before);
            let read = || {
                hidden.set(after);
                text()
            };
            assert_eq!(read_unless(|| hidden.get(), read), expected);
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    /// Needs an X server (e.g. `xvfb-run cargo test`); skipped without DISPLAY.
    #[test]
    fn x11_password_hint_is_seen() {
        use x11rb::connection::Connection;
        use x11rb::protocol::Event;
        use x11rb::protocol::xproto::*;
        use x11rb::wrapper::ConnectionExt as _;
        if std::env::var_os("DISPLAY").is_none() {
            return;
        }
        let (conn, screen) = x11rb::connect(None).unwrap();
        let root = conn.setup().roots[screen].root;
        let atom = |n: &str| conn.intern_atom(false, n.as_bytes()).unwrap().reply().unwrap().atom;
        let (clipboard, targets, hint) = (atom("CLIPBOARD"), atom("TARGETS"), atom("x-kde-passwordManagerHint"));
        let win = conn.generate_id().unwrap();
        conn.create_window(0, win, root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &Default::default()).unwrap();
        conn.set_selection_owner(win, clipboard, x11rb::CURRENT_TIME).unwrap();
        conn.flush().unwrap();
        let check = std::thread::spawn(|| super::x11_has_target("x-kde-passwordManagerHint"));
        loop {
            if let Event::SelectionRequest(r) = conn.wait_for_event().unwrap() {
                conn.change_property32(PropMode::REPLACE, r.requestor, r.property, AtomEnum::ATOM, &[targets, hint]).unwrap();
                let ev = SelectionNotifyEvent { response_type: SELECTION_NOTIFY_EVENT, sequence: 0, time: r.time, requestor: r.requestor, selection: r.selection, target: r.target, property: r.property };
                conn.send_event(false, r.requestor, EventMask::NO_EVENT, ev).unwrap();
                conn.flush().unwrap();
                break;
            }
        }
        assert_eq!(check.join().unwrap(), Some(true));
        // An owner that does not answer: nobody knows whether it is a password.
        assert!(super::excluded());
    }
}
