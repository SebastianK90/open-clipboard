//! Text helpers: emoji font runs, flags, kaomoji and preview text.
use super::*;
use iced::widget::row;

/// Text in the system's colour emoji font (when one was found).
pub(super) fn emoji_text<'a>(s: &'a str) -> iced::widget::Text<'a> {
    match catalog::get().emoji_font {
        Some(f) => text(s).font(iced::Font::with_name(f)),
        None => text(s),
    }
}

/// Windows' Segoe UI Emoji omits country flag graphics and renders two-letter codes instead.
/// Slice each flag from a compact 36×36 Noto Color Emoji sprite sheet once on demand.
#[cfg(any(windows, test))]
pub(super) fn flag_handle(s: &str) -> Option<image::Handle> {
    use std::sync::OnceLock;
    static MAP: OnceLock<HashMap<&'static str, image::Handle>> = OnceLock::new();
    MAP.get_or_init(|| {
        const PNG: &[u8] = include_bytes!("../icons/flags.png");
        const LIST: &str = include_str!("../icons/flags.txt");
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
    fn flag_atlas_contains_country_and_zwj_flags() {
        assert!(super::flag_handle("🇩🇪").is_some());
        assert!(super::flag_handle("🇺🇸").is_some());
        assert!(super::flag_handle("🏳️‍🌈").is_some());
        assert!(super::flag_handle("🏴󠁧󠁢󠁥󠁮󠁧󠁿").is_some());
        assert!(super::flag_handle("😀").is_none());
    }
}

pub(super) fn is_emoji_codepoint(c: char) -> bool {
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
pub(super) enum SpanFont {
    Default,
    Emoji,
    Latin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EmojiSplit {
    /// Do not split emoji runs.
    None,
    /// Only explicit colour emojis (U+1F000..=U+1FAFF or variation selector U+FE0F) — keeps
    /// monochrome kaomoji symbols like `✿`, `☆`, `★`, `♡` in the normal text font.
    Strict,
    /// All emoji codepoints plus keycap sequences (used for clipboard text previews).
    All,
}

pub(super) fn has_strict_emoji(s: &str) -> bool {
    s.chars().any(|c| matches!(c as u32, 0x1F000..=0x1FAFF | 0xFE0F))
}

pub(super) fn split_text_runs(s: &str, emoji_mode: EmojiSplit, split_latin_ascii: bool) -> Vec<(String, SpanFont)> {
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

pub(super) fn spans_from_runs(runs: Vec<(String, SpanFont)>, emoji_font: Option<&'static str>) -> Vec<iced::widget::text::Span<'static, (), iced::Font>> {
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
pub(super) fn kaomoji_text(s: &'static str) -> Element<'static, Message> {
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
pub(super) fn preview_rich(t: &str) -> Element<'static, Message> {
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

pub(super) fn preview_text(t: &str) -> String {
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
