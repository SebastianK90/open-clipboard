//! The popup: clipboard history ⇄ emoji / kaomoji / symbols, plus settings.
use crate::secrets::{self, GIF_PROVIDERS};
use crate::catalog::{self, Entry, KAOMOJI_GROUPS, Kind, SYMBOL_GROUPS};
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

mod clipboard_view;
mod gif;
mod nav;
mod picker;
mod picker_view;
mod richtext;
mod settings;
mod widgets;
use gif::*;
use nav::*;
use picker::*;
use richtext::*;
pub use settings::Setting;
use settings::*;
use widgets::*;

const SEARCH: Id = Id::new("search");
const GIF_KEY_INPUT: Id = Id::new("gif_key");
const RATE_MAX_INPUT: Id = Id::new("rate_max");
const RATE_WIN_INPUT: Id = Id::new("rate_win");
const LIST: Id = Id::new("list");
/// Bumped on every insert, pick or new clipboard copy so stale 400ms restore timers cancel.
static RESTORE_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Call before putting something new on the clipboard; returns the new generation.
fn cancel_restore() -> u64 {
    RESTORE_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
}

const CATS: Id = Id::new("cats");
const MAX_RECENT: usize = 32;

const SKIN_TONES: [&str; 6] = ["✋", "✋🏻", "✋🏼", "✋🏽", "✋🏾", "✋🏿"];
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
    Autostart(bool),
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
    /// Number of the pick (`gif_pick`), downloaded file.
    GifReady(u64, Result<(std::path::PathBuf, std::sync::Arc<[u8]>), String>),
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
    /// Whether the app starts at login, read from the system when the settings open.
    autostart: bool,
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
    /// Bumped on every GIF pick and new window, so a download that ends too late is not pasted.
    gif_pick: u64,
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
        | Message::Autostart(..)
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
    let gif_recent = std::fs::read(recent_gifs_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let thumbs: Vec<_> = history.items.iter().filter_map(|i| thumb_task(i.id, &i.content)).collect();
    let mut app = App::new(cfg, history, recent, gif_recent, crate::system::look());
    let welcome = if first_run { app.open_welcome() } else { Task::none() };
    (app, Task::batch(thumbs).chain(welcome))
}

impl App {
    /// The app state from what `boot` loaded, without touching files or the system (also for tests).
    fn new(cfg: Config, history: History, recent: Vec<String>, gif_recent: Vec<Gif>, look: crate::system::Look) -> App {
        let last_pos = cfg.pos.map(|(x, y)| iced::Point::new(x, y));
        App {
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
            gif_recent,
            gif_gen: 0,
            gif_pick: 0,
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
            autostart: false,
            mods: Modifiers::default(),
            menu: None,
            cat_scroll: (0.0, 0.0),
            list_restore: None,
            list_y: 0.0,
            cat_restore: None,
            look,
        }
    }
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

/// Width of one action ("paste as text", "delete") beside a slid clipboard entry.
const ACTION_W: f32 = 76.0;

impl App {
    fn sections(&self) -> Vec<Section> {
        sections(self.tab, self.group, &self.query, &self.recent)
    }

    fn entries(&self) -> Vec<&'static Entry> {
        entries(self.tab, self.group, &self.query, &self.recent)
    }

    fn history_view(&self) -> Vec<&history::Item> {
        history_view_items(&self.history.items, &self.query)
    }

    fn reset_rate_inputs(&mut self) {
        let r = gifs::rate(&self.cfg.gif_rates, GIF_PROVIDERS[self.gif_index()].0);
        self.rate_inputs = (r.max.to_string(), r.window_min.to_string());
    }

    fn save_history(&self) {
        history::save_async(self.history.snapshot(self.cfg.persist_history));
    }

    /// Changes the history, drops the thumbnails of removed entries, and keeps the same entry
    /// selected; if that one is gone, the entry now in its place.
    fn change_history<T>(&mut self, change: impl FnOnce(&mut History) -> T) -> T {
        let selected = self.history_view().get(self.selected).map(|i| i.id);
        let result = change(&mut self.history);
        self.thumbs.retain(|id, _| self.history.get(*id).is_some());
        if self.tab == Tab::Clipboard {
            let view = self.history_view();
            let pos = view.iter().position(|i| Some(i.id) == selected);
            self.selected = pos.unwrap_or(self.selected.min(view.len().saturating_sub(1)));
        }
        result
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
        self.gif_pick += 1;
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
        self.free_gif_anims();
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
        cancel_restore();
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
        push_front(&mut self.recent, s.to_string(), |a, b| a == b);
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
        cancel_restore();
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
        // The GIF tab comes back in a moment: don't download its previews again.
        // shortcut: if the paste fails the panel stays closed and they stay until it was used again.
        let anims = std::mem::take(&mut self.gif_anims);
        let close = self.close();
        if self.cfg.reopen_after_insert {
            self.gif_anims = anims;
        }
        let previous = self.last_clip.clone();
        let restore_gen = cancel_restore();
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

    fn apply_hotkeys(&mut self) {
        self.status = hotkey::apply(&self.cfg).err();
    }

    fn move_selection(&mut self, delta: isize) -> Task<Message> {
        let len = match self.tab {
            Tab::Clipboard => self.history_view().len(),
            Tab::Settings | Tab::Welcome => return Task::none(),
            Tab::Gif => self.gif_list.len(),
            _ => self.entries().len(),
        };
        if len == 0 {
            return Task::none();
        }
        self.selected = next_index(self.selected, step(self.tab, delta, cols(kind_of(self.tab), self.cfg.width)), len);
        operation::snap_to(LIST, scrollable::RelativeOffset { x: 0.0, y: self.selected as f32 / (len.max(2) - 1) as f32 })
    }

    fn activate(&mut self, shift: bool) -> Task<Message> {
        match self.tab {
            Tab::Clipboard => {
                let id = self.history_view().get(self.selected).map(|i| i.id);
                id.map_or(Task::none(), |id| self.pick(id, shift))
            }
            Tab::Settings | Tab::Welcome => Task::none(),
            Tab::Gif => self.update(Message::GifPick(self.selected)),
            _ => {
                let tone = self.cfg.skin_tone;
                match self.entries().get(self.selected).map(|e| e.with_tone(tone)) {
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
                self.autostart = crate::integration::autostart_enabled();
                let load = (0..GIF_PROVIDERS.len()).map(|i| Task::perform(secrets::has_key(GIF_PROVIDERS[i].0), move |r| Message::GifKeyStatus(i, r)));
                task.chain(Task::batch(load))
            }
            Message::App(AppEvent::Clipboard(c)) => {
                cancel_restore();
                self.last_clip = Some(c.clone());
                if !self.cfg.clipboard_enabled {
                    return Task::none();
                }
                let is_img = matches!(c, Content::Image { .. });
                let max = self.cfg.max_items;
                if self.change_history(|h| h.add(c, max)) {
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
                cancel_restore();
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
                        self.free_gif_anims();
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
                self.change_history(|h| h.remove(id));
                self.save_history();
                Task::none()
            }
            Message::ClearAll => {
                self.change_history(History::clear_unpinned);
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
                set(&mut self.cfg, &s);
                self.cfg.save();
                // Only what the setting touches: binding the shortcuts again can open a desktop dialog.
                match s {
                    Setting::ClipboardEnabled(_) | Setting::EmojiEnabled(_) => self.apply_hotkeys(),
                    Setting::MaxItems(max) => {
                        self.change_history(|h| h.trim(max));
                        self.save_history();
                    }
                    Setting::Persist(_) => self.save_history(),
                    Setting::WindowPosition(_) => self.sync_kwin(),
                    Setting::RateWindow(_) | Setting::RateMax(_) => gifs::set_rates(&self.cfg.gif_rates),
                    Setting::Language(_) => {
                        crate::i18n::set(&self.cfg.language);
                        crate::tray::relabel();
                        // The desktop shows the shortcuts' names.
                        self.apply_hotkeys();
                    }
                    Setting::AutoPaste(_) | Setting::ReopenAfterInsert(_) | Setting::PasteKeys(_) => {}
                }
                Task::none()
            }
            m @ (Message::GifProvider(_)
            | Message::GifKeyInput(_)
            | Message::GifKeySave
            | Message::GifKeyDelete
            | Message::GifKeyStatus(..)
            | Message::GifKey(_)
            | Message::GifTerms(_)
            | Message::GifSearch(_)
            | Message::GifList(..)
            | Message::GifAnim(..)
            | Message::GifPick(_)
            | Message::GifReady(..)) => self.gif_update(m),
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
                let (s, n) = rate_field(&s);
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
            Message::Autostart(on) => {
                self.status = crate::integration::autostart(on).err();
                self.autostart = crate::integration::autostart_enabled();
                Task::none()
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
                    let show = self.show(pos, use_reopen_id);
                    // Previews that were still loading when the panel closed.
                    if self.tab == Tab::Gif { show.chain(self.gif_load_anims()) } else { show }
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
                if !combo.is_global() {
                    self.status = Some(t("Bitte mit Strg, Alt oder Win kombinieren (Esc bricht ab)", "Combine it with Ctrl, Alt or Win (Esc cancels)").into());
                    return Task::none();
                }
                match panel {
                    Panel::Clipboard => self.cfg.hotkey_clipboard = combo.to_string(),
                    Panel::Emoji => self.cfg.hotkey_emoji = combo.to_string(),
                }
                self.recording = None;
                self.cfg.save();
                self.apply_hotkeys();
            }
            return Task::none();
        }
        match key_action(&key, mods, captured, self.tab, self.query.is_empty()) {
            // shortcut: pastes at the end of the field (iced can't tell us the cursor), fine for keys and searches.
            Action::PasteText if clip::own_paste() => Task::perform(clip::get_text(), Message::Pasted),
            Action::Close => self.close(),
            Action::Move(delta) => self.move_selection(delta),
            Action::Activate(shift) => self.activate(shift),
            Action::Delete => match self.history_view().get(self.selected).map(|i| i.id) {
                Some(id) => self.update(Message::Delete(id)),
                None => Task::none(),
            },
            Action::Pin => match self.history_view().get(self.selected).map(|i| i.id) {
                Some(id) => self.update(Message::Pin(id)),
                None => Task::none(),
            },
            Action::Tab(tab) => self.update(Message::Tab(tab)),
            Action::Type(c) => {
                if self.tab != Tab::Clipboard {
                    self.tab = Tab::Home;
                }
                self.query.push_str(&c);
                self.selected = 0;
                operation::focus(SEARCH).chain(operation::move_cursor_to_end(SEARCH))
            }
            Action::PasteText | Action::None => Task::none(),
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

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_log_skips_content() {
        let gif: std::sync::Arc<[u8]> = std::sync::Arc::from(&b"GIF89a"[..]);
        assert!(!loggable(&Message::GifReady(1, Ok((std::path::PathBuf::from("/tmp/a.gif"), gif)))));
        assert!(!loggable(&Message::Insert("🙂", false)));
        assert!(!loggable(&Message::Query("secret".into())));
        assert!(!loggable(&Message::GifKeyInput("key".into())));
        assert!(!loggable(&Message::App(AppEvent::Clipboard(Content::Text { text: "x".into(), html: None }))));
        assert!(loggable(&Message::App(AppEvent::ClipboardHidden)));
        assert!(loggable(&Message::Close));
        assert!(loggable(&Message::Pick(1, false)));
    }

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

    /// An app without windows or system calls; files go to a scratch directory (`config::base`).
    fn app(tab: Tab, clips: &[&str]) -> App {
        let mut history = History::default();
        for c in clips.iter().rev() {
            history.add(Content::Text { text: (*c).into(), html: None }, 50);
        }
        let mut a = App::new(Config::default(), history, Vec::new(), Vec::new(), crate::system::Look { dark: false, accent: Color::BLACK });
        a.tab = tab;
        a.group = RECENT;
        a
    }

    fn press(a: &mut App, key: Key, mods: Modifiers) {
        let _ = a.update(Message::Key(key, mods, false));
    }

    #[test]
    fn arrows_move_through_the_clipboard_list_and_stop_at_its_ends() {
        let mut a = app(Tab::Clipboard, &["one", "two", "three"]);
        let down = || Key::Named(Named::ArrowDown);
        press(&mut a, down(), Modifiers::empty());
        press(&mut a, down(), Modifiers::empty());
        press(&mut a, down(), Modifiers::empty());
        assert_eq!(a.selected, 2);
        press(&mut a, Key::Named(Named::ArrowUp), Modifiers::empty());
        assert_eq!(a.selected, 1);
        assert_eq!(a.history_view().get(a.selected).map(|i| &i.content), Some(&Content::Text { text: "two".into(), html: None }));
    }

    #[test]
    fn clipboard_search_resets_the_selection() {
        let mut a = app(Tab::Clipboard, &["apple", "banana", "apricot"]);
        a.selected = 2;
        let _ = a.update(Message::Query("AP".into()));
        assert_eq!((a.selected, a.history_view().len()), (0, 2));
    }

    #[test]
    fn down_in_the_emoji_grid_moves_one_row() {
        let mut a = app(Tab::Emoji, &[]);
        press(&mut a, Key::Named(Named::ArrowDown), Modifiers::empty());
        assert_eq!(a.selected, cols(Kind::Emoji, a.cfg.width));
        press(&mut a, Key::Named(Named::ArrowLeft), Modifiers::empty());
        assert_eq!(a.selected, cols(Kind::Emoji, a.cfg.width) - 1);
    }

    #[test]
    fn typing_in_the_kaomoji_tab_searches_from_home() {
        let mut a = app(Tab::Kaomoji, &[]);
        a.selected = 4;
        press(&mut a, Key::Character("s".into()), Modifiers::SHIFT);
        assert_eq!((a.tab, a.query.as_str(), a.selected), (Tab::Home, "s", 0));
    }

    #[test]
    fn tab_key_switches_tabs_and_clears_the_search() {
        let mut a = app(Tab::Home, &[]);
        a.query = "x".into();
        press(&mut a, Key::Named(Named::Tab), Modifiers::empty());
        assert_eq!((a.tab, a.query.as_str()), (Tab::Emoji, ""));
        press(&mut a, Key::Named(Named::Tab), Modifiers::SHIFT);
        assert_eq!(a.tab, Tab::Home);
    }

    #[test]
    fn recording_a_shortcut_refuses_a_bare_letter() {
        let mut a = app(Tab::Settings, &[]);
        let before = a.cfg.hotkey_clipboard.clone();
        let _ = a.update(Message::Record(Panel::Clipboard));
        for mods in [Modifiers::empty(), Modifiers::SHIFT] {
            press(&mut a, Key::Character("v".into()), mods);
            assert_eq!((a.recording, &a.cfg.hotkey_clipboard), (Some(Panel::Clipboard), &before), "keeps waiting for a usable one");
        }
    }

    #[test]
    fn the_same_entry_stays_selected_when_the_history_changes() {
        let selected = |a: &App| a.history_view().get(a.selected).map(|i| i.id);
        let copy = |a: &mut App, s: &str| {
            let _ = a.update(Message::App(AppEvent::Clipboard(Content::Text { text: s.into(), html: None })));
        };
        let mut a = app(Tab::Clipboard, &["one", "two", "three"]);
        a.selected = 1;
        let two = selected(&a);
        copy(&mut a, "new");
        assert_eq!((a.selected, selected(&a)), (2, two));
        copy(&mut a, "two");
        assert_eq!((a.selected, selected(&a)), (0, two), "copied again: moves to the top");
        // Deleting the last entry selects the one above it, down to an empty list.
        a.selected = 3;
        for left in [2, 1, 0, 0] {
            press(&mut a, Key::Named(Named::Delete), Modifiers::empty());
            assert_eq!(a.selected, left);
        }
        assert!(a.history.items.is_empty());
        // Clear all keeps the pinned entry and its selection.
        let mut a = app(Tab::Clipboard, &["one", "two", "three"]);
        a.selected = 2;
        press(&mut a, Key::Named(Named::Delete), Modifiers::empty());
        let two = selected(&a);
        a.history.toggle_pin(two.unwrap());
        let _ = a.update(Message::ClearAll);
        assert_eq!((a.selected, selected(&a)), (0, two));
        // Other tabs have their own selection.
        let mut a = app(Tab::Emoji, &["one"]);
        a.selected = 7;
        copy(&mut a, "new");
        assert_eq!(a.selected, 7);
    }

    #[test]
    fn unrelated_settings_leave_the_shortcuts_alone() {
        let mut a = app(Tab::Settings, &["one", "two", "three"]);
        // Binding the shortcuts would replace the status.
        a.status = Some("shortcut taken".into());
        for s in [Setting::RateMax(7), Setting::RateWindow(9), Setting::AutoPaste(false), Setting::Persist(true), Setting::MaxItems(2)] {
            let _ = a.update(Message::Set(s));
            assert_eq!(a.status.as_deref(), Some("shortcut taken"));
        }
        assert_eq!(a.history.items.len(), 2, "a smaller limit applies at once");
    }

    #[test]
    fn closing_the_panel_frees_the_gif_previews() {
        let gif = Gif { id: "a".into(), ..Default::default() };
        let anim = || Message::GifAnim("a".into(), Anim::default());
        let mut a = app(Tab::Gif, &[]);
        a.window = Some(window::Id::unique());
        a.gif_list = vec![gif];
        let _ = a.update(anim());
        let _ = a.update(Message::GifAnim("not shown".into(), Anim::default()));
        assert_eq!(a.gif_anims.len(), 1);
        // Kept while the panel only hides for the paste.
        a.cfg.reopen_after_insert = true;
        let _ = a.finish_paste_and_reopen(false, None);
        assert_eq!((a.window, a.gif_anims.len()), (None, 1));
        a.window = Some(window::Id::unique());
        let _ = a.close();
        assert!(a.gif_anims.is_empty());
        let _ = a.update(anim());
        assert!(a.gif_anims.is_empty(), "downloads that finish after closing are dropped");
    }

    #[test]
    fn a_gif_is_only_pasted_into_the_panel_it_was_picked_in() {
        let mut a = app(Tab::Gif, &[]);
        a.cfg.auto_paste = false;
        a.gif_list = vec![Gif { id: "a".into(), ..Default::default() }];
        let ready = |pick| Message::GifReady(pick, Ok((std::path::PathBuf::from("/tmp/a.gif"), Vec::new().into())));
        let pick = |a: &mut App| {
            a.window = Some(window::Id::unique());
            a.tab = Tab::Gif;
            let _ = a.update(Message::GifPick(0));
            a.gif_pick
        };
        // Taking the GIF closes the panel, dropping it leaves the panel as it is.
        let old = pick(&mut a);
        let new = pick(&mut a);
        let _ = a.update(ready(old));
        assert!(a.window.is_some(), "another GIF was picked since");
        a.tab = Tab::Clipboard;
        let _ = a.update(ready(new));
        assert!(a.window.is_some(), "the tab was left");
        a.tab = Tab::Gif;
        let _ = a.update(ready(new));
        assert!(a.window.is_none());
        let closed = pick(&mut a);
        let _ = a.close();
        let _ = a.show(window::Position::Centered, false);
        let _ = a.update(ready(closed));
        assert!(a.window.is_some(), "the panel was closed and opened again");
    }

    #[test]
    fn picking_an_entry_cancels_a_pending_restore() {
        let mut a = app(Tab::Clipboard, &["one"]);
        let pending = cancel_restore();
        let _ = a.pick(a.history.items[0].id, false);
        assert!(RESTORE_GEN.load(std::sync::atomic::Ordering::Relaxed) > pending);
    }

    #[test]
    fn late_gif_answers_are_dropped() {
        // The search waits for a typing pause with a tokio timer.
        let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        let _guard = rt.enter();
        let mut a = app(Tab::Gif, &[]);
        let _ = a.update(Message::Query("cat".into()));
        let _ = a.update(Message::Query("cats".into()));
        assert_eq!(a.gif_gen, 2, "each keystroke starts a new search generation");
        let _ = a.update(Message::GifList(1, Err("old".into())));
        assert_eq!(a.gif_status, None);
    }

}
