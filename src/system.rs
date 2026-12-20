//! Light/dark mode and accent colour of the desktop: Windows personalization, KDE Plasma kdeglobals.
use iced::Color;

/// Windows' default blue, as Win+V shows it on light and dark.
const FALLBACK: (Color, Color) = (Color::from_rgb8(0x00, 0x5F, 0xB8), Color::from_rgb8(0x60, 0xCD, 0xFF));

pub struct Look {
    pub dark: bool,
    pub accent: Color,
}

#[cfg(windows)]
pub fn look() -> Look {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RegGetValueW};
    fn read(key: &str, value: &str, flags: u32, buf: &mut [u8]) -> bool {
        let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let mut len = buf.len() as u32;
        unsafe { RegGetValueW(HKEY_CURRENT_USER, w(key).as_ptr(), w(value).as_ptr(), flags, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut len) == 0 }
    }
    let mut light = [1u8; 4];
    let dark = read(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme", RRF_RT_REG_DWORD, &mut light) && light[0] == 0;
    // AccentPalette holds 8 RGBA shades, light to dark; Windows uses Light2 on dark and Dark1 on light themes.
    let mut pal = [0u8; 32];
    let accent = if read(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent", "AccentPalette", RRF_RT_REG_BINARY, &mut pal) {
        let i = if dark { 4 } else { 16 };
        Color::from_rgb8(pal[i], pal[i + 1], pal[i + 2])
    } else if dark {
        FALLBACK.1
    } else {
        FALLBACK.0
    };
    Look { dark, accent }
}

#[cfg(not(windows))]
pub fn look() -> Look {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_ascii_uppercase();
    if desktop.contains("KDE")
        && let Some(ini) = dirs::config_dir().and_then(|d| std::fs::read_to_string(d.join("kdeglobals")).ok())
        && !ini.trim().is_empty()
    {
        return from_kdeglobals(&ini);
    }
    if (desktop.contains("CINNAMON") || desktop.contains("GNOME") || desktop.contains("MATE") || desktop.contains("XFCE"))
        && let Some(l) = from_gsettings(&desktop)
    {
        return l;
    }
    let ini = dirs::config_dir().and_then(|d| std::fs::read_to_string(d.join("kdeglobals")).ok()).unwrap_or_default();
    from_kdeglobals(&ini)
}

#[cfg(not(windows))]
fn gsettings_get(schema: &str, key: &str) -> Option<String> {
    let out = std::process::Command::new("gsettings").args(["get", schema, key]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().trim_matches('\'').to_string();
    (!s.is_empty()).then_some(s)
}

#[cfg(not(windows))]
fn from_gsettings(desktop_upper: &str) -> Option<Look> {
    let (theme, scheme, accent) = if desktop_upper.contains("CINNAMON") {
        let theme = gsettings_get("org.cinnamon.desktop.interface", "gtk-theme").unwrap_or_default();
        let scheme = gsettings_get("org.x.apps.portal", "color-scheme")
            .or_else(|| gsettings_get("org.gnome.desktop.interface", "color-scheme"))
            .unwrap_or_default();
        let accent = gsettings_get("org.gnome.desktop.interface", "accent-color");
        (theme, scheme, accent)
    } else {
        let theme = gsettings_get("org.gnome.desktop.interface", "gtk-theme").unwrap_or_default();
        let scheme = gsettings_get("org.gnome.desktop.interface", "color-scheme").unwrap_or_default();
        let accent = gsettings_get("org.gnome.desktop.interface", "accent-color");
        (theme, scheme, accent)
    };
    if theme.is_empty() && scheme.is_empty() && accent.is_none() {
        return None;
    }
    Some(from_gtk_settings(&theme, &scheme, accent.as_deref()))
}

#[cfg_attr(windows, allow(dead_code))]
fn named_accent(name: &str) -> Option<Color> {
    Some(match name {
        "aqua" => Color::from_rgb8(0x1F, 0x9E, 0xDE),
        "blue" => Color::from_rgb8(0x0C, 0x75, 0xDE),
        "cyan" => Color::from_rgb8(0x14, 0xB8, 0xA6),
        "green" => Color::from_rgb8(0x35, 0xA8, 0x54),
        "grey" | "gray" | "slate" => Color::from_rgb8(0x70, 0x73, 0x7A),
        "orange" => Color::from_rgb8(0xFF, 0x71, 0x39),
        "pink" => Color::from_rgb8(0xE5, 0x49, 0x80),
        "purple" => Color::from_rgb8(0x8C, 0x5D, 0xD9),
        "red" => Color::from_rgb8(0xE8, 0x21, 0x27),
        "sand" | "yellow" => Color::from_rgb8(0xC5, 0xA0, 0x7C),
        "teal" => Color::from_rgb8(0x19, 0x9C, 0xA8),
        _ => return None,
    })
}

/// Parses Cinnamon / GNOME GTK theme name, Freedesktop color-scheme, and optional accent name.
#[cfg_attr(windows, allow(dead_code))]
fn from_gtk_settings(theme: &str, color_scheme: &str, accent_name: Option<&str>) -> Look {
    let tl = theme.to_ascii_lowercase();
    let sl = color_scheme.to_ascii_lowercase();
    let dark = sl.contains("prefer-dark") || tl.contains("-dark") || tl.ends_with("dark");
    // Mint-Y / Mint-L themes carry their accent in the suffix (e.g. Mint-Y-Dark-Aqua); plain Mint-Y/Mint-L is green.
    let mint_accent = if tl.starts_with("mint-y") || tl.starts_with("mint-l") {
        tl.rsplit('-').next().and_then(named_accent).or_else(|| named_accent("green"))
    } else {
        None
    };
    let accent = mint_accent
        .or_else(|| accent_name.and_then(|a| named_accent(&a.to_ascii_lowercase())))
        .unwrap_or(if dark { FALLBACK.1 } else { FALLBACK.0 });
    Look { dark, accent }
}

/// `[General] AccentColor` (set when the user picks an accent), else the selection colour;
/// dark when the window background is dark.
#[cfg_attr(windows, allow(dead_code))]
fn from_kdeglobals(ini: &str) -> Look {
    let get = |section: &str, key: &str| -> Option<Color> {
        let mut inside = false;
        for line in ini.lines().map(str::trim) {
            if line.starts_with('[') {
                inside = line == format!("[{section}]");
            } else if inside
                && let Some(v) = line.strip_prefix(key).and_then(|r| r.trim_start().strip_prefix('='))
            {
                let c: Vec<u8> = v.split(',').filter_map(|n| n.trim().parse().ok()).collect();
                return (c.len() >= 3).then(|| Color::from_rgb8(c[0], c[1], c[2]));
            }
        }
        None
    };
    let dark = get("Colors:Window", "BackgroundNormal").is_some_and(|c| 0.299 * c.r + 0.587 * c.g + 0.114 * c.b < 0.5);
    let accent = get("General", "AccentColor").or_else(|| get("Colors:Selection", "BackgroundNormal")).unwrap_or(if dark { FALLBACK.1 } else { FALLBACK.0 });
    Look { dark, accent }
}

#[cfg(test)]
mod tests {
    #[test]
    fn kdeglobals() {
        let l = super::from_kdeglobals("[Colors:Window]\nBackgroundNormal=32,35,38\n\n[General]\nAccentColor=61,174,233\n");
        assert!(l.dark);
        assert_eq!(l.accent, iced::Color::from_rgb8(61, 174, 233));
        let l = super::from_kdeglobals("[Colors:Selection]\nBackgroundNormal=1,2,3\n[Colors:Window]\nBackgroundNormal=239,240,241\n");
        assert!(!l.dark);
        assert_eq!(l.accent, iced::Color::from_rgb8(1, 2, 3));
    }

    #[test]
    fn cinnamon_and_gtk_themes() {
        let aqua = super::from_gtk_settings("Mint-Y-Dark-Aqua", "prefer-dark", None);
        assert!(aqua.dark);
        assert_eq!(aqua.accent, iced::Color::from_rgb8(0x1F, 0x9E, 0xDE));
        let mint_green = super::from_gtk_settings("Mint-Y-Dark", "", None);
        assert!(mint_green.dark);
        assert_eq!(mint_green.accent, iced::Color::from_rgb8(0x35, 0xA8, 0x54));
        let light_red = super::from_gtk_settings("Mint-L-Red", "default", None);
        assert!(!light_red.dark);
        assert_eq!(light_red.accent, iced::Color::from_rgb8(0xE8, 0x21, 0x27));
        let gnome_teal = super::from_gtk_settings("Adwaita", "prefer-dark", Some("teal"));
        assert!(gnome_teal.dark);
        assert_eq!(gnome_teal.accent, iced::Color::from_rgb8(0x19, 0x9C, 0xA8));
    }
}
