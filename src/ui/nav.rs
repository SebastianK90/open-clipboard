//! Keyboard handling of the open panel as pure functions: which key does what, and where the
//! selection moves. `App::on_key` carries the actions out.
use super::Tab;
use iced::keyboard::{Key, Modifiers, key::Named};

/// What a key press in the panel asks for.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Action {
    None,
    /// Ctrl+V into a text field (only used where iced can't read the system clipboard itself).
    PasteText,
    Close,
    /// Arrow keys: ±1 is left/right, ±2 up/down (a whole grid row).
    Move(isize),
    /// Enter; Shift keeps the panel open (pick several) or pastes clipboard entries as plain text.
    Activate(bool),
    /// Delete the selected clipboard entry.
    Delete,
    /// Ctrl+P: pin the selected clipboard entry.
    Pin,
    Tab(Tab),
    /// A typed character starts or extends the search.
    Type(String),
}

/// Tab and Shift+Tab cycle through these.
pub(super) const TAB_ORDER: [Tab; 6] = [Tab::Home, Tab::Emoji, Tab::Gif, Tab::Kaomoji, Tab::Symbols, Tab::Clipboard];

/// `captured`: a widget (the search field) already handled the key.
pub(super) fn key_action(key: &Key, mods: Modifiers, captured: bool, tab: Tab, query_empty: bool) -> Action {
    if tab == Tab::Welcome {
        return match key {
            Key::Named(Named::Escape | Named::Enter) => Action::Close,
            _ => Action::None,
        };
    }
    match key {
        Key::Character(c) if mods.control() && c.as_str().eq_ignore_ascii_case("v") => Action::PasteText,
        Key::Named(Named::Escape) => Action::Close,
        Key::Named(Named::ArrowDown) => Action::Move(2),
        Key::Named(Named::ArrowUp) => Action::Move(-2),
        Key::Named(Named::ArrowRight) if tab != Tab::Clipboard && query_empty => Action::Move(1),
        Key::Named(Named::ArrowLeft) if tab != Tab::Clipboard && query_empty => Action::Move(-1),
        Key::Named(Named::Enter) => Action::Activate(mods.shift()),
        Key::Named(Named::Delete) if tab == Tab::Clipboard && query_empty => Action::Delete,
        Key::Named(Named::Tab) if !captured => {
            let i = TAB_ORDER.iter().position(|t| *t == tab).unwrap_or(0);
            let n = if mods.shift() { i + TAB_ORDER.len() - 1 } else { i + 1 };
            Action::Tab(TAB_ORDER[n % TAB_ORDER.len()])
        }
        Key::Character(c) if !captured && !mods.control() && !mods.alt() && !mods.logo() && matches!(tab, Tab::Clipboard | Tab::Kaomoji | Tab::Symbols) => {
            Action::Type(c.to_string())
        }
        Key::Character(c) if mods.control() && c.as_str().eq_ignore_ascii_case("p") && tab == Tab::Clipboard => Action::Pin,
        _ => Action::None,
    }
}

/// How far the selection moves for `delta` (see `Action::Move`) in a grid of `cols` columns.
pub(super) fn step(tab: Tab, delta: isize, cols: usize) -> isize {
    match tab {
        Tab::Clipboard => delta.signum(),
        _ if delta.abs() == 1 => delta.signum(),
        Tab::Gif => delta.signum() * 3,
        _ => delta.signum() * cols as isize,
    }
}

/// The selection after moving `step` in a list of `len` (> 0) items, kept inside the list.
pub(super) fn next_index(selected: usize, step: isize, len: usize) -> usize {
    (selected as isize + step).clamp(0, len as isize - 1) as usize
}

/// Name of a key for a recorded shortcut, as `hotkey::Combo` spells it; None for keys that can't be one.
pub(super) fn key_name(key: &Key) -> Option<String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn key(s: &str) -> Key {
        Key::Character(s.into())
    }
    fn named(n: Named) -> Key {
        Key::Named(n)
    }
    fn act(k: Key, mods: Modifiers, tab: Tab) -> Action {
        key_action(&k, mods, false, tab, true)
    }
    const NO: Modifiers = Modifiers::empty();

    #[test]
    fn arrows_move_by_one_sideways_and_by_a_row_vertically() {
        assert_eq!(act(named(Named::ArrowRight), NO, Tab::Emoji), Action::Move(1));
        assert_eq!(act(named(Named::ArrowUp), NO, Tab::Emoji), Action::Move(-2));
        // Left/right move the text cursor in the search field and do nothing in the clipboard list.
        assert_eq!(key_action(&named(Named::ArrowLeft), NO, false, Tab::Emoji, false), Action::None);
        assert_eq!(act(named(Named::ArrowLeft), NO, Tab::Clipboard), Action::None);
        assert_eq!(step(Tab::Emoji, 2, 5), 5);
        assert_eq!(step(Tab::Emoji, -1, 5), -1);
        assert_eq!(step(Tab::Gif, -2, 5), -3);
        assert_eq!(step(Tab::Clipboard, 2, 5), 1);
    }

    #[test]
    fn selection_stays_inside_the_list() {
        assert_eq!(next_index(0, -5, 10), 0);
        assert_eq!(next_index(8, 5, 10), 9);
        assert_eq!(next_index(3, 5, 10), 8);
        assert_eq!(next_index(0, 1, 1), 0);
    }

    #[test]
    fn tab_cycles_both_ways() {
        assert_eq!(act(named(Named::Tab), NO, Tab::Home), Action::Tab(Tab::Emoji));
        assert_eq!(act(named(Named::Tab), NO, Tab::Clipboard), Action::Tab(Tab::Home));
        assert_eq!(act(named(Named::Tab), Modifiers::SHIFT, Tab::Home), Action::Tab(Tab::Clipboard));
        assert_eq!(act(named(Named::Tab), Modifiers::SHIFT, Tab::Gif), Action::Tab(Tab::Emoji));
        // Settings are not in the cycle: Tab goes to the first tab.
        assert_eq!(act(named(Named::Tab), NO, Tab::Settings), Action::Tab(Tab::Emoji));
        assert_eq!(key_action(&named(Named::Tab), NO, true, Tab::Home, true), Action::None, "focus moves between fields");
    }

    #[test]
    fn typing_searches_only_where_no_field_has_focus() {
        assert_eq!(act(key("h"), NO, Tab::Kaomoji), Action::Type("h".into()));
        assert_eq!(act(key("h"), Modifiers::SHIFT, Tab::Clipboard), Action::Type("h".into()));
        assert_eq!(key_action(&key("h"), NO, true, Tab::Kaomoji, true), Action::None);
        assert_eq!(act(key("h"), Modifiers::ALT, Tab::Symbols), Action::None);
        // Only the clipboard, kaomoji and symbol tabs start a search by typing here.
        assert_eq!(act(key("h"), NO, Tab::Emoji), Action::None);
    }

    #[test]
    fn clipboard_shortcuts() {
        assert_eq!(act(key("p"), Modifiers::CTRL, Tab::Clipboard), Action::Pin);
        assert_eq!(act(key("P"), Modifiers::CTRL, Tab::Emoji), Action::None);
        assert_eq!(act(named(Named::Delete), NO, Tab::Clipboard), Action::Delete);
        assert_eq!(key_action(&named(Named::Delete), NO, false, Tab::Clipboard, false), Action::None, "deletes text while searching");
        assert_eq!(act(key("V"), Modifiers::CTRL, Tab::Settings), Action::PasteText);
        assert_eq!(act(named(Named::Enter), Modifiers::SHIFT, Tab::Clipboard), Action::Activate(true));
        assert_eq!(act(named(Named::Escape), NO, Tab::Gif), Action::Close);
    }

    #[test]
    fn welcome_page_only_closes() {
        assert_eq!(act(named(Named::Enter), NO, Tab::Welcome), Action::Close);
        assert_eq!(act(named(Named::Escape), NO, Tab::Welcome), Action::Close);
        assert_eq!(act(named(Named::Tab), NO, Tab::Welcome), Action::None);
        assert_eq!(act(key("a"), NO, Tab::Welcome), Action::None);
    }

    #[test]
    fn recorded_key_names() {
        assert_eq!(key_name(&key("v")).as_deref(), Some("V"));
        assert_eq!(key_name(&key(".")).as_deref(), Some("Period"));
        assert_eq!(key_name(&named(Named::F12)).as_deref(), Some("F12"));
        assert_eq!(key_name(&named(Named::Space)).as_deref(), Some("Space"));
        assert_eq!(key_name(&key("ä")), None);
        assert_eq!(key_name(&named(Named::Shift)), None);
        assert_eq!(key_name(&named(Named::Fn)), None);
    }
}
