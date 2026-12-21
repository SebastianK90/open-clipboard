//! Debug logging: `OC_DEBUG=1` (stderr) or `open-clipboard debug on` (persistent, logs to a file,
//! which is the only way to see anything from the Windows release build).
//! Never log clipboard content, typed text or API keys.
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);

/// Milliseconds since startup, to time steps in the log.
pub fn ms() -> u128 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis()
}

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Marker file: its presence turns debug logging on at startup.
fn marker() -> PathBuf {
    crate::config::config_dir().join("debug")
}

pub fn log_path() -> PathBuf {
    crate::config::data_dir().join("debug.log")
}

/// Called once at startup.
pub fn init() {
    ms();
    if marker().exists() {
        apply(true);
    } else if std::env::var_os("OC_DEBUG").is_some() {
        ON.store(true, Ordering::Relaxed);
    }
}

/// `open-clipboard debug on|off`: persists the choice (takes effect at once in a running instance via IPC).
pub fn set(enable: bool) -> Result<(), String> {
    if enable {
        std::fs::write(marker(), b"").map_err(|e| e.to_string())
    } else {
        std::fs::remove_file(marker()).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }).map_err(|e| e.to_string())
    }
}

/// Turns logging on (into the log file) or off in this process.
pub fn apply(enable: bool) {
    if enable && !on() {
        redirect_stderr();
        eprintln!("open-clipboard {}: debug log started", env!("CARGO_PKG_VERSION"));
    }
    ON.store(enable, Ordering::Relaxed);
}

fn redirect_stderr() {
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let Ok(f) = opts.open(log_path()) else { return };
    trim_log();
    static WATCH: std::sync::Once = std::sync::Once::new();
    WATCH.call_once(|| {
        let _ = std::thread::Builder::new().name("debug-log-trim".into()).spawn(|| loop {
            std::thread::sleep(std::time::Duration::from_secs(30));
            if on() {
                trim_log();
            }
        });
    });
    #[cfg(unix)]
    unsafe {
        use std::os::fd::IntoRawFd;
        let fd = f.into_raw_fd();
        libc::dup2(fd, 2);
        libc::close(fd);
    }
    #[cfg(windows)]
    unsafe {
        use std::os::windows::io::IntoRawHandle;
        // Rust looks the handle up on every write, so eprintln! now goes to the file.
        windows_sys::Win32::System::Console::SetStdHandle(windows_sys::Win32::System::Console::STD_ERROR_HANDLE, f.into_raw_handle() as _);
    }
}

/// Starts the log fresh once it passes 10 MiB. stderr is opened in append mode, so later
/// writes land at the new end of the file.
fn trim_log() {
    if let Ok(f) = std::fs::OpenOptions::new().write(true).open(log_path())
        && f.metadata().is_ok_and(|m| m.len() > MAX_LOG)
    {
        let _ = f.set_len(0);
    }
}

const MAX_LOG: u64 = 10 << 20;

/// Windows release builds have no console: show CLI output in the terminal that started us.
pub fn attach_console() {
    #[cfg(all(windows, not(debug_assertions)))]
    unsafe {
        windows_sys::Win32::System::Console::AttachConsole(windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS);
    }
}
