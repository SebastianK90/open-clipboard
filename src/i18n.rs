//! Tiny two-language UI: German and English, picked from the system language or the config.
use std::sync::atomic::{AtomicBool, Ordering};

static EN: AtomicBool = AtomicBool::new(true);

/// "de", "en" or "auto" (system language; German only if the system is German).
pub fn set(lang: &str) {
    let de = match lang {
        "de" => true,
        "en" => false,
        _ => system_is_german(),
    };
    EN.store(!de, Ordering::Relaxed);
}

pub fn t(de: &'static str, en: &'static str) -> &'static str {
    if EN.load(Ordering::Relaxed) { en } else { de }
}

#[cfg(windows)]
fn system_is_german() -> bool {
    // Primary language id 0x07 = German.
    unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() & 0x3ff == 0x07 }
}

#[cfg(not(windows))]
fn system_is_german() -> bool {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty()))
        .is_some_and(|l| l.starts_with("de"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn switch() {
        super::set("de");
        assert_eq!(super::t("Ja", "Yes"), "Ja");
        super::set("en");
        assert_eq!(super::t("Ja", "Yes"), "Yes");
    }
}
