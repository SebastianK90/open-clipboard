//! xdg-desktop-portal integration for Wayland (KDE Plasma, GNOME, Hyprland, ...):
//! - RemoteDesktop: sends the paste keystroke into the focused app (auto-paste).
//!   Desktop asks once; "allow without asking again" yields a restore token we keep.
//! - Clipboard: attached to the RemoteDesktop session on compositors without
//!   ext-data-control / wlr-data-control (e.g. GNOME Mutter 48), giving full native
//!   Wayland clipboard history and copy/paste without XWayland or focus stealing.
//! - GlobalShortcuts: system-wide shortcuts, changeable in the desktop's settings.
use crate::events::{self, AppEvent, Panel};
use crate::history::Content;
use crate::hotkey::Combo;
use ashpd::desktop::clipboard::{Clipboard, SetSelectionOptions};
use ashpd::desktop::global_shortcuts::{BindShortcutsOptions, GlobalShortcuts, NewShortcut};
use ashpd::desktop::remote_desktop::{DeviceType, KeyState, RemoteDesktop, SelectDevicesOptions};
use ashpd::desktop::{PersistMode, Session};
use iced::futures::StreamExt;
use std::collections::HashMap;
use std::fs::File;
use std::os::fd::OwnedFd;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::runtime::Runtime;
use tokio::sync::{Mutex, OnceCell};
use zbus::{OwnedObjectPath, OwnedVariant};

pub const APP_ID: &str = "io.github.open_clipboard";

const TEXT_MIMES: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING", "TEXT"];
const IMAGE_MIMES: [&str; 4] = ["image/png", "image/jpeg", "image/bmp", "image/x-bmp"];

static RT: OnceLock<Runtime> = OnceLock::new();
static REGISTERED: OnceCell<()> = OnceCell::const_new();
/// Serializes startup portal dialogs on GNOME so RemoteDesktop and GlobalShortcuts never overlap.
static GNOME_DIALOG_LOCK: Mutex<()> = Mutex::const_new(());

fn is_gnome() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_ascii_uppercase().contains("GNOME"))
}

fn debug_on() -> bool {
    crate::debug::on()
}

struct RdSession {
    proxy: RemoteDesktop,
    session: Session<RemoteDesktop>,
    clipboard: Option<Clipboard>,
    clip_task: std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
}

/// Puts `new` in place and ends the old session. Its clipboard watcher holds an `Arc` to the
/// session, so it never stops by itself.
fn replace_rd(current: &mut Option<Arc<RdSession>>, new: Option<Arc<RdSession>>) {
    // The watcher of a new session has already set this.
    if new.as_ref().is_none_or(|n| n.clipboard.is_none()) {
        CLIP_ACTIVE.store(false, Ordering::Relaxed);
        CLIP_OWNED.store(false, Ordering::Relaxed);
    }
    if let Some(old) = std::mem::replace(current, new) {
        if let Some(t) = old.clip_task.lock().unwrap_or_else(|e| e.into_inner()).take() {
            t.abort();
        }
        rt().spawn(async move {
            let _ = old.session.close().await;
        });
    }
}

static RD: Mutex<Option<Arc<RdSession>>> = Mutex::const_new(None);
static WANT_CLIPBOARD: AtomicBool = AtomicBool::new(false);
static RESTORE_EMPTY: AtomicBool = AtomicBool::new(false);
static CLIP_ACTIVE: AtomicBool = AtomicBool::new(false);
/// Serializes `SetSelection` and `SelectionRead` so we never call `SelectionRead` while we own
/// the selection (which triggers a SIGSEGV in `xdg-desktop-portal-gnome` 48.0).
static CLIP_IO: Mutex<()> = Mutex::const_new(());
static CLIP_OWNED: AtomicBool = AtomicBool::new(false);
static OWN_PENDING: AtomicU32 = AtomicU32::new(0);
static LAST_SET_AT: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
static CLIP_PAYLOAD: std::sync::Mutex<Vec<(String, Arc<[u8]>)>> = std::sync::Mutex::new(Vec::new());
static CLIP_TEXT_MIME: std::sync::Mutex<Option<&'static str>> = std::sync::Mutex::new(None);

type GsState = (GlobalShortcuts, Session<GlobalShortcuts>, tokio::task::JoinHandle<()>);
static GS: Mutex<Option<GsState>> = Mutex::const_new(None);

fn rt() -> &'static Runtime {
    RT.get_or_init(|| tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("tokio runtime"))
}

/// Tells the portal which .desktop file we are, so dialogs and settings show our name.
async fn register() {
    REGISTERED
        .get_or_init(|| async {
            if let Ok(id) = ashpd::AppID::try_from(APP_ID) {
                match ashpd::register_host_app(id).await {
                    Ok(()) if debug_on() => eprintln!("[portal] Registry.Register({APP_ID}) ok"),
                    Ok(()) => {}
                    Err(e) => eprintln!("open-clipboard: portal registry: {e}"),
                }
            }
        })
        .await;
}

fn token_path() -> std::path::PathBuf {
    crate::config::data_dir().join("portal-restore-token")
}

pub fn clipboard_active() -> bool {
    CLIP_ACTIVE.load(Ordering::Relaxed)
}

/// Extracts `mime_types` from `SelectionOwnerChanged` options, accepting both the spec `as`
/// and GNOME 48's `(as)` 1-tuple wire format (`xdg-desktop-portal-gnome` 48 `clipboard.c`).
fn parse_mime_types(v: &OwnedVariant) -> Vec<String> {
    if let Ok(c) = v.try_clone()
        && let Ok(list) = Vec::<String>::try_from(c)
    {
        return list;
    }
    if let Ok(c) = v.try_clone()
        && let Ok((list,)) = <(Vec<String>,)>::try_from(c)
    {
        return list;
    }
    Vec::new()
}

async fn open_rd_once(want_clipboard: bool, use_token: bool) -> Result<(Arc<RdSession>, bool), String> {
    register().await;
    let proxy = RemoteDesktop::new().await.map_err(|e| e.to_string())?;
    let session = proxy.create_session(Default::default()).await.map_err(|e| e.to_string())?;
    let token = if use_token {
        std::fs::read_to_string(token_path()).ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
    } else {
        None
    };
    let had_token = token.is_some();

    let cb = if want_clipboard {
        match Clipboard::new().await {
            Ok(cb) => match cb.request(&session, Default::default()).await {
                Ok(()) => {
                    if debug_on() {
                        eprintln!("[portal] RequestClipboard ok");
                    }
                    Some(cb)
                }
                Err(e) => {
                    eprintln!("open-clipboard: Clipboard portal request failed ({e})");
                    None
                }
            },
            Err(e) => {
                eprintln!("open-clipboard: Clipboard portal unavailable ({e})");
                None
            }
        }
    } else {
        None
    };

    proxy
        .select_devices(
            &session,
            SelectDevicesOptions::default()
                .set_devices(DeviceType::KEYBOARD)
                .set_persist_mode(PersistMode::ExplicitlyRevoked)
                .set_restore_token(token.as_deref()),
        )
        .await
        .map_err(|e| e.to_string())?
        .response()
        .map_err(|e| e.to_string())?;

    let started = proxy.start(&session, None, Default::default()).await.map_err(|e| e.to_string())?;
    let resp = started.response().map_err(|e| e.to_string())?;
    // Any non-empty token counts: KDE's are not UUIDs.
    if let Some(t) = resp.restore_token().filter(|t| !t.is_empty()) {
        let _ = crate::config::write_atomic(&token_path(), t.as_bytes(), true);
    }
    if debug_on() {
        eprintln!("[portal] RemoteDesktop started: devices={:?}, clipboard_enabled={}", resp.devices(), resp.is_clipboard_enabled());
    }
    if !resp.devices().contains(DeviceType::KEYBOARD) {
        let _ = session.close().await;
        return Err("keyboard access not granted".into());
    }
    let cb_ok = cb.is_some() && resp.is_clipboard_enabled();
    if want_clipboard && cb.is_some() && !cb_ok && had_token {
        // A restore token saved before clipboard support was requested may only authorize keyboard.
        let _ = session.close().await;
        return Err("stale-token-no-clipboard".into());
    }
    // GNOME's RemoteDesktop session can drop its very first key event; warm it up with a harmless Control tap.
    if is_gnome() {
        let _ = proxy.notify_keyboard_keysym(&session, 0xffe3, KeyState::Pressed, Default::default()).await;
        let _ = proxy.notify_keyboard_keysym(&session, 0xffe3, KeyState::Released, Default::default()).await;
    }

    let state = Arc::new(RdSession {
        proxy,
        session,
        clipboard: if cb_ok { cb } else { None },
        clip_task: std::sync::Mutex::new(None),
    });
    if cb_ok {
        start_portal_clipboard(state.clone());
    }
    Ok((state, cb_ok))
}

async fn open_rd(want_clipboard: bool) -> Result<Arc<RdSession>, String> {
    let _dialog = if is_gnome() { Some(GNOME_DIALOG_LOCK.lock().await) } else { None };
    match open_rd_once(want_clipboard, true).await {
        Ok((s, _)) => Ok(s),
        Err(e) if e == "stale-token-no-clipboard" => {
            let _ = std::fs::remove_file(token_path());
            open_rd_once(want_clipboard, false).await.map(|(s, _)| s)
        }
        Err(e) => Err(e),
    }
}

fn own_selection_pending() -> bool {
    if OWN_PENDING.load(Ordering::Relaxed) == 0 {
        return false;
    }
    let recent = LAST_SET_AT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some_and(|t| t.elapsed() < Duration::from_millis(500));
    if !recent {
        OWN_PENDING.store(0, Ordering::Relaxed);
    }
    recent
}

fn own_clipboard_text() -> Option<String> {
    let payload = CLIP_PAYLOAD.lock().unwrap_or_else(|e| e.into_inner());
    TEXT_MIMES
        .iter()
        .find_map(|m| payload.iter().find(|(k, _)| k == m))
        .and_then(|(_, b)| String::from_utf8(b.to_vec()).ok())
}

/// A session's D-Bus object path. ashpd keeps `Session::path` private but serialises a
/// session as exactly that path.
fn session_path<T: ashpd::desktop::SessionPortal>(s: &Session<T>) -> Option<String> {
    serde_json::to_value(s).ok()?.as_str().map(str::to_owned)
}

fn start_portal_clipboard(rd: Arc<RdSession>) {
    CLIP_ACTIVE.store(true, Ordering::Relaxed);
    CLIP_OWNED.store(false, Ordering::Relaxed);
    OWN_PENDING.store(0, Ordering::Relaxed);
    *LAST_SET_AT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let watcher_rd = rd.clone();
    let handle = rt().spawn(async move {
        let Some(cb) = watcher_rd.clipboard.as_ref() else {
            return;
        };
        // Subscribe to the raw D-Bus signal so we accept both `as` (spec) and GNOME 48's `(as)`.
        let Ok(mut changed) = cb.receive_signal("SelectionOwnerChanged").await else {
            CLIP_ACTIVE.store(false, Ordering::Relaxed);
            return;
        };
        let Ok(transfer) = cb.receive_selection_transfer::<RemoteDesktop>().await else {
            CLIP_ACTIVE.store(false, Ordering::Relaxed);
            return;
        };
        let mut transfer = std::pin::pin!(transfer);
        let Some(expected_path) = session_path(&watcher_rd.session) else {
            CLIP_ACTIVE.store(false, Ordering::Relaxed);
            return;
        };
        // Mutter emits a brief empty selection right before replacing the clipboard on copy;
        // debounce so we only restore genuinely cleared clipboards (e.g. when a source app exits).
        let mut clear_deadline: Option<Pin<Box<tokio::time::Sleep>>> = None;
        loop {
            tokio::select! {
                Some(sig) = changed.next() => {
                    let Ok((sess_path, opts)): Result<(OwnedObjectPath, HashMap<String, OwnedVariant>), _> = sig.body().deserialize() else {
                        if debug_on() {
                            eprintln!("[portal] SelectionOwnerChanged deserialize failed");
                        }
                        continue;
                    };
                    if sess_path.as_str() != expected_path {
                        continue;
                    }
                    let session_is_owner = opts.get("session_is_owner").and_then(|v| bool::try_from(v).ok());
                    let mimes = opts.get("mime_types").map(parse_mime_types).unwrap_or_default();
                    if debug_on() {
                        eprintln!("[portal] SelectionOwnerChanged: owner={session_is_owner:?}, mimes={mimes:?}");
                    }
                    let text_mime = TEXT_MIMES.iter().copied().find(|m| mimes.iter().any(|x| x == m));
                    *CLIP_TEXT_MIME.lock().unwrap_or_else(|e| e.into_inner()) = text_mime;

                    let io = CLIP_IO.lock().await;
                    if session_is_owner == Some(true) {
                        clear_deadline = None;
                        CLIP_OWNED.store(true, Ordering::Relaxed);
                        OWN_PENDING.store(OWN_PENDING.load(Ordering::Relaxed).saturating_sub(1), Ordering::Relaxed);
                        continue;
                    }
                    // Ignore stale external signals queued before our own SetSelection took ownership;
                    // calling SelectionRead while we own the selection crashes xdg-desktop-portal-gnome 48.0.
                    if own_selection_pending() {
                        if debug_on() {
                            eprintln!("[portal] skipping SelectionRead while own SetSelection is pending");
                        }
                        continue;
                    }
                    if mimes.is_empty() {
                        CLIP_OWNED.store(false, Ordering::Relaxed);
                        if RESTORE_EMPTY.load(Ordering::Relaxed) {
                            clear_deadline = Some(Box::pin(tokio::time::sleep(Duration::from_millis(150))));
                        }
                        continue;
                    }
                    clear_deadline = None;
                    CLIP_OWNED.store(false, Ordering::Relaxed);
                    if mimes.iter().any(|m| m == "x-kde-passwordManagerHint") {
                        events::send(AppEvent::ClipboardHidden);
                        continue;
                    }
                    if let Some(t) = text_mime {
                        let has_html = mimes.iter().any(|m| m == "text/html");
                        let text_fd = cb.selection_read(&watcher_rd.session, t).await.ok();
                        let html_fd = if has_html {
                            cb.selection_read(&watcher_rd.session, "text/html").await.ok()
                        } else {
                            None
                        };
                        drop(io);
                        tokio::task::spawn_blocking(move || {
                            let Some(text) = text_fd.and_then(|fd| crate::clip::read_pipe(File::from(OwnedFd::from(fd)))).and_then(|b| String::from_utf8(b).ok()) else {
                                return;
                            };
                            let html = html_fd.and_then(|fd| crate::clip::read_pipe(File::from(OwnedFd::from(fd)))).and_then(|b| String::from_utf8(b).ok());
                            let c = Content::Text { text, html };
                            if !crate::clip::take_ignored(c.hash64()) {
                                events::send(AppEvent::Clipboard(c));
                            }
                        });
                    } else if let Some(m) = IMAGE_MIMES.iter().copied().find(|m| mimes.iter().any(|x| x == m)) {
                        let png = m == "image/png";
                        let fd = cb.selection_read(&watcher_rd.session, m).await.ok();
                        drop(io);
                        if let Some(fd) = fd {
                            tokio::task::spawn_blocking(move || {
                                if let Some(c) = crate::clip::read_pipe(File::from(OwnedFd::from(fd))).and_then(|b| crate::clip::encoded_to_content(&b, png))
                                    && !crate::clip::take_ignored(c.hash64())
                                {
                                    events::send(AppEvent::Clipboard(c));
                                }
                            });
                        }
                    }
                }
                _ = async {
                    match clear_deadline.as_mut() {
                        Some(s) => s.as_mut().await,
                        None => std::future::pending().await,
                    }
                } => {
                    clear_deadline = None;
                    if RESTORE_EMPTY.load(Ordering::Relaxed) && !CLIP_OWNED.load(Ordering::Relaxed) {
                        events::send(AppEvent::ClipboardCleared);
                    }
                }
                Some((sess, mime, serial)) = transfer.next() => {
                    if session_path(&sess).as_deref() != Some(expected_path.as_str()) {
                        continue;
                    }
                    if debug_on() {
                        eprintln!("[portal] SelectionTransfer: mime={mime}, serial={serial}");
                    }
                    let data = CLIP_PAYLOAD
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .iter()
                        .find(|(m, _)| *m == mime)
                        .map(|(_, d)| d.clone());
                    let Ok(fd) = cb.selection_write(&watcher_rd.session, serial).await else {
                        continue;
                    };
                    let ok = match data {
                        Some(bytes) => tokio::task::spawn_blocking(move || {
                            crate::clip::write_pipe(File::from(OwnedFd::from(fd)), &bytes)
                        })
                        .await
                        .unwrap_or(false),
                        None => {
                            drop(OwnedFd::from(fd));
                            false
                        }
                    };
                    let _ = cb.selection_write_done(&watcher_rd.session, serial, ok).await;
                }
                else => break,
            }
        }
        CLIP_ACTIVE.store(false, Ordering::Relaxed);
        CLIP_OWNED.store(false, Ordering::Relaxed);
    });
    *rd.clip_task.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
}

pub fn set_clipboard_content(c: Content) {
    set_clipboard_payload(match c {
        Content::Text { text, html } => {
            let t: Arc<[u8]> = Arc::from(text.into_bytes());
            let mut v: Vec<_> = TEXT_MIMES.iter().map(|m| (m.to_string(), t.clone())).collect();
            if let Some(h) = html {
                v.push(("text/html".into(), Arc::from(h.into_bytes())));
            }
            v
        }
        Content::Image { png, .. } => vec![("image/png".into(), png)],
    });
}

pub fn set_clipboard_payload(payload: Vec<(String, Arc<[u8]>)>) {
    let mimes: Vec<String> = payload.iter().map(|(m, _)| m.clone()).collect();
    *CLIP_PAYLOAD.lock().unwrap_or_else(|e| e.into_inner()) = payload;
    rt().spawn(async move {
        let _io = CLIP_IO.lock().await;
        let rd = RD.lock().await.clone();
        let Some(rd) = rd else { return };
        let Some(cb) = rd.clipboard.as_ref() else { return };
        let refs: Vec<&str> = mimes.iter().map(String::as_str).collect();
        if cb.set_selection(&rd.session, SetSelectionOptions::default().set_mime_types(&refs)).await.is_ok() {
            CLIP_OWNED.store(true, Ordering::Relaxed);
            OWN_PENDING.fetch_add(1, Ordering::Relaxed);
            *LAST_SET_AT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        }
    });
}

pub async fn get_clipboard_text() -> Option<String> {
    rt().spawn(async move {
        let io = CLIP_IO.lock().await;
        if CLIP_OWNED.load(Ordering::Relaxed) {
            return own_clipboard_text();
        }
        let rd = RD.lock().await.clone()?;
        let cb = rd.clipboard.as_ref()?;
        let mime = (*CLIP_TEXT_MIME.lock().unwrap_or_else(|e| e.into_inner())).unwrap_or(TEXT_MIMES[0]);
        let fd = cb.selection_read(&rd.session, mime).await.ok()?;
        drop(io);
        tokio::task::spawn_blocking(move || crate::clip::read_pipe(File::from(OwnedFd::from(fd))).and_then(|b| String::from_utf8(b).ok()))
            .await
            .ok()
            .flatten()
    })
    .await
    .ok()
    .flatten()
}

/// Asks for input (and on GNOME/non-data-control compositors, clipboard) permission at startup,
/// so the one-time dialog never interrupts a paste.
pub fn init_remote_desktop(want_clipboard: bool, restore_empty: bool) {
    WANT_CLIPBOARD.store(want_clipboard, Ordering::Relaxed);
    RESTORE_EMPTY.store(restore_empty, Ordering::Relaxed);
    rt().spawn(async move {
        let mut g = RD.lock().await;
        match open_rd(want_clipboard).await {
            Ok(s) => replace_rd(&mut g, Some(s)),
            Err(e) => eprintln!("open-clipboard: RemoteDesktop portal unavailable ({e}); using uinput if permitted"),
        }
    });
}

/// Re-requests RemoteDesktop (and clipboard, if needed) permission after clearing any saved token.
pub fn reinit_remote_desktop() {
    init_remote_desktop(WANT_CLIPBOARD.load(Ordering::Relaxed), RESTORE_EMPTY.load(Ordering::Relaxed));
}

/// A paste is only sent this soon after the pick; later, another window may have the focus.
pub const PASTE_DEADLINE: Duration = Duration::from_secs(2);

/// Presses the keysyms in order and releases them in reverse. Uses the session opened by
/// `init_remote_desktop`; a broken session is reopened once (silently, thanks to the token).
/// Gives up instead of waiting for an open permission dialog, which holds `RD`.
pub async fn send_keysyms(keysyms: Vec<i32>) -> Result<(), String> {
    rt().spawn(async move {
        let start = Instant::now();
        let Ok(mut g) = tokio::time::timeout(Duration::from_secs(1), RD.lock()).await else {
            return Err("waiting for the permission dialog".to_string());
        };
        for attempt in 0..2 {
            if start.elapsed() > PASTE_DEADLINE {
                return Err("permission came too late for this paste".to_string());
            }
            let Some(rd) = g.as_ref() else {
                return Err("no RemoteDesktop permission".to_string());
            };
            let mut ok = true;
            for (k, state) in keysyms.iter().map(|k| (*k, KeyState::Pressed)).chain(keysyms.iter().rev().map(|k| (*k, KeyState::Released))) {
                if rd.proxy.notify_keyboard_keysym(&rd.session, k, state, Default::default()).await.is_err() {
                    ok = false;
                    break;
                }
            }
            if ok {
                return Ok(());
            }
            let new = if attempt == 0 { open_rd(WANT_CLIPBOARD.load(Ordering::Relaxed)).await.ok() } else { None };
            replace_rd(&mut g, new);
        }
        Err("RemoteDesktop session failed".to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

pub fn bind_shortcuts(bindings: Vec<(Combo, Panel)>) {
    rt().spawn(async move {
        if let Err(e) = bind(bindings).await {
            eprintln!("open-clipboard: GlobalShortcuts portal unavailable ({e}); bind `open-clipboard toggle` / `open-clipboard emoji` in your desktop's shortcut settings");
        }
    });
}

async fn bind(bindings: Vec<(Combo, Panel)>) -> Result<(), String> {
    register().await;
    let _dialog = if is_gnome() { Some(GNOME_DIALOG_LOCK.lock().await) } else { None };
    let mut g = GS.lock().await;
    if let Some((_, old, listener)) = g.take() {
        listener.abort();
        let _ = old.close().await;
    }
    if bindings.is_empty() {
        return Ok(());
    }
    let proxy = GlobalShortcuts::new().await.map_err(|e| e.to_string())?;
    let session = proxy.create_session(Default::default()).await.map_err(|e| e.to_string())?;
    let shortcuts: Vec<NewShortcut> = bindings
        .iter()
        .map(|(c, p)| {
            let (id, desc) = match p {
                Panel::Clipboard => ("clipboard", crate::i18n::t("Zwischenablage-Verlauf anzeigen", "Show clipboard history")),
                Panel::Emoji => ("emoji", crate::i18n::t("Emoji-Panel anzeigen", "Show emoji panel")),
            };
            NewShortcut::new(id, desc).preferred_trigger(c.to_xdg().as_str())
        })
        .collect();
    // Always call BindShortcuts on each new session: both KDE (KGlobalAccel) and GNOME
    // require it to activate shortcut delivery for this session.
    match proxy.bind_shortcuts(&session, &shortcuts, None, BindShortcutsOptions::default()).await {
        Ok(req) => match req.response() {
            Ok(bound) => {
                if debug_on() {
                    eprintln!("[portal] GlobalShortcuts bound: {:?}", bound.shortcuts());
                }
                remember_triggers(bound.shortcuts());
            }
            Err(e) => {
                // xdg-desktop-portal-gnome 48.0 forgets to set response=0 in shell_grab_accelerators_done,
                // so it returns response=2 even when GNOME Shell actually grabbed the shortcuts.
                // Query ListShortcuts to populate trigger labels and keep listening for Activated.
                let listed = proxy
                    .list_shortcuts(&session, Default::default())
                    .await
                    .ok()
                    .and_then(|r| r.response().ok());
                if let Some(list) = listed
                    && !list.shortcuts().is_empty()
                {
                    if debug_on() {
                        eprintln!("[portal] GlobalShortcuts bind returned ({e}), active shortcuts: {:?}", list.shortcuts());
                    }
                    remember_triggers(list.shortcuts());
                } else {
                    eprintln!("open-clipboard: GlobalShortcuts bind failed ({e}); bind `open-clipboard toggle` / `open-clipboard emoji` in your desktop settings");
                }
            }
        },
        Err(e) => {
            let _ = session.close().await;
            return Err(e.to_string());
        }
    }
    let mut activated = proxy.receive_activated().await.map_err(|e| e.to_string())?;
    let mut changed = proxy.receive_shortcuts_changed().await.map_err(|e| e.to_string())?;
    let listener = tokio::spawn(async move {
        loop {
            tokio::select! {
                Some(a) = activated.next() => {
                    if debug_on() {
                        eprintln!("[portal] GlobalShortcuts activated: {}", a.shortcut_id());
                    }
                    match a.shortcut_id() {
                        "clipboard" => events::send(AppEvent::Toggle(Panel::Clipboard)),
                        "emoji" => events::send(AppEvent::Toggle(Panel::Emoji)),
                        _ => {}
                    }
                }
                Some(c) = changed.next() => remember_triggers(c.shortcuts()),
                else => break,
            }
        }
    });
    *g = Some((proxy, session, listener));
    Ok(())
}

/// The clipboard shortcut as the desktop actually assigned it (e.g. "Meta+V"), shown next to the title.
static CLIPBOARD_TRIGGER: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Normalizes desktop shortcut descriptions into `+`-separated keycap tokens.
/// KDE already returns e.g. `"Meta+V"`, while GNOME returns `"Press <Super>v"` or `"<Control><Alt>period"`.
fn normalize_trigger_description(raw: &str) -> String {
    let s = raw.trim();
    let Some(start) = s.find('<') else {
        return s.to_string();
    };
    let mut rest = &s[start..];
    let mut parts: Vec<String> = Vec::new();
    while let Some(after_lt) = rest.strip_prefix('<') {
        let Some(end) = after_lt.find('>') else {
            break;
        };
        let token = &after_lt[..end];
        let mapped = match token.to_ascii_lowercase().as_str() {
            "super" | "meta" | "logo" | "mod4" => "Super",
            "control" | "ctrl" | "primary" => "Ctrl",
            "alt" | "mod1" => "Alt",
            "shift" => "Shift",
            _ => token,
        };
        parts.push(mapped.to_string());
        rest = &after_lt[end + 1..];
    }
    let key = rest.trim();
    if !key.is_empty() {
        let formatted = match key.to_ascii_lowercase().as_str() {
            "period" => "Period".to_string(),
            "comma" => "Comma".to_string(),
            "space" => "Space".to_string(),
            _ if key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic() => key.to_ascii_uppercase(),
            _ => {
                let mut k = key.to_string();
                if let Some(first) = k.get_mut(..1) {
                    first.make_ascii_uppercase();
                }
                k
            }
        };
        parts.push(formatted);
    }
    if parts.is_empty() { s.to_string() } else { parts.join("+") }
}

fn remember_triggers(list: &[ashpd::desktop::global_shortcuts::Shortcut]) {
    if let Some(s) = list.iter().find(|s| s.id() == "clipboard") {
        let desc = normalize_trigger_description(s.trigger_description());
        *CLIPBOARD_TRIGGER.lock().unwrap() = Some(desc).filter(|d| !d.is_empty());
    }
}

pub fn clipboard_trigger() -> Option<String> {
    CLIPBOARD_TRIGGER.lock().unwrap().clone()
}

/// Opens the desktop's own dialog for changing our shortcuts (portal v2 on KDE, or GNOME Settings -> Keyboard on GNOME v1).
pub fn configure_shortcuts() {
    rt().spawn(async {
        let g = GS.lock().await;
        if let Some((proxy, session, _)) = g.as_ref()
            && proxy.version() >= 2
        {
            if let Err(e) = proxy.configure_shortcuts(session, None, Default::default()).await {
                eprintln!("open-clipboard: cannot open shortcut settings: {e}");
            }
            return;
        }
        drop(g);
        if is_gnome() {
            let _ = std::process::Command::new("gnome-control-center").arg("keyboard").spawn();
        }
    });
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn paste_does_not_wait_for_an_open_permission_dialog() {
        let _dialog = super::RD.lock().await;
        let sent = tokio::time::timeout(super::PASTE_DEADLINE, super::send_keysyms(vec![0x76])).await;
        assert!(sent.expect("gives up in time").is_err());
    }

    use super::{normalize_trigger_description, parse_mime_types};
    use zbus::{OwnedVariant, Variant};

    #[test]
    fn parses_spec_and_gnome48_tuple_mime_types() {
        let spec: OwnedVariant = Variant::from(vec!["text/plain;charset=utf-8", "text/html"]).try_into().unwrap();
        assert_eq!(parse_mime_types(&spec), vec!["text/plain;charset=utf-8", "text/html"]);

        let gnome48: OwnedVariant = Variant::from((vec!["text/plain;charset=utf-8", "image/png"],)).try_into().unwrap();
        assert_eq!(parse_mime_types(&gnome48), vec!["text/plain;charset=utf-8", "image/png"]);
    }

    #[test]
    fn normalizes_gnome_and_kde_trigger_descriptions() {
        assert_eq!(normalize_trigger_description("Press <Super>v"), "Super+V");
        assert_eq!(normalize_trigger_description("Drücken Sie <Control><Alt>period"), "Ctrl+Alt+Period");
        assert_eq!(normalize_trigger_description("<Primary><Shift>v"), "Ctrl+Shift+V");
        assert_eq!(normalize_trigger_description("Meta+V"), "Meta+V");
    }
}
