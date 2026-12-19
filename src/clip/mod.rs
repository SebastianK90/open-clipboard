//! Clipboard backends. Wayland uses the data-control protocol (event driven, no polling);
//! Windows, macOS and X11 use arboard + clipboard-master (native change notifications).
use crate::history::Content;
use std::sync::{Arc, Mutex};

mod generic;
#[cfg(target_os = "linux")]
mod wayland;

/// Hashes of content we put on the clipboard ourselves, so the watcher skips them once.
static IGNORE: Mutex<Vec<u64>> = Mutex::new(Vec::new());

pub(crate) fn take_ignored(hash: u64) -> bool {
    let mut v = IGNORE.lock().unwrap();
    match v.iter().position(|h| *h == hash) {
        Some(i) => {
            v.remove(i);
            true
        }
        None => false,
    }
}

pub fn start(restore_empty: bool) {
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        match wayland::start(restore_empty) {
            Ok(()) => return,
            Err(e) => eprintln!("open-clipboard: Wayland data-control unavailable ({e}), falling back to X11"),
        }
    }
    let _ = restore_empty;
    generic::start();
}

/// Puts content on the system clipboard. `plain` drops formatting (paste as plain text).
pub fn set(content: &Content, plain: bool) {
    let c = match content {
        Content::Text { text, .. } if plain => Content::Text { text: text.clone(), html: None },
        c => c.clone(),
    };
    {
        let mut v = IGNORE.lock().unwrap();
        v.push(c.hash64());
        if v.len() > 16 {
            v.remove(0);
        }
    }
    #[cfg(target_os = "linux")]
    if wayland::active() {
        wayland::set(c);
        return;
    }
    generic::set(c);
}

/// RGBA pixels -> PNG content (fast compression; PNG keeps RAM and disk usage small).
pub fn rgba_to_content(width: u32, height: u32, rgba: &[u8]) -> Option<Content> {
    use image::ImageEncoder;
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    let mut png = Vec::new();
    PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Adaptive)
        .write_image(rgba, width, height, image::ExtendedColorType::Rgba8)
        .ok()?;
    Some(Content::Image { png: Arc::from(png), width, height })
}

/// Any encoded image -> PNG content.
#[cfg(target_os = "linux")]
pub fn encoded_to_content(bytes: &[u8], is_png: bool) -> Option<Content> {
    if is_png {
        let (w, h) = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()?;
        return Some(Content::Image { png: Arc::from(bytes), width: w, height: h });
    }
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    rgba_to_content(img.width(), img.height(), img.as_raw())
}
