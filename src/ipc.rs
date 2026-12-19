//! Single instance + remote control: `open-clipboard` (again) toggles the running popup.
//! On Wayland this is what a desktop shortcut can run if the portal shortcut is unavailable.
use crate::events::{self, AppEvent, Panel};
use std::io::{BufRead, BufReader, Read, Write};

const MAX_CMD_BYTES: u64 = 128;

fn dispatch(line: &str) {
    match line.trim() {
        "toggle" | "clipboard" => events::send(AppEvent::Toggle(Panel::Clipboard)),
        "emoji" => events::send(AppEvent::Toggle(Panel::Emoji)),
        "settings" => events::send(AppEvent::Settings),
        "quit" => events::send(AppEvent::Quit),
        _ => {}
    }
}

#[cfg(unix)]
mod imp {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;
    use std::time::Duration;

    /// Placed in the owner-only XDG runtime dir (or 0700 data_dir), never a world-accessible namespace.
    fn socket_path() -> PathBuf {
        dirs::runtime_dir().unwrap_or_else(crate::config::data_dir).join("open-clipboard.sock")
    }

    pub fn send(cmd: &str) -> bool {
        let Ok(mut s) = UnixStream::connect(socket_path()) else { return false };
        let _ = s.set_write_timeout(Some(Duration::from_millis(500)));
        s.write_all(format!("{cmd}\n").as_bytes()).is_ok()
    }

    pub fn serve() -> std::io::Result<()> {
        let path = socket_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        // Only called after send("toggle") returned false, so any existing file is stale.
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path)?;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        std::thread::spawn(move || {
            for conn in listener.incoming().flatten() {
                let _ = conn.set_read_timeout(Some(Duration::from_millis(500)));
                let mut line = String::new();
                if BufReader::new(conn.take(MAX_CMD_BYTES)).read_line(&mut line).is_ok() {
                    dispatch(&line);
                }
            }
        });
        Ok(())
    }
}

#[cfg(not(unix))]
mod imp {
    use super::*;
    use interprocess::local_socket::{prelude::*, GenericNamespaced, ListenerOptions, Name, Stream};

    fn name() -> std::io::Result<Name<'static>> {
        let user = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default();
        format!("open-clipboard-{user}.sock").to_ns_name::<GenericNamespaced>().map(|n| n.into_owned())
    }

    pub fn send(cmd: &str) -> bool {
        let Ok(mut s) = name().and_then(Stream::connect) else { return false };
        s.write_all(format!("{cmd}\n").as_bytes()).is_ok()
    }

    pub fn serve() -> std::io::Result<()> {
        let listener = ListenerOptions::new().name(name()?).create_sync()?;
        std::thread::spawn(move || {
            for conn in listener.incoming().flatten() {
                let mut line = String::new();
                if BufReader::new(conn.take(MAX_CMD_BYTES)).read_line(&mut line).is_ok() {
                    dispatch(&line);
                }
            }
        });
        Ok(())
    }
}

/// Sends a command to a running instance. Returns false if none is running.
pub fn send(cmd: &str) -> bool {
    imp::send(cmd)
}

pub fn serve() -> std::io::Result<()> {
    imp::serve()
}
