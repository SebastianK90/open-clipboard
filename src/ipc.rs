//! Single instance + remote control: `open-clipboard` (again) toggles the running popup.
//! On Wayland this is what a desktop shortcut can run if the portal shortcut is unavailable.
use crate::events::{self, AppEvent, Panel};
#[cfg(unix)]
use std::io::{BufRead, BufReader};
use std::io::{Read, Write};

const MAX_CMD_BYTES: u64 = 128;

fn dispatch(line: &str) {
    match line.trim() {
        "toggle" | "clipboard" => events::send(AppEvent::Toggle(Panel::Clipboard)),
        "emoji" => events::send(AppEvent::Toggle(Panel::Emoji)),
        "settings" => events::send(AppEvent::Settings),
        "quit" => events::send(AppEvent::Quit),
        "debug-on" => crate::debug::apply(true),
        "debug-off" => crate::debug::apply(false),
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
    use interprocess::local_socket::{GenericNamespaced, ListenerOptions, Name, Stream, prelude::*};
    use interprocess::os::windows::local_socket::ListenerOptionsExt;
    use interprocess::os::windows::security_descriptor::{AsSecurityDescriptorExt, BorrowedSecurityDescriptor, SecurityDescriptor};
    use std::time::{Duration, Instant};

    /// Returns the current Windows user's SID string (e.g. "S-1-5-21-...-1001").
    fn current_user_sid() -> Option<String> {
        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree};
        use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
        use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        unsafe {
            let mut tok: HANDLE = std::ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok) == 0 || tok.is_null() {
                return None;
            }
            let mut needed = 0u32;
            GetTokenInformation(tok, TokenUser, std::ptr::null_mut(), 0, &mut needed);
            if needed == 0 {
                CloseHandle(tok);
                return None;
            }
            let mut buf = vec![0u8; needed as usize];
            let ok = GetTokenInformation(tok, TokenUser, buf.as_mut_ptr().cast(), needed, &mut needed) != 0;
            CloseHandle(tok);
            if !ok {
                return None;
            }
            let user = &*(buf.as_ptr() as *const TOKEN_USER);
            let mut sid_ptr: *mut u16 = std::ptr::null_mut();
            if ConvertSidToStringSidW(user.User.Sid, &mut sid_ptr) == 0 || sid_ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while *sid_ptr.add(len) != 0 {
                len += 1;
            }
            let sid = String::from_utf16_lossy(std::slice::from_raw_parts(sid_ptr, len));
            LocalFree(sid_ptr.cast());
            (!sid.is_empty()).then_some(sid)
        }
    }

    /// Owner-only security descriptor granting access only to the current user SID and SYSTEM.
    fn owner_only_sd(sid: &str) -> Option<SecurityDescriptor> {
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
        use windows_sys::Win32::Security::PSECURITY_DESCRIPTOR;
        let sddl: Vec<u16> = format!("D:P(A;;GA;;;{sid})(A;;GA;;;SY)\0").encode_utf16().collect();
        let mut raw: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        unsafe {
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut raw, std::ptr::null_mut()) == 0 || raw.is_null() {
                return None;
            }
            let sd = BorrowedSecurityDescriptor::from_ptr(raw).to_owned_sd().ok();
            LocalFree(raw);
            sd
        }
    }

    fn name() -> std::io::Result<Name<'static>> {
        let id = current_user_sid()
            .or_else(|| std::env::var("USERNAME").ok())
            .unwrap_or_default();
        format!("open-clipboard-{id}.sock").to_ns_name::<GenericNamespaced>().map(|n| n.into_owned())
    }

    pub fn send(cmd: &str) -> bool {
        let Ok(mut s) = name().and_then(Stream::connect) else { return false };
        s.write_all(format!("{cmd}\n").as_bytes()).is_ok()
    }

    fn read_line_bounded(mut conn: Stream) -> Option<String> {
        let _ = conn.set_nonblocking(true);
        let deadline = Instant::now() + Duration::from_millis(500);
        let mut buf = Vec::with_capacity(MAX_CMD_BYTES as usize);
        let mut chunk = [0u8; 64];
        loop {
            match conn.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    let take = n.min(MAX_CMD_BYTES as usize - buf.len());
                    buf.extend_from_slice(&chunk[..take]);
                    if buf.contains(&b'\n') || buf.len() >= MAX_CMD_BYTES as usize {
                        break;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        return None;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => return None,
            }
        }
        String::from_utf8(buf).ok()
    }

    pub fn serve() -> std::io::Result<()> {
        let mut opts = ListenerOptions::new().name(name()?);
        if let Some(sd) = current_user_sid().and_then(|sid| owner_only_sd(&sid)) {
            opts = opts.security_descriptor(sd);
        }
        let listener = opts.create_sync()?;
        std::thread::spawn(move || {
            for conn in listener.incoming().flatten() {
                if let Some(line) = read_line_bounded(conn) {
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
