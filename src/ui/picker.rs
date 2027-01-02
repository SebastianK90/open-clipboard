//! What the picker and clipboard tabs list for a tab, category and search, and the grid geometry.
//! Pure functions of their arguments, so they are unit-tested below.
use super::Tab;
use crate::catalog::{self, EMOJI_GROUPS, Entry, KAOMOJI_GROUPS, Kind, SYMBOL_GROUPS};
use crate::history::{self, Content};
use crate::i18n::{fold, t};

const MAX_RESULTS: usize = 400;

/// A titled block of tiles.
pub(super) type Section = (&'static str, Kind, Vec<&'static Entry>);

/// "Recently used" pseudo-group.
pub(super) const RECENT: usize = usize::MAX;

fn recent_entries(recent: &[String]) -> Vec<&'static Entry> {
    let cat = catalog::get();
    recent
        .iter()
        .filter_map(|r| cat.entries.iter().find(|e| e.text == r || e.emoji.and_then(|em| em.skin_tones()).is_some_and(|mut t| t.any(|x| x.as_str() == r))))
        .collect()
}

pub(super) fn kind_of(tab: Tab) -> Kind {
    match tab {
        Tab::Kaomoji => Kind::Kaomoji,
        Tab::Symbols => Kind::Symbol,
        _ => Kind::Emoji,
    }
}

/// Picker tabs whose position is remembered (GIFs load asynchronously, so they are left out).
pub(super) const PICKER_TABS: [(Tab, &str); 4] = [(Tab::Home, "home"), (Tab::Emoji, "emoji"), (Tab::Kaomoji, "kaomoji"), (Tab::Symbols, "symbols")];

pub(super) fn picker_name(tab: Tab) -> Option<&'static str> {
    PICKER_TABS.iter().find(|p| p.0 == tab).map(|p| p.1)
}

pub(super) fn group_count(kind: Kind) -> usize {
    match kind {
        Kind::Emoji => EMOJI_GROUPS.len(),
        Kind::Kaomoji => KAOMOJI_GROUPS.len(),
        Kind::Symbol => SYMBOL_GROUPS.len(),
    }
}

pub(super) fn group_name(kind: Kind, g: usize) -> &'static str {
    match kind {
        Kind::Emoji => t(EMOJI_GROUPS[g].0, EMOJI_GROUPS[g].1),
        Kind::Kaomoji => t(KAOMOJI_GROUPS[g].0, KAOMOJI_GROUPS[g].1),
        Kind::Symbol => t(SYMBOL_GROUPS[g].0, SYMBOL_GROUPS[g].1),
    }
}

/// What the picker tabs show, as titled sections, in display order (also the keyboard order).
pub(super) fn sections(tab: Tab, group: usize, query: &str, recent: &[String]) -> Vec<Section> {
    let cat = catalog::get();
    let words: Vec<String> = fold(query).split_whitespace().map(str::to_owned).collect();
    let all = |k: Kind| cat.entries.iter().filter(move |e| e.kind == k);
    let recent = |k: Kind| recent_entries(recent).into_iter().filter(|e| e.kind == k).collect::<Vec<_>>();
    if !words.is_empty() {
        let hits = |k: Kind| all(k).filter(|e| e.matches(&words)).take(MAX_RESULTS).collect::<Vec<_>>();
        return match tab {
            Tab::Emoji => vec![(t("Suchergebnisse", "Search results"), Kind::Emoji, hits(Kind::Emoji))],
            _ => [("Emoji", Kind::Emoji), ("Kaomoji", Kind::Kaomoji), (t("Symbole", "Symbols"), Kind::Symbol)]
                .into_iter()
                .map(|(t, k)| (t, k, hits(k)))
                .filter(|s| !s.2.is_empty())
                .collect(),
        };
    }
    if tab == Tab::Home {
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
    let kind = kind_of(tab);
    if group != RECENT {
        return vec![(group_name(kind, group), kind, all(kind).filter(|e| e.group == group).collect())];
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

pub(super) fn entries(tab: Tab, group: usize, query: &str, recent: &[String]) -> Vec<&'static Entry> {
    sections(tab, group, query, recent).into_iter().flat_map(|s| s.2).collect()
}

/// Height of one picker tile (and so of one grid row).
pub(super) fn tile_height(kind: Kind) -> f32 {
    match kind {
        Kind::Emoji => 52.0,
        Kind::Kaomoji => 32.0,
        Kind::Symbol => 44.0,
    }
}

pub(super) fn cols(kind: Kind, width: f32) -> usize {
    let tile = match kind {
        Kind::Emoji => 56.0,
        Kind::Kaomoji => 116.0,
        Kind::Symbol => 56.0,
    };
    (((width - 36.0) / tile) as usize).max(3)
}

/// Whether a grid row at `y` (height `h`) is near enough to the visible part of the list
/// (scrolled to `scroll`, `view_h` high) to get real tiles; the rest are blank spacers.
pub(super) fn row_visible(y: f32, h: f32, scroll: f32, view_h: f32) -> bool {
    const MARGIN: f32 = 400.0;
    y + h >= scroll - MARGIN && y <= scroll + view_h + MARGIN
}

pub(super) fn history_view_items<'a>(items: &'a [history::Item], query: &str) -> Vec<&'a history::Item> {
    let q = fold(query);
    items
        .iter()
        .filter(|i| q.is_empty() || matches!(&i.content, Content::Text { text, .. } if fold(text).contains(&q)))
        .collect()
}

#[cfg(test)]
mod tests {
    // Titles are not compared: they follow the global UI language, which other tests switch.
    use super::*;

    fn texts(s: &Section) -> Vec<&'static str> {
        s.2.iter().map(|e| e.text).collect()
    }

    #[test]
    fn home_shows_recents_first_then_fills_up_to_12_6_12() {
        let shrug = "¯\\_(ツ)_/¯";
        let recent = vec![shrug.to_string(), "→".to_string(), "not in catalog".to_string()];
        let secs = sections(Tab::Home, RECENT, "", &recent);
        assert_eq!(secs.iter().map(|s| (s.1, s.2.len())).collect::<Vec<_>>(), [(Kind::Emoji, 12), (Kind::Kaomoji, 6), (Kind::Symbol, 12)]);
        assert_eq!(texts(&secs[1])[0], shrug);
        assert_eq!(texts(&secs[2])[0], "→");
        // A recent entry is not listed twice.
        assert_eq!(texts(&secs[1]).iter().filter(|t| **t == shrug).count(), 1);
    }

    #[test]
    fn recent_skin_tone_variant_finds_its_base_emoji() {
        let secs = sections(Tab::Emoji, RECENT, "", &["👍🏽".to_string()]);
        assert_eq!(texts(&secs[0]), ["👍"], "recents section first");
    }

    #[test]
    fn no_recents_section_when_nothing_was_used() {
        let secs = sections(Tab::Symbols, RECENT, "", &[]);
        assert_eq!(secs.len(), 1, "recents are left out, first category only");
        assert!(secs[0].2.iter().all(|e| e.kind == Kind::Symbol && e.group == 0));
        // Kaomoji show every category on the start page.
        assert_eq!(sections(Tab::Kaomoji, RECENT, "", &[]).len(), KAOMOJI_GROUPS.len());
    }

    #[test]
    fn chosen_category_lists_only_that_group() {
        let secs = sections(Tab::Kaomoji, 2, "", &["¯\\_(ツ)_/¯".to_string()]);
        assert_eq!(secs.len(), 1);
        assert!(!secs[0].2.is_empty() && secs[0].2.iter().all(|e| e.kind == Kind::Kaomoji && e.group == 2));
    }

    #[test]
    fn search_spans_all_kinds_outside_the_emoji_tab() {
        let secs = sections(Tab::Home, RECENT, "Arrow", &[]);
        assert!(secs.iter().all(|s| !s.2.is_empty()), "empty sections are dropped");
        assert!(secs.iter().any(|s| s.1 == Kind::Symbol && s.2.iter().any(|e| e.text == "→")));
        // The emoji tab only searches emoji, in one section.
        let emoji = sections(Tab::Emoji, RECENT, "arrow", &[]);
        assert_eq!(emoji.len(), 1);
        assert!(emoji[0].2.iter().all(|e| e.kind == Kind::Emoji));
        assert_eq!(sections(Tab::Symbols, RECENT, "zzqxj", &[]).len(), 0);
    }

    #[test]
    fn search_results_are_capped() {
        let n: usize = sections(Tab::Emoji, RECENT, "a", &[]).iter().map(|s| s.2.len()).sum();
        assert!(n <= MAX_RESULTS, "{n}");
    }

    #[test]
    fn entries_follow_section_order() {
        let flat = entries(Tab::Home, RECENT, "", &[]);
        let secs = sections(Tab::Home, RECENT, "", &[]);
        assert_eq!(flat.iter().map(|e| e.text).collect::<Vec<_>>(), secs.iter().flat_map(texts).collect::<Vec<_>>());
    }

    #[test]
    fn grid_has_at_least_three_columns() {
        assert_eq!(cols(Kind::Emoji, 0.0), 3);
        assert_eq!(cols(Kind::Emoji, 360.0), 5);
        assert_eq!(cols(Kind::Kaomoji, 360.0), 3);
        assert!(cols(Kind::Symbol, 1000.0) > cols(Kind::Kaomoji, 1000.0));
    }

    #[test]
    fn only_rows_near_the_view_are_drawn() {
        assert!(row_visible(0.0, 52.0, 0.0, 400.0));
        assert!(row_visible(790.0, 52.0, 0.0, 400.0), "inside the margin below");
        assert!(!row_visible(900.0, 52.0, 0.0, 400.0));
        assert!(!row_visible(0.0, 52.0, 1000.0, 400.0), "far above");
        assert!(row_visible(560.0, 52.0, 1000.0, 400.0), "touches the margin above");
    }

    #[test]
    fn clipboard_search_is_case_insensitive() {
        let item = |id, text: &str| history::Item { id, content: Content::Text { text: text.into(), html: None }, pinned: false, time: 0, hash: id };
        let items = [item(1, "Hello World"), item(2, "other"), item(3, "İstanbul")];
        assert_eq!(history_view_items(&items, "").len(), 3);
        assert_eq!(history_view_items(&items, "WORLD").iter().map(|i| i.id).collect::<Vec<_>>(), [1]);
        assert_eq!(history_view_items(&items, "istanbul").iter().map(|i| i.id).collect::<Vec<_>>(), [3]);
        assert!(history_view_items(&items, "nope").is_empty());
    }
}
