//! Tray icon: open the panels or settings, show the version, quit.
//! Windows uses the notification area, Linux a StatusNotifierItem (KDE Plasma, GNOME with extension).
use crate::events::{self, AppEvent, Panel};
use crate::i18n::t;

const PNG: &[u8] = include_bytes!("icons/tray.png");
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn rgba() -> (Vec<u8>, u32, u32) {
    let img = image::load_from_memory(PNG).expect("tray icon").into_rgba8();
    let (w, h) = img.dimensions();
    (img.into_raw(), w, h)
}

/// (id, label) of the menu entries; the version line is shown disabled.
fn entries() -> [(&'static str, String); 4] {
    [
        ("clipboard", t("Zwischenablage öffnen", "Open clipboard").into()),
        ("emoji", t("Emojis öffnen", "Open emoji").into()),
        ("settings", t("Einstellungen", "Settings").into()),
        ("quit", t("Beenden", "Quit").into()),
    ]
}

fn on_menu(id: &str) {
    events::send(match id {
        "clipboard" => AppEvent::Toggle(Panel::Clipboard),
        "emoji" => AppEvent::Toggle(Panel::Emoji),
        "settings" => AppEvent::Settings,
        _ => AppEvent::Quit,
    });
}

fn version_label() -> String {
    format!("open-clipboard {VERSION}")
}

#[cfg(windows)]
thread_local! {
    // Menu items aren't Send; the UI that relabels them runs on this (main) thread too.
    static ITEMS: std::cell::RefCell<Vec<tray_icon::menu::MenuItem>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Re-reads the labels after a language switch.
#[cfg(windows)]
pub fn relabel() {
    ITEMS.with(|v| {
        for (item, (_, label)) in v.borrow().iter().zip(entries()) {
            item.set_text(label);
        }
    });
}

/// Must run on the main thread before the event loop starts (Windows needs its message pump).
#[cfg(windows)]
pub fn start() {
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    let menu = Menu::new();
    let _ = menu.append(&MenuItem::new(version_label(), false, None));
    let _ = menu.append(&PredefinedMenuItem::separator());
    for (id, label) in entries() {
        if id == "quit" {
            let _ = menu.append(&PredefinedMenuItem::separator());
        }
        let item = MenuItem::with_id(id, label, true, None);
        let _ = menu.append(&item);
        ITEMS.with(|v| v.borrow_mut().push(item));
    }
    let (data, w, h) = rgba();
    let built = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip(version_label())
        .with_icon(tray_icon::Icon::from_rgba(data, w, h).expect("tray icon"))
        .build();
    match built {
        // The icon lives as long as the process.
        Ok(tray) => std::mem::forget(tray),
        Err(e) => return eprintln!("open-clipboard: tray icon: {e}"),
    }
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(|e: MenuEvent| on_menu(&e.id.0))));
    TrayIconEvent::set_event_handler(Some(|e| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            events::send(AppEvent::Toggle(Panel::Clipboard));
        }
    }));
}

#[cfg(target_os = "linux")]
struct LinuxTray;

#[cfg(target_os = "linux")]
static HANDLE: std::sync::OnceLock<ksni::blocking::Handle<LinuxTray>> = std::sync::OnceLock::new();

/// Re-reads the labels after a language switch (the host fetches the menu again).
#[cfg(target_os = "linux")]
pub fn relabel() {
    if let Some(h) = HANDLE.get() {
        h.update(|_| {});
    }
}

#[cfg(target_os = "linux")]
impl ksni::Tray for LinuxTray {
    fn id(&self) -> String {
        "open-clipboard".into()
    }
    fn title(&self) -> String {
        version_label()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let (mut data, w, h) = rgba();
        for px in data.as_chunks_mut::<4>().0 {
            px.rotate_right(1); // RGBA -> ARGB
        }
        vec![ksni::Icon { width: w as i32, height: h as i32, data }]
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: version_label(), ..Default::default() }
    }
    fn activate(&mut self, _x: i32, _y: i32, _token: Option<String>) {
        events::send(AppEvent::Toggle(Panel::Clipboard));
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        let mut items: Vec<ksni::MenuItem<Self>> = vec![StandardItem { label: version_label(), enabled: false, ..Default::default() }.into(), ksni::MenuItem::Separator];
        for (id, label) in entries() {
            if id == "quit" {
                items.push(ksni::MenuItem::Separator);
            }
            items.push(StandardItem { label, activate: Box::new(move |_: &mut Self, _| on_menu(id)), ..Default::default() }.into());
        }
        items
    }
}

#[cfg(target_os = "linux")]
fn wait_for_status_notifier_watcher() {
    let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else {
        return;
    };
    rt.block_on(async {
        let Ok(conn) = zbus::Connection::session().await else {
            return;
        };
        let Ok(dbus) = zbus::fdo::DBusProxy::new(&conn).await else {
            return;
        };
        let Ok(name) = zbus::names::BusName::try_from("org.kde.StatusNotifierWatcher") else {
            return;
        };
        // Wait up to 60 s for the desktop's tray watcher (e.g. Cinnamon's xapp-sn-watcher) to own
        // the bus name before spawning ksni, avoiding ksni's ServiceUnknown -> NameOwnerChanged race.
        for _ in 0..120 {
            if dbus.name_has_owner(name.clone()).await.unwrap_or(false) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
    });
}

#[cfg(target_os = "linux")]
pub fn start() {
    use ksni::blocking::TrayMethods;
    // Assume SNI will come online even when autostarted before the desktop's tray watcher
    // (Cinnamon's xapp-sn-watcher waits until the panel status applet connects to D-Bus).
    let _ = std::thread::Builder::new().name("linux-tray".into()).spawn(|| {
        wait_for_status_notifier_watcher();
        for attempt in 0..10 {
            match LinuxTray.assume_sni_available(true).spawn() {
                Ok(handle) => {
                    let _ = HANDLE.set(handle);
                    return;
                }
                Err(e) => {
                    if attempt == 9 {
                        eprintln!("open-clipboard: tray icon: {e}");
                    } else {
                        std::thread::sleep(std::time::Duration::from_secs(1));
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn icon_decodes() {
        let (data, w, h) = super::rgba();
        assert_eq!(data.len() as u32, w * h * 4);
    }
}
