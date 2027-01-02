//! UI languages: German and English inline at each call site, the others from strings.tsv
//! (keyed by the English text), picked from the system language or the config.
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Language codes; the index is the column order: de, en inline, the rest in strings.tsv.
pub const CODES: [&str; 8] = ["de", "en", "cs", "fr", "it", "ja", "tr", "es"];

static LANG: AtomicUsize = AtomicUsize::new(1);

/// Tests that switch the global language hold this, so parallel tests don't flip it under each other.
#[cfg(test)]
pub static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// A code from CODES or "auto" (system language; English if it isn't one of ours).
pub fn set(lang: &str) {
    let code = if lang == "auto" { system_lang() } else { lang.to_owned() };
    LANG.store(CODES.iter().position(|c| *c == code).unwrap_or(1), Ordering::Relaxed);
}

/// The active language code, e.g. for API locales.
pub fn code() -> &'static str {
    CODES[LANG.load(Ordering::Relaxed)]
}

fn table() -> &'static HashMap<&'static str, Vec<&'static str>> {
    static T: OnceLock<HashMap<&'static str, Vec<&'static str>>> = OnceLock::new();
    T.get_or_init(|| {
        include_str!("i18n/strings.tsv")
            .lines()
            .filter(|l| !l.is_empty())
            .map(|l| {
                let mut f = l.split('\t');
                (f.next().unwrap_or_default(), f.collect())
            })
            .collect()
    })
}

pub fn t(de: &'static str, en: &'static str) -> &'static str {
    match LANG.load(Ordering::Relaxed) {
        0 => de,
        1 => en,
        i => table().get(en).and_then(|v| v.get(i - 2)).copied().unwrap_or(en),
    }
}

/// Lower case for searching. Turkish has four letters i: "İ" lower-cases to "i" plus a combining dot and
/// "I" to "i" instead of "ı", so without this "istanbul" misses "İstanbul" and "ISPARTA" misses "Isparta".
pub fn fold(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| *c != '\u{307}').map(|c| if c == 'ı' { 'i' } else { c }).collect()
}

#[cfg(windows)]
fn system_lang() -> String {
    let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() } & 0x3ff;
    // Primary language ids: 0x07 German, 0x05 Czech, 0x0c French, 0x10 Italian, 0x11 Japanese, 0x1f Turkish, 0x0a Spanish.
    match id {
        0x07 => "de",
        0x05 => "cs",
        0x0c => "fr",
        0x10 => "it",
        0x11 => "ja",
        0x1f => "tr",
        0x0a => "es",
        _ => "en",
    }
    .into()
}

#[cfg(not(windows))]
fn system_lang() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty()))
        .map(|l| l.chars().take(2).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #[test]
    fn switch() {
        let _g = super::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        super::set("de");
        assert_eq!(super::t("Ja", "Yes"), "Ja");
        super::set("en");
        assert_eq!(super::t("Ja", "Yes"), "Yes");
        super::set("fr");
        assert_eq!(super::t("Speichern", "Save"), "Enregistrer");
        assert_eq!(super::t("Unbekannt", "Not in table"), "Not in table");
        super::set("ja");
        assert_eq!(super::code(), "ja");
        assert_eq!(super::t("Speichern", "Save"), "保存");
        super::set("tr");
        assert_eq!(super::t("Speichern", "Save"), "Kaydet");
        super::set("es");
        assert_eq!(super::t("Speichern", "Save"), "Guardar");
        super::set("en");
    }

    #[test]
    fn table_rows_complete() {
        for l in include_str!("i18n/strings.tsv").lines().filter(|l| !l.is_empty()) {
            let f: Vec<_> = l.split('\t').collect();
            assert!(f.len() == super::CODES.len() - 1 && f.iter().all(|s| !s.trim().is_empty()), "bad row: {l}");
        }
    }
}
