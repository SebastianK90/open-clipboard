//! xdg-desktop-portal integration for Wayland (KDE Plasma, GNOME, Hyprland, ...):
//! - RemoteDesktop: sends the paste keystroke into the focused app (auto-paste).
//!   KDE asks once; "allow without asking again" yields a restore token we keep.
//! - GlobalShortcuts: system-wide shortcuts, changeable in the desktop's settings.
use crate::events::{self, AppEvent, Panel};
use crate::hotkey::Combo;
use ashpd::desktop::global_shortcuts::{BindShortcutsOptions, GlobalShortcuts, NewShortcut};
use ashpd::desktop::remote_desktop::{DeviceType, KeyState, RemoteDesktop, SelectDevicesOptions};
use ashpd::desktop::{PersistMode, Session};
use iced::futures::StreamExt;
use std::sync::OnceLock;
use tokio::runtime::Runtime;
use tokio::sync::{Mutex, OnceCell};

pub const APP_ID: &str = "io.github.open_clipboard";

static RT: OnceLock<Runtime> = OnceLock::new();
static REGISTERED: OnceCell<()> = OnceCell::const_new();
static RD: Mutex<Option<(RemoteDesktop, Session<RemoteDesktop>)>> = Mutex::const_new(None);
static GS: Mutex<Option<(GlobalShortcuts, Session<GlobalShortcuts>, tokio::task::JoinHandle<()>)>> = Mutex::const_new(None);

fn rt() -> &'static Runtime {
    RT.get_or_init(|| tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().expect("tokio runtime"))
}

/// Tells the portal which .desktop file we are, so dialogs and settings show our name.
async fn register() {
    REGISTERED
        .get_or_init(|| async {
            if let Ok(id) = ashpd::AppID::try_from(APP_ID) {
                if let Err(e) = ashpd::register_host_app(id).await {
                    eprintln!("open-clipboard: portal registry: {e}");
                }
            }
        })
        .await;
}

fn token_path() -> std::path::PathBuf {
    crate::config::data_dir().join("portal-restore-token")
}

async fn open_rd() -> Result<(RemoteDesktop, Session<RemoteDesktop>), String> {
    register().await;
    let proxy = RemoteDesktop::new().await.map_err(|e| e.to_string())?;
    let session = proxy.create_session(Default::default()).await.map_err(|e| e.to_string())?;
    let token = std::fs::read_to_string(token_path()).ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    proxy
        .select_devices(
            &session,
            SelectDevicesOptions::default()
                .set_devices(DeviceType::KEYBOARD)
                .set_persist_mode(PersistMode::ExplicitlyRevoked)
                .set_restore_token(token.as_deref()),
        )
        .await
        .map_err(|e| e.to_string())?;
    let started = proxy.start(&session, None, Default::default()).await.map_err(|e| e.to_string())?;
    let resp = started.response().map_err(|e| e.to_string())?;
    // Any non-empty token counts: KDE's are not UUIDs.
    if let Some(t) = resp.restore_token().filter(|t| !t.is_empty()) {
        let path = token_path();
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, t).is_ok() {
            #[cfg(unix)]
            let _ = std::fs::set_permissions(&tmp, std::os::unix::fs::PermissionsExt::from_mode(0o600));
            let _ = std::fs::rename(&tmp, &path);
        }
    }
    if !resp.devices().contains(DeviceType::KEYBOARD) {
        return Err("keyboard access not granted".into());
    }
    Ok((proxy, session))
}

/// Asks for input permission at startup, so the one-time dialog never interrupts a paste.
pub fn init_remote_desktop() {
    rt().spawn(async {
        let mut g = RD.lock().await;
        match open_rd().await {
            Ok(s) => *g = Some(s),
            Err(e) => eprintln!("open-clipboard: RemoteDesktop portal unavailable ({e}); using uinput if permitted"),
        }
    });
}

/// Presses the keysyms in order and releases them in reverse. Uses the session opened by
/// `init_remote_desktop`; a broken session is reopened once (silently, thanks to the token).
pub async fn send_keysyms(keysyms: Vec<i32>) -> Result<(), String> {
    rt().spawn(async move {
        let mut g = RD.lock().await;
        for attempt in 0..2 {
            let Some((proxy, session)) = g.as_ref() else {
                return Err("no RemoteDesktop permission".to_string());
            };
            let mut ok = true;
            for (k, state) in keysyms.iter().map(|k| (*k, KeyState::Pressed)).chain(keysyms.iter().rev().map(|k| (*k, KeyState::Released))) {
                if proxy.notify_keyboard_keysym(session, k, state, Default::default()).await.is_err() {
                    ok = false;
                    break;
                }
            }
            if ok {
                return Ok(());
            }
            *g = if attempt == 0 { open_rd().await.ok() } else { None };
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
    let bound = proxy
        .bind_shortcuts(&session, &shortcuts, None, BindShortcutsOptions::default())
        .await
        .map_err(|e| e.to_string())?
        .response()
        .map_err(|e| e.to_string())?;
    remember_triggers(bound.shortcuts());
    let mut activated = proxy.receive_activated().await.map_err(|e| e.to_string())?;
    let mut changed = proxy.receive_shortcuts_changed().await.map_err(|e| e.to_string())?;
    let listener = tokio::spawn(async move {
        loop {
            tokio::select! {
                Some(a) = activated.next() => match a.shortcut_id() {
                    "clipboard" => events::send(AppEvent::Toggle(Panel::Clipboard)),
                    "emoji" => events::send(AppEvent::Toggle(Panel::Emoji)),
                    _ => {}
                },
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

fn remember_triggers(list: &[ashpd::desktop::global_shortcuts::Shortcut]) {
    if let Some(s) = list.iter().find(|s| s.id() == "clipboard") {
        *CLIPBOARD_TRIGGER.lock().unwrap() = Some(s.trigger_description().to_string()).filter(|d| !d.is_empty());
    }
}

pub fn clipboard_trigger() -> Option<String> {
    CLIPBOARD_TRIGGER.lock().unwrap().clone()
}

/// Opens the desktop's own dialog for changing our shortcuts (portal v2, KDE supports it).
pub fn configure_shortcuts() {
    rt().spawn(async {
        let g = GS.lock().await;
        if let Some((proxy, session, _)) = g.as_ref() {
            if let Err(e) = proxy.configure_shortcuts(session, None, Default::default()).await {
                eprintln!("open-clipboard: cannot open shortcut settings: {e}");
            }
        }
    });
}
