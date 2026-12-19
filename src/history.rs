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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Item {
    pub id: u64,
    pub content: Content,
    pub pinned: bool,
    /// Unix seconds.
    pub time: u64,
    pub hash: u64,
}

#[derive(Default, Serialize, Deserialize)]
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
        if let Some(pos) = self.items.iter().position(|i| i.hash == hash && i.content == content) {
            if pos == 0 {
                return false;
            }
            let mut item = self.items.remove(pos);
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
        let mut h: History = std::fs::read(Self::path())
            .ok()
            .and_then(|b| postcard::from_bytes(&b).ok())
            .unwrap_or_default();
        if !keep_unpinned {
            h.clear_unpinned();
        }
        // Recompute hashes on load so Rust DefaultHasher changes never cause duplicate entries.
        for item in &mut h.items {
            item.hash = item.content.hash64();
        }
        h
    }

    /// Serialises on the caller's thread, writes atomically. Only pinned items unless `keep_unpinned`.
    pub fn snapshot(&self, keep_unpinned: bool) -> Vec<u8> {
        let view = History {
            items: self.items.iter().filter(|i| keep_unpinned || i.pinned).cloned().collect(),
            next_id: self.next_id,
        };
        postcard::to_allocvec(&view).unwrap_or_default()
    }
}

enum WriteCmd {
    Write(Vec<u8>),
    Flush(std::sync::mpsc::Sender<()>),
}

fn writer() -> &'static std::sync::mpsc::Sender<WriteCmd> {
    static TX: std::sync::OnceLock<std::sync::mpsc::Sender<WriteCmd>> = std::sync::OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<WriteCmd>();
        std::thread::Builder::new()
            .name("history-writer".into())
            .spawn(move || {
                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        WriteCmd::Write(bytes) => write_atomic(bytes),
                        WriteCmd::Flush(done) => {
                            let _ = done.send(());
                        }
                    }
                }
            })
            .ok();
        tx
    })
}

/// Queues a history snapshot for ordered atomic writing on the dedicated writer thread.
pub fn save_async(bytes: Vec<u8>) {
    let _ = writer().send(WriteCmd::Write(bytes));
}

/// Waits until all queued history writes have completed (used before process exit).
pub fn flush() {
    let (tx, rx) = std::sync::mpsc::channel();
    if writer().send(WriteCmd::Flush(tx)).is_ok() {
        let _ = rx.recv_timeout(std::time::Duration::from_secs(2));
    }
}

pub fn write_atomic(bytes: Vec<u8>) {
    let path = History::path();
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, bytes).is_ok() {
        // Owner-only: the history can hold anything that was copied (also older files written 0644).
        #[cfg(unix)]
        let _ = std::fs::set_permissions(&tmp, std::os::unix::fs::PermissionsExt::from_mode(0o600));
        let _ = std::fs::rename(&tmp, &path);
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
        let a = h.items[0].id;
        h.toggle_pin(a);
        h.add(t("c"), 2);
        h.add(t("d"), 2); // b falls off, pinned a stays
        let texts: Vec<_> = h.items.iter().map(|i| i.content.clone()).collect();
        assert_eq!(texts, vec![t("d"), t("c"), t("a")]);
        h.clear_unpinned();
        assert_eq!(h.items.len(), 1);
        assert!(!h.add(t("   "), 2));
        let bytes = h.snapshot(false);
        let back: History = postcard::from_bytes(&bytes).unwrap();
        assert_eq!(back.items.len(), 1);
    }
}
