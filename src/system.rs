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
    let ini = dirs::config_dir().and_then(|d| std::fs::read_to_string(d.join("kdeglobals")).ok()).unwrap_or_default();
    from_kdeglobals(&ini)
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
            } else if inside {
                if let Some(v) = line.strip_prefix(key).and_then(|r| r.trim_start().strip_prefix('=')) {
                    let c: Vec<u8> = v.split(',').filter_map(|n| n.trim().parse().ok()).collect();
                    return (c.len() >= 3).then(|| Color::from_rgb8(c[0], c[1], c[2]));
                }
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
}
