//! Single instance + remote control: `open-clipboard` (again) toggles the running popup.
//! On Wayland this is what a desktop shortcut can run if the portal shortcut is unavailable.
use crate::events::{self, AppEvent, Panel};
use interprocess::local_socket::{prelude::*, GenericNamespaced, ListenerOptions, Name, Stream};
use std::io::{BufRead, BufReader, Write};

fn name() -> std::io::Result<Name<'static>> {
    let user = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default();
    format!("open-clipboard-{user}.sock").to_ns_name::<GenericNamespaced>().map(|n| n.into_owned())
}

/// Sends a command to a running instance. Returns false if none is running.
pub fn send(cmd: &str) -> bool {
    let Ok(mut s) = name().and_then(Stream::connect) else { return false };
    s.write_all(format!("{cmd}\n").as_bytes()).is_ok()
}

pub fn serve() -> std::io::Result<()> {
    let listener = ListenerOptions::new().name(name()?).create_sync()?;
    std::thread::spawn(move || {
        for conn in listener.incoming().flatten() {
            let mut line = String::new();
            if BufReader::new(conn).read_line(&mut line).is_err() {
                continue;
            }
            match line.trim() {
                "toggle" | "clipboard" => events::send(AppEvent::Toggle(Panel::Clipboard)),
                "emoji" => events::send(AppEvent::Toggle(Panel::Emoji)),
                "settings" => events::send(AppEvent::Settings),
                "quit" => events::send(AppEvent::Quit),
                _ => {}
            }
        }
    });
    Ok(())
}
