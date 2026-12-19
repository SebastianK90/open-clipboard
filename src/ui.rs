//! The popup: clipboard history ⇄ emoji / kaomoji / symbols, plus settings.
use crate::catalog::{self, EMOJI_GROUPS, Entry, KAOMOJI_GROUPS, Kind, SYMBOL_GROUPS};
use crate::clip;
use crate::config::Config;
use crate::events::{self, AppEvent, Panel};
use crate::history::{self, Content, History};
use crate::hotkey::{self, Combo};
use crate::paste;
use iced::keyboard::{self, Key, Modifiers, key::Named};
use iced::widget::{Id, button, checkbox, column, container, image, mouse_area, operation, pick_list, row, scrollable, text, text_input};
use iced::window::{self, Direction};
use iced::{Alignment, Background, Border, Color, Element, Event, Length, Size, Subscription, Task, Theme};
use std::collections::HashMap;

const SEARCH: Id = Id::new("search");
const LIST: Id = Id::new("list");
const MAX_RECENT: usize = 32;
const MAX_RESULTS: usize = 400;

/// Six accent palettes (name, colour).
pub const PALETTES: [(&str, Color); 6] = [
    ("Blau", Color::from_rgb(0.23, 0.51, 0.96)),
    ("Violett", Color::from_rgb(0.55, 0.36, 0.96)),
    ("Grün", Color::from_rgb(0.06, 0.73, 0.51)),
    ("Orange", Color::from_rgb(0.96, 0.55, 0.13)),
    ("Rosa", Color::from_rgb(0.93, 0.28, 0.60)),
    ("Türkis", Color::from_rgb(0.02, 0.71, 0.83)),
];
const SKIN_TONES: [&str; 6] = ["✋", "✋🏻", "✋🏼", "✋🏽", "✋🏾", "✋🏿"];
const PASTE_KEYS: [&str; 3] = ["ctrl+v", "ctrl+shift+v", "shift+insert"];
const MAX_ITEMS: [usize; 5] = [25, 50, 100, 200, 500];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Clipboard,
    Emoji,
    Kaomoji,
    Symbols,
    Settings,
}

#[derive(Clone, Debug)]
pub enum Setting {
    ClipboardEnabled(bool),
    EmojiEnabled(bool),
    AutoPaste(bool),
    Persist(bool),
    PasteKeys(&'static str),
    MaxItems(usize),
    Palette(usize),
    Dark(bool),
    Glass(bool),
}

#[derive(Clone, Debug)]
pub enum Message {
    App(AppEvent),
    Window(window::Id, window::Event),
    Key(Key, Modifiers, bool),
    Modifiers(Modifiers),
    Query(String),
    Tab(Tab),
    Group(usize),
    Pick(u64, bool),
    Pin(u64),
    Delete(u64),
    ClearAll,
    Insert(&'static str, bool),
    InsertPending,
    ClearPending,
    SkinTone(u8),
    Thumb(u64, image::Handle),
    Set(Setting),
    Record(Panel),
    ConfigureDesktopShortcuts,
    RequestPastePermission,
    Drag,
    Resize,
    CloseIfUnfocused,
}

pub struct App {
    cfg: Config,
    history: History,
    thumbs: HashMap<u64, image::Handle>,
    window: Option<window::Id>,
    focused_once: bool,
    focused: bool,
    tab: Tab,
    query: String,
    selected: usize,
    group: usize,
    recent: Vec<String>,
    pending: String,
    recording: Option<Panel>,
    status: Option<String>,
    mods: Modifiers,
}

fn recent_path() -> std::path::PathBuf {
    crate::config::data_dir().join("recent.json")
}

pub fn boot(cfg: Config) -> (App, Task<Message>) {
    let history = History::load(cfg.persist_history);
    let recent = std::fs::read(recent_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let thumbs: Vec<_> = history.items.iter().filter_map(|i| thumb_task(i.id, &i.content)).collect();
    let app = App {
        cfg,
        history,
        thumbs: HashMap::new(),
        window: None,
        focused_once: false,
        focused: false,
        tab: Tab::Clipboard,
        query: String::new(),
        selected: 0,
        group: 0,
        recent,
        pending: String::new(),
        recording: None,
        status: None,
        mods: Modifiers::default(),
    };
    (app, Task::batch(thumbs))
}

fn thumb_task(id: u64, c: &Content) -> Option<Task<Message>> {
    let Content::Image { png, .. } = c else { return None };
    let png = png.clone();
    Some(Task::future(async move {
        tokio::task::spawn_blocking(move || {
            let img = ::image::load_from_memory(&png).ok()?.thumbnail(640, 240).into_rgba8();
            Some(Message::Thumb(id, image::Handle::from_rgba(img.width(), img.height(), img.into_raw())))
        })
        .await
        .ok()
        .flatten()
    })
    .and_then(Task::done))
}

/// Results for the emoji/kaomoji/symbol tabs. A search covers all three kinds at once.
fn entries(app: &App) -> Vec<&'static Entry> {
    let cat = catalog::get();
    let words: Vec<String> = app.query.to_lowercase().split_whitespace().map(str::to_owned).collect();
    if !words.is_empty() {
        return cat.entries.iter().filter(|e| e.matches(&words)).take(MAX_RESULTS).collect();
    }
    let kind = match app.tab {
        Tab::Kaomoji => Kind::Kaomoji,
        Tab::Symbols => Kind::Symbol,
        _ => Kind::Emoji,
    };
    cat.entries.iter().filter(|e| e.kind == kind && e.group == app.group).collect()
}

fn recent_entries(app: &App) -> Vec<&'static Entry> {
    let cat = catalog::get();
    app.recent.iter().filter_map(|r| cat.entries.iter().find(|e| e.text == r || e.emoji.and_then(|em| em.skin_tones()).is_some_and(|mut t| t.any(|x| x.as_str() == r)))).collect()
}

fn history_view_items(app: &App) -> Vec<&history::Item> {
    let q = app.query.to_lowercase();
    app.history
        .items
        .iter()
        .filter(|i| q.is_empty() || matches!(&i.content, Content::Text { text, .. } if text.to_lowercase().contains(&q)))
        .collect()
}

impl App {
    fn save_history(&self) {
        let bytes = self.history.snapshot(self.cfg.persist_history);
        std::thread::spawn(move || history::write_atomic(bytes));
    }

    fn save_recent(&self) {
        let _ = std::fs::write(recent_path(), serde_json::to_vec(&self.recent).unwrap_or_default());
    }

    fn open(&mut self, panel: Panel) -> Task<Message> {
        paste::remember_target();
        self.tab = match panel {
            Panel::Clipboard => Tab::Clipboard,
            Panel::Emoji => Tab::Emoji,
        };
        self.query.clear();
        self.selected = 0;
        self.group = 0;
        self.pending.clear();
        self.focused_once = false;
        let (id, open) = window::open(window::Settings {
            size: Size::new(self.cfg.width, self.cfg.height),
            min_size: Some(Size::new(300.0, 300.0)),
            position: position(),
            decorations: false,
            resizable: true,
            transparent: self.cfg.glass,
            blur: self.cfg.glass,
            level: window::Level::AlwaysOnTop,
            exit_on_close_request: false,
            #[cfg(target_os = "linux")]
            platform_specific: window::settings::PlatformSpecific { application_id: crate::portal::APP_ID.into(), ..Default::default() },
            #[cfg(windows)]
            platform_specific: window::settings::PlatformSpecific { skip_taskbar: true, corner_preference: window::settings::platform::CornerPreference::Round, ..Default::default() },
            ..Default::default()
        });
        self.window = Some(id);
        open.discard().chain(window::gain_focus(id)).chain(operation::focus(SEARCH))
    }

    fn close(&mut self) -> Task<Message> {
        self.recording = None;
        self.cfg.save();
        match self.window.take() {
            Some(id) => window::close(id),
            None => Task::none(),
        }
    }

    fn paste_task(&self) -> Task<Message> {
        if !self.cfg.auto_paste {
            return Task::none();
        }
        Task::future(paste::paste(self.cfg.paste_keys.clone(), self.cfg.paste_delay_ms)).discard()
    }

    fn pick(&mut self, id: u64, plain: bool) -> Task<Message> {
        let Some(item) = self.history.get(id) else { return Task::none() };
        let content = item.content.clone();
        clip::set(&content, plain);
        if self.history.add(content, self.cfg.max_items) {
            self.save_history();
        }
        let close = self.close();
        close.chain(self.paste_task())
    }

    fn remember(&mut self, s: &str) {
        self.recent.retain(|r| r != s);
        self.recent.insert(0, s.to_string());
        self.recent.truncate(MAX_RECENT);
        self.save_recent();
    }

    /// Types emoji/kaomoji/symbols into the app via the clipboard, then puts the
    /// previous clipboard content back.
    fn insert(&mut self, s: &str, keep_open: bool) -> Task<Message> {
        self.remember(s);
        self.pending.push_str(s);
        if keep_open {
            return Task::none();
        }
        self.insert_pending()
    }

    fn insert_pending(&mut self) -> Task<Message> {
        if self.pending.is_empty() {
            return Task::none();
        }
        let text = std::mem::take(&mut self.pending);
        clip::set(&Content::Text { text, html: None }, false);
        let close = self.close();
        if !self.cfg.auto_paste {
            return close;
        }
        let previous = self.history.items.first().map(|i| i.content.clone());
        let (keys, delay) = (self.cfg.paste_keys.clone(), self.cfg.paste_delay_ms);
        close.chain(Task::future(async move {
            let pasted = paste::paste(keys, delay).await;
            // If paste failed the text stays on the clipboard for a manual Ctrl+V.
            if let (true, Some(prev)) = (pasted, previous) {
                // Give the target app time to read the clipboard before restoring it.
                tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                clip::set(&prev, false);
            }
        })
        .discard())
    }

    fn apply_settings(&mut self) {
        self.cfg.save();
        self.status = hotkey::apply(&self.cfg).err();
        self.history.trim(self.cfg.max_items);
        self.save_history();
    }

    fn move_selection(&mut self, delta: isize) -> Task<Message> {
        let len = match self.tab {
            Tab::Clipboard => history_view_items(self).len(),
            Tab::Settings => return Task::none(),
            _ => entries(self).len(),
        };
        if len == 0 {
            return Task::none();
        }
        let step = if self.tab == Tab::Clipboard { delta } else { delta * self.grid_cols(delta) };
        self.selected = (self.selected as isize + step).clamp(0, len as isize - 1) as usize;
        operation::snap_to(LIST, scrollable::RelativeOffset { x: 0.0, y: self.selected as f32 / (len.max(2) - 1) as f32 })
    }

    fn grid_cols(&self, delta: isize) -> isize {
        // Up/Down move by a whole row in grids; Left/Right are sent as ±1 / ±1 col.
        if delta.abs() == 1 { 1 } else { ((self.cfg.width - 24.0) / 44.0).max(1.0) as isize }
    }

    fn activate(&mut self, shift: bool) -> Task<Message> {
        match self.tab {
            Tab::Clipboard => {
                let id = history_view_items(self).get(self.selected).map(|i| i.id);
                id.map_or(Task::none(), |id| self.pick(id, shift))
            }
            Tab::Settings => Task::none(),
            _ => {
                let tone = self.cfg.skin_tone;
                match entries(self).get(self.selected).map(|e| e.with_tone(tone)) {
                    Some(s) => self.insert(s, shift),
                    None => self.insert_pending(),
                }
            }
        }
    }

    pub fn update(&mut self, msg: Message) -> Task<Message> {
        if std::env::var_os("OC_DEBUG").is_some() && !matches!(msg, Message::Thumb(..)) {
            eprintln!("[ui] {msg:?}");
        }
        match msg {
            Message::App(AppEvent::Toggle(panel)) => {
                let enabled = match panel {
                    Panel::Clipboard => self.cfg.clipboard_enabled,
                    Panel::Emoji => self.cfg.emoji_enabled,
                };
                if self.window.is_some() {
                    return self.close();
                }
                if enabled { self.open(panel) } else { Task::none() }
            }
            Message::App(AppEvent::Clipboard(c)) => {
                if !self.cfg.clipboard_enabled {
                    return Task::none();
                }
                let t = thumb_task(0, &c);
                if self.history.add(c, self.cfg.max_items) {
                    self.save_history();
                    let top = &self.history.items[0];
                    if t.is_some() && !self.thumbs.contains_key(&top.id) {
                        return thumb_task(top.id, &top.content).unwrap_or_else(Task::none);
                    }
                }
                Task::none()
            }
            Message::App(AppEvent::ClipboardCleared) => {
                if self.cfg.restore_empty_clipboard {
                    if let Some(top) = self.history.items.first() {
                        clip::set(&top.content, false);
                    }
                }
                Task::none()
            }
            Message::App(AppEvent::Quit) => {
                self.cfg.save();
                iced::exit()
            }
            Message::Window(id, ev) => {
                if Some(id) != self.window {
                    return Task::none();
                }
                match ev {
                    window::Event::Focused => {
                        self.focused_once = true;
                        self.focused = true;
                    }
                    // Some compositors send a short leave/enter (e.g. keymap changes): only
                    // hide if focus stays away.
                    window::Event::Unfocused => {
                        self.focused = false;
                        if self.focused_once && self.recording.is_none() {
                            return Task::future(tokio::time::sleep(std::time::Duration::from_millis(150))).map(|_| Message::CloseIfUnfocused);
                        }
                    }
                    window::Event::Resized(s) => {
                        self.cfg.width = s.width;
                        self.cfg.height = s.height;
                    }
                    window::Event::Closed => self.window = None,
                    _ => {}
                }
                Task::none()
            }
            Message::Key(key, mods, captured) => self.on_key(key, mods, captured),
            Message::Query(q) => {
                self.query = q;
                self.selected = 0;
                Task::none()
            }
            Message::Tab(t) => {
                self.tab = t;
                self.group = 0;
                self.selected = 0;
                self.query.clear();
                operation::focus(SEARCH)
            }
            Message::Group(g) => {
                self.group = g;
                self.selected = 0;
                operation::snap_to(LIST, scrollable::RelativeOffset::START)
            }
            Message::Pick(id, plain) => self.pick(id, plain),
            Message::Pin(id) => {
                self.history.toggle_pin(id);
                self.save_history();
                Task::none()
            }
            Message::Delete(id) => {
                self.history.remove(id);
                self.thumbs.remove(&id);
                self.save_history();
                Task::none()
            }
            Message::ClearAll => {
                self.history.clear_unpinned();
                self.thumbs.retain(|id, _| self.history.get(*id).is_some());
                self.save_history();
                Task::none()
            }
            Message::Insert(s, keep) => self.insert(s, keep || self.mods.shift()),
            Message::Modifiers(m) => {
                self.mods = m;
                Task::none()
            }
            Message::InsertPending => self.insert_pending(),
            Message::ClearPending => {
                self.pending.clear();
                Task::none()
            }
            Message::SkinTone(t) => {
                self.cfg.skin_tone = t;
                self.cfg.save();
                Task::none()
            }
            Message::Thumb(id, h) => {
                self.thumbs.insert(id, h);
                Task::none()
            }
            Message::Set(s) => {
                match s {
                    Setting::ClipboardEnabled(v) => self.cfg.clipboard_enabled = v,
                    Setting::EmojiEnabled(v) => self.cfg.emoji_enabled = v,
                    Setting::AutoPaste(v) => self.cfg.auto_paste = v,
                    Setting::Persist(v) => self.cfg.persist_history = v,
                    Setting::PasteKeys(v) => self.cfg.paste_keys = v.into(),
                    Setting::MaxItems(v) => self.cfg.max_items = v,
                    Setting::Palette(v) => self.cfg.palette = v,
                    Setting::Dark(v) => self.cfg.dark = v,
                    Setting::Glass(v) => self.cfg.glass = v,
                }
                self.apply_settings();
                Task::none()
            }
            Message::Record(p) => {
                self.recording = Some(p);
                self.status = Some("Tastenkombination drücken … (Esc bricht ab)".into());
                Task::none()
            }
            Message::ConfigureDesktopShortcuts => {
                #[cfg(target_os = "linux")]
                crate::portal::configure_shortcuts();
                Task::none()
            }
            Message::RequestPastePermission => {
                #[cfg(target_os = "linux")]
                {
                    let _ = std::fs::remove_file(crate::config::data_dir().join("portal-restore-token"));
                    crate::portal::init_remote_desktop();
                }
                Task::none()
            }
            Message::CloseIfUnfocused if !self.focused && self.window.is_some() => self.close(),
            Message::CloseIfUnfocused => Task::none(),
            Message::Drag => self.window.map_or(Task::none(), window::drag),
            Message::Resize => self.window.map_or(Task::none(), |id| window::drag_resize(id, Direction::SouthEast)),
        }
    }

    fn on_key(&mut self, key: Key, mods: Modifiers, captured: bool) -> Task<Message> {
        if let Some(panel) = self.recording {
            if let Key::Named(Named::Escape) = key {
                self.recording = None;
                self.status = None;
                return Task::none();
            }
            if let Some(name) = key_name(&key) {
                let combo = Combo { ctrl: mods.control(), alt: mods.alt(), shift: mods.shift(), sup: mods.logo(), key: name };
                match panel {
                    Panel::Clipboard => self.cfg.hotkey_clipboard = combo.to_string(),
                    Panel::Emoji => self.cfg.hotkey_emoji = combo.to_string(),
                }
                self.recording = None;
                self.apply_settings();
            }
            return Task::none();
        }
        match key {
            Key::Named(Named::Escape) => self.close(),
            Key::Named(Named::ArrowDown) => self.move_selection(if self.tab == Tab::Clipboard { 1 } else { 2 }),
            Key::Named(Named::ArrowUp) => self.move_selection(if self.tab == Tab::Clipboard { -1 } else { -2 }),
            Key::Named(Named::ArrowRight) if self.tab != Tab::Clipboard && self.query.is_empty() => self.move_selection(1),
            Key::Named(Named::ArrowLeft) if self.tab != Tab::Clipboard && self.query.is_empty() => self.move_selection(-1),
            Key::Named(Named::Enter) => self.activate(mods.shift()),
            Key::Named(Named::Delete) if self.tab == Tab::Clipboard && self.query.is_empty() => {
                let id = history_view_items(self).get(self.selected).map(|i| i.id);
                if let Some(id) = id {
                    return self.update(Message::Delete(id));
                }
                Task::none()
            }
            Key::Named(Named::Tab) if !captured => {
                let order = [Tab::Clipboard, Tab::Emoji, Tab::Kaomoji, Tab::Symbols];
                let i = order.iter().position(|t| *t == self.tab).unwrap_or(0);
                let n = if mods.shift() { i + order.len() - 1 } else { i + 1 } % order.len();
                self.update(Message::Tab(order[n % order.len()]))
            }
            Key::Character(c) if mods.control() && c.as_str() == "p" && self.tab == Tab::Clipboard => {
                let id = history_view_items(self).get(self.selected).map(|i| i.id);
                id.map_or(Task::none(), |id| self.update(Message::Pin(id)))
            }
            _ => Task::none(),
        }
    }

    pub fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            events::subscription().map(Message::App),
            window::events().map(|(id, e)| Message::Window(id, e)),
            iced::event::listen_with(|ev, status, _| match ev {
                Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                    Some(Message::Key(key, modifiers, status == iced::event::Status::Captured))
                }
                Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => Some(Message::Modifiers(m)),
                _ => None,
            }),
        ])
    }

    pub fn theme(&self, _: window::Id) -> Theme {
        let accent = PALETTES[self.cfg.palette.min(5)].1;
        let (bg, fg) = if self.cfg.dark { (Color::from_rgb8(0x20, 0x20, 0x24), Color::from_rgb8(0xEE, 0xEE, 0xF0)) } else { (Color::from_rgb8(0xF7, 0xF7, 0xF9), Color::from_rgb8(0x1A, 0x1A, 0x1E)) };
        Theme::custom(
            "open-clipboard",
            iced::theme::Palette { background: bg, text: fg, primary: accent, success: Color::from_rgb(0.2, 0.7, 0.4), warning: Color::from_rgb(0.95, 0.7, 0.2), danger: Color::from_rgb(0.9, 0.3, 0.3) },
        )
    }

    pub fn style(&self, theme: &Theme) -> iced::theme::Style {
        let p = theme.palette();
        iced::theme::Style { background_color: if self.cfg.glass { Color::TRANSPARENT } else { p.background }, text_color: p.text }
    }

    pub fn view(&self, _: window::Id) -> Element<'_, Message> {
        let tabs = row![
            tab_button("📋", "Zwischenablage", Tab::Clipboard, self.tab, self.cfg.clipboard_enabled),
            tab_button("☺", "Emoji", Tab::Emoji, self.tab, self.cfg.emoji_enabled),
            tab_button("(ツ)", "Kaomoji", Tab::Kaomoji, self.tab, self.cfg.emoji_enabled),
            tab_button("Ω", "Symbole", Tab::Symbols, self.tab, self.cfg.emoji_enabled),
            iced::widget::space::horizontal(),
            tab_button("⚙", "Einstellungen", Tab::Settings, self.tab, true),
        ]
        .spacing(2)
        .align_y(Alignment::Center);
        let header = mouse_area(container(tabs).padding([6, 8])).on_press(Message::Drag);

        let body: Element<_> = match self.tab {
            Tab::Clipboard => self.clipboard_view(),
            Tab::Settings => self.settings_view(),
            _ => self.picker_view(),
        };

        let mut col = column![header];
        if self.tab != Tab::Settings {
            let placeholder = if self.tab == Tab::Clipboard { "Verlauf durchsuchen …" } else { "Suchen: Emoji, Kaomoji, Symbole …" };
            col = col.push(container(text_input(placeholder, &self.query).id(SEARCH).on_input(Message::Query).padding(8)).padding([0, 8]));
        }
        col = col.push(body);
        let grip = row![iced::widget::space::horizontal(), mouse_area(text("◢").size(12)).on_press(Message::Resize)].padding([0, 4]);
        let glass = self.cfg.glass;
        container(col.push(grip))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |t: &Theme| {
                let p = t.extended_palette();
                let mut bg = p.background.base.color;
                if glass {
                    bg.a = 0.72;
                }
                container::Style { background: Some(Background::Color(bg)), border: Border { color: p.background.strong.color, width: 1.0, radius: 10.0.into() }, ..Default::default() }
            })
            .into()
    }

    fn clipboard_view(&self) -> Element<'_, Message> {
        if !self.cfg.clipboard_enabled {
            return centered("Der Zwischenablage-Verlauf ist ausgeschaltet (⚙).");
        }
        let items = history_view_items(self);
        let head = row![
            text("Zwischenablage").size(14),
            iced::widget::space::horizontal(),
            button(text("Alle löschen").size(12)).style(button::text).on_press(Message::ClearAll),
        ]
        .align_y(Alignment::Center)
        .padding([4, 10]);
        if items.is_empty() {
            let msg = if self.history.items.is_empty() { "Noch nichts kopiert.\nKopierte Texte und Bilder erscheinen hier." } else { "Keine Treffer." };
            return column![head, centered(msg)].into();
        }
        let list = column(items.iter().enumerate().map(|(i, item)| self.card(item, i == self.selected))).spacing(6).padding([4, 10]);
        column![head, scrollable(list).id(LIST).height(Length::Fill)].into()
    }

    fn card<'a>(&'a self, item: &'a history::Item, selected: bool) -> Element<'a, Message> {
        let preview: Element<_> = match &item.content {
            Content::Text { text: t, .. } => text(preview_text(t)).size(13).into(),
            Content::Image { width, height, .. } => match self.thumbs.get(&item.id) {
                Some(h) => column![image(h.clone()).height(Length::Fixed(110.0)), text(format!("{width} × {height}")).size(11)].spacing(2).into(),
                None => text(format!("Bild {width} × {height}")).size(13).into(),
            },
        };
        let mut actions = column![
            icon_button(if item.pinned { "📌" } else { "📍" }, if item.pinned { "Lösen" } else { "Anheften" }, Message::Pin(item.id)),
            icon_button("🗑", "Löschen", Message::Delete(item.id)),
        ]
        .spacing(2);
        if matches!(&item.content, Content::Text { html: Some(_), .. }) {
            actions = actions.push(icon_button("T", "Als reinen Text einfügen", Message::Pick(item.id, true)));
        }
        let body = button(container(preview).width(Length::Fill)).style(button::text).padding(8).on_press(Message::Pick(item.id, false));
        let pinned = item.pinned;
        container(row![body, actions].align_y(Alignment::Start))
            .style(move |t: &Theme| {
                let p = t.extended_palette();
                container::Style {
                    background: Some(Background::Color(p.background.weak.color)),
                    border: Border {
                        color: if selected { p.primary.base.color } else if pinned { p.primary.weak.color } else { Color::TRANSPARENT },
                        width: if selected { 2.0 } else { 1.0 },
                        radius: 8.0.into(),
                    },
                    ..Default::default()
                }
            })
            .into()
    }

    fn picker_view(&self) -> Element<'_, Message> {
        if !self.cfg.emoji_enabled {
            return centered("Das Emoji-Panel ist ausgeschaltet (⚙).");
        }
        let mut col = column![].spacing(6).padding([4, 10]);
        if self.query.is_empty() {
            let groups: Element<_> = match self.tab {
                Tab::Emoji => row(EMOJI_GROUPS.iter().enumerate().map(|(i, (icon, name))| group_button(icon, name, i, self.group, true))).spacing(1).wrap().into(),
                Tab::Kaomoji => row(KAOMOJI_GROUPS.iter().enumerate().map(|(i, name)| group_button(name, name, i, self.group, false))).spacing(1).wrap().into(),
                _ => row(SYMBOL_GROUPS.iter().enumerate().map(|(i, name)| group_button(name, name, i, self.group, false))).spacing(1).wrap().into(),
            };
            col = col.push(groups);
        }
        if self.tab == Tab::Emoji {
            col = col.push(
                row(std::iter::once(text("Hautton").size(12).into()).chain(
                    SKIN_TONES.iter().enumerate().map(|(i, s)| {
                        let active = self.cfg.skin_tone as usize == i;
                        button(emoji_text(s).size(16)).padding([2, 4]).style(if active { button::secondary } else { button::text }).on_press(Message::SkinTone(i as u8)).into()
                    }),
                ))
                .spacing(2)
                .align_y(Alignment::Center),
            );
        }
        let tone = self.cfg.skin_tone;
        let mut grid = column![].spacing(6);
        let kind = match self.tab {
            Tab::Kaomoji => Kind::Kaomoji,
            Tab::Symbols => Kind::Symbol,
            _ => Kind::Emoji,
        };
        let recent: Vec<_> = recent_entries(self).into_iter().filter(|e| e.kind == kind).collect();
        if self.query.is_empty() && !recent.is_empty() {
            grid = grid.push(text("Zuletzt verwendet").size(12));
            grid = grid.push(row(recent.iter().map(|e| self.cell(e, tone, false))).spacing(2).wrap());
            grid = grid.push(text("Alle").size(12));
        }
        let list = entries(self);
        if list.is_empty() {
            grid = grid.push(text("Keine Treffer.").size(13));
        }
        grid = grid.push(row(list.iter().enumerate().map(|(i, e)| self.cell(e, tone, i == self.selected))).spacing(2).wrap());
        col = col.push(scrollable(grid.padding(iced::Padding { right: 12.0, ..Default::default() })).id(LIST).height(Length::Fill));
        if !self.pending.is_empty() {
            col = col.push(
                row![
                    text(&self.pending).size(18).width(Length::Fill),
                    button(text("✕").size(12)).style(button::text).on_press(Message::ClearPending),
                    button(text("Einfügen").size(12)).on_press(Message::InsertPending),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        } else {
            col = col.push(text("Klick: einfügen · Umschalt+Klick oder Rechtsklick: mehrere sammeln").size(11));
        }
        col.into()
    }

    fn cell(&self, e: &'static Entry, tone: u8, selected: bool) -> Element<'_, Message> {
        let s = e.with_tone(tone);
        let t = match e.kind {
            Kind::Kaomoji => text(s).size(15),
            Kind::Emoji => emoji_text(s).size(22),
            Kind::Symbol => text(s).size(20),
        };
        let b = button(t).padding([4, 6]).style(if selected { button::secondary } else { button::text });
        mouse_area(b.on_press(Message::Insert(s, false)))
            .on_right_press(Message::Insert(s, true))
            .into()
    }

    fn settings_view(&self) -> Element<'_, Message> {
        let c = &self.cfg;
        let wayland = cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some();
        let shortcut = |label: &'static str, value: &str, panel: Panel| {
            let recording = self.recording == Some(panel);
            row![
                text(label).width(Length::Fixed(130.0)),
                text(if recording { "…".to_string() } else { value.to_string() }).width(Length::Fill),
                button(text("Ändern").size(12)).on_press(Message::Record(panel)),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
        };
        let palettes = row(PALETTES.iter().enumerate().map(|(i, (name, color))| -> Element<'_, Message> {
            let color = *color;
            let active = c.palette == i;
            let b = button(text(if active { "✓" } else { " " }).size(12).center())
                .width(Length::Fixed(28.0))
                .height(Length::Fixed(28.0))
                .style(move |_: &Theme, _| button::Style { background: Some(Background::Color(color)), text_color: Color::WHITE, border: Border { radius: 14.0.into(), ..Default::default() }, ..Default::default() })
                .on_press(Message::Set(Setting::Palette(i)));
            iced::widget::tooltip(b, text(*name).size(12), iced::widget::tooltip::Position::Bottom).into()
        }))
        .spacing(6);
        let mut col = column![
            text("Panels").size(15),
            checkbox(c.clipboard_enabled).label("Zwischenablage-Verlauf").on_toggle(|v| Message::Set(Setting::ClipboardEnabled(v))),
            checkbox(c.emoji_enabled).label("Emoji-, Kaomoji- und Symbol-Panel").on_toggle(|v| Message::Set(Setting::EmojiEnabled(v))),
            text("Tastenkürzel").size(15),
            shortcut("Zwischenablage", &c.hotkey_clipboard, Panel::Clipboard),
            shortcut("Emoji-Panel", &c.hotkey_emoji, Panel::Emoji),
        ]
        .spacing(8)
        .padding([4, 14]);
        if wayland {
            col = col.push(
                row![
                    text("Unter Wayland vergibt der Desktop die Kürzel.").size(12).width(Length::Fill),
                    button(text("Im System ändern").size(12)).on_press(Message::ConfigureDesktopShortcuts),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        col = col
            .push(text("Einfügen").size(15))
            .push(checkbox(c.auto_paste).label("Direkt in die vorherige App einfügen").on_toggle(|v| Message::Set(Setting::AutoPaste(v))))
            .push(row![text("Einfüge-Tasten").width(Length::Fixed(130.0)), pick_list(&PASTE_KEYS[..], PASTE_KEYS.iter().find(|k| **k == c.paste_keys), |k| Message::Set(Setting::PasteKeys(k)))].spacing(8).align_y(Alignment::Center));
        if wayland {
            col = col.push(button(text("Einfüge-Berechtigung neu anfragen").size(12)).on_press(Message::RequestPastePermission));
        }
        col = col
            .push(text("Verlauf").size(15))
            .push(checkbox(c.persist_history).label("Verlauf nach Neustart behalten (Angeheftetes bleibt immer)").on_toggle(|v| Message::Set(Setting::Persist(v))))
            .push(row![text("Max. Einträge").width(Length::Fixed(130.0)), pick_list(&MAX_ITEMS[..], MAX_ITEMS.iter().find(|m| **m == c.max_items), |m| Message::Set(Setting::MaxItems(m)))].spacing(8).align_y(Alignment::Center))
            .push(text("Aussehen").size(15))
            .push(palettes)
            .push(checkbox(c.dark).label("Dunkles Design").on_toggle(|v| Message::Set(Setting::Dark(v))))
            .push(checkbox(c.glass).label("Glas-Look (durchscheinend, ab nächstem Öffnen)").on_toggle(|v| Message::Set(Setting::Glass(v))));
        if let Some(s) = &self.status {
            col = col.push(text(s.clone()).size(12));
        }
        col = col.push(text(format!("Konfiguration: {}", crate::config::config_dir().join("config.json").display())).size(11));
        scrollable(col).height(Length::Fill).into()
    }
}

fn key_name(key: &Key) -> Option<String> {
    Some(match key {
        Key::Character(c) => match c.as_str() {
            "." => "Period".into(),
            "," => "Comma".into(),
            ";" => "Semicolon".into(),
            "-" => "Minus".into(),
            "/" => "Slash".into(),
            s if s.chars().count() == 1 && s.chars().all(|c| c.is_ascii_alphanumeric()) => s.to_ascii_uppercase(),
            _ => return None,
        },
        Key::Named(Named::Space) => "Space".into(),
        Key::Named(Named::Insert) => "Insert".into(),
        Key::Named(n) => {
            let s = format!("{n:?}");
            if s.starts_with('F') && s[1..].parse::<u8>().is_ok() { s } else { return None }
        }
        _ => return None,
    })
}

/// Text in the system's colour emoji font (when one was found).
fn emoji_text<'a>(s: &'a str) -> iced::widget::Text<'a> {
    match catalog::get().emoji_font {
        Some(f) => text(s).font(iced::Font::with_name(f)),
        None => text(s),
    }
}

fn preview_text(t: &str) -> String {
    let mut out = String::new();
    for (i, line) in t.lines().filter(|l| !l.trim().is_empty()).take(4).enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let line = line.trim_end();
        if line.chars().count() > 90 {
            out.extend(line.chars().take(90));
            out.push('…');
        } else {
            out.push_str(line);
        }
    }
    out
}

fn centered(msg: &str) -> Element<'_, Message> {
    container(text(msg).size(13).center()).center(Length::Fill).into()
}

fn tab_button<'a>(icon: &'a str, tip: &'a str, tab: Tab, current: Tab, enabled: bool) -> Element<'a, Message> {
    let label = if icon.chars().next().is_some_and(|c| c as u32 >= 0x1F000) { emoji_text(icon) } else { text(icon) };
    let b = button(label.size(16)).padding([4, 10]).style(if tab == current { button::secondary } else { button::text });
    iced::widget::tooltip(b.on_press_maybe(enabled.then_some(Message::Tab(tab))), text(tip).size(12), iced::widget::tooltip::Position::Bottom).into()
}

fn group_button<'a>(label: &'a str, tip: &'a str, i: usize, current: usize, emoji: bool) -> Element<'a, Message> {
    let label = if emoji { emoji_text(label) } else { text(label) };
    let b = button(label.size(14)).padding([3, 6]).style(if i == current { button::secondary } else { button::text }).on_press(Message::Group(i));
    iced::widget::tooltip(b, text(tip).size(12), iced::widget::tooltip::Position::Bottom).into()
}

fn icon_button(icon: &'static str, tip: &'static str, msg: Message) -> Element<'static, Message> {
    let label = if icon.chars().next().is_some_and(|c| c as u32 >= 0x1F000) { emoji_text(icon) } else { text(icon) };
    let b = button(label.size(13)).padding([3, 6]).style(button::text).on_press(msg);
    iced::widget::tooltip(b, text(tip.to_string()).size(12), iced::widget::tooltip::Position::Left).into()
}

/// Windows: open at the mouse cursor like Win+V. Elsewhere the window manager places it.
fn position() -> window::Position {
    #[cfg(windows)]
    unsafe {
        let mut p = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
        if windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p) != 0 {
            CURSOR.store(((p.x as i64) << 32) | (p.y as u32 as i64), std::sync::atomic::Ordering::Relaxed);
            return window::Position::SpecificWith(|win, screen| {
                let v = CURSOR.load(std::sync::atomic::Ordering::Relaxed);
                let (x, y) = ((v >> 32) as i32 as f32, v as i32 as f32);
                iced::Point::new(x.min(screen.width - win.width).max(0.0), y.min(screen.height - win.height).max(0.0))
            });
        }
    }
    window::Position::Centered
}

#[cfg(windows)]
static CURSOR: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
