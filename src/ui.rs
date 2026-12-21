//! The popup: clipboard history ⇄ emoji / kaomoji / symbols, plus settings.
use crate::secrets::{self, GIF_PROVIDERS};
use crate::catalog::{self, EMOJI_GROUPS, Entry, KAOMOJI_GROUPS, Kind, SYMBOL_GROUPS};
use crate::clip;
use crate::gifs::{self, Anim, Gif};
use crate::config::{Config, WindowPosition};
use crate::events::{self, AppEvent, Panel};
use crate::history::{self, Content, History};
use crate::hotkey::{self, Combo};
use crate::i18n::t;
use crate::paste;
use iced::keyboard::{self, Key, Modifiers, key::Named};
use iced::widget::{Id, button, checkbox, column, container, image, mouse_area, operation, pick_list, row, scrollable, text, text_input};
use iced::window::{self, Direction};
use iced::{Alignment, Background, Border, Color, Element, Event, Length, Size, Subscription, Task, Theme};
use std::collections::HashMap;

const SEARCH: Id = Id::new("search");
const GIF_KEY_INPUT: Id = Id::new("gif_key");
const RATE_MAX_INPUT: Id = Id::new("rate_max");
const RATE_WIN_INPUT: Id = Id::new("rate_win");
const LIST: Id = Id::new("list");
/// Bumped on every emoji insert or new clipboard copy so stale 400ms restore timers cancel.
static RESTORE_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
const CATS: Id = Id::new("cats");
const MAX_RECENT: usize = 32;
const MAX_RESULTS: usize = 400;

const SKIN_TONES: [&str; 6] = ["✋", "✋🏻", "✋🏼", "✋🏽", "✋🏾", "✋🏿"];
const PASTE_KEYS: [&str; 3] = ["ctrl+v", "ctrl+shift+v", "shift+insert"];
/// (config value, label)
const LANGUAGES: [(&str, &str); 7] =
    [("auto", "Auto"), ("de", "Deutsch"), ("en", "English"), ("cs", "Čeština"), ("fr", "Français"), ("it", "Italiano"), ("ja", "日本語")];
const MAX_ITEMS: [usize; 5] = [25, 50, 100, 200, 500];
/// Rate-limit window choices in minutes (GIPHY and KLIPY allow 100 requests per hour).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Home,
    Clipboard,
    Emoji,
    Gif,
    Kaomoji,
    Symbols,
    Settings,
    Welcome,
}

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

#[derive(Clone, Debug)]
pub enum Message {
    #[cfg_attr(all(not(windows), not(debug_assertions)), allow(dead_code))]
    SipFont(bool),
    MonitorSize(Option<Size>),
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
    #[cfg(target_os = "linux")]
    FinishPasteAndReopen(crate::integration::KwinReopen),
    Reopen(bool),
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
    Menu(u64),
    Close,
    /// Category bar: wheel delta, scrolled (offset, max offset), arrow step.
    CatWheel(f32),
    CatScrolled(f32, f32),
    CatStep(f32),
    /// Picker list scrolled: (offset, max offset).
    ListScrolled(f32, f32),
    GifProvider(&'static str),
    GifKeyInput(String),
    GifKeySave,
    GifKeyDelete,
    GifKeyStatus(usize, Result<bool, String>),
    GifKey(Result<gifs::Keys, String>),
    GifTerms(Vec<String>),
    GifList(u64, Result<(&'static str, Vec<Gif>), String>),
    GifAnim(String, Anim),
    GifSearch(u64),
    GifPick(usize),
    GifReady(Result<(std::path::PathBuf, std::sync::Arc<[u8]>), String>),
    Tick,
    Pasted(Option<String>),
    SettingsPaste(u8, String),
    /// Typed text of the "max. requests" / "time window" fields.
    RateInput(bool, String),
    DragEnd,
}

pub struct App {
    cfg: Config,
    history: History,
    thumbs: HashMap<u64, image::Handle>,
    window: Option<window::Id>,
    focused_once: bool,
    /// Where the panel was last (Windows/X11; Wayland uses KWin rules).
    last_pos: Option<iced::Point>,
    /// Last reported monitor logical size (used for KDE Wayland tray-corner coordinates).
    screen_size: Option<Size>,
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
    menu: Option<u64>,
    cat_scroll: (f32, f32),
    /// Offsets (list, category bar) still to be restored in a freshly opened window. Until the
    /// scrollable reports them, its reports (0 from the first frame) are not stored.
    list_restore: Option<f32>,
    /// Current scroll offset of the picker list; rows far outside the view are drawn as blank space.
    list_y: f32,
    cat_restore: Option<f32>,
    /// System light/dark mode and accent colour, read again on every opening.
    look: crate::system::Look,
    /// Typed but not yet saved API keys, and whether a key is stored, per GIF provider.
    gif_input: String,
    /// What is on the system clipboard as far as we know, put back after an insert.
    /// shortcut: content we can't read (file lists, other formats) keeps the last known value;
    /// snapshot every format if that matters.
    last_clip: Option<Content>,
    gif_stored: [Option<Result<bool, String>>; 2],
    /// GIPHY key from the credential store (None until loaded), trending terms, shown GIFs.
    gif_key: Option<Result<gifs::Keys, String>>,
    /// Provider whose GIFs are shown (differs from the chosen one after a failover).
    gif_source: Option<&'static str>,
    /// Requests used per provider in the rate-limit window, shown in the GIF tab.
    gif_usage: Vec<(&'static str, usize)>,
    /// Text of the rate-limit fields (max. requests, window minutes) for the selected provider.
    rate_inputs: (String, String),
    gif_terms: Vec<String>,
    gif_list: Vec<Gif>,
    gif_status: Option<String>,
    gif_anims: HashMap<String, Anim>,
    gif_recent: Vec<Gif>,
    /// Bumped on every request, so late answers to old searches are dropped.
    gif_gen: u64,
    gif_start: std::time::Instant,
    /// When the "…" actions of `menu` were opened (they slide in).
    menu_at: std::time::Instant,
    /// True while a Wayland interactive move/resize grab is in progress (Mutter unfocuses the window mid-drag).
    dragging: bool,
}

fn recent_path() -> std::path::PathBuf {
    crate::config::data_dir().join("recent.json")
}

fn recent_gifs_path() -> std::path::PathBuf {
    crate::config::data_dir().join("recent_gifs.json")
}

/// Never log typed text (key presses, Shift state, search, API key fields) or clipboard content.
/// Insert is fine: it only carries entries of the built-in emoji/kaomoji/symbol catalog.
/// Debug log allowlist: only messages that carry no clipboard, typed or downloaded content.
/// New variants stay out of the log until they are added here.
fn loggable(msg: &Message) -> bool {
    match msg {
        Message::App(ev) => !matches!(ev, AppEvent::Clipboard(..)),
        Message::Window(_, ev) => !matches!(ev, window::Event::FileHovered(..) | window::Event::FileDropped(..)),
        Message::SipFont(..)
        | Message::MonitorSize(..)
        | Message::Tab(..)
        | Message::Group(..)
        | Message::Pick(..)
        | Message::Pin(..)
        | Message::Delete(..)
        | Message::ClearAll
        | Message::Reopen(..)
        | Message::InsertPending
        | Message::ClearPending
        | Message::SkinTone(..)
        | Message::Set(..)
        | Message::Record(..)
        | Message::ConfigureDesktopShortcuts
        | Message::RequestPastePermission
        | Message::Drag
        | Message::Resize
        | Message::CloseIfUnfocused
        | Message::Menu(..)
        | Message::Close
        | Message::CatWheel(..)
        | Message::CatScrolled(..)
        | Message::CatStep(..)
        | Message::ListScrolled(..)
        | Message::GifProvider(..)
        | Message::GifKeySave
        | Message::GifKeyDelete
        | Message::GifSearch(..)
        | Message::GifPick(..)
        | Message::DragEnd => true,
        #[cfg(target_os = "linux")]
        Message::FinishPasteAndReopen(..) => true,
        _ => false,
    }
}

pub fn boot(cfg: Config, first_run: bool) -> (App, Task<Message>) {
    let history = History::load(cfg.persist_history);
    let recent = std::fs::read(recent_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let thumbs: Vec<_> = history.items.iter().filter_map(|i| thumb_task(i.id, &i.content)).collect();
    let last_pos = cfg.pos.map(|(x, y)| iced::Point::new(x, y));
    let mut app = App {
        cfg,
        history,
        thumbs: HashMap::new(),
        window: None,
        focused_once: false,
        last_pos,
        screen_size: None,
        gif_input: Default::default(),
        last_clip: None,
        gif_stored: Default::default(),
        gif_key: None,
        gif_source: None,
        gif_usage: Vec::new(),
        rate_inputs: Default::default(),
        gif_terms: Vec::new(),
        gif_list: Vec::new(),
        gif_status: None,
        gif_anims: HashMap::new(),
        gif_recent: std::fs::read(recent_gifs_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default(),
        gif_gen: 0,
        gif_start: std::time::Instant::now(),
        menu_at: std::time::Instant::now(),
        dragging: false,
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
        menu: None,
        cat_scroll: (0.0, 0.0),
        list_restore: None,
        list_y: 0.0,
        cat_restore: None,
        look: crate::system::look(),
    };
    let welcome = if first_run { app.open_welcome() } else { Task::none() };
    (app, Task::batch(thumbs).chain(welcome))
}

fn thumb_task(id: u64, c: &Content) -> Option<Task<Message>> {
    let Content::Image { png, .. } = c else { return None };
    let png = png.clone();
    Some(Task::future(async move {
        tokio::task::spawn_blocking(move || {
            let img = clip::decode_image_bounded(&png)?.thumbnail(640, 240).into_rgba8();
            Some(Message::Thumb(id, image::Handle::from_rgba(img.width(), img.height(), img.into_raw())))
        })
        .await
        .ok()
        .flatten()
    })
    .and_then(Task::done))
}

/// "Recently used" pseudo-group.
const RECENT: usize = usize::MAX;

/// Width of one action ("paste as text", "delete") beside a slid clipboard entry.
const ACTION_W: f32 = 76.0;

fn recent_entries(app: &App) -> Vec<&'static Entry> {
    let cat = catalog::get();
    app.recent
        .iter()
        .filter_map(|r| cat.entries.iter().find(|e| e.text == r || e.emoji.and_then(|em| em.skin_tones()).is_some_and(|mut t| t.any(|x| x.as_str() == r))))
        .collect()
}

fn kind_of(tab: Tab) -> Kind {
    match tab {
        Tab::Kaomoji => Kind::Kaomoji,
        Tab::Symbols => Kind::Symbol,
        _ => Kind::Emoji,
    }
}

/// Picker tabs whose position is remembered (GIFs load asynchronously, so they are left out).
const PICKER_TABS: [(Tab, &str); 4] = [(Tab::Home, "home"), (Tab::Emoji, "emoji"), (Tab::Kaomoji, "kaomoji"), (Tab::Symbols, "symbols")];

fn picker_name(tab: Tab) -> Option<&'static str> {
    PICKER_TABS.iter().find(|p| p.0 == tab).map(|p| p.1)
}

fn group_count(kind: Kind) -> usize {
    match kind {
        Kind::Emoji => EMOJI_GROUPS.len(),
        Kind::Kaomoji => KAOMOJI_GROUPS.len(),
        Kind::Symbol => SYMBOL_GROUPS.len(),
    }
}

fn group_name(kind: Kind, g: usize) -> &'static str {
    match kind {
        Kind::Emoji => t(EMOJI_GROUPS[g].0, EMOJI_GROUPS[g].1),
        Kind::Kaomoji => t(KAOMOJI_GROUPS[g].0, KAOMOJI_GROUPS[g].1),
        Kind::Symbol => t(SYMBOL_GROUPS[g].0, SYMBOL_GROUPS[g].1),
    }
}

/// What the picker tabs show, as titled sections, in display order (also the keyboard order).
fn sections(app: &App) -> Vec<(&'static str, Kind, Vec<&'static Entry>)> {
    let cat = catalog::get();
    let words: Vec<String> = app.query.to_lowercase().split_whitespace().map(str::to_owned).collect();
    let all = |k: Kind| cat.entries.iter().filter(move |e| e.kind == k);
    let recent = |k: Kind| recent_entries(app).into_iter().filter(|e| e.kind == k).collect::<Vec<_>>();
    if !words.is_empty() {
        let hits = |k: Kind| all(k).filter(|e| e.matches(&words)).take(MAX_RESULTS).collect::<Vec<_>>();
        return match app.tab {
            Tab::Emoji => vec![(t("Suchergebnisse", "Search results"), Kind::Emoji, hits(Kind::Emoji))],
            _ => [("Emoji", Kind::Emoji), ("Kaomoji", Kind::Kaomoji), (t("Symbole", "Symbols"), Kind::Symbol)]
                .into_iter()
                .map(|(t, k)| (t, k, hits(k)))
                .filter(|s| !s.2.is_empty())
                .collect(),
        };
    }
    if app.tab == Tab::Home {
        let mut out = Vec::new();
        for (title, k, n) in [("Emoji", Kind::Emoji, 12), ("Kaomoji", Kind::Kaomoji, 6), (t("Symbole", "Symbols"), Kind::Symbol, 12)] {
            let mut v = recent(k);
            let rest: Vec<_> = all(k).filter(|e| !v.iter().any(|r| r.text == e.text)).take(n).collect();
            v.extend(rest);
            v.truncate(n);
            out.push((title, k, v));
        }
        return out;
    }
    let kind = kind_of(app.tab);
    if app.group != RECENT {
        return vec![(group_name(kind, app.group), kind, all(kind).filter(|e| e.group == app.group).collect())];
    }
    let mut out = Vec::new();
    let r = recent(kind);
    if !r.is_empty() {
        out.push((t("Zuletzt verwendet", "Recently used"), kind, r));
    }
    let groups = match kind {
        Kind::Emoji | Kind::Symbol => 1, // like Windows: recents + first category; the category bar reaches the rest
        Kind::Kaomoji => KAOMOJI_GROUPS.len(),
    };
    for g in 0..groups {
        out.push((group_name(kind, g), kind, all(kind).filter(|e| e.group == g).collect()));
    }
    out
}

fn entries(app: &App) -> Vec<&'static Entry> {
    sections(app).into_iter().flat_map(|s| s.2).collect()
}

/// Height of one picker tile (and so of one grid row).
fn tile_height(kind: Kind) -> f32 {
    match kind {
        Kind::Emoji => 52.0,
        Kind::Kaomoji => 32.0,
        Kind::Symbol => 44.0,
    }
}

fn cols(kind: Kind, width: f32) -> usize {
    let tile = match kind {
        Kind::Emoji => 56.0,
        Kind::Kaomoji => 116.0,
        Kind::Symbol => 56.0,
    };
    (((width - 36.0) / tile) as usize).max(3)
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
    fn reset_rate_inputs(&mut self) {
        let r = gifs::rate(&self.cfg.gif_rates, GIF_PROVIDERS[self.gif_index()].0);
        self.rate_inputs = (r.max.to_string(), r.window_min.to_string());
    }

    fn gif_refresh_usage(&mut self) {
        let order: Vec<_> = self.gif_key.as_ref().and_then(|k| k.as_ref().ok()).map(|k| k.iter().map(|k| k.0).collect()).unwrap_or_default();
        self.gif_usage = gifs::usage(&order);
    }

    /// Provider whose attribution and search placeholder are shown: the one that answered last.
    fn gif_shown(&self) -> &'static str {
        self.gif_source.unwrap_or(GIF_PROVIDERS[self.gif_index()].0)
    }

    fn gif_index(&self) -> usize {
        GIF_PROVIDERS.iter().position(|p| p.0 == self.cfg.gif_provider).unwrap_or(0)
    }

    fn save_history(&self) {
        let bytes = self.history.snapshot(self.cfg.persist_history);
        history::save_async(bytes);
    }

    fn save_recent(&self) {
        let _ = crate::config::write_atomic(&recent_path(), &serde_json::to_vec(&self.recent).unwrap_or_default(), true);
    }

    fn panel_position(&self) -> window::Position {
        let saved = self.last_pos.or_else(|| self.cfg.pos.map(|(x, y)| iced::Point::new(x, y)));
        crate::placement::window_position(self.cfg.window_position, saved)
    }

    fn sync_kwin(&self) {
        let screen = self.screen_size.map(|s| (s.width, s.height));
        crate::integration::sync_kwin_position(self.cfg.window_position, (self.cfg.width, self.cfg.height), screen);
    }

    fn open(&mut self, panel: Panel) -> Task<Message> {
        self.query.clear();
        self.selected = 0;
        self.group = RECENT;
        self.tab = match panel {
            Panel::Clipboard => Tab::Clipboard,
            Panel::Emoji => {
                // Back where the panel was left: same tab and category (scroll follows in show()).
                let pos = &self.cfg.picker_pos;
                let tab = PICKER_TABS.iter().find(|p| p.1 == pos.tab).map_or(Tab::Emoji, |p| p.0);
                if tab != Tab::Home && pos.group < group_count(kind_of(tab)) {
                    self.group = pos.group;
                }
                tab
            }
        };
        self.menu = None;
        self.pending.clear();
        self.show(self.panel_position(), false)
    }

    /// Opens the window without resetting tab, category or search (used after an emoji insert).
    fn show(&mut self, position: window::Position, reopen: bool) -> Task<Message> {
        self.look = crate::system::look();
        paste::remember_target();
        self.focused_once = false;
        self.dragging = false;
        #[cfg(target_os = "linux")]
        let app_id = if reopen { format!("{}.reopen", crate::portal::APP_ID) } else { crate::portal::APP_ID.into() };
        #[cfg(not(target_os = "linux"))]
        let _ = reopen;
        let (id, open) = window::open(window::Settings {
            size: Size::new(self.cfg.width.max(crate::config::DEFAULT_WIDTH), self.cfg.height.max(crate::config::DEFAULT_HEIGHT)),
            min_size: Some(Size::new(crate::config::DEFAULT_WIDTH, crate::config::DEFAULT_HEIGHT)),
            position,
            decorations: false,
            resizable: true,
            level: window::Level::AlwaysOnTop,
            exit_on_close_request: false,
            #[cfg(target_os = "linux")]
            platform_specific: window::settings::PlatformSpecific { application_id: app_id, ..Default::default() },
            #[cfg(windows)]
            platform_specific: window::settings::PlatformSpecific { skip_taskbar: true, corner_preference: window::settings::platform::CornerPreference::Round, ..Default::default() },
            ..Default::default()
        });
        self.window = Some(id);
        let mon = window::monitor_size(id).map(Message::MonitorSize);
        // Fonts can only be loaded once a window (and with it the renderer) exists.
        let font = if sip_font().is_none() { load_sip_font() } else { Task::none() };
        let restore = self.restore_scroll();
        open.discard().chain(mon).chain(font).chain(window::gain_focus(id)).chain(operation::focus(SEARCH)).chain(restore)
    }

    /// Compact centered notice shown once on the very first start.
    fn open_welcome(&mut self) -> Task<Message> {
        self.tab = Tab::Welcome;
        self.look = crate::system::look();
        self.focused_once = false;
        self.dragging = false;
        let (id, open) = window::open(window::Settings {
            size: Size::new(360.0, 175.0),
            position: window::Position::Centered,
            decorations: false,
            resizable: false,
            level: window::Level::AlwaysOnTop,
            exit_on_close_request: false,
            #[cfg(target_os = "linux")]
            platform_specific: window::settings::PlatformSpecific { application_id: format!("{}.welcome", crate::portal::APP_ID), ..Default::default() },
            #[cfg(windows)]
            platform_specific: window::settings::PlatformSpecific { skip_taskbar: true, corner_preference: window::settings::platform::CornerPreference::Round, ..Default::default() },
            ..Default::default()
        });
        self.window = Some(id);
        let center = window::monitor_size(id).then(move |mon| match mon {
            Some(s) => window::move_to(id, iced::Point::new(((s.width - 360.0) / 2.0).max(0.0), ((s.height - 175.0) / 2.0).max(0.0))),
            None => Task::none(),
        });
        open.discard().chain(center).chain(window::gain_focus(id))
    }

    /// A new window starts scrolled to the top: scroll the picker back to where it was left.
    fn restore_scroll(&mut self) -> Task<Message> {
        let pos = &self.cfg.picker_pos;
        let same = picker_name(self.tab) == Some(pos.tab.as_str()) && (self.tab == Tab::Home || self.group == pos.group) && self.query.is_empty();
        self.list_restore = (same && pos.scroll > 0.0).then_some(pos.scroll);
        self.cat_restore = (same && pos.cat_scroll > 0.0).then_some(pos.cat_scroll);
        self.cat_scroll = (0.0, 0.0);
        let list = self.list_restore.map_or(Task::none(), |y| operation::scroll_to(LIST, scrollable::AbsoluteOffset { x: None, y: Some(y) }));
        let cats = self.cat_restore.map_or(Task::none(), |x| operation::scroll_to(CATS, scrollable::AbsoluteOffset { x: Some(x), y: None }));
        list.chain(cats)
    }

    /// Remembers the picker tab and category shown now, scrolled to the top.
    fn note_picker_tab(&mut self, cat_scroll: f32) {
        self.list_restore = None;
        self.list_y = 0.0;
        self.cat_restore = None;
        if let (Some(name), true) = (picker_name(self.tab), self.query.is_empty()) {
            self.cfg.picker_pos = crate::config::PickerPos { tab: name.into(), group: self.group, scroll: 0.0, cat_scroll };
        }
    }

    fn close(&mut self) -> Task<Message> {
        self.recording = None;
        self.dragging = false;
        self.cfg.save();
        if self.cfg.window_position == WindowPosition::Tray && self.tab != Tab::Welcome {
            self.sync_kwin();
        }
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
        self.last_clip = Some(match &content {
            Content::Text { text, .. } if plain => Content::Text { text: text.clone(), html: None },
            c => c.clone(),
        });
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
        self.paste_and_reopen()
    }

    /// Hides the panel, pastes what is on the clipboard now, puts the previous clipboard back
    /// and shows the panel again at the exact same position if enabled.
    fn paste_and_reopen(&mut self) -> Task<Message> {
        if !self.cfg.auto_paste {
            return self.close();
        }
        // On KDE Wayland (except `Last`, where KWin already remembers position), capture the
        // window's exact coordinates before closing so auto-reopen returns to the same spot.
        #[cfg(target_os = "linux")]
        if self.cfg.reopen_after_insert
            && self.cfg.window_position != WindowPosition::Last
            && std::env::var_os("WAYLAND_DISPLAY").is_some()
        {
            return Task::perform(crate::integration::prepare_kwin_reopen(), Message::FinishPasteAndReopen);
        }
        self.finish_paste_and_reopen(false, None)
    }

    fn finish_paste_and_reopen(&mut self, use_reopen_id: bool, reconfigured_at: Option<std::time::Instant>) -> Task<Message> {
        let close = self.close();
        let previous = self.last_clip.clone();
        let restore_gen = RESTORE_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        let (keys, delay, reopen) = (self.cfg.paste_keys.clone(), self.cfg.paste_delay_ms, self.cfg.reopen_after_insert);
        // Hide so the target app gets focus and the paste; reopen on the same tab if enabled.
        close.chain(Task::future(async move {
            let pasted = paste::paste(keys, delay).await;
            if crate::debug::on() {
                eprintln!("[paste] {}ms keystroke sent: {pasted}", crate::debug::ms());
            }
            // If paste failed the text stays on the clipboard for a manual Ctrl+V.
            if let (true, Some(prev)) = (pasted, previous) {
                tokio::spawn(async move {
                    // Give the target app time to read the clipboard before restoring it.
                    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                    if RESTORE_GEN.load(std::sync::atomic::Ordering::Relaxed) == restore_gen {
                        clip::set(&prev, false);
                    }
                });
            }
            if pasted && reopen && let Some(at) = reconfigured_at {
                // KWin's Workspace::reconfigure() reloads kwinrulesrc after a 200 ms debounce timer.
                let wait = std::time::Duration::from_millis(250).saturating_sub(at.elapsed());
                if !wait.is_zero() {
                    tokio::time::sleep(wait).await;
                }
            }
            pasted
        })
        .then(move |pasted| if pasted && reopen { Task::done(Message::Reopen(use_reopen_id)) } else { Task::none() }))
    }

    /// Opening the GIF tab: load the key first, then trending terms and GIFs.
    fn gif_open(&mut self) -> Task<Message> {
        match &self.gif_key {
            None => Task::perform(secrets::gif_keys(GIF_PROVIDERS[self.gif_index()].0), Message::GifKey),
            Some(Ok(k)) if !k.is_empty() => self.gif_fetch(),
            Some(_) => Task::none(),
        }
    }

    /// Loads what the GIF tab shows now: search results, a trending term, "Trending" or recents.
    fn gif_fetch(&mut self) -> Task<Message> {
        self.gif_gen += 1;
        self.selected = 0;
        let generation = self.gif_gen;
        let Some(Ok(keys)) = self.gif_key.clone() else { return Task::none() };
        let q = self.query.trim();
        if q.is_empty() && self.group == RECENT {
            self.gif_list = self.gif_recent.clone();
            self.gif_status = self.gif_list.is_empty().then(|| t("Noch keine GIFs verwendet.", "No GIFs used yet.").into());
            return self.gif_load_anims();
        }
        let query = if !q.is_empty() { Some(q.to_string()) } else { self.group.checked_sub(1).and_then(|i| self.gif_terms.get(i).cloned()) };
        self.gif_list.clear();
        self.gif_status = Some(t("Wird geladen …", "Loading …").into());
        Task::perform(gifs::gifs(keys, query, crate::i18n::code()), move |r| Message::GifList(generation, r))
    }

    /// Fetches the previews not in memory yet and forgets those no longer shown.
    fn gif_load_anims(&mut self) -> Task<Message> {
        let list = &self.gif_list;
        self.gif_anims.retain(|id, _| list.iter().any(|g| &g.id == id));
        Task::batch(self.gif_list.iter().filter(|g| !self.gif_anims.contains_key(&g.id)).map(|g| {
            let id = g.id.clone();
            Task::future(gifs::anim(g.preview.clone())).then(move |r| match r {
                Ok(a) => Task::done(Message::GifAnim(id.clone(), a)),
                Err(_) => Task::none(),
            })
        }))
    }

    fn apply_settings(&mut self) {
        self.cfg.save();
        self.status = hotkey::apply(&self.cfg).err();
        self.history.trim(self.cfg.max_items);
        self.thumbs.retain(|id, _| self.history.get(*id).is_some());
        self.save_history();
    }

    fn move_selection(&mut self, delta: isize) -> Task<Message> {
        let len = match self.tab {
            Tab::Clipboard => history_view_items(self).len(),
            Tab::Settings | Tab::Welcome => return Task::none(),
            Tab::Gif => self.gif_list.len(),
            _ => entries(self).len(),
        };
        if len == 0 {
            return Task::none();
        }
        let step = match self.tab {
            Tab::Clipboard => delta.signum(),
            _ if delta.abs() == 1 => delta.signum(),
            Tab::Gif => delta.signum() * 3,
            _ => delta.signum() * cols(kind_of(self.tab), self.cfg.width) as isize,
        };
        self.selected = (self.selected as isize + step).clamp(0, len as isize - 1) as usize;
        operation::snap_to(LIST, scrollable::RelativeOffset { x: 0.0, y: self.selected as f32 / (len.max(2) - 1) as f32 })
    }

    fn activate(&mut self, shift: bool) -> Task<Message> {
        match self.tab {
            Tab::Clipboard => {
                let id = history_view_items(self).get(self.selected).map(|i| i.id);
                id.map_or(Task::none(), |id| self.pick(id, shift))
            }
            Tab::Settings | Tab::Welcome => Task::none(),
            Tab::Gif => self.update(Message::GifPick(self.selected)),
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
        if crate::debug::on() && loggable(&msg) {
            eprintln!("[ui] {}ms {msg:?}", crate::debug::ms());
        }
        match msg {
            Message::App(AppEvent::Toggle(panel)) => {
                let enabled = match panel {
                    Panel::Clipboard => self.cfg.clipboard_enabled,
                    Panel::Emoji => self.cfg.emoji_enabled,
                };
                if self.window.is_some() {
                    if self.tab == Tab::Welcome {
                        let close = self.close();
                        return if enabled { close.chain(self.open(panel)) } else { close };
                    }
                    return self.close();
                }
                if enabled { self.open(panel) } else { Task::none() }
            }
            Message::App(AppEvent::Settings) => {
                self.reset_rate_inputs();
                let task = if self.window.is_some() && self.tab == Tab::Welcome {
                    self.close().chain(self.open(Panel::Clipboard))
                } else if self.window.is_some() {
                    Task::none()
                } else {
                    self.open(Panel::Clipboard)
                };
                self.tab = Tab::Settings;
                let load = (0..GIF_PROVIDERS.len()).map(|i| Task::perform(secrets::has_key(GIF_PROVIDERS[i].0), move |r| Message::GifKeyStatus(i, r)));
                task.chain(Task::batch(load))
            }
            Message::App(AppEvent::Clipboard(c)) => {
                RESTORE_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                self.last_clip = Some(c.clone());
                if !self.cfg.clipboard_enabled {
                    return Task::none();
                }
                let is_img = matches!(c, Content::Image { .. });
                if self.history.add(c, self.cfg.max_items) {
                    self.thumbs.retain(|id, _| self.history.get(*id).is_some());
                    self.save_history();
                    let top = &self.history.items[0];
                    if is_img && !self.thumbs.contains_key(&top.id) {
                        return thumb_task(top.id, &top.content).unwrap_or_else(Task::none);
                    }
                }
                Task::none()
            }
            Message::App(AppEvent::ClipboardCleared) => {
                self.last_clip = self.history.items.first().filter(|_| self.cfg.restore_empty_clipboard).map(|top| top.content.clone());
                if let Some(c) = &self.last_clip {
                    clip::set(c, false);
                }
                Task::none()
            }
            Message::App(AppEvent::ClipboardHidden) => {
                // A password must neither be put back later nor be overwritten by a pending restore.
                RESTORE_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                self.last_clip = None;
                Task::none()
            }
            Message::SipFont(ok) => {
                SIP_FONT.store(ok, std::sync::atomic::Ordering::Relaxed);
                Task::none()
            }
            Message::MonitorSize(s) => {
                if let Some(s) = s {
                    self.screen_size = Some(s);
                    if self.cfg.window_position == WindowPosition::Tray {
                        self.sync_kwin();
                    }
                }
                Task::none()
            }
            Message::App(AppEvent::Quit) => {
                self.cfg.save();
                history::flush();
                // iced::exit() left the process running on Windows (hook/tray threads); history writes are atomic.
                std::process::exit(0)
            }
            Message::Window(id, ev) => {
                if Some(id) != self.window {
                    return Task::none();
                }
                match ev {
                    window::Event::Focused => {
                        let first_focus = !self.focused_once;
                        self.focused_once = true;
                        self.focused = true;
                        self.dragging = false;
                        let mon = if self.screen_size.is_none() {
                            window::monitor_size(id).map(Message::MonitorSize)
                        } else {
                            Task::none()
                        };
                        #[cfg(target_os = "linux")]
                        let presync = if first_focus
                            && !matches!(self.tab, Tab::Welcome | Tab::Settings)
                            && self.cfg.reopen_after_insert
                            && self.cfg.window_position != WindowPosition::Last
                            && std::env::var_os("WAYLAND_DISPLAY").is_some()
                        {
                            Task::future(crate::integration::prepare_kwin_reopen()).discard()
                        } else {
                            Task::none()
                        };
                        #[cfg(not(target_os = "linux"))]
                        let presync = {
                            let _ = first_focus;
                            Task::none()
                        };
                        return Task::batch([mon, presync]);
                    }
                    // Some compositors send a short leave/enter (e.g. keymap changes), and GNOME
                    // Mutter unfocuses the window for the duration of an interactive move/resize.
                    window::Event::Unfocused => {
                        self.focused = false;
                        if self.focused_once && !self.dragging && self.recording.is_none() && self.tab != Tab::Welcome {
                            return Task::future(tokio::time::sleep(std::time::Duration::from_millis(150))).map(|_| Message::CloseIfUnfocused);
                        }
                    }
                    window::Event::Resized(s) if self.tab != Tab::Welcome => {
                        self.cfg.width = s.width.max(crate::config::DEFAULT_WIDTH);
                        self.cfg.height = s.height.max(crate::config::DEFAULT_HEIGHT);
                    }
                    window::Event::Closed => {
                        self.window = None;
                        self.dragging = false;
                    }
                    window::Event::Moved(p) if self.tab != Tab::Welcome => {
                        self.last_pos = Some(p);
                        self.cfg.pos = Some((p.x, p.y));
                    }
                    window::Event::Opened { position: Some(p), .. } if self.tab != Tab::Welcome => {
                        self.last_pos = Some(p);
                        if self.cfg.pos.is_none() {
                            self.cfg.pos = Some((p.x, p.y));
                        }
                    }
                    _ => {}
                }
                Task::none()
            }
            Message::Key(key, mods, captured) => self.on_key(key, mods, captured),
            Message::Query(q) => {
                // Keeps typing in the box after the X button cleared it.
                let refocus = if q.is_empty() { operation::focus(SEARCH) } else { Task::none() };
                self.query = q;
                self.selected = 0;
                self.list_restore = None;
                self.cat_restore = None;
                if self.tab != Tab::Gif {
                    return refocus;
                }
                // Search once typing pauses.
                self.gif_gen += 1;
                let generation = self.gif_gen;
                refocus.chain(Task::future(tokio::time::sleep(std::time::Duration::from_millis(400))).map(move |_| Message::GifSearch(generation)))
            }
            Message::Tab(t) => {
                self.tab = t;
                self.group = RECENT;
                self.menu = None;
                self.selected = 0;
                self.cat_scroll = (0.0, 0.0);
                self.query.clear();
                self.note_picker_tab(0.0);
                if t == Tab::Gif {
                    // Like Win+.: GIFs open on "Trending".
                    self.group = 0;
                    return operation::focus(SEARCH).chain(self.gif_open());
                }
                operation::focus(SEARCH)
            }
            Message::Group(g) => {
                self.group = g;
                self.selected = 0;
                self.note_picker_tab(self.cat_scroll.0);
                let fetch = if self.tab == Tab::Gif { self.gif_fetch() } else { Task::none() };
                operation::snap_to(LIST, scrollable::RelativeOffset::START).chain(fetch)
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
                    Setting::ReopenAfterInsert(v) => self.cfg.reopen_after_insert = v,
                    Setting::Persist(v) => self.cfg.persist_history = v,
                    Setting::PasteKeys(v) => self.cfg.paste_keys = v.into(),
                    Setting::MaxItems(v) => self.cfg.max_items = v,
                    Setting::WindowPosition(v) => {
                        self.cfg.window_position = v;
                        self.sync_kwin();
                    }
                    // Both apply to the provider picked in the GIF settings.
                    Setting::RateWindow(v) => {
                        self.cfg.gif_rates.entry(GIF_PROVIDERS[self.gif_index()].0.into()).or_default().window_min = v;
                        gifs::set_rates(&self.cfg.gif_rates);
                    }
                    Setting::RateMax(v) => {
                        self.cfg.gif_rates.entry(GIF_PROVIDERS[self.gif_index()].0.into()).or_default().max = v;
                        gifs::set_rates(&self.cfg.gif_rates);
                    }
                    Setting::Language(v) => {
                        self.cfg.language = LANGUAGES.iter().find(|l| l.1 == v).map_or("auto", |l| l.0).into();
                        crate::i18n::set(&self.cfg.language);
                        crate::tray::relabel();
                    }
                }
                self.apply_settings();
                Task::none()
            }
            Message::GifProvider(name) => {
                self.cfg.gif_provider = GIF_PROVIDERS.iter().find(|p| p.1 == name).map_or("giphy", |p| p.0).into();
                self.reset_rate_inputs();
                self.cfg.save();
                self.gif_input.clear();
                // The GIF tab loads the new provider's key and terms next time.
                self.gif_key = None;
                self.gif_source = None;
                self.gif_terms.clear();
                Task::none()
            }
            Message::GifKeyInput(s) => {
                self.gif_input = s;
                Task::none()
            }
            Message::GifKeySave if !self.gif_input.trim().is_empty() => {
                let key = std::mem::take(&mut self.gif_input);
                let i = self.gif_index();
                Task::perform(secrets::set_key(GIF_PROVIDERS[i].0, key), move |r| Message::GifKeyStatus(i, r))
            }
            Message::GifKeySave => Task::none(),
            Message::GifKeyDelete => {
                let i = self.gif_index();
                Task::perform(secrets::delete_key(GIF_PROVIDERS[i].0), move |r| Message::GifKeyStatus(i, r))
            }
            Message::GifKeyStatus(i, r) => {
                self.gif_stored[i] = Some(r);
                // Load the key again next time the GIF tab opens.
                self.gif_key = None;
                self.gif_source = None;
                Task::none()
            }
            Message::GifKey(k) => {
                let keys = k.as_ref().ok().cloned().unwrap_or_default();
                self.gif_key = Some(k);
                if keys.is_empty() {
                    return Task::none();
                }
                let terms = Task::perform(gifs::trending_terms(keys, crate::i18n::code()), |r| Message::GifTerms(r.unwrap_or_default()));
                terms.chain(self.gif_fetch())
            }
            Message::GifTerms(v) => {
                self.gif_terms = v;
                self.gif_refresh_usage();
                Task::none()
            }
            Message::GifSearch(generation) if generation == self.gif_gen => self.gif_fetch(),
            Message::GifSearch(_) => Task::none(),
            Message::GifList(generation, r) if generation == self.gif_gen => {
                match r {
                    Ok((source, list)) => {
                        self.gif_source = Some(source);
                        self.gif_status = list.is_empty().then(|| t("Keine Treffer.", "No results.").into());
                        self.gif_list = list;
                    }
                    Err(e) => self.gif_status = Some(e),
                }
                self.gif_refresh_usage();
                self.gif_load_anims()
            }
            Message::GifList(..) => Task::none(),
            Message::GifAnim(id, a) => {
                self.gif_anims.insert(id, a);
                Task::none()
            }
            Message::GifPick(i) => {
                let Some(g) = self.gif_list.get(i).cloned() else { return Task::none() };
                self.gif_recent.retain(|r| r.id != g.id);
                self.gif_recent.insert(0, g.clone());
                self.gif_recent.truncate(MAX_RECENT);
                let _ = crate::config::write_atomic(&recent_gifs_path(), &serde_json::to_vec(&self.gif_recent).unwrap_or_default(), true);
                self.gif_status = Some(t("GIF wird geladen …", "Loading GIF …").into());
                Task::perform(gifs::download(g), Message::GifReady)
            }
            Message::GifReady(r) => match r {
                Ok((path, bytes)) => {
                    self.gif_status = None;
                    clip::set_gif(&path, bytes);
                    self.paste_and_reopen()
                }
                Err(e) => {
                    self.gif_status = Some(e);
                    Task::none()
                }
            },
            Message::Tick => Task::none(),
            Message::Pasted(Some(text)) => {
                let text = text.trim_end_matches(['\r', '\n']).to_string();
                if self.tab == Tab::Settings {
                    let t1 = text.clone();
                    let t2 = text.clone();
                    return Task::batch([
                        operation::is_focused(GIF_KEY_INPUT).then(move |f| if f { Task::done(Message::SettingsPaste(0, t1.clone())) } else { Task::none() }),
                        operation::is_focused(RATE_MAX_INPUT).then(move |f| if f { Task::done(Message::SettingsPaste(1, t2.clone())) } else { Task::none() }),
                        operation::is_focused(RATE_WIN_INPUT).then(move |f| if f { Task::done(Message::SettingsPaste(2, text.clone())) } else { Task::none() }),
                    ]);
                }
                let q = format!("{}{text}", self.query);
                self.update(Message::Query(q)).chain(operation::move_cursor_to_end(SEARCH))
            }
            Message::Pasted(None) => Task::none(),
            Message::SettingsPaste(field, text) => match field {
                0 => {
                    self.gif_input.push_str(text.trim());
                    Task::none()
                }
                1 => {
                    let s = format!("{}{}", self.rate_inputs.0, text.trim());
                    self.update(Message::RateInput(true, s))
                }
                2 => {
                    let s = format!("{}{}", self.rate_inputs.1, text.trim());
                    self.update(Message::RateInput(false, s))
                }
                _ => Task::none(),
            },
            Message::RateInput(max, s) => {
                let s: String = s.chars().filter(char::is_ascii_digit).take(6).collect();
                // Only whole numbers above 0 are applied; an empty or 0 field keeps the last value.
                let n: u64 = s.parse().unwrap_or(0);
                if max {
                    self.rate_inputs.0 = s;
                } else {
                    self.rate_inputs.1 = s;
                }
                match (n, max) {
                    (0, _) => Task::none(),
                    (n, true) => self.update(Message::Set(Setting::RateMax(n as usize))),
                    (n, false) => self.update(Message::Set(Setting::RateWindow(n))),
                }
            }
            Message::Record(p) => {
                self.recording = Some(p);
                self.status = Some(t("Tastenkombination drücken … (Esc bricht ab)", "Press a key combination … (Esc cancels)").into());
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
                    crate::portal::reinit_remote_desktop();
                }
                Task::none()
            }
            Message::CloseIfUnfocused if !self.focused && !self.dragging && self.window.is_some() => self.close(),
            Message::CloseIfUnfocused => Task::none(),
            Message::Menu(id) => {
                self.menu = if self.menu == Some(id) { None } else { Some(id) };
                self.menu_at = std::time::Instant::now();
                Task::none()
            }
            Message::Close => self.close(),
            #[cfg(target_os = "linux")]
            Message::FinishPasteAndReopen(prep) => self.finish_paste_and_reopen(prep.use_reopen_id, prep.reconfigured_at),
            Message::Reopen(use_reopen_id) => match self.window {
                Some(_) => Task::none(),
                None => {
                    let pos = crate::placement::reopen_position(self.cfg.window_position, self.last_pos);
                    self.show(pos, use_reopen_id)
                }
            },
            Message::CatWheel(dy) => operation::scroll_by(CATS, scrollable::AbsoluteOffset { x: -dy, y: 0.0 }),
            Message::CatScrolled(x, max) => {
                if let Some(target) = self.cat_restore {
                    // The first frame of a new window reports 0: scroll again until the target shows.
                    if (x - target.min(max)).abs() > 1.0 {
                        return operation::scroll_to(CATS, scrollable::AbsoluteOffset { x: Some(target), y: None });
                    }
                    self.cat_restore = None;
                }
                self.cat_scroll = (x, max);
                if picker_name(self.tab).is_some() && self.query.is_empty() {
                    self.cfg.picker_pos.cat_scroll = x;
                }
                Task::none()
            }
            Message::ListScrolled(y, max) => {
                self.list_y = y;
                if let Some(target) = self.list_restore {
                    if (y - target.min(max)).abs() > 1.0 {
                        return operation::scroll_to(LIST, scrollable::AbsoluteOffset { x: None, y: Some(target) });
                    }
                    self.list_restore = None;
                }
                if picker_name(self.tab).is_some() && self.query.is_empty() {
                    self.cfg.picker_pos.scroll = y;
                }
                Task::none()
            }
            Message::CatStep(dx) => operation::scroll_by(CATS, scrollable::AbsoluteOffset { x: dx, y: 0.0 }),
            Message::Drag => {
                #[cfg(target_os = "linux")]
                if std::env::var_os("WAYLAND_DISPLAY").is_some() {
                    self.dragging = true;
                }
                self.window.map_or(Task::none(), window::drag)
            }
            Message::Resize => {
                #[cfg(target_os = "linux")]
                if std::env::var_os("WAYLAND_DISPLAY").is_some() {
                    self.dragging = true;
                }
                self.window.map_or(Task::none(), |id| window::drag_resize(id, Direction::SouthEast))
            }
            Message::DragEnd => {
                if self.focused {
                    self.dragging = false;
                }
                Task::none()
            }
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
        if self.tab == Tab::Welcome {
            return match key {
                Key::Named(Named::Escape | Named::Enter) => self.close(),
                _ => Task::none(),
            };
        }
        match key {
            // shortcut: pastes at the end of the field (iced can't tell us the cursor), fine for keys and searches.
            Key::Character(c) if mods.control() && c.as_str().eq_ignore_ascii_case("v") && clip::own_paste() => Task::perform(clip::get_text(), Message::Pasted),
            Key::Named(Named::Escape) => self.close(),
            Key::Named(Named::ArrowDown) => self.move_selection(2),
            Key::Named(Named::ArrowUp) => self.move_selection(-2),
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
                let order = [Tab::Home, Tab::Emoji, Tab::Gif, Tab::Kaomoji, Tab::Symbols, Tab::Clipboard];
                let i = order.iter().position(|t| *t == self.tab).unwrap_or(0);
                let n = if mods.shift() { i + order.len() - 1 } else { i + 1 } % order.len();
                self.update(Message::Tab(order[n % order.len()]))
            }
            Key::Character(c) if !captured && !mods.control() && !mods.alt() && !mods.logo() && matches!(self.tab, Tab::Clipboard | Tab::Kaomoji | Tab::Symbols) => {
                if self.tab != Tab::Clipboard {
                    self.tab = Tab::Home;
                }
                self.query.push_str(c.as_str());
                self.selected = 0;
                operation::focus(SEARCH).chain(operation::move_cursor_to_end(SEARCH))
            }
            Key::Character(c) if mods.control() && c.as_str().eq_ignore_ascii_case("p") && self.tab == Tab::Clipboard => {
                let id = history_view_items(self).get(self.selected).map(|i| i.id);
                id.map_or(Task::none(), |id| self.update(Message::Pin(id)))
            }
            _ => Task::none(),
        }
    }

    pub fn subscription(&self) -> Subscription<Message> {
        // Redraws for the GIF animations, only while they are on screen.
        let animate = self.window.is_some() && self.tab == Tab::Gif && !self.gif_anims.is_empty();
        let sliding = self.window.is_some() && self.menu.is_some() && self.menu_progress() < 1.0;
        Subscription::batch([
            if animate { iced::time::every(std::time::Duration::from_millis(50)).map(|_| Message::Tick) } else { Subscription::none() },
            if sliding { iced::time::every(std::time::Duration::from_millis(16)).map(|_| Message::Tick) } else { Subscription::none() },
            events::subscription().map(Message::App),
            window::events().map(|(id, e)| Message::Window(id, e)),
            iced::event::listen_with(|ev, status, _| match ev {
                Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                    Some(Message::Key(key, modifiers, status == iced::event::Status::Captured))
                }
                Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => Some(Message::Modifiers(m)),
                Event::Mouse(iced::mouse::Event::ButtonReleased(_)) => Some(Message::DragEnd),
                _ => None,
            }),
        ])
    }

    pub fn theme(&self, _: window::Id) -> Theme {
        let accent = self.look.accent;
        let (bg, fg) = if self.look.dark { (Color::from_rgb8(0x20, 0x20, 0x24), Color::from_rgb8(0xEE, 0xEE, 0xF0)) } else { (Color::from_rgb8(0xF7, 0xF7, 0xF9), Color::from_rgb8(0x1A, 0x1A, 0x1E)) };
        Theme::custom(
            "open-clipboard",
            iced::theme::Palette { background: bg, text: fg, primary: accent, success: Color::from_rgb(0.2, 0.7, 0.4), warning: Color::from_rgb(0.95, 0.7, 0.2), danger: Color::from_rgb(0.9, 0.3, 0.3) },
        )
    }

    pub fn style(&self, theme: &Theme) -> iced::theme::Style {
        let p = theme.palette();
        iced::theme::Style { background_color: panel_bg(self.look.dark), text_color: p.text }
    }

    pub fn view(&self, _: window::Id) -> Element<'_, Message> {
        if self.tab == Tab::Welcome {
            return self.welcome_view();
        }
        let title = row![
            text(t("Emojis und mehr", "Emoji and more")).size(12),
            container(keycaps(&clipboard_shortcut(&self.cfg), self.look.dark)).padding([0, 8]),
            iced::widget::space::horizontal(),
            icon_button(ICON_CLOSE, 14.0, t("Schließen", "Close"), Message::Close),
        ]
        .align_y(Alignment::Center)
        .padding(iced::Padding { top: 8.0, right: 8.0, bottom: 4.0, left: 15.0 });
        let mut col = column![mouse_area(title).on_press(Message::Drag), self.tab_row()].spacing(2);
        let gif_ready = matches!(&self.gif_key, Some(Ok(k)) if !k.is_empty());
        if matches!(self.tab, Tab::Home | Tab::Emoji) || (self.tab == Tab::Gif && gif_ready) || (self.tab == Tab::Clipboard && !self.query.is_empty()) {
            let placeholder = match self.tab {
                Tab::Emoji => t("Emojis suchen", "Search emoji"),
                // KLIPY requires exactly "Search KLIPY" as the placeholder.
                Tab::Gif if self.gif_shown() == "klipy" => "Search KLIPY",
                Tab::Gif => t("GIPHY-GIFs durchsuchen", "Search GIPHY GIFs"),
                Tab::Clipboard => t("Verlauf durchsuchen", "Search history"),
                _ => t("Suche", "Search"),
            };
            col = col.push(container(search_box(placeholder, &self.query)).padding([6, 14]));
        }
        col = col.push(match self.tab {
            Tab::Clipboard => self.clipboard_view(),
            Tab::Settings => self.settings_view(),
            Tab::Gif => self.gif_view(),
            _ => self.picker_view(),
        });
        let grip = container(mouse_area(text("◢").size(8).style(|t: &Theme| text::Style { color: Some(Color { a: 0.25, ..t.palette().text }) })).on_press(Message::Resize))
            .align_right(Length::Fill)
            .align_bottom(Length::Fill)
            .padding(2);
        let dark = self.look.dark;
        container(iced::widget::stack![col, grip])
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_: &Theme| {
                let bg = panel_bg(dark);
                let border = if dark { Color::from_rgb8(0x3A, 0x3A, 0x3A) } else { Color::from_rgb8(0xD8, 0xD8, 0xD8) };
                // The window itself is square (tiny-skia has no transparent windows), so a rounded
                // border would leave corner pixels; on Windows DWM rounds the window and draws its own border.
                let border = if cfg!(windows) { Border::default() } else { Border { color: border, width: 1.0, radius: 0.0.into() } };
                container::Style { background: Some(Background::Color(bg)), border, ..Default::default() }
            })
            .into()
    }

    /// First-run notice informing the user that open-clipboard runs in the background in the system tray.
    fn welcome_view(&self) -> Element<'_, Message> {
        let dark = self.look.dark;
        let title = row![
            text("open-clipboard").size(13),
            iced::widget::space::horizontal(),
            icon_button(ICON_CLOSE, 14.0, t("Schließen", "Close"), Message::Close),
        ]
        .align_y(Alignment::Center)
        .padding(iced::Padding { top: 8.0, right: 8.0, bottom: 4.0, left: 16.0 });
        let body = column![
            text(t("open-clipboard läuft im Hintergrund und ist im Systemtray zu finden.", "open-clipboard is running in the background and can be found in the system tray.")).size(13),
            text(t("Du kannst das Panel jederzeit per Tastenkürzel oder über das Tray-Symbol öffnen.", "You can open the panel anytime via shortcut or the tray icon."))
                .size(12)
                .style(|t: &Theme| text::Style { color: Some(Color { a: 0.7, ..t.palette().text }) }),
            iced::widget::space::vertical(),
            row![
                iced::widget::space::horizontal(),
                button(text("OK").size(13)).padding([5, 18]).on_press(Message::Close),
            ],
        ]
        .spacing(8)
        .padding(iced::Padding { top: 6.0, right: 16.0, bottom: 14.0, left: 16.0 });
        container(column![mouse_area(title).on_press(Message::Drag), body])
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_: &Theme| {
                let bg = panel_bg(dark);
                let border = if dark { Color::from_rgb8(0x3A, 0x3A, 0x3A) } else { Color::from_rgb8(0xD8, 0xD8, 0xD8) };
                let border = if cfg!(windows) { Border::default() } else { Border { color: border, width: 1.0, radius: 0.0.into() } };
                container::Style { background: Some(Background::Color(bg)), border, ..Default::default() }
            })
            .into()
    }

    /// Windows-style tab bar: icons with an accent underline; inside a picker the bar
    /// becomes "← 🕒 categories" like Win+.
    fn tab_row(&self) -> Element<'_, Message> {
        let accent = self.look.accent;
        let picker = matches!(self.tab, Tab::Emoji | Tab::Gif | Tab::Kaomoji | Tab::Symbols);
        if !picker || !self.query.is_empty() {
            let mut r = row![].spacing(1).align_y(Alignment::Center);
            for (icon, tip, tab, on) in [
                (Icon::Svg(ICON_HOME), t("Start", "Home"), Tab::Home, self.cfg.emoji_enabled),
                (Icon::Svg(ICON_SMILEY), "Emoji", Tab::Emoji, self.cfg.emoji_enabled),
                (Icon::Boxed("GIF"), "GIF", Tab::Gif, self.cfg.emoji_enabled),
                (Icon::Text(";-)", '\u{ED59}'), "Kaomoji", Tab::Kaomoji, self.cfg.emoji_enabled),
                (Icon::Svg(ICON_SYMBOLS), t("Symbole", "Symbols"), Tab::Symbols, self.cfg.emoji_enabled),
                (Icon::Svg(ICON_CLIPBOARD), t("Zwischenablage", "Clipboard"), Tab::Clipboard, self.cfg.clipboard_enabled),
            ] {
                if on {
                    r = r.push(tab_button(icon, tip, Message::Tab(tab), self.tab == tab, accent));
                }
            }
            if !picker {
                r = r.push(iced::widget::space::horizontal());
                r = r.push(tab_button(Icon::Svg(ICON_SETTINGS), t("Einstellungen", "Settings"), Message::App(AppEvent::Settings), self.tab == Tab::Settings, accent));
            }
            return container(r).width(Length::Fill).padding([0, 17]).into();
        }
        let kind = kind_of(self.tab);
        let mut r = row![tab_button(Icon::Cat(ICON_CLOCK), t("Zuletzt verwendet", "Recently used"), Message::Group(RECENT), self.group == RECENT, accent)].spacing(2).align_y(Alignment::Center);
        match kind {
            _ if self.tab == Tab::Gif => {
                r = r.push(tab_button(Icon::Label("↗"), t("Populär", "Trending"), Message::Group(0), self.group == 0, accent));
                for (i, term) in self.gif_terms.iter().enumerate() {
                    r = r.push(tab_button(Icon::Label(term), term, Message::Group(i + 1), self.group == i + 1, accent));
                }
            }
            Kind::Emoji => {
                // Like Win+.: monochrome category glyphs; the flags tab only where the font draws flags.
                let has_flags = catalog::get().entries.iter().any(|e| e.kind == Kind::Emoji && e.group == EMOJI_ICONS.len() - 1);
                for (i, icon) in EMOJI_ICONS.into_iter().enumerate().filter(|(i, _)| *i < EMOJI_ICONS.len() - 1 || has_flags) {
                    r = r.push(tab_button(Icon::Cat(icon), group_name(kind, i), Message::Group(i), self.group == i, accent));
                }
            }
            _ => {
                let n = if kind == Kind::Kaomoji { KAOMOJI_GROUPS.len() } else { SYMBOL_GROUPS.len() };
                for i in 0..n {
                    let name = group_name(kind, i);
                    r = r.push(tab_button(Icon::Label(name), name, Message::Group(i), self.group == i, accent));
                }
            }
        }
        let cats = scrollable(r)
            .id(CATS)
            .direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::new().width(0).scroller_width(0)))
            .on_scroll(|v| Message::CatScrolled(v.absolute_offset().x, (v.content_bounds().width - v.bounds().width).max(0.0)));
        // Like Win+.: the mouse wheel scrolls the categories sideways.
        let cats = mouse_area(cats).on_scroll(|d| {
            Message::CatWheel(match d {
                iced::mouse::ScrollDelta::Lines { x, y } => (if y != 0.0 { y } else { x }) * 60.0,
                iced::mouse::ScrollDelta::Pixels { x, y } => if y != 0.0 { y } else { x },
            })
        });
        // Arrows only show up once the bar has been scrolled, as in Windows.
        let (off, max) = self.cat_scroll;
        let may_overflow = max == 0.0 && ((kind == Kind::Kaomoji && self.cfg.width < 620.0) || (kind == Kind::Symbol && self.cfg.width < 1100.0));
        let dark = self.look.dark;
        let arrow = |glyph: char, fallback: &'static str, step: f32, show: bool| -> Element<'_, Message> {
            if !show {
                return iced::widget::space::horizontal().width(Length::Shrink).into();
            }
            let label: Element<_> = match icon_font() {
                Some(f) => text(glyph).font(f).size(8).into(),
                None => text(fallback).size(10).into(),
            };
            button(container(label).center_y(Length::Fill)).height(Length::Fixed(36.0)).padding([0, 4]).style(move |t, s| card_button(t, s, dark, false)).on_press(Message::CatStep(step)).into()
        };
        let arrows = row![
            arrow('\u{EDD9}', "◀", -150.0, off > 0.5),
            iced::widget::space::horizontal(),
            arrow('\u{EDDA}', "▶", 150.0, (max > 0.5 && off < max - 0.5) || may_overflow),
        ]
        .height(Length::Fill)
        .align_y(Alignment::Center);
        let bar = row![
            tab_button(Icon::Svg(ICON_BACK), t("Zurück", "Back"), Message::Tab(Tab::Home), false, accent),
            iced::widget::stack![cats, arrows].height(Length::Shrink),
        ]
        .align_y(Alignment::Center);
        container(bar).padding([0, 8]).into()
    }

    fn clipboard_view(&self) -> Element<'_, Message> {
        if !self.cfg.clipboard_enabled {
            return centered(t("Der Zwischenablage-Verlauf ist ausgeschaltet (Tray → Einstellungen).", "Clipboard history is turned off (tray → Settings)."));
        }
        let items = history_view_items(self);
        let dark = self.look.dark;
        let head = row![
            text(t("Zwischenablage", "Clipboard")).size(14.5),
            iced::widget::space::horizontal(),
            button(text(t("Alle löschen", "Clear all")).size(12)).padding([4, 9]).style(move |t, s| card_button(t, s, dark, false)).on_press(Message::ClearAll),
        ]
        .align_y(Alignment::Center)
        .padding(iced::Padding { top: 18.0, right: 17.0, bottom: 8.0, left: 16.0 });
        if items.is_empty() {
            let msg = if self.history.items.is_empty() { t("Hier wird alles angezeigt, was du kopierst.", "Everything you copy shows up here.") } else { t("Keine Treffer.", "No results.") };
            return column![head, centered(msg)].into();
        }
        let list = column(items.iter().enumerate().map(|(i, item)| self.card(item, i == self.selected))).spacing(8).padding(iced::Padding { top: 2.0, right: 18.0, bottom: 8.0, left: 16.0 });
        column![head, scrollable(list).id(LIST).direction(thin()).height(Length::Fill)].into()
    }

    /// A history entry like Win+V: content left, "…" top right, pin bottom right;
    /// "…" opens "paste as text" and "delete" over the right part of the card.
    fn card<'a>(&'a self, item: &'a history::Item, selected: bool) -> Element<'a, Message> {
        let dark = self.look.dark;
        let bg = if dark { Color::from_rgb8(0x2D, 0x2D, 0x2D) } else { Color::from_rgb8(0xFB, 0xFB, 0xFB) };
        let open = self.menu == Some(item.id);
        let outer = move |t: &Theme| {
            let text_color = t.palette().text;
            container::Style {
                background: Some(Background::Color(bg)),
                border: Border {
                    color: if selected { text_color } else if dark { Color::from_rgb8(0x1C, 0x1C, 0x1C) } else { Color::from_rgb8(0xE5, 0xE5, 0xE5) },
                    width: if selected { 2.0 } else { 1.0 },
                    radius: 7.0.into(),
                },
                ..Default::default()
            }
        };
        if !open {
            return container(self.card_panel(item)).style(outer).width(Length::Fill).height(Length::Fixed(78.0)).into();
        }
        // Like Win+V: "…" slides the entry to the left inside its card; the actions appear on the right.
        let plain = matches!(&item.content, Content::Text { .. });
        let action = |icon: Element<'a, Message>, tip: &'a str, msg: Message| -> Element<'a, Message> {
            let b = button(container(icon).center(Length::Fill)).width(Length::Fill).height(Length::Fill).padding(0).style(subtle_button).on_press(msg);
            container(with_tip(b, tip, iced::widget::tooltip::Position::Bottom)).width(Length::Fixed(ACTION_W)).height(Length::Fill).padding(4).into()
        };
        let divider = || container(iced::widget::space::vertical()).width(Length::Fixed(1.0)).height(Length::Fixed(44.0)).style(move |t: &Theme| container::Style {
            background: Some(Background::Color(Color { a: 0.15, ..t.palette().text })),
            ..Default::default()
        });
        let shift = (if plain { 2.0 * ACTION_W + 1.0 } else { ACTION_W }) * self.menu_progress();
        let slid = iced::widget::responsive(move |size| {
            // No background on the moving part: iced clips text to the card, but not quads.
            let panel = container(self.card_panel(item)).width(Length::Fixed(size.width)).height(Length::Fill);
            let mut actions = row![].align_y(Alignment::Center).height(Length::Fill);
            if plain {
                actions = actions.push(action(sip_icon(ICON_PASTE_TEXT, '\u{F5D5}', 18.0), t("Als Text einfügen", "Paste as text"), Message::Pick(item.id, true))).push(divider());
            }
            actions = actions.push(action(sip_icon(ICON_TRASH, '\u{E74D}', 18.0), t("Löschen", "Delete"), Message::Delete(item.id)));
            let visible = (size.width - shift).max(0.0);
            let edge = container(iced::widget::space::vertical()).width(Length::Fixed(6.0)).height(Length::Fill).style(move |_: &Theme| container::Style {
                background: Some(Background::Gradient(iced::Gradient::Linear(
                    iced::gradient::Linear::new(std::f32::consts::FRAC_PI_2).add_stop(0.0, Color::from_rgba(0.0, 0.0, 0.0, if dark { 0.45 } else { 0.12 })).add_stop(1.0, Color::TRANSPARENT),
                ))),
                ..Default::default()
            });
            row![container(iced::widget::pin(panel).x(-shift)).width(Length::Fixed(visible)).clip(true), edge, container(actions).width(Length::Fixed((shift - 6.0).max(0.0))).clip(true)].into()
        });
        container(slid).style(outer).width(Length::Fill).height(Length::Fixed(78.0)).clip(true).into()
    }

    /// The entry itself: preview left, "…" top right, pin bottom right.
    fn card_panel<'a>(&'a self, item: &'a history::Item) -> Element<'a, Message> {
        let preview: Element<_> = match &item.content {
            Content::Text { text: t, .. } => preview_rich(t),
            Content::Image { width, height, .. } => match self.thumbs.get(&item.id) {
                Some(h) => image(h.clone()).height(Length::Fixed(58.0)).into(),
                None => text(format!("{} {width} × {height}", t("Bild", "Image"))).size(13).into(),
            },
        };
        let body = button(container(preview).width(Length::Fill).height(Length::Fixed(58.0)).clip(true))
            .padding(iced::Padding { top: 10.0, right: 4.0, bottom: 10.0, left: 9.0 })
            .width(Length::Fill)
            .style(|t: &Theme, _| button::Style { text_color: t.palette().text, ..button::Style::default() })
            .on_press(Message::Pick(item.id, false));
        let pin = if item.pinned { (ICON_PIN_FILLED, '\u{F676}') } else { (ICON_PIN, '\u{E840}') };
        let side = column![
            icon_button_sip(ICON_MORE, '\u{E712}', 16.0, t("Weitere Optionen", "More options"), Message::Menu(item.id)),
            iced::widget::space::vertical(),
            icon_button_sip(pin.0, pin.1, 16.0, if item.pinned { t("Lösen", "Unpin") } else { t("Element anheften", "Pin item") }, Message::Pin(item.id)),
        ];
        row![body, container(side).padding(6).height(Length::Fill)].height(Length::Fill).into()
    }

    /// 0..1 while the "…" actions slide in (about 0.2 s, eased).
    fn menu_progress(&self) -> f32 {
        let p = (self.menu_at.elapsed().as_secs_f32() / 0.2).min(1.0);
        1.0 - (1.0 - p) * (1.0 - p)
    }

    fn picker_view(&self) -> Element<'_, Message> {
        if !self.cfg.emoji_enabled {
            return centered(t("Das Emoji-Panel ist ausgeschaltet (Tray → Einstellungen).", "The emoji panel is turned off (tray → Settings)."));
        }
        let tone = self.cfg.skin_tone;
        const GAP: f32 = 6.0;
        // Approximate section header height; MARGIN absorbs the error.
        const HEAD_H: f32 = 32.0;
        const MARGIN: f32 = 400.0;
        let mut grid = column![].spacing(GAP);
        let mut index = 0;
        let mut y = 0.0;
        let secs = sections(self);
        if secs.iter().all(|s| s.2.is_empty()) {
            grid = grid.push(text(t("Keine Treffer.", "No results.")).size(13));
        }
        for (title, kind, list) in secs {
            let jump = (self.tab == Tab::Home && self.query.is_empty()).then_some(match kind {
                Kind::Emoji => Tab::Emoji,
                Kind::Kaomoji => Tab::Kaomoji,
                Kind::Symbol => Tab::Symbols,
            });
            let mut head = row![text(title).size(14), iced::widget::space::horizontal()].align_y(Alignment::Center);
            if let Some(tab) = jump {
                head = head.push(icon_button(ICON_CHEVRON, 14.0, t("Mehr", "More"), Message::Tab(tab)));
            }
            if kind == Kind::Emoji && self.tab == Tab::Emoji && index == 0 {
                head = head.push(self.tone_button());
            }
            grid = grid.push(container(head).padding([6, 0]));
            y += HEAD_H + GAP;
            let n = cols(kind, self.cfg.width);
            let row_h = tile_height(kind);
            for chunk in list.chunks(n) {
                // Only rows near the visible part get real tiles: shaping all ~500 kaomoji made opening the tab hang.
                if y + row_h < self.list_y - MARGIN || y > self.list_y + self.cfg.height + MARGIN {
                    grid = grid.push(iced::widget::space::horizontal().height(Length::Fixed(row_h)));
                    index += chunk.len();
                    y += row_h + GAP;
                    continue;
                }
                y += row_h + GAP;
                let mut r = row![].spacing(6);
                for e in chunk {
                    r = r.push(self.cell(e, tone, index == self.selected));
                    index += 1;
                }
                for _ in chunk.len()..n {
                    r = r.push(iced::widget::space::horizontal());
                }
                grid = grid.push(r);
            }
        }
        let mut col = column![scrollable(grid.padding(iced::Padding { top: 0.0, right: 18.0, bottom: 8.0, left: 16.0 }))
            .id(LIST)
            .direction(thin())
            .height(Length::Fill)
            .on_scroll(|v| Message::ListScrolled(v.absolute_offset().y, (v.content_bounds().height - v.bounds().height).max(0.0)))];
        if !self.pending.is_empty() {
            col = col.push(
                container(
                    row![
                        emoji_text(&self.pending).size(18).width(Length::Fill),
                        button(text(t("Verwerfen", "Discard")).size(12)).style(button::text).on_press(Message::ClearPending),
                        button(text(t("Einfügen", "Paste")).size(12)).on_press(Message::InsertPending),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([4, 14]),
            );
        }
        col.into()
    }

    /// GIF tab like Win+.: title, "Powered by GIPHY", three columns of animated previews.
    fn gif_view(&self) -> Element<'_, Message> {
        if !self.cfg.emoji_enabled {
            return centered(t("Das Emoji-Panel ist ausgeschaltet (Tray → Einstellungen).", "The emoji panel is turned off (tray → Settings)."));
        }
        match &self.gif_key {
            None => return centered("…"),
            Some(Err(e)) => return centered(e),
            Some(Ok(k)) if k.is_empty() => {
                return container(
                    column![
                        text(format!("{} {}", t("Für GIFs wird ein eigener API-Key gebraucht:", "GIFs need your own API key:"), GIF_PROVIDERS[self.gif_index()].1)).size(13).center(),
                        button(text(t("Einstellungen öffnen", "Open settings")).size(12)).on_press(Message::App(AppEvent::Settings)),
                    ]
                    .spacing(10)
                    .align_x(Alignment::Center),
                )
                .center(Length::Fill)
                .padding(16)
                .into();
            }
            Some(Ok(_)) => {}
        }
        let title = if !self.query.trim().is_empty() {
            self.query.trim()
        } else if self.group == RECENT {
            t("Zuletzt verwendet", "Recently used")
        } else {
            self.group.checked_sub(1).and_then(|i| self.gif_terms.get(i)).map_or(t("Populär", "Trending"), |s| s.as_str())
        };
        let faint = |th: &Theme| text::Style { color: Some(Color { a: 0.7, ..th.palette().text }) };
        let head = row![text(title).size(14), iced::widget::space::horizontal(), text(if self.gif_shown() == "klipy" { t("Unterstützt von KLIPY", "Powered by KLIPY") } else { t("Unterstützt von GIPHY", "Powered by GIPHY") }).size(11).style(faint)]
            .align_y(Alignment::Center)
            .padding(iced::Padding { top: 6.0, right: 18.0, bottom: 6.0, left: 16.0 });
        // Requests used in the rate-limit window, e.g. "GIPHY 3/100 · KLIPY 0/100 (60 min)".
        let usage = self
            .gif_usage
            .iter()
            .map(|(p, n)| {
                let r = gifs::rate(&self.cfg.gif_rates, p);
                format!("{} {n}/{} ({} {})", GIF_PROVIDERS.iter().find(|g| g.0 == *p).map_or(*p, |g| g.1), r.max, r.window_min, t("Min.", "min"))
            })
            .collect::<Vec<_>>()
            .join(" · ");
        let head = column![head]
            .push((!usage.is_empty()).then(|| container(text(usage).size(10).style(faint)).padding(iced::Padding { top: -4.0, right: 18.0, bottom: 4.0, left: 16.0 })));
        if let Some(s) = &self.gif_status {
            return column![head, centered(s)].into();
        }
        // Masonry: each GIF goes into the currently shortest column.
        let gap = 6.0;
        let col_w = ((self.cfg.width - 34.0 - 2.0 * gap) / 3.0).max(40.0);
        let dark = self.look.dark;
        let ms = self.gif_start.elapsed().as_millis();
        let mut cols: [Vec<Element<'_, Message>>; 3] = Default::default();
        let mut heights = [0.0f32; 3];
        for (i, g) in self.gif_list.iter().enumerate() {
            let c = (0..3).min_by(|a, b| heights[*a].total_cmp(&heights[*b])).unwrap_or(0);
            let h = col_w * g.height as f32 / g.width as f32;
            heights[c] += h + gap;
            let content: Element<_> = match self.gif_anims.get(&g.id) {
                Some(a) => image(a.frame(ms).clone()).width(Length::Fill).height(Length::Fixed(h)).content_fit(iced::ContentFit::Cover).into(),
                None => iced::widget::space::horizontal().height(Length::Fixed(h)).into(),
            };
            let selected = i == self.selected;
            cols[c].push(button(content).padding(if selected { 2 } else { 0 }).width(Length::Fill).style(move |th, st| card_button(th, st, dark, selected)).on_press(Message::GifPick(i)).into());
        }
        let grid = row(cols.into_iter().map(|c| column(c).spacing(gap).width(Length::Fill).into())).spacing(gap).padding(iced::Padding { top: 0.0, right: 18.0, bottom: 8.0, left: 16.0 });
        column![head, scrollable(grid).id(LIST).direction(thin()).height(Length::Fill)].into()
    }

    /// Skin tone picker: one swatch that cycles through the six tones.
    fn tone_button(&self) -> Element<'_, Message> {
        let tone = self.cfg.skin_tone as usize % SKIN_TONES.len();
        let b = button(emoji_text(SKIN_TONES[tone]).size(16)).padding([2, 6]).style(subtle_button).on_press(Message::SkinTone(((tone + 1) % SKIN_TONES.len()) as u8));
        with_tip(b, t("Hautton", "Skin tone"), iced::widget::tooltip::Position::Left)
    }

    fn cell(&self, e: &'static Entry, tone: u8, selected: bool) -> Element<'_, Message> {
        let s = e.with_tone(tone);
        let dark = self.look.dark;
        let (label, height, tile): (Element<'_, Message>, f32, bool) = match e.kind {
            #[cfg(windows)]
            Kind::Emoji => match flag_handle(s) {
                Some(h) => (image(h).width(Length::Fixed(28.0)).height(Length::Fixed(28.0)).into(), tile_height(Kind::Emoji), false),
                None => (emoji_text(s).size(28).into(), tile_height(Kind::Emoji), false),
            },
            #[cfg(not(windows))]
            Kind::Emoji => (emoji_text(s).size(28).into(), tile_height(Kind::Emoji), false),
            Kind::Kaomoji => (kaomoji_text(s), tile_height(Kind::Kaomoji), true),
            Kind::Symbol => (text(s).size(17).into(), tile_height(Kind::Symbol), true),
        };
        let b = button(container(label).center(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fixed(height))
            .padding(0)
            .style(move |t, st| {
                let mut style = card_button(t, st, dark, selected);
                if !tile && !selected && st == button::Status::Active {
                    style.background = None;
                    style.border.color = Color::TRANSPARENT;
                }
                style
            });
        let cell = mouse_area(b.on_press(Message::Insert(s, false))).on_right_press(Message::Insert(s, true));
        // Like Win+.: hovering an emoji shows its name.
        match (e.kind, catalog::name(e.text)) {
            (Kind::Emoji, Some(name)) => with_tip(cell, name, iced::widget::tooltip::Position::Bottom),
            _ => cell.into(),
        }
    }

    fn settings_view(&self) -> Element<'_, Message> {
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
            text(t("Panels", "Panels")).size(15),
            checkbox(c.clipboard_enabled).label(t("Zwischenablage-Verlauf", "Clipboard history")).on_toggle(|v| Message::Set(Setting::ClipboardEnabled(v))),
            checkbox(c.emoji_enabled).label(t("Emoji-, Kaomoji- und Symbol-Panel", "Emoji, kaomoji and symbol panel")).on_toggle(|v| Message::Set(Setting::EmojiEnabled(v))),
            text(t("Tastenkürzel", "Shortcuts")).size(15),
            shortcut(t("Zwischenablage", "Clipboard"), &c.hotkey_clipboard, Panel::Clipboard),
            shortcut(t("Emoji-Panel", "Emoji panel"), &c.hotkey_emoji, Panel::Emoji),
        ]
        .spacing(8)
        .padding([4, 14]);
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
                        let mode = WindowPosition::ALL.into_iter().find(|m| m.label() == v).unwrap_or(WindowPosition::Mouse);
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
        if let Some(s) = &self.status {
            col = col.push(text(s.clone()).size(12));
        }
        col = col.push(text(format!("{}: {}", t("Konfiguration", "Configuration"), crate::config::config_dir().join("config.json").display())).size(11));
        scrollable(col).direction(thin()).height(Length::Fill).into()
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

/// Windows' Segoe UI Emoji omits country flag graphics and renders two-letter codes instead.
/// Slice each flag from a compact 36×36 Noto Color Emoji sprite sheet once on demand.
#[cfg(any(windows, test))]
fn flag_handle(s: &str) -> Option<image::Handle> {
    use std::sync::OnceLock;
    static MAP: OnceLock<HashMap<&'static str, image::Handle>> = OnceLock::new();
    MAP.get_or_init(|| {
        const PNG: &[u8] = include_bytes!("icons/flags.png");
        const LIST: &str = include_str!("icons/flags.txt");
        const W: u32 = 36;
        const H: u32 = 36;
        const COLS: u32 = 16;
        let Ok(sheet) = ::image::load_from_memory(PNG) else { return HashMap::new() };
        let rgba = sheet.into_rgba8();
        let sw = rgba.width();
        let raw = rgba.as_raw();
        let mut map = HashMap::new();
        for (i, flag) in LIST.lines().enumerate() {
            let (col, row) = ((i as u32) % COLS, (i as u32) / COLS);
            let mut tile = Vec::with_capacity((W * H * 4) as usize);
            for y in 0..H {
                let start = (((row * H + y) * sw + col * W) * 4) as usize;
                let end = start + (W * 4) as usize;
                if end <= raw.len() {
                    tile.extend_from_slice(&raw[start..end]);
                }
            }
            if tile.len() == (W * H * 4) as usize {
                map.insert(flag, image::Handle::from_rgba(W, H, tile));
            }
        }
        map
    })
    .get(s)
    .cloned()
}

#[cfg(test)]
mod flag_tests {
    #[test]
    fn debug_log_skips_typed_text() {
        use super::{Message, loggable};
        use iced::keyboard::{Key, Modifiers};
        for m in [
            Message::GifKeyInput("secret".into()),
            Message::Key(Key::Character("s".into()), Modifiers::default(), true),
            Message::Modifiers(Modifiers::SHIFT),
            Message::Query("secret".into()),
            Message::Pasted(Some("secret".into())),
            Message::SettingsPaste(0, "secret".into()),
            Message::RateInput(true, "1".into()),
        ] {
            assert!(!loggable(&m), "{m:?}");
        }
        assert!(loggable(&Message::GifKeySave));
    }

    #[test]
    fn flag_atlas_contains_country_and_zwj_flags() {
        assert!(super::flag_handle("🇩🇪").is_some());
        assert!(super::flag_handle("🇺🇸").is_some());
        assert!(super::flag_handle("🏳️‍🌈").is_some());
        assert!(super::flag_handle("🏴󠁧󠁢󠁥󠁮󠁧󠁿").is_some());
        assert!(super::flag_handle("😀").is_none());
    }
}

fn is_emoji_codepoint(c: char) -> bool {
    matches!(
        c as u32,
        0x231A..=0x231B
            | 0x23E9..=0x23F3
            | 0x23F8..=0x23FA
            | 0x2600..=0x27BF
            | 0x2934..=0x2935
            | 0x2B05..=0x2B07
            | 0x2B1B..=0x2B1C
            | 0x2B50
            | 0x2B55
            | 0x3030
            | 0x303D
            | 0x3297
            | 0x3299
            | 0x1F000..=0x1FAFF
            | 0xFE0F
            | 0x200D
            | 0x20E3
            | 0xE0020..=0xE007F
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpanFont {
    Default,
    Emoji,
    Latin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EmojiSplit {
    /// Do not split emoji runs.
    None,
    /// Only explicit colour emojis (U+1F000..=U+1FAFF or variation selector U+FE0F) — keeps
    /// monochrome kaomoji symbols like `✿`, `☆`, `★`, `♡` in the normal text font.
    Strict,
    /// All emoji codepoints plus keycap sequences (used for clipboard text previews).
    All,
}

fn has_strict_emoji(s: &str) -> bool {
    s.chars().any(|c| matches!(c as u32, 0x1F000..=0x1FAFF | 0xFE0F))
}

fn split_text_runs(s: &str, emoji_mode: EmojiSplit, split_latin_ascii: bool) -> Vec<(String, SpanFont)> {
    let chars: Vec<char> = s.chars().collect();
    let mut runs: Vec<(String, SpanFont)> = Vec::new();
    for (i, &ch) in chars.iter().enumerate() {
        let is_em = match emoji_mode {
            EmojiSplit::None => false,
            EmojiSplit::Strict => {
                matches!(ch as u32, 0x1F000..=0x1FAFF | 0xFE0F)
                    || (is_emoji_codepoint(ch) && chars.get(i + 1) == Some(&'\u{FE0F}'))
            }
            EmojiSplit::All => {
                let keycap_base = matches!(ch, '0'..='9' | '#' | '*')
                    && matches!(chars.get(i + 1), Some('\u{FE0F}' | '\u{20E3}'));
                is_emoji_codepoint(ch) || keycap_base
            }
        };
        let kind = if is_em {
            SpanFont::Emoji
        } else if split_latin_ascii && ch.is_ascii() {
            SpanFont::Latin
        } else {
            SpanFont::Default
        };
        if let Some((buf, prev)) = runs.last_mut()
            && *prev == kind
        {
            buf.push(ch);
            continue;
        }
        runs.push((ch.to_string(), kind));
    }
    runs
}

fn spans_from_runs(runs: Vec<(String, SpanFont)>, emoji_font: Option<&'static str>) -> Vec<iced::widget::text::Span<'static, (), iced::Font>> {
    let em_font = emoji_font.map(iced::Font::with_name);
    let latin_font = iced::Font::with_name("Segoe UI");
    runs.into_iter()
        .map(|(s, kind)| match kind {
            SpanFont::Emoji => match em_font {
                Some(f) => iced::widget::span(s).font(f),
                None => iced::widget::span(s),
            },
            SpanFont::Latin => iced::widget::span(s).font(latin_font),
            SpanFont::Default => iced::widget::span(s),
        })
        .collect()
}

/// Renders a kaomoji tile. Uses `emoji_font` for embedded colour emojis (e.g. `❤️`, `✍️`, `👉`, `👈`)
/// and on Windows isolates ASCII onto Segoe UI (preventing `\` -> `¥`). Uses separate `text` widgets
/// in a `row` rather than `rich_text` so colour emoji spans cannot disturb shaping of adjacent
/// halfwidth katakana marks (like `ﾟ` in `(👉ﾟヮﾟ)👉`).
fn kaomoji_text(s: &'static str) -> Element<'static, Message> {
    let emoji_font = catalog::get().emoji_font.filter(|_| has_strict_emoji(s));
    let fix_win_ascii = cfg!(windows) && !s.is_ascii() && s.bytes().any(|b| b.is_ascii());
    if emoji_font.is_none() && !fix_win_ascii {
        return text(s).size(13).into();
    }
    let mode = if emoji_font.is_some() { EmojiSplit::Strict } else { EmojiSplit::None };
    let runs = split_text_runs(s, mode, fix_win_ascii);
    if emoji_font.is_some() {
        let em_font = emoji_font.map(iced::Font::with_name);
        let latin_font = iced::Font::with_name("Segoe UI");
        let parts: Vec<Element<'static, Message>> = runs
            .into_iter()
            .map(|(seg, kind)| {
                let t = text(seg).size(13);
                match kind {
                    SpanFont::Emoji => match em_font {
                        Some(f) => t.font(f).into(),
                        None => t.into(),
                    },
                    SpanFont::Latin => t.font(latin_font).into(),
                    SpanFont::Default => t.into(),
                }
            })
            .collect();
        return row(parts).align_y(Alignment::Center).into();
    }
    let spans = spans_from_runs(runs, None);
    iced::widget::rich_text(spans).size(13).into()
}

/// Renders a clipboard text preview using the colour emoji font for emoji runs (so monochrome
/// fallback fonts do not override older Unicode emojis on Linux) and isolating ASCII on Windows
/// when `\` appears alongside non-ASCII text (preventing Japanese fallback fonts from drawing `¥`).
fn preview_rich(t: &str) -> Element<'static, Message> {
    let preview = preview_text(t);
    let emoji_font = catalog::get().emoji_font.filter(|_| preview.chars().any(is_emoji_codepoint));
    let fix_win_backslash = cfg!(windows) && preview.contains('\\') && !preview.is_ascii();
    if emoji_font.is_none() && !fix_win_backslash {
        return text(preview).size(13).line_height(1.5).into();
    }
    let mode = if emoji_font.is_some() { EmojiSplit::All } else { EmojiSplit::None };
    let spans = spans_from_runs(split_text_runs(&preview, mode, fix_win_backslash), emoji_font);
    iced::widget::rich_text(spans).size(13).line_height(1.5).into()
}

#[cfg(test)]
mod text_run_tests {
    use super::{EmojiSplit, SpanFont, has_strict_emoji, split_text_runs};

    #[test]
    fn isolates_ascii_in_shrug_kaomoji() {
        let runs = split_text_runs("¯\\_(ツ)_/¯", EmojiSplit::None, true);
        assert_eq!(
            runs,
            vec![
                ("¯".into(), SpanFont::Default),
                ("\\_(".into(), SpanFont::Latin),
                ("ツ".into(), SpanFont::Default),
                (")_/".into(), SpanFont::Latin),
                ("¯".into(), SpanFont::Default),
            ]
        );
    }

    #[test]
    fn renders_color_hearts_in_kaomoji_without_touching_monochrome_symbols() {
        assert!(has_strict_emoji("(❤️´艸｀❤️)"));
        assert!(!has_strict_emoji("(✿◠‿◠)"));
        let runs = split_text_runs("(❤️´艸｀❤️)", EmojiSplit::Strict, false);
        assert_eq!(
            runs,
            vec![
                ("(".into(), SpanFont::Default),
                ("❤️".into(), SpanFont::Emoji),
                ("´艸｀".into(), SpanFont::Default),
                ("❤️".into(), SpanFont::Emoji),
                (")".into(), SpanFont::Default),
            ]
        );
    }

    #[test]
    fn preserves_keycap_and_regular_emojis_alongside_kaomoji() {
        let runs = split_text_runs("1\u{FE0F}\u{20E3} ¯\\_(ツ)_/¯ 😀", EmojiSplit::All, true);
        assert_eq!(
            runs,
            vec![
                ("1\u{FE0F}\u{20E3}".into(), SpanFont::Emoji),
                (" ".into(), SpanFont::Latin),
                ("¯".into(), SpanFont::Default),
                ("\\_(".into(), SpanFont::Latin),
                ("ツ".into(), SpanFont::Default),
                (")_/".into(), SpanFont::Latin),
                ("¯".into(), SpanFont::Default),
                (" ".into(), SpanFont::Latin),
                ("😀".into(), SpanFont::Emoji),
            ]
        );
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

/// Thin overlay-style scrollbar like Windows 11.
fn thin() -> scrollable::Direction {
    scrollable::Direction::Vertical(scrollable::Scrollbar::new().width(3).scroller_width(3).margin(3))
}

const ICON_CLOSE: Ico = Ico(include_bytes!("icons/close.svg"), '\u{E8BB}');
const ICON_MORE: Ico = Ico(include_bytes!("icons/more.svg"), '\u{E712}');
const ICON_PIN: Ico = Ico(include_bytes!("icons/pin.svg"), '\u{E718}');
const ICON_PIN_FILLED: Ico = Ico(include_bytes!("icons/pin_filled.svg"), '\u{E840}');
const ICON_TRASH: Ico = Ico(include_bytes!("icons/trash.svg"), '\u{E74D}');
const ICON_PASTE_TEXT: Ico = Ico(include_bytes!("icons/paste_text.svg"), '\u{E77F}');
const ICON_BACK: Ico = Ico(include_bytes!("icons/back.svg"), '\u{E72B}');
const ICON_CLOCK: Ico = Ico(include_bytes!("icons/clock.svg"), '\u{ED5A}');
const ICON_HOME: Ico = Ico(include_bytes!("icons/home.svg"), '\u{F6B8}');
const ICON_SMILEY: Ico = Ico(include_bytes!("icons/smiley.svg"), '\u{E76E}');
const ICON_SYMBOLS: Ico = Ico(include_bytes!("icons/symbols.svg"), '\u{F6BA}');
const ICON_CLIPBOARD: Ico = Ico(include_bytes!("icons/clipboard.svg"), '\u{F0E3}');
const ICON_SETTINGS: Ico = Ico(include_bytes!("icons/settings.svg"), '\u{E713}');
const ICON_SEARCH: Ico = Ico(include_bytes!("icons/search.svg"), '\u{E721}');
/// Glyphs of the Win+. panel's own icon font (see sip_font), in EMOJI_GROUPS order; flags have no Windows tab.
const EMOJI_ICONS: [Ico; 7] = [
    Ico(include_bytes!("icons/cat_smileys.svg"), '\u{ED54}'),
    Ico(include_bytes!("icons/cat_people.svg"), '\u{ED53}'),
    Ico(include_bytes!("icons/cat_celebration.svg"), '\u{ED55}'),
    Ico(include_bytes!("icons/cat_food.svg"), '\u{ED56}'),
    Ico(include_bytes!("icons/cat_travel.svg"), '\u{ED57}'),
    Ico(include_bytes!("icons/cat_symbols.svg"), '\u{EB51}'),
    Ico(include_bytes!("icons/cat_flags.svg"), '\u{E7C1}'),
];
const ICON_CHEVRON: Ico = Ico(include_bytes!("icons/chevron.svg"), '\u{E76C}');

/// Icon as SVG plus its Segoe Fluent Icons glyph, which Windows draws natively like Win+V.
#[derive(Clone, Copy)]
#[cfg_attr(windows, allow(dead_code))]
struct Ico(&'static [u8], char);

enum Icon<'a> {
    Svg(Ico),
    /// Category bar glyph: from the Win+. panel font where Windows has it.
    Cat(Ico),
    Text(&'static str, char),
    Label(&'a str),
    /// Text in a rounded frame, like the GIF tab of Win+.
    Boxed(&'static str),
}

/// Windows: the system icon font (Segoe Fluent Icons on 11, MDL2 Assets on 10). Elsewhere: SVG.
#[cfg(windows)]
fn icon_font() -> Option<iced::Font> {
    static F: std::sync::OnceLock<Option<&'static str>> = std::sync::OnceLock::new();
    let fonts = std::path::Path::new(&std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into())).join("Fonts");
    F.get_or_init(|| {
        if fonts.join("SegoeIcons.ttf").exists() {
            Some("Segoe Fluent Icons")
        } else if fonts.join("segmdl2.ttf").exists() {
            Some("Segoe MDL2 Assets")
        } else {
            None
        }
    })
    .map(iced::Font::with_name)
}
#[cfg(not(windows))]
fn icon_font() -> Option<iced::Font> {
    None
}

/// The icon font of the Windows 11 emoji panel itself ("Emoji SIP Fluent Icons"). It ships with
/// Windows but isn't installed as a system font, so it is loaded from its app folder at start.
#[cfg(windows)]
fn sip_font_path() -> std::path::PathBuf {
    std::path::Path::new(&std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()))
        .join("SystemApps\\MicrosoftWindows.Client.CBS_cw5n1h2txyewy\\InputApp\\Assets\\Fonts\\EmojiSIPIcons.ttf")
}

#[cfg(windows)]
fn load_sip_font() -> Task<Message> {
    match std::fs::read(sip_font_path()) {
        Ok(bytes) => iced::font::load(bytes).map(|r| Message::SipFont(r.is_ok())),
        Err(_) => Task::none(),
    }
}
/// Elsewhere only in debug builds for testing the Windows look: OC_SIP_FONT=/path/to/EmojiSIPIcons.ttf.
#[cfg(all(not(windows), debug_assertions))]
fn load_sip_font() -> Task<Message> {
    match std::env::var_os("OC_SIP_FONT").map(std::fs::read) {
        Some(Ok(bytes)) => iced::font::load(bytes).map(|r| Message::SipFont(r.is_ok())),
        _ => Task::none(),
    }
}
#[cfg(all(not(windows), not(debug_assertions)))]
fn load_sip_font() -> Task<Message> {
    Task::none()
}

static SIP_FONT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn sip_font() -> Option<iced::Font> {
    SIP_FONT.load(std::sync::atomic::Ordering::Relaxed).then(|| iced::Font::with_name("Emoji SIP Fluent Icons"))
}

/// Monochrome icon tinted with the theme's text colour.
fn svg_icon(icon: Ico, size: f32) -> Element<'static, Message> {
    if let Some(font) = icon_font() {
        return text(icon.1).font(font).size(size * 0.8).line_height(1.0).width(Length::Fixed(size)).height(Length::Fixed(size)).center().into();
    }
    #[cfg(windows)]
    return iced::widget::space::horizontal().width(Length::Fixed(size)).into();
    #[cfg(not(windows))]
    iced::widget::svg(iced::widget::svg::Handle::from_memory(icon.0))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(|t: &Theme, _| iced::widget::svg::Style { color: Some(t.palette().text) })
        .into()
}

fn tab_button<'a>(icon: Icon<'a>, tip: &'a str, msg: Message, active: bool, accent: Color) -> Element<'a, Message> {
    let content: Element<_> = match icon {
        Icon::Svg(b) => svg_icon(b, 20.0),
        Icon::Cat(b) => match sip_font() {
            Some(f) if b.1 != '\u{E7C1}' => text(b.1).font(f).size(18).line_height(1.0).width(Length::Fixed(20.0)).height(Length::Fixed(20.0)).center().into(),
            _ => svg_icon(b, 20.0),
        },
        Icon::Text(t, glyph) => match icon_font() {
            Some(f) => text(glyph).font(f).size(16).into(),
            None => text(t).size(15).into(),
        },
        Icon::Label(t) => text(t).size(14).into(),
        Icon::Boxed(t) => container(text(t).size(9).font(iced::Font { weight: iced::font::Weight::Bold, ..Default::default() }))
            .padding([0, 3])
            .style(|th: &Theme| container::Style { border: Border { color: th.palette().text, width: 1.2, radius: 3.0.into() }, ..Default::default() })
            .into(),
    };
    let bar = container(iced::widget::space::horizontal())
        .width(Length::Fixed(16.0))
        .height(Length::Fixed(3.0))
        .style(move |_: &Theme| container::Style { background: active.then_some(Background::Color(accent)), border: Border { radius: 2.0.into(), ..Default::default() }, ..Default::default() });
    let b = button(column![container(content).height(Length::Fixed(22.0)).center_y(Length::Fixed(22.0)), bar].spacing(5).align_x(Alignment::Center))
        .padding([6, 10])
        .style(subtle_button)
        .on_press(msg);
    with_tip(b, tip, iced::widget::tooltip::Position::Bottom)
}

/// An icon from the Win+V panel's own font (see sip_font) where Windows has it, else the usual icon.
fn sip_icon(icon: Ico, glyph: char, size: f32) -> Element<'static, Message> {
    match sip_font() {
        Some(f) => text(glyph).font(f).size(size * 0.8).line_height(1.0).width(Length::Fixed(size)).height(Length::Fixed(size)).center().into(),
        None => svg_icon(icon, size),
    }
}

fn icon_button_sip(icon: Ico, glyph: char, size: f32, tip: &'static str, msg: Message) -> Element<'static, Message> {
    let b = button(sip_icon(icon, glyph, size)).padding(6).style(subtle_button).on_press(msg);
    with_tip(b, tip, iced::widget::tooltip::Position::Bottom)
}

fn icon_button(icon: Ico, size: f32, tip: &'static str, msg: Message) -> Element<'static, Message> {
    let b = button(svg_icon(icon, size)).padding(6).style(subtle_button).on_press(msg);
    with_tip(b, tip, iced::widget::tooltip::Position::Bottom)
}

/// The clipboard shortcut drawn as key caps next to the title.
#[cfg(not(windows))]
const ICON_TUX: &[u8] = include_bytes!("icons/tux.svg");

/// The clipboard shortcut as it is set now: what the desktop assigned on Wayland, else our own setting.
fn clipboard_shortcut(cfg: &Config) -> String {
    #[cfg(target_os = "linux")]
    if let Some(trigger) = crate::portal::clipboard_trigger() {
        return trigger;
    }
    cfg.hotkey_clipboard.clone()
}

fn keycaps(combo: &str, dark: bool) -> Element<'static, Message> {
    let border = if dark { Color::from_rgb8(0x50, 0x50, 0x50) } else { Color::from_rgb8(0xC8, 0xC8, 0xC8) };
    let cap = move |content: Element<'static, Message>| -> Element<'static, Message> {
        container(content)
            .center_x(Length::Shrink)
            .center_y(Length::Fixed(15.0))
            .width(Length::Shrink)
            .padding([0, 3])
            .style(move |_: &Theme| container::Style { border: Border { color: border, width: 1.0, radius: 3.0.into() }, ..Default::default() })
            .into()
    };
    let caps = combo.split('+').map(|key| match key {
        // Linux: the Tux key instead of the Windows logo.
        #[cfg(not(windows))]
        "Super" | "Win" | "Meta" | "Logo" => cap(
            iced::widget::svg(iced::widget::svg::Handle::from_memory(ICON_TUX))
                .width(9)
                .height(10)
                .style(|t: &Theme, _| iced::widget::svg::Style { color: Some(t.palette().text) })
                .into(),
        ),
        #[cfg(windows)]
        "Super" | "Win" | "Meta" | "Logo" => cap(text("Win").size(9).into()),
        "Period" | "." => cap(text(".").size(10).into()),
        "Comma" | "," => cap(text(",").size(10).into()),
        k => cap(text(k.to_string()).size(9).into()),
    });
    row(caps).spacing(6).align_y(Alignment::Center).into()
}

/// Background of the whole panel, like Win+V.
fn panel_bg(dark: bool) -> Color {
    if dark { Color::from_rgb8(0x20, 0x20, 0x20) } else { Color::from_rgb8(0xF3, 0xF3, 0xF3) }
}

/// Tooltip on a light/dark bubble with border and shadow like Windows 11.
fn with_tip<'a>(content: impl Into<Element<'a, Message>>, label: &'a str, pos: iced::widget::tooltip::Position) -> Element<'a, Message> {
    let bubble = container(text(label).size(12)).padding([5, 9]).style(|t: &Theme| {
        let dark = t.palette().background.r < 0.5;
        container::Style {
            background: Some(Background::Color(if dark { Color::from_rgb8(0x2C, 0x2C, 0x2C) } else { Color::from_rgb8(0xF9, 0xF9, 0xF9) })),
            border: Border { color: if dark { Color::from_rgb8(0x45, 0x45, 0x45) } else { Color::from_rgb8(0xE0, 0xE0, 0xE0) }, width: 1.0, radius: 6.0.into() },
            shadow: iced::Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.18), offset: iced::Vector::new(0.0, 2.0), blur_radius: 6.0 },
            ..Default::default()
        }
    });
    // iced_tiny_skia's Layer::damage only invalidates quad.bounds (+1px) and ignores
    // quad.shadow, leaving ghost shadows when a tooltip shrinks or disappears. A
    // transparent wrapper quad covering the shadow overhang ensures the full area is cleared.
    let padded = container(bubble)
        .padding(iced::Padding { top: 6.0, right: 7.0, bottom: 9.0, left: 7.0 })
        .style(|_: &Theme| container::Style { background: Some(Background::Color(Color::TRANSPARENT)), ..Default::default() });
    iced::widget::tooltip(content, padded, pos).gap(0).into()
}

fn search_box<'a>(placeholder: &'a str, value: &'a str) -> Element<'a, Message> {
    let input = text_input(placeholder, value).id(SEARCH).on_input(Message::Query).padding([7, 4]).size(14).style(|t: &Theme, s| {
        let mut st = text_input::default(t, s);
        st.border = Border::default();
        st.background = Background::Color(Color::TRANSPARENT);
        st
    });
    let accent = |t: &Theme| t.palette().primary;
    // Like Win+.: an X on the right clears the search once there is text.
    let clear = (!value.is_empty()).then(|| {
        let b = button(svg_icon(ICON_CLOSE, 12.0)).padding(5).style(subtle_button).on_press(Message::Query(String::new()));
        with_tip(b, t("Suche löschen", "Clear search"), iced::widget::tooltip::Position::Bottom)
    });
    container(row![svg_icon(ICON_SEARCH, 15.0), input].push(clear).spacing(6).align_y(Alignment::Center))
        .padding([0, 10])
        .style(move |t: &Theme| {
            let p = t.extended_palette();
            container::Style {
                background: Some(Background::Color(p.background.weakest.color)),
                border: Border { color: accent(t), width: 1.0, radius: 5.0.into() },
                ..Default::default()
            }
        })
        .into()
}

/// Subtle rounded hover/press fill for flat icon, tab and card-action buttons (like Windows 11).
fn subtle_button(t: &Theme, status: button::Status) -> button::Style {
    let dark = t.palette().background.r < 0.5;
    let bg = match status {
        button::Status::Hovered => Some(Background::Color(if dark { Color::from_rgba(1.0, 1.0, 1.0, 0.07) } else { Color::from_rgba(0.0, 0.0, 0.0, 0.055) })),
        button::Status::Pressed => Some(Background::Color(if dark { Color::from_rgba(1.0, 1.0, 1.0, 0.10) } else { Color::from_rgba(0.0, 0.0, 0.0, 0.09) })),
        _ => None,
    };
    button::Style { background: bg, text_color: t.palette().text, border: Border { radius: 5.0.into(), ..Default::default() }, ..Default::default() }
}

/// Light "card" button look of Windows 11 (tiles, t("Alle löschen", "Clear all")).
fn card_button(t: &Theme, status: button::Status, dark: bool, selected: bool) -> button::Style {
    let base = if dark { Color::from_rgb8(0x2D, 0x2D, 0x2D) } else { Color::from_rgb8(0xFB, 0xFB, 0xFB) };
    let hover = if dark { Color::from_rgb8(0x36, 0x36, 0x36) } else { Color::from_rgb8(0xF0, 0xF0, 0xF0) };
    let border = if dark { Color::from_rgb8(0x1C, 0x1C, 0x1C) } else { Color::from_rgb8(0xE0, 0xE0, 0xE0) };
    button::Style {
        background: Some(Background::Color(if matches!(status, button::Status::Hovered | button::Status::Pressed) { hover } else { base })),
        text_color: t.palette().text,
        border: Border { color: if selected { t.palette().text } else { border }, width: if selected { 2.0 } else { 1.0 }, radius: 5.0.into() },
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_log_skips_content() {
        let gif: std::sync::Arc<[u8]> = std::sync::Arc::from(&b"GIF89a"[..]);
        assert!(!loggable(&Message::GifReady(Ok((std::path::PathBuf::from("/tmp/a.gif"), gif)))));
        assert!(!loggable(&Message::Insert("🙂", false)));
        assert!(!loggable(&Message::Query("secret".into())));
        assert!(!loggable(&Message::GifKeyInput("key".into())));
        assert!(!loggable(&Message::App(AppEvent::Clipboard(Content::Text { text: "x".into(), html: None }))));
        assert!(loggable(&Message::App(AppEvent::ClipboardHidden)));
        assert!(loggable(&Message::Close));
        assert!(loggable(&Message::Pick(1, false)));
    }
}
