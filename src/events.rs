//! One channel from all background threads (clipboard, hotkeys, IPC) into the UI.
use crate::history::Content;
pub use crate::hotkey::Panel;
use iced::futures::stream;
use iced::Subscription;
use std::sync::{Mutex, OnceLock};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

#[derive(Debug, Clone)]
pub enum AppEvent {
    /// Show or hide the popup on the given panel.
    Toggle(Panel),
    /// Open the popup on the settings page (tray menu, `settings` command).
    Settings,
    Clipboard(Content),
    /// Another app put something on the clipboard that must not be read (password manager).
    ClipboardHidden,
    #[cfg_attr(windows, allow(dead_code))]
    ClipboardCleared,
    Quit,
}

static TX: OnceLock<UnboundedSender<AppEvent>> = OnceLock::new();
static RX: Mutex<Option<UnboundedReceiver<AppEvent>>> = Mutex::new(None);

pub fn init() {
    let (tx, rx) = mpsc::unbounded_channel();
    let _ = TX.set(tx);
    *RX.lock().unwrap() = Some(rx);
}

pub fn send(ev: AppEvent) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(ev);
    }
}

pub fn subscription() -> Subscription<AppEvent> {
    Subscription::run(|| {
        let rx = RX.lock().unwrap().take();
        stream::unfold(rx, |rx| async move {
            let mut rx = rx?;
            let ev = rx.recv().await?;
            Some((ev, Some(rx)))
        })
    })
}
