//! Icons, fonts, small widgets and button styles shared by the views.
use super::*;
use iced::widget::{column, row};

pub(super) fn centered(msg: &str) -> Element<'_, Message> {
    container(text(msg).size(13).center()).center(Length::Fill).into()
}

/// Thin overlay-style scrollbar like Windows 11.
pub(super) fn thin() -> scrollable::Direction {
    scrollable::Direction::Vertical(scrollable::Scrollbar::new().width(3).scroller_width(3).margin(3))
}

pub(super) const ICON_CLOSE: Ico = Ico(include_bytes!("../icons/close.svg"), '\u{E8BB}');
pub(super) const ICON_MORE: Ico = Ico(include_bytes!("../icons/more.svg"), '\u{E712}');
pub(super) const ICON_PIN: Ico = Ico(include_bytes!("../icons/pin.svg"), '\u{E718}');
pub(super) const ICON_PIN_FILLED: Ico = Ico(include_bytes!("../icons/pin_filled.svg"), '\u{E840}');
pub(super) const ICON_TRASH: Ico = Ico(include_bytes!("../icons/trash.svg"), '\u{E74D}');
pub(super) const ICON_PASTE_TEXT: Ico = Ico(include_bytes!("../icons/paste_text.svg"), '\u{E77F}');
pub(super) const ICON_BACK: Ico = Ico(include_bytes!("../icons/back.svg"), '\u{E72B}');
pub(super) const ICON_CLOCK: Ico = Ico(include_bytes!("../icons/clock.svg"), '\u{ED5A}');
pub(super) const ICON_HOME: Ico = Ico(include_bytes!("../icons/home.svg"), '\u{F6B8}');
pub(super) const ICON_SMILEY: Ico = Ico(include_bytes!("../icons/smiley.svg"), '\u{E76E}');
pub(super) const ICON_SYMBOLS: Ico = Ico(include_bytes!("../icons/symbols.svg"), '\u{F6BA}');
pub(super) const ICON_CLIPBOARD: Ico = Ico(include_bytes!("../icons/clipboard.svg"), '\u{F0E3}');
pub(super) const ICON_SETTINGS: Ico = Ico(include_bytes!("../icons/settings.svg"), '\u{E713}');
pub(super) const ICON_SEARCH: Ico = Ico(include_bytes!("../icons/search.svg"), '\u{E721}');
/// Glyphs of the Win+. panel's own icon font (see sip_font), in EMOJI_GROUPS order; flags have no Windows tab.
pub(super) const EMOJI_ICONS: [Ico; 7] = [
    Ico(include_bytes!("../icons/cat_smileys.svg"), '\u{ED54}'),
    Ico(include_bytes!("../icons/cat_people.svg"), '\u{ED53}'),
    Ico(include_bytes!("../icons/cat_celebration.svg"), '\u{ED55}'),
    Ico(include_bytes!("../icons/cat_food.svg"), '\u{ED56}'),
    Ico(include_bytes!("../icons/cat_travel.svg"), '\u{ED57}'),
    Ico(include_bytes!("../icons/cat_symbols.svg"), '\u{EB51}'),
    Ico(include_bytes!("../icons/cat_flags.svg"), '\u{E7C1}'),
];
pub(super) const ICON_CHEVRON: Ico = Ico(include_bytes!("../icons/chevron.svg"), '\u{E76C}');

/// Icon as SVG plus its Segoe Fluent Icons glyph, which Windows draws natively like Win+V.
#[derive(Clone, Copy)]
#[cfg_attr(windows, allow(dead_code))]
pub(super) struct Ico(&'static [u8], char);

pub(super) enum Icon<'a> {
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
pub(super) fn icon_font() -> Option<iced::Font> {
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
pub(super) fn icon_font() -> Option<iced::Font> {
    None
}

/// The icon font of the Windows 11 emoji panel itself ("Emoji SIP Fluent Icons"). It ships with
/// Windows but isn't installed as a system font, so it is loaded from its app folder at start.
#[cfg(windows)]
pub(super) fn sip_font_path() -> std::path::PathBuf {
    std::path::Path::new(&std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()))
        .join("SystemApps\\MicrosoftWindows.Client.CBS_cw5n1h2txyewy\\InputApp\\Assets\\Fonts\\EmojiSIPIcons.ttf")
}

#[cfg(windows)]
pub(super) fn load_sip_font() -> Task<Message> {
    match std::fs::read(sip_font_path()) {
        Ok(bytes) => iced::font::load(bytes).map(|r| Message::SipFont(r.is_ok())),
        Err(_) => Task::none(),
    }
}
/// Elsewhere only in debug builds for testing the Windows look: OC_SIP_FONT=/path/to/EmojiSIPIcons.ttf.
#[cfg(all(not(windows), debug_assertions))]
pub(super) fn load_sip_font() -> Task<Message> {
    match std::env::var_os("OC_SIP_FONT").map(std::fs::read) {
        Some(Ok(bytes)) => iced::font::load(bytes).map(|r| Message::SipFont(r.is_ok())),
        _ => Task::none(),
    }
}
#[cfg(all(not(windows), not(debug_assertions)))]
pub(super) fn load_sip_font() -> Task<Message> {
    Task::none()
}

pub(super) static SIP_FONT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) fn sip_font() -> Option<iced::Font> {
    SIP_FONT.load(std::sync::atomic::Ordering::Relaxed).then(|| iced::Font::with_name("Emoji SIP Fluent Icons"))
}

/// Monochrome icon tinted with the theme's text colour.
pub(super) fn svg_icon(icon: Ico, size: f32) -> Element<'static, Message> {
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

pub(super) fn tab_button<'a>(icon: Icon<'a>, tip: &'a str, msg: Message, active: bool, accent: Color) -> Element<'a, Message> {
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
pub(super) fn sip_icon(icon: Ico, glyph: char, size: f32) -> Element<'static, Message> {
    match sip_font() {
        Some(f) => text(glyph).font(f).size(size * 0.8).line_height(1.0).width(Length::Fixed(size)).height(Length::Fixed(size)).center().into(),
        None => svg_icon(icon, size),
    }
}

pub(super) fn icon_button_sip(icon: Ico, glyph: char, size: f32, tip: &'static str, msg: Message) -> Element<'static, Message> {
    let b = button(sip_icon(icon, glyph, size)).padding(6).style(subtle_button).on_press(msg);
    with_tip(b, tip, iced::widget::tooltip::Position::Bottom)
}

pub(super) fn icon_button(icon: Ico, size: f32, tip: &'static str, msg: Message) -> Element<'static, Message> {
    let b = button(svg_icon(icon, size)).padding(6).style(subtle_button).on_press(msg);
    with_tip(b, tip, iced::widget::tooltip::Position::Bottom)
}

/// The clipboard shortcut drawn as key caps next to the title.
#[cfg(not(windows))]
pub(super) const ICON_TUX: &[u8] = include_bytes!("../icons/tux.svg");

/// The clipboard shortcut as it is set now: what the desktop assigned on Wayland, else our own setting.
pub(super) fn clipboard_shortcut(cfg: &Config) -> String {
    #[cfg(target_os = "linux")]
    if let Some(trigger) = crate::portal::clipboard_trigger() {
        return trigger;
    }
    cfg.hotkey_clipboard.clone()
}

pub(super) fn keycaps(combo: &str, dark: bool) -> Element<'static, Message> {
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
pub(super) fn panel_bg(dark: bool) -> Color {
    if dark { Color::from_rgb8(0x20, 0x20, 0x20) } else { Color::from_rgb8(0xF3, 0xF3, 0xF3) }
}

/// Tooltip on a light/dark bubble with border and shadow like Windows 11.
pub(super) fn with_tip<'a>(content: impl Into<Element<'a, Message>>, label: &'a str, pos: iced::widget::tooltip::Position) -> Element<'a, Message> {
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

pub(super) fn search_box<'a>(placeholder: &'a str, value: &'a str) -> Element<'a, Message> {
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
pub(super) fn subtle_button(t: &Theme, status: button::Status) -> button::Style {
    let dark = t.palette().background.r < 0.5;
    let bg = match status {
        button::Status::Hovered => Some(Background::Color(if dark { Color::from_rgba(1.0, 1.0, 1.0, 0.07) } else { Color::from_rgba(0.0, 0.0, 0.0, 0.055) })),
        button::Status::Pressed => Some(Background::Color(if dark { Color::from_rgba(1.0, 1.0, 1.0, 0.10) } else { Color::from_rgba(0.0, 0.0, 0.0, 0.09) })),
        _ => None,
    };
    button::Style { background: bg, text_color: t.palette().text, border: Border { radius: 5.0.into(), ..Default::default() }, ..Default::default() }
}

/// Light "card" button look of Windows 11 (tiles, t("Alle löschen", "Clear all")).
pub(super) fn card_button(t: &Theme, status: button::Status, dark: bool, selected: bool) -> button::Style {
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
