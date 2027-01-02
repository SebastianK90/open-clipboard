//! Clipboard history: ordered newest-first, pinned items survive "clear all".
use serde::{Deserialize, Serialize};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum Content {
    Text { text: String, html: Option<String> },
    /// PNG-encoded image (compact in RAM and on disk; decoded only for display).
    Image { png: Arc<[u8]>, width: u32, height: u32 },
}

impl Content {
    pub fn hash64(&self) -> u64 {
        let mut h = DefaultHasher::new();
        match self {
            Content::Text { text, .. } => {
                0u8.hash(&mut h);
                text.hash(&mut h);
            }
            Content::Image { png, .. } => {
                1u8.hash(&mut h);
                png.hash(&mut h);
            }
        }
        h.finish()
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Content::Text { text, .. } => text.trim().is_empty(),
            Content::Image { png, .. } => png.is_empty(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: u64,
    pub content: Content,
    pub pinned: bool,
    /// Unix seconds.
    pub time: u64,
    pub hash: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    pub items: Vec<Item>,
    next_id: u64,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl History {
    /// Adds content at the top. A duplicate moves to the top (keeping its pin).
    /// Returns false if nothing changed.
    pub fn add(&mut self, content: Content, max_items: usize) -> bool {
        if content.is_empty() {
            return false;
        }
        let hash = content.hash64();
        let same = |a: &Content, b: &Content| match (a, b) {
            (Content::Text { text: a, .. }, Content::Text { text: b, .. }) => a == b,
            _ => a == b,
        };
        if let Some(pos) = self.items.iter().position(|i| i.hash == hash && same(&i.content, &content)) {
            if pos == 0 && self.items[0].content == content {
                return false;
            }
            let mut item = self.items.remove(pos);
            // Keep newer HTML formatting if re-copied with HTML; preserve existing HTML if re-copied plain.
            if let (Content::Text { html: old_html, .. }, Content::Text { text, html: new_html }) = (&item.content, content) {
                item.content = Content::Text { text, html: new_html.or_else(|| old_html.clone()) };
            }
            item.time = now();
            self.items.insert(0, item);
            return true;
        }
        self.next_id += 1;
        self.items.insert(0, Item { id: self.next_id, content, pinned: false, time: now(), hash });
        self.trim(max_items);
        true
    }

    /// Drops the oldest unpinned items beyond `max_items` (pins don't count, like Windows).
    pub fn trim(&mut self, max_items: usize) {
        let mut unpinned = 0;
        self.items.retain(|i| {
            if i.pinned {
                return true;
            }
            unpinned += 1;
            unpinned <= max_items
        });
    }

    pub fn get(&self, id: u64) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn toggle_pin(&mut self, id: u64) {
        if let Some(i) = self.items.iter_mut().find(|i| i.id == id) {
            i.pinned = !i.pinned;
        }
    }

    pub fn remove(&mut self, id: u64) {
        self.items.retain(|i| i.id != id);
    }

    /// "Clear all" keeps pinned items, exactly like Win+V.
    pub fn clear_unpinned(&mut self) {
        self.items.retain(|i| i.pinned);
    }

    pub fn path() -> PathBuf {
        crate::config::data_dir().join("history.bin")
    }

    pub fn load(keep_unpinned: bool) -> Self {
        Self::load_from(&Self::path(), keep_unpinned)
    }

    fn load_from(path: &std::path::Path, keep_unpinned: bool) -> Self {
        let mut h: History = match crate::config::read_or_keep(path) {
            Ok(raw) => match unprotect(raw).and_then(|b| postcard::from_bytes(&b).ok()) {
                Some(h) => h,
                None => {
                    // Unreadable (DPAPI failure, format change): keep it aside so the next save can't wipe the pins.
                    let bak = path.with_extension(format!("bin.bak-{}", now()));
                    eprintln!("open-clipboard: cannot read {}, moved it to {}", path.display(), bak.display());
                    let _ = std::fs::rename(path, &bak);
                    prune_backups(path, 2);
                    History::default()
                }
            },
            Err(_) => History::default(),
        };
        if !keep_unpinned {
            h.clear_unpinned();
        }
        // Recompute hashes on load so Rust DefaultHasher changes never cause duplicate entries.
        for item in &mut h.items {
            item.hash = item.content.hash64();
        }
        h
    }

    /// What goes to disk: only pinned items unless `keep_unpinned`. Cheap, images are shared.
    /// `next_id` follows from the items, so snapshots with the same items are equal.
    pub fn snapshot(&self, keep_unpinned: bool) -> History {
        let items: Vec<Item> = self.items.iter().filter(|i| keep_unpinned || i.pinned).cloned().collect();
        let next_id = items.iter().map(|i| i.id).max().unwrap_or(0);
        History { items, next_id }
    }
}

/// Magic header for DPAPI-encrypted history files on Windows (allows migrating legacy plaintext files).
#[cfg(windows)]
const DPAPI_MAGIC: &[u8; 4] = b"OCDP";

#[cfg(windows)]
fn protect(plain: Vec<u8>) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData};
    if plain.is_empty() {
        return Some(plain);
    }
    if plain.len() > u32::MAX as usize {
        eprintln!("open-clipboard: history too large for DPAPI encryption, skipping save");
        return None;
    }
    let input = CRYPT_INTEGER_BLOB { cbData: plain.len() as u32, pbData: plain.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    let ok = unsafe {
        CryptProtectData(&input, std::ptr::null(), std::ptr::null(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output) != 0
    };
    if !ok || output.pbData.is_null() {
        eprintln!("open-clipboard: DPAPI CryptProtectData failed, refusing to save plaintext history");
        return None;
    }
    let mut out = Vec::with_capacity(DPAPI_MAGIC.len() + output.cbData as usize);
    out.extend_from_slice(DPAPI_MAGIC);
    unsafe {
        out.extend_from_slice(std::slice::from_raw_parts(output.pbData, output.cbData as usize));
        LocalFree(output.pbData.cast());
    }
    Some(out)
}

#[cfg(not(windows))]
fn protect(plain: Vec<u8>) -> Option<Vec<u8>> {
    Some(plain)
}

#[cfg(windows)]
fn unprotect(bytes: Vec<u8>) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData};
    let Some(cipher) = bytes.strip_prefix(DPAPI_MAGIC) else {
        // Legacy unencrypted file from before DPAPI was added: load normally; next save encrypts it.
        return Some(bytes);
    };
    if cipher.len() > u32::MAX as usize {
        return None;
    }
    let input = CRYPT_INTEGER_BLOB { cbData: cipher.len() as u32, pbData: cipher.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    let ok = unsafe {
        CryptUnprotectData(&input, std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output) != 0
    };
    if !ok || output.pbData.is_null() {
        return None;
    }
    let plain = unsafe {
        let v = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        v
    };
    Some(plain)
}

#[cfg(not(windows))]
fn unprotect(bytes: Vec<u8>) -> Option<Vec<u8>> {
    Some(bytes)
}

enum WriteCmd {
    Write(History),
    Flush(std::sync::mpsc::Sender<()>),
}

fn writer() -> &'static std::sync::mpsc::Sender<WriteCmd> {
    static TX: std::sync::OnceLock<std::sync::mpsc::Sender<WriteCmd>> = std::sync::OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<WriteCmd>();
        std::thread::Builder::new()
            .name("history-writer".into())
            .spawn(move || run_writer(rx, &History::path()))
            .ok();
        tx
    })
}

/// Writes the newest queued snapshot, and only if it differs from the last one written.
/// shortcut: with "keep history after restart" every copy still rewrites the whole file;
/// store images as separate files if that gets too slow.
fn run_writer(rx: std::sync::mpsc::Receiver<WriteCmd>, path: &std::path::Path) {
    let mut written: Option<History> = None;
    while let Ok(cmd) = rx.recv() {
        let (mut newest, mut waiting) = (None, Vec::new());
        for cmd in std::iter::once(cmd).chain(rx.try_iter()) {
            match cmd {
                WriteCmd::Write(h) => newest = Some(h),
                WriteCmd::Flush(done) => waiting.push(done),
            }
        }
        if let Some(h) = newest
            && written.as_ref() != Some(&h)
            && write(path, &h)
        {
            written = Some(h);
        }
        for done in waiting {
            let _ = done.send(());
        }
    }
}

/// Queues a history snapshot for the dedicated writer thread.
pub fn save_async(snapshot: History) {
    let _ = writer().send(WriteCmd::Write(snapshot));
}

/// Waits until all queued history writes have completed (used before process exit).
pub fn flush() {
    let (tx, rx) = std::sync::mpsc::channel();
    if writer().send(WriteCmd::Flush(tx)).is_ok() {
        let _ = rx.recv_timeout(std::time::Duration::from_secs(2));
    }
}

/// Returns whether the file now holds `h`.
fn write(path: &std::path::Path, h: &History) -> bool {
    let saved = postcard::to_allocvec(h).map_err(|e| e.to_string()).and_then(|bytes| {
        let data = protect(bytes).ok_or("encryption failed")?;
        crate::config::write_atomic(path, &data, true).map_err(|e| e.to_string())
    });
    if let Err(e) = &saved {
        eprintln!("open-clipboard: cannot save {}: {e}", path.display());
    }
    saved.is_ok()
}

/// Keeps only the `keep` newest `history.bin.bak-<time>` files next to `path`.
fn prune_backups(path: &std::path::Path, keep: usize) {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else { return };
    let prefix = format!("{name}.bak-");
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut baks: Vec<(u64, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().into_string().ok()?;
            let t = n.strip_prefix(&prefix)?.parse().ok()?;
            Some((t, e.path()))
        })
        .collect();
    baks.sort_by_key(|b| std::cmp::Reverse(b.0));
    for (_, p) in baks.into_iter().skip(keep) {
        let _ = std::fs::remove_file(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(s: &str) -> Content {
        Content::Text { text: s.into(), html: None }
    }

    #[test]
    fn dedupe_pin_trim_clear() {
        let mut h = History::default();
        assert!(h.add(t("a"), 2));
        assert!(h.add(t("b"), 2));
        assert!(!h.add(t("b"), 2)); // already on top
        assert!(h.add(t("a"), 2)); // moves to top
        assert_eq!(h.items[0].content, t("a"));
        // Same text copied with HTML upgrades in place instead of creating a duplicate card.
        assert!(h.add(Content::Text { text: "a".into(), html: Some("<b>a</b>".into()) }, 2));
        assert_eq!(h.items.len(), 2);
        assert_eq!(h.items[0].content, Content::Text { text: "a".into(), html: Some("<b>a</b>".into()) });
        let a = h.items[0].id;
        h.toggle_pin(a);
        h.add(t("c"), 2);
        h.add(t("d"), 2); // b falls off, pinned a stays
        let texts: Vec<_> = h.items.iter().map(|i| i.content.clone()).collect();
        assert_eq!(texts, vec![t("d"), t("c"), Content::Text { text: "a".into(), html: Some("<b>a</b>".into()) }]);
        h.clear_unpinned();
        assert_eq!(h.items.len(), 1);
        assert!(!h.add(t("   "), 2));
    }

    #[test]
    fn only_changes_to_saved_items_are_written() {
        let dir = std::env::temp_dir().join(format!("oc-writer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("history.bin");
        let (tx, rx) = std::sync::mpsc::channel();
        let p = path.clone();
        let thread = std::thread::spawn(move || run_writer(rx, &p));
        // Saves `h` like the app does and tells whether the file was written.
        let written = |h: &History, keep_unpinned| {
            let _ = std::fs::remove_file(&path);
            let (done, wait) = std::sync::mpsc::channel();
            tx.send(WriteCmd::Write(h.snapshot(keep_unpinned))).unwrap();
            tx.send(WriteCmd::Flush(done)).unwrap();
            wait.recv().unwrap();
            path.exists()
        };
        let mut h = History::default();
        h.add(t("pinned"), 5);
        h.toggle_pin(h.items[0].id);
        assert!(written(&h, false), "the first save always writes");
        h.add(t("copy"), 5);
        assert!(!written(&h, false), "a plain copy changes nothing on disk");
        assert!(written(&h, true), "it does when the whole history is kept");
        assert!(written(&h, false), "switching that off removes the copy again");
        assert_eq!(History::load_from(&path, true).items.len(), 1);
        h.add(Content::Text { text: "pinned".into(), html: Some("<b>pinned</b>".into()) }, 5);
        assert!(written(&h, false), "new formatting of a pinned entry");
        assert_eq!(History::load_from(&path, true), h.snapshot(false));
        drop(tx);
        thread.join().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unreadable_file_is_kept_aside() {
        let dir = std::env::temp_dir().join(format!("oc-hist-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("history.bin");
        std::fs::write(&path, [0xFFu8; 7]).unwrap();
        assert!(History::load_from(&path, true).items.is_empty());
        assert!(!path.exists());
        let kept: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        assert!(kept.iter().any(|n| n.starts_with("history.bin.bak-")), "{kept:?}");
        // Old backups are cleaned up: only the two newest stay.
        for t in [1u64, 2, 3] {
            std::fs::write(dir.join(format!("history.bin.bak-{t}")), b"x").unwrap();
        }
        std::fs::write(dir.join("unrelated.bak-1"), b"x").unwrap();
        prune_backups(&path, 2);
        let mut kept: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        kept.sort();
        assert_eq!(kept.len(), 3, "{kept:?}");
        assert!(!kept.contains(&"history.bin.bak-1".to_string()) && !kept.contains(&"history.bin.bak-2".to_string()), "{kept:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
