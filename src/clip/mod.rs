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

#[cfg(target_os = "linux")]
pub fn wayland_active() -> bool {
    wayland::active()
}

pub fn start(restore_empty: bool) {
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        match wayland::start(restore_empty) {
            Ok(()) => return,
            Err(e) => {
                // On Wayland compositors without data-control (e.g. GNOME Mutter 48), the
                // RemoteDesktop + XDG Clipboard portal handles clipboard watching and pasting;
                // clipboard-master would only fail with the same missing Wayland protocol error.
                eprintln!("open-clipboard: Wayland data-control unavailable ({e}), using Clipboard portal");
                return;
            }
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
    } else if crate::portal::clipboard_active() {
        crate::portal::set_clipboard_content(c);
        return;
    }
    generic::set(c);
}

/// Whether Ctrl+V into our own text fields must go through us: iced's Wayland
/// clipboard is off (it crashes KWin), elsewhere iced pastes itself.
pub fn own_paste() -> bool {
    #[cfg(target_os = "linux")]
    return wayland::active() || crate::portal::clipboard_active();
    #[cfg(not(target_os = "linux"))]
    false
}

/// The clipboard as text (Wayland only, see `own_paste`).
pub async fn get_text() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        if wayland::active() {
            return wayland::get_text().await;
        }
        if crate::portal::clipboard_active() {
            return crate::portal::get_clipboard_text().await;
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    None
}

/// Puts a GIF file on the clipboard the way file managers and chat apps take it.
pub fn set_gif(path: &std::path::Path, gif: Arc<[u8]>) {
    #[cfg(target_os = "linux")]
    if wayland::active() || crate::portal::clipboard_active() {
        let uri: Arc<[u8]> = Arc::from(format!("{}\r\n", file_uri(path)).into_bytes());
        let gnome: Arc<[u8]> = Arc::from(format!("copy\n{}", file_uri(path)).into_bytes());
        let payload = vec![("text/uri-list".into(), uri), ("x-special/gnome-copied-files".into(), gnome), ("image/gif".into(), gif)];
        if wayland::active() {
            wayland::set_payload(payload);
        } else {
            crate::portal::set_clipboard_payload(payload);
        }
        return;
    }
    let _ = gif;
    generic::put(generic::Put::Files(vec![path.to_path_buf()]));
}

#[cfg(target_os = "linux")]
fn file_uri(path: &std::path::Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut s = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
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

/// Decodes an image with strict dimension and allocation limits to guard against decompression bombs.
pub fn decode_image_bounded(bytes: &[u8]) -> Option<image::DynamicImage> {
    let mut r = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 << 20);
    r.limits(limits);
    r.decode().ok()
}

/// Any encoded image -> PNG content.
#[cfg(target_os = "linux")]
pub fn encoded_to_content(bytes: &[u8], is_png: bool) -> Option<Content> {
    if is_png {
        let (w, h) = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()?;
        if w > 8192 || h > 8192 {
            return None;
        }
        return Some(Content::Image { png: Arc::from(bytes), width: w, height: h });
    }
    let img = decode_image_bounded(bytes)?.into_rgba8();
    rgba_to_content(img.width(), img.height(), img.as_raw())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn file_uri_escapes() {
        assert_eq!(super::file_uri(std::path::Path::new("/home/a b/ä.gif")), "file:///home/a%20b/%C3%A4.gif");
    }
}
