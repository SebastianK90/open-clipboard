//! Windows / macOS / X11 backend.
use crate::events::{self, AppEvent};
use crate::history::Content;
use arboard::Clipboard;
use clipboard_master::{CallbackResult, ClipboardHandler, Master};
use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};

static SETTER: OnceLock<Sender<Content>> = OnceLock::new();

struct Handler(Clipboard);

impl ClipboardHandler for Handler {
    fn on_clipboard_change(&mut self) -> CallbackResult {
        if excluded() {
            return CallbackResult::Next;
        }
        if let Some(c) = read(&mut self.0) {
            if !super::take_ignored(c.hash64()) {
                events::send(AppEvent::Clipboard(c));
            }
        }
        CallbackResult::Next
    }

    fn on_clipboard_error(&mut self, e: std::io::Error) -> CallbackResult {
        eprintln!("open-clipboard: clipboard watch error: {e}");
        CallbackResult::Next
    }
}

fn read(cb: &mut Clipboard) -> Option<Content> {
    if let Ok(text) = cb.get_text() {
        let html = cb.get().html().ok();
        return Some(Content::Text { text, html });
    }
    let img = cb.get_image().ok()?;
    super::rgba_to_content(img.width as u32, img.height as u32, &img.bytes)
}

/// Password managers mark secrets so clipboard histories skip them.
#[cfg(windows)]
fn excluded() -> bool {
    use windows_sys::Win32::System::DataExchange::{IsClipboardFormatAvailable, RegisterClipboardFormatW};
    ["ExcludeClipboardContentFromMonitorProcessing", "Clipboard Viewer Ignore"].iter().any(|n| {
        let w: Vec<u16> = n.encode_utf16().chain(Some(0)).collect();
        unsafe { IsClipboardFormatAvailable(RegisterClipboardFormatW(w.as_ptr())) != 0 }
    })
}

#[cfg(not(windows))]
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

    let (tx, rx) = channel::<Content>();
    let _ = SETTER.set(tx);
    std::thread::Builder::new()
        .name("clip-set".into())
        .spawn(move || {
            // Kept alive: on X11 the owning Clipboard serves our data to other apps.
            let Ok(mut cb) = Clipboard::new() else { return };
            for c in rx {
                let r = match c {
                    Content::Text { text, html: Some(html) } => cb.set_html(html, Some(text)),
                    Content::Text { text, html: None } => cb.set_text(text),
                    Content::Image { png, .. } => match image::load_from_memory(&png) {
                        Ok(img) => {
                            let img = img.into_rgba8();
                            cb.set_image(arboard::ImageData {
                                width: img.width() as usize,
                                height: img.height() as usize,
                                bytes: img.into_raw().into(),
                            })
                        }
                        Err(_) => continue,
                    },
                };
                if let Err(e) = r {
                    eprintln!("open-clipboard: could not set clipboard: {e}");
                }
            }
        })
        .ok();
}

pub fn set(c: Content) {
    if let Some(tx) = SETTER.get() {
        let _ = tx.send(c);
    }
}
