//! The settings page: what each setting changes in the config, and the page itself.
use super::*;
use iced::widget::{column, row};

const PASTE_KEYS: [&str; 3] = ["ctrl+v", "ctrl+shift+v", "shift+insert"];
/// (config value, label)
const LANGUAGES: [(&str, &str); 9] = [
    ("auto", "Auto"),
    ("de", "Deutsch"),
    ("en", "English"),
    ("cs", "Čeština"),
    ("fr", "Français"),
    ("it", "Italiano"),
    ("ja", "日本語"),
    ("tr", "Türkçe"),
    ("es", "Español"),
];
const MAX_ITEMS: [usize; 5] = [25, 50, 100, 200, 500];

#[derive(Clone, Debug)]
pub enum Setting {
    ClipboardEnabled(bool),
    EmojiEnabled(bool),
    AutoPaste(bool),
    ReopenAfterInsert(bool),
    Persist(bool),
    PasteKeys(&'static str),
    MaxItems(usize),
    WindowPosition(WindowPosition),
    RateWindow(u64),
    RateMax(usize),
    Language(&'static str),
}

/// Stores a setting in the config. Side effects (hotkeys, KWin rules, language) are left to the caller.
pub(super) fn set(cfg: &mut Config, s: &Setting) {
    // The rate limits apply to the provider picked in the GIF settings.
    let provider = || GIF_PROVIDERS.iter().find(|p| p.0 == cfg.gif_provider).unwrap_or(&GIF_PROVIDERS[0]).0.to_string();
    match *s {
        Setting::ClipboardEnabled(v) => cfg.clipboard_enabled = v,
        Setting::EmojiEnabled(v) => cfg.emoji_enabled = v,
        Setting::AutoPaste(v) => cfg.auto_paste = v,
        Setting::ReopenAfterInsert(v) => cfg.reopen_after_insert = v,
        Setting::Persist(v) => cfg.persist_history = v,
        Setting::PasteKeys(v) => cfg.paste_keys = v.into(),
        Setting::MaxItems(v) => cfg.max_items = v,
        Setting::WindowPosition(v) => cfg.window_position = v,
        Setting::RateWindow(v) => {
            let p = provider();
            cfg.gif_rates.entry(p).or_default().window_min = v;
        }
        Setting::RateMax(v) => {
            let p = provider();
            cfg.gif_rates.entry(p).or_default().max = v;
        }
        Setting::Language(v) => cfg.language = LANGUAGES.iter().find(|l| l.1 == v).map_or("auto", |l| l.0).into(),
    }
}

/// Text of a rate-limit field, digits only (at most 6), and its value. Only whole numbers above 0
/// are applied; an empty or 0 field keeps the last value.
pub(super) fn rate_field(s: &str) -> (String, u64) {
    let s: String = s.chars().filter(char::is_ascii_digit).take(6).collect();
    let n = s.parse().unwrap_or(0);
    (s, n)
}

impl App {
    pub(super) fn settings_view(&self) -> Element<'_, Message> {
        let c = &self.cfg;
        let wayland = cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some();
        let shortcut = |label: &'static str, value: &str, panel: Panel| {
            let recording = self.recording == Some(panel);
            row![
                text(label).width(Length::Fixed(130.0)),
                text(if recording { "…".to_string() } else { value.to_string() }).width(Length::Fill),
                button(text(t("Ändern", "Change")).size(12)).on_press(Message::Record(panel)),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
        };
        let mut col = column![
            text(t("Allgemein", "General")).size(15),
            checkbox(self.autostart).label(t("Beim Anmelden automatisch starten", "Start automatically at login")).on_toggle(Message::Autostart),
            text(t("Panels", "Panels")).size(15),
            checkbox(c.clipboard_enabled).label(t("Zwischenablage-Verlauf", "Clipboard history")).on_toggle(|v| Message::Set(Setting::ClipboardEnabled(v))),
            checkbox(c.emoji_enabled).label(t("Emoji-, Kaomoji- und Symbol-Panel", "Emoji, kaomoji and symbol panel")).on_toggle(|v| Message::Set(Setting::EmojiEnabled(v))),
            text(t("Tastenkürzel", "Shortcuts")).size(15),
            shortcut(t("Zwischenablage", "Clipboard"), &c.hotkey_clipboard, Panel::Clipboard),
            shortcut(t("Emoji-Panel", "Emoji panel"), &c.hotkey_emoji, Panel::Emoji),
        ]
        .spacing(8)
        .padding([4, 14]);
        if let Some(s) = &self.status {
            col = col.push(text(s.clone()).size(12));
        }
        if wayland {
            col = col.push(
                row![
                    text(t("Unter Wayland vergibt der Desktop die Kürzel.", "On Wayland the desktop assigns the shortcuts.")).size(12).width(Length::Fill),
                    button(text(t("Im System ändern", "Change in system")).size(12)).on_press(Message::ConfigureDesktopShortcuts),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        col = col
            .push(text(t("Einfügen", "Paste")).size(15))
            .push(checkbox(c.auto_paste).label(t("Direkt in die vorherige App einfügen", "Paste straight into the previous app")).on_toggle(|v| Message::Set(Setting::AutoPaste(v))))
            .push(checkbox(c.reopen_after_insert).label(t("Panel nach dem Einfügen wieder öffnen", "Reopen panel after inserting")).on_toggle(|v| Message::Set(Setting::ReopenAfterInsert(v))))
            .push(row![text(t("Einfüge-Tasten", "Paste keys")).width(Length::Fixed(130.0)), pick_list(&PASTE_KEYS[..], PASTE_KEYS.iter().find(|k| **k == c.paste_keys), |k| Message::Set(Setting::PasteKeys(k)))].spacing(8).align_y(Alignment::Center));
        if wayland {
            col = col.push(button(text(t("Einfüge-Berechtigung neu anfragen", "Ask for paste permission again")).size(12)).on_press(Message::RequestPastePermission));
        }
        col = col
            .push(text(t("Verlauf", "History")).size(15))
            .push(checkbox(c.persist_history).label(t("Verlauf nach Neustart behalten (Angeheftetes bleibt immer)", "Keep history after restart (pinned items always stay)")).on_toggle(|v| Message::Set(Setting::Persist(v))))
            .push(row![text(t("Max. Einträge", "Max. entries")).width(Length::Fixed(130.0)), pick_list(&MAX_ITEMS[..], MAX_ITEMS.iter().find(|m| **m == c.max_items), |m| Message::Set(Setting::MaxItems(m)))].spacing(8).align_y(Alignment::Center))
            .push(text(t("Aussehen", "Appearance")).size(15))
            .push(
                row![
                    text(t("Sprache", "Language")).width(Length::Fixed(130.0)),
                    pick_list(LANGUAGES.map(|l| l.1), LANGUAGES.iter().find(|l| l.0 == c.language).map(|l| l.1), |v| Message::Set(Setting::Language(v))),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        let can_place_window = !wayland || std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_ascii_uppercase().contains("KDE"));
        if can_place_window {
            col = col.push(
                row![
                    text(t("Fensterposition", "Window position")).width(Length::Fixed(130.0)),
                    pick_list(WindowPosition::ALL.map(WindowPosition::label), Some(c.window_position.label()), |v| {
                        let mode = WindowPosition::ALL.into_iter().find(|m| m.label() == v).unwrap_or_default();
                        Message::Set(Setting::WindowPosition(mode))
                    }),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        } else {
            col = col.push(
                row![
                    text(t("Fensterposition", "Window position")).width(Length::Fixed(130.0)),
                    text(t("Auf diesem Wayland-Desktop steuert der Desktop die Fensterposition.", "On this Wayland desktop, the desktop controls window placement.")).size(12).width(Length::Fill),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        col = col.push(text("GIFs").size(15)).push(
            row![
                text(t("Anbieter", "Provider")).width(Length::Fixed(130.0)),
                pick_list(GIF_PROVIDERS.map(|p| p.1), GIF_PROVIDERS.iter().find(|p| p.0 == c.gif_provider).map(|p| p.1), Message::GifProvider),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
        let i = self.gif_index();
        let stored = matches!(self.gif_stored[i], Some(Ok(true)));
        let state = match &self.gif_stored[i] {
            Some(Ok(true)) => t("Key ist gespeichert", "Key is stored").to_string(),
            Some(Ok(false)) => t("Kein Key gespeichert", "No key stored").to_string(),
            Some(Err(e)) => e.clone(),
            None => "…".into(),
        };
        col = col
            .push(
                row![
                    text(t("API-Key", "API key")).width(Length::Fixed(130.0)),
                    text_input(if stored { t("Neuer Key ersetzt den alten", "A new key replaces the old one") } else { t("API-Key eingeben", "Enter API key") }, &self.gif_input)
                        .id(GIF_KEY_INPUT)
                        .secure(true)
                        .size(12)
                        .on_input(Message::GifKeyInput)
                        .on_submit(Message::GifKeySave),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .push(
                row![
                    text(state).size(11).width(Length::Fill),
                    button(text(t("Speichern", "Save")).size(12)).on_press_maybe((!self.gif_input.trim().is_empty()).then_some(Message::GifKeySave)),
                    button(text(t("Löschen", "Delete")).size(12)).style(button::secondary).on_press_maybe(stored.then_some(Message::GifKeyDelete)),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        col = col.push(
            text(if cfg!(windows) {
                t("Keys liegen in der Windows-Anmeldeinformationsverwaltung.", "Keys are kept in Windows Credential Manager.")
            } else {
                t("Keys liegen im Schlüsselbund des Systems (KWallet / GNOME Schlüsselbund).", "Keys are kept in the system keyring (KWallet / GNOME Keyring).")
            })
            .size(11),
        );
        // Rate limit of the provider picked above.
        col = col
            .push(
                row![
                    text(t("Max. Anfragen", "Max. requests")).width(Length::Fixed(130.0)),
                    text_input("100", &self.rate_inputs.0).id(RATE_MAX_INPUT).size(12).width(Length::Fixed(80.0)).on_input(|s| Message::RateInput(true, s)),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .push(
                row![
                    text(t("Zeitfenster", "Time window")).width(Length::Fixed(130.0)),
                    text_input("60", &self.rate_inputs.1).id(RATE_WIN_INPUT).size(12).width(Length::Fixed(80.0)).on_input(|s| Message::RateInput(false, s)),
                    text(t("Min.", "min")).size(12),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .push(
                text(format!(
                    "{} {}",
                    t("Gilt für den gewählten Anbieter. Ist sein Limit erreicht, wird zum anderen gewechselt.", "Applies to the selected provider. Once its limit is reached, the other one is used."),
                    t("GIPHY und KLIPY erlauben je 100 Anfragen pro Stunde.", "GIPHY and KLIPY each allow 100 requests per hour."),
                ))
                .size(11),
            );
        col = col.push(text(format!("{}: {}", t("Konfiguration", "Configuration"), crate::config::config_dir().join("config.json").display())).size(11));
        scrollable(col).direction(thin()).height(Length::Fill).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_label_maps_to_its_code() {
        let mut cfg = Config::default();
        set(&mut cfg, &Setting::Language("Français"));
        assert_eq!(cfg.language, "fr");
        set(&mut cfg, &Setting::Language("Klingon"));
        assert_eq!(cfg.language, "auto");
    }

    #[test]
    fn rate_limits_go_to_the_chosen_provider() {
        let mut cfg = Config::default();
        let other = GIF_PROVIDERS.iter().map(|p| p.0).find(|p| *p != cfg.gif_provider).expect("two providers");
        cfg.gif_provider = other.into();
        set(&mut cfg, &Setting::RateMax(42));
        set(&mut cfg, &Setting::RateWindow(5));
        assert_eq!((gifs::rate(&cfg.gif_rates, other).max, gifs::rate(&cfg.gif_rates, other).window_min), (42, 5));
        assert_eq!(cfg.gif_rates.len(), 1, "other providers keep their defaults");
        // An unknown provider name falls back to the first one.
        cfg.gif_provider = "gone".into();
        set(&mut cfg, &Setting::RateMax(7));
        assert_eq!(gifs::rate(&cfg.gif_rates, GIF_PROVIDERS[0].0).max, 7);
    }

    #[test]
    fn plain_settings_are_stored() {
        let mut cfg = Config::default();
        for s in [Setting::AutoPaste(false), Setting::Persist(true), Setting::MaxItems(25), Setting::PasteKeys("shift+insert"), Setting::EmojiEnabled(false)] {
            set(&mut cfg, &s);
        }
        assert!(!cfg.auto_paste && cfg.persist_history && !cfg.emoji_enabled);
        assert_eq!((cfg.max_items, cfg.paste_keys.as_str()), (25, "shift+insert"));
    }

    #[test]
    fn rate_field_keeps_digits_only() {
        assert_eq!(rate_field("1a2 3"), ("123".into(), 123));
        assert_eq!(rate_field("12345678"), ("123456".into(), 123456));
        assert_eq!(rate_field(""), (String::new(), 0));
        assert_eq!(rate_field("-5"), ("5".into(), 5));
        assert_eq!(rate_field("0"), ("0".into(), 0));
    }
}
